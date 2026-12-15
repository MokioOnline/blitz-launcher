# Blitz Client (in-game mod)

The in-game side of Blitz: a [Fabric](https://fabricmc.net) mod for **Minecraft 26.1.2** that draws the HUD
modules, a custom crosshair and zoom, and adds an in-game menu to switch modules on and off.
It is configured from the Blitz launcher's **Client mode**, which also installs and launches it.

## How it fits together

* The launcher's client mode keeps a normal Fabric instance called **Blitz Client**. It is hidden from the
  launcher's instance list and only appears in client mode.
  Pressing **Play** creates it the first time, installs Fabric API and this mod's jar,
  writes your client settings to `config/blitzclient.json` inside the instance, and starts the game.
* The mod reads that file (and reloads it if it changes). Switching a module in the in-game menu
  writes the same file; the launcher picks the change up and updates its own settings.
* The release workflow builds this mod first and compiles the jar **into the launcher** (see `build.rs`),
  so pressing Play never depends on a separate download. If a launcher build has no embedded jar, it falls
  back to downloading `blitz-client.jar` from the latest release and refuses it unless its `.sha256`
  matches. For development, a `blitz-client.jar` placed in the Blitz data folder wins over both.
* If the mod ever fails to build, the launcher itself still releases. Play then looks for the jar in older
  releases, and if there is none the game still starts (as plain Fabric plus the optimization mods) and the
  Overview says the mod was left out. Nothing in Play waits for a person; see "Starting the client with no
  clicks" in the main README for the `--play-client` flag.

## Optimization mods

Pressing Play also installs a set of well-known optimization mods, chosen to work together on 26.1.2
(configurable on client mode's **Performance** page):

| Mod | Role | Default |
|-----|------|---------|
| [VulkanMod](https://modrinth.com/mod/vulkanmod) | Vulkan renderer with much faster chunk loading (the original project, not a fork) | on when the computer has Vulkan |
| [Sodium](https://modrinth.com/mod/sodium) | Standard fast renderer | used instead of VulkanMod when there is no Vulkan |
| [Lithium](https://modrinth.com/mod/lithium) | Game logic | on |
| [FerriteCore](https://modrinth.com/mod/ferrite-core) | Memory | on |
| [ModernFix](https://modrinth.com/mod/modernfix) | Startup, memory, fixes | on |
| [Entity Culling](https://modrinth.com/mod/entityculling) | Skip hidden entities | on |
| [More Culling](https://modrinth.com/mod/moreculling) | Skip hidden block faces | on |
| [Krypton](https://modrinth.com/mod/krypton) | Network stack | on |
| [C2ME](https://modrinth.com/mod/c2me-fabric) | Multi-core chunk generation (alpha builds only) | off |

VulkanMod and Sodium cannot run together (VulkanMod's authors state Sodium will never be supported), so only one
is ever installed. Switching renderer removes the other. A mod with no build for 26.1.2 is skipped and reported;
it never stops the game from starting. Mojang's own Vulkan renderer exists only from Minecraft 26.2 on, and
VulkanMod does not support 26.2 or newer yet, which is why this client is built on 26.1.2.

## What is in the game today

| Area | Modules |
|------|---------|
| Info | FPS, CPS, coordinates, direction, clock, memory, speed, day counter |
| Combat | armor status, potion effects, combo counter, reach display |
| Movement | keystrokes, toggle sprint, zoom |
| Visual | custom crosshair (cross, dot, circle, square, diamond, outline, dynamic spread, hit flash) |

Each module honours the launcher's settings for position, size, opacity, colour, background, shadow and
its own options. The launcher also lists modules that are **not in the game yet** (ping, server address,
scoreboard, freelook, time/weather changer, low fire, hurt camera, block outline, particles, old
animations, chat tweaks, quick screenshot, nametags, hit colour). They are marked "planned" there.

Keys (changeable in Minecraft's normal Controls screen, under *Blitz Client*): **Insert** opens the menu,
**C** zooms, **R** toggles sprint. The launcher's Controls page sets the starting keys.

## Building

Needs **Java 25** (what Minecraft 26.1 itself needs).

```sh
cd blitz-client
./gradlew build        # the jar ends up in build/libs/
./gradlew runClient    # start a development game with the mod
```

GitHub builds it on every change (`.github/workflows/client.yml`) and on each release.
If the build fails, the log shows the exact line.

## Updating to a new Minecraft version

Change `minecraft_version`, `fabric_api_version` (and `loader_version`/`loom_version` if needed) in
`gradle.properties` using <https://fabricmc.net/develop>, change `MC` in `src/blitzclient.rs`, and fix
whatever Minecraft changed. Zoom hooks one method in `Camera` (`CameraMixin`); if a Minecraft update
renames it, the hook is skipped and zoom does nothing rather than crashing the game.

## Layout

```
src/client/java/net/blitz/client/
  BlitzClient.java   entry point: keys, HUD registration, tick and attack events
  Config.java        reads/writes config/blitzclient.json, reloads on change
  Hud.java           draws the HUD modules and keystrokes
  Crosshair.java     the custom crosshair
  BlitzScreen.java   the in-game menu
  State.java         live numbers: fps, clicks, speed, combo, zoom
  Modules.java       the module list (ids match the launcher)
  Keys.java          key name -> GLFW code
  mixin/CameraMixin  zoom
```
