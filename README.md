# Blitz Launcher

> ## ⚠️ In development — 
>
> **Blitz Launcher is still being built and tested. It is not released, and I am not asking or recommending
> that anyone install it yet.** Things may be broken, change without notice, or be removed.
>
> It will be officially available at **[mokio.online](https://mokio.online)** when complete. Please wait for it to be
> announced there, and only download it from there or other official sources.
>
> This repository exists to host the project and its test builds. Anything in the Releases section is
> an early test build, not a finished product, and comes with no support or guarantees.
>
> Blitz Launcher is not approved by or associated with Mojang or Microsoft.

A Minecraft launcher written in Rust with egui (Linux, with Windows builds in testing). It is a port of the earlier Go, Windows-only
Blitz Launcher.

## Install

Not yet. Please wait for the official release at [mokio.online](https://mokio.online).

(Testers only: the test builds are on the Releases page, and the release workflow attaches an `install.sh` to each of them.)

## Features
Mandatory Microsoft sign-in (device code, fixed Azure client ID), vanilla/Fabric/Quilt
instances, game + Java download and launch, console, Modrinth mod search/install with
dependencies, jar drag-and-drop, skin/cape/name management with a 3D skin viewer, settings,
and erase-all-data.

## Changed from the Go version
Windows-only code, dev overrides and the uninstall script are gone ("Uninstall" now removes
the data and the executable). The custom renderer was replaced by egui. The local HTTP API
became direct method calls.

## Forge and NeoForge
Forge (1.7.10 and newer) and NeoForge are installed with their official installer jar, run
headless into the shared game folder the first time an instance is prepared (it can take a few
minutes). Version lists come from the Forge / NeoForge Maven metadata. Modrinth mod search and
install works for them too. Paper is no longer offered.

## Stevenarella (Rust client)
A game type that runs [Stevenarella](https://github.com/iceiix/stevenarella), a Minecraft-compatible
client written in Rust, for every version it supports (1.7.10 to 1.18.2, 28 versions). It has no
prebuilt downloads, so the first launch downloads the source and builds it with `cargo`
and sets up everything it needs, so Play is the only step and nothing is asked of you. On Linux, if the system
lacks the build tools (C compiler, cmake, pkg-config, OpenSSL, XCB, fontconfig), the launcher downloads its own
private copy into its data folder (`shared/build-tools`, about 1 GB; micromamba with conda-forge packages) and also
a private Rust if you have none. That needs no administrator rights, shows no password window, changes nothing
outside the launcher's folder, and works on any distro; if the system already has the tools they are used instead.
The client is then built once (about 8 minutes). On macOS the launcher installs Apple's command line tools behind
the standard administrator password window; on Windows it downloads Microsoft's Build Tools installer and runs it
through the UAC window. It does not use Java or Mojang's game files. It only joins servers, and cannot sign in with
Microsoft, so use offline-mode servers: set a server address on the instance and the launcher passes your account
name, version and server.
