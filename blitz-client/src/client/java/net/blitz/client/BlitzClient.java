package net.blitz.client;

import org.lwjgl.glfw.GLFW;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import com.mojang.blaze3d.platform.InputConstants;

import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.keymapping.v1.KeyMappingHelper;
import net.fabricmc.fabric.api.client.rendering.v1.hud.HudElementRegistry;
import net.fabricmc.fabric.api.client.rendering.v1.hud.VanillaHudElements;
import net.fabricmc.fabric.api.event.player.AttackEntityCallback;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.resources.Identifier;
import net.minecraft.world.InteractionResult;

public class BlitzClient implements ClientModInitializer {
	static final Logger LOG = LoggerFactory.getLogger("blitzclient");

	private static KeyMapping menuKey;
	private static KeyMapping zoomKey;
	private static KeyMapping sprintKey;
	private static int pollTicks;

	@Override
	public void onInitializeClient() {
		Config.init();

		KeyMapping.Category category = KeyMapping.Category.register(Identifier.fromNamespaceAndPath("blitzclient", "main"));
		menuKey = KeyMappingHelper.registerKeyMapping(new KeyMapping("key.blitzclient.menu", InputConstants.Type.KEYSYM,
			Keys.glfw(Config.keys.get("menu"), GLFW.GLFW_KEY_INSERT), category));
		zoomKey = KeyMappingHelper.registerKeyMapping(new KeyMapping("key.blitzclient.zoom", InputConstants.Type.KEYSYM,
			Keys.glfw(Config.keys.get("zoom"), GLFW.GLFW_KEY_C), category));
		sprintKey = KeyMappingHelper.registerKeyMapping(new KeyMapping("key.blitzclient.sprint", InputConstants.Type.KEYSYM,
			Keys.glfw(Config.keys.get("sprint"), GLFW.GLFW_KEY_R), category));

		// The modules, drawn above the rest of the HUD.
		HudElementRegistry.attachElementAfter(VanillaHudElements.SUBTITLES, Identifier.fromNamespaceAndPath("blitzclient", "hud"), Hud::render);

		// The custom crosshair replaces the vanilla one only while it is switched on.
		HudElementRegistry.replaceElement(VanillaHudElements.CROSSHAIR, original -> (graphics, tracker) -> {
			if (Config.cross.enabled) {
				Crosshair.draw(graphics);
			} else {
				original.extractRenderState(graphics, tracker);
			}
		});

		ClientTickEvents.END_CLIENT_TICK.register(BlitzClient::tick);

		AttackEntityCallback.EVENT.register((player, level, hand, entity, hitResult) -> {
			if (level.isClientSide()) {
				State.onAttack(player, entity);
			}
			return InteractionResult.PASS;
		});

		LOG.info("Blitz Client loaded ({} modules)", Modules.ALL.size());
	}

	private static void tick(Minecraft mc) {
		if (++pollTicks >= 40) {
			pollTicks = 0;
			Config.poll();
		}
		while (menuKey.consumeClick()) {
			mc.setScreen(new BlitzScreen());
		}
		LocalPlayer p = mc.player;
		if (p == null) {
			State.tickZoom(false, Config.mods.get("zoom"));
			return;
		}
		State.onTick(p);

		while (sprintKey.consumeClick()) {
			State.sprintToggled = !State.sprintToggled;
		}
		if (State.sprintToggled && Config.on("sprint") && mc.options.keyUp.isDown() && !p.isShiftKeyDown()) {
			p.setSprinting(true);
		}

		State.tickZoom(zoomKey.isDown() && mc.screen == null, Config.mods.get("zoom"));
	}
}
