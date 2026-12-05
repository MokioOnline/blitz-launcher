package net.blitz.client;

import java.util.ArrayDeque;

import org.lwjgl.glfw.GLFW;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.player.Player;

/** Live numbers the HUD modules show: frame rate, clicks, speed, combo and zoom. */
final class State {
	private State() {}

	/* ---------- frames per second (counted here, one per rendered HUD frame) ---------- */
	static int fps;
	private static int frames;
	private static long fpsStart = System.currentTimeMillis();
	private static final float[] fpsHistory = new float[10];
	private static int fpsHistoryCount;

	/* ---------- clicks per second ---------- */
	private static final ArrayDeque<Long> leftClicks = new ArrayDeque<>();
	private static final ArrayDeque<Long> rightClicks = new ArrayDeque<>();
	private static boolean leftDown;
	private static boolean rightDown;

	/* ---------- movement ---------- */
	static float speed; // blocks per second
	private static double lastX;
	private static double lastZ;
	private static boolean haveLast;

	/* ---------- combat ---------- */
	static int combo;
	static float lastReach;
	static long lastHit;
	static long flashUntil;

	/* ---------- toggles ---------- */
	static boolean sprintToggled;

	/** Called once for every rendered HUD frame. */
	static void onFrame(Minecraft mc) {
		long now = System.currentTimeMillis();
		frames++;
		if (now - fpsStart >= 1000) {
			fps = frames;
			frames = 0;
			fpsStart = now;
			fpsHistory[fpsHistoryCount % fpsHistory.length] = fps;
			fpsHistoryCount++;
		}
		pollMouse(mc, now);
	}

	static int fpsAverage() {
		int n = Math.min(fpsHistoryCount, fpsHistory.length);
		if (n == 0) {
			return fps;
		}
		float sum = 0;
		for (int i = 0; i < n; i++) {
			sum += fpsHistory[i];
		}
		return Math.round(sum / n);
	}

	/** Mouse buttons are polled every frame so quick clicks are not missed between ticks. */
	private static void pollMouse(Minecraft mc, long now) {
		long window = mc.getWindow().handle();
		boolean l = GLFW.glfwGetMouseButton(window, GLFW.GLFW_MOUSE_BUTTON_LEFT) == GLFW.GLFW_PRESS;
		boolean r = GLFW.glfwGetMouseButton(window, GLFW.GLFW_MOUSE_BUTTON_RIGHT) == GLFW.GLFW_PRESS;
		if (l && !leftDown) {
			leftClicks.addLast(now);
		}
		if (r && !rightDown) {
			rightClicks.addLast(now);
		}
		leftDown = l;
		rightDown = r;
		while (!leftClicks.isEmpty() && now - leftClicks.peekFirst() > 1000) {
			leftClicks.removeFirst();
		}
		while (!rightClicks.isEmpty() && now - rightClicks.peekFirst() > 1000) {
			rightClicks.removeFirst();
		}
	}

	static int leftCps() {
		return leftClicks.size();
	}

	static int rightCps() {
		return rightClicks.size();
	}

	static boolean leftDown() {
		return leftDown;
	}

	static boolean rightDown() {
		return rightDown;
	}

	/** Once per game tick. */
	static void onTick(LocalPlayer p) {
		if (haveLast) {
			double dx = p.getX() - lastX;
			double dz = p.getZ() - lastZ;
			float now = (float) (Math.sqrt(dx * dx + dz * dz) * 20.0);
			speed += (now - speed) * 0.3f;
		}
		lastX = p.getX();
		lastZ = p.getZ();
		haveLast = true;

		Config.ModCfg c = Config.mods.get("combo");
		if (c != null) {
			long timeout = Math.round(c.opt("timeout", 3f) * 1000f);
			if (combo > 0 && System.currentTimeMillis() - lastHit > timeout) {
				combo = 0;
			}
			if (combo > 0 && c.optB("reset", true) && p.hurtTime > 0) {
				combo = 0;
			}
		}
	}

	/** The local player attacked something. */
	static void onAttack(Player p, Entity target) {
		long now = System.currentTimeMillis();
		Config.ModCfg c = Config.mods.get("combo");
		long timeout = c == null ? 3000 : Math.round(c.opt("timeout", 3f) * 1000f);
		if (now - lastHit > timeout) {
			combo = 0;
		}
		combo++;
		lastHit = now;
		double dx = target.getX() - p.getX();
		double dy = target.getY() - p.getY();
		double dz = target.getZ() - p.getZ();
		lastReach = (float) Math.sqrt(dx * dx + dy * dy + dz * dz);
		flashUntil = now + 150;
	}

	/** Zero when idle; used by the crosshair to open up while moving. */
	static float spread() {
		return Math.min(1f, speed / 5f);
	}

	/* ---------- zoom ---------- */
	private static float zoom = 1f;

	static void tickZoom(boolean held, Config.ModCfg c) {
		if (c == null) {
			zoom = 1f;
			return;
		}
		float target = held && c.enabled ? Math.max(1f, c.opt("factor", 4f)) : 1f;
		if (!c.optB("smooth", true)) {
			zoom = target;
			return;
		}
		float k = 0.1f + 0.05f * Math.max(1f, c.opt("smoothness", 5f));
		zoom += (target - zoom) * Math.min(0.9f, k);
		if (Math.abs(zoom - target) < 0.01f) {
			zoom = target;
		}
	}

	static float zoomFactor() {
		return zoom;
	}
}
