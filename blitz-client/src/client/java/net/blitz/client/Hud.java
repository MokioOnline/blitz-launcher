package net.blitz.client;

import java.time.LocalTime;
import java.time.format.DateTimeFormatter;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

import net.minecraft.client.DeltaTracker;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.item.ItemStack;

/** Draws every enabled HUD module. */
final class Hud {
	private Hud() {}

	static void render(GuiGraphicsExtractor g, DeltaTracker tracker) {
		Minecraft mc = Minecraft.getInstance();
		State.onFrame(mc);
		LocalPlayer p = mc.player;
		if (p == null || mc.level == null) {
			return;
		}
		for (Modules.Mod mod : Modules.ALL) {
			if (!mod.hud()) {
				continue;
			}
			Config.ModCfg m = Config.mods.get(mod.id());
			if (m == null || !m.enabled) {
				continue;
			}
			if (mod.id().equals("keystrokes")) {
				drawKeystrokes(g, mc, m);
				continue;
			}
			List<String> lines = lines(mod.id(), m, mc, p);
			if (!lines.isEmpty()) {
				drawBox(g, mc.font, lines, m);
			}
		}
	}

	/* ---------- text for each module ---------- */

	private static List<String> lines(String id, Config.ModCfg m, Minecraft mc, LocalPlayer p) {
		List<String> out = new ArrayList<>();
		switch (id) {
			case "fps" -> {
				int f = State.fps;
				out.add(switch (m.optI("format", 0)) {
					case 1 -> "FPS: " + f;
					case 2 -> "[" + f + "]";
					default -> f + " FPS";
				});
				if (m.optB("avg", false)) {
					out.add("Avg " + State.fpsAverage());
				}
			}
			case "cps" -> {
				String n = m.optI("buttons", 1) == 1 ? State.leftCps() + " | " + State.rightCps() : String.valueOf(State.leftCps());
				out.add(m.optB("label", true) ? n + " CPS" : n);
			}
			case "coords" -> {
				int d = Math.max(0, Math.min(3, m.optI("dec", 1)));
				String fx = "%." + d + "f";
				if (m.optB("y", true)) {
					out.add(String.format(Locale.ROOT, "XYZ: " + fx + " / " + fx + " / " + fx, p.getX(), p.getY(), p.getZ()));
				} else {
					out.add(String.format(Locale.ROOT, "XZ: " + fx + " / " + fx, p.getX(), p.getZ()));
				}
			}
			case "direction" -> {
				String[] compass = {"S", "SW", "W", "NW", "N", "NE", "E", "SE"};
				String[] names = {"South", "South-west", "West", "North-west", "North", "North-east", "East", "South-east"};
				float yaw = ((p.getYRot() % 360f) + 360f) % 360f;
				int i = (int) ((yaw + 22.5f) / 45f) % 8;
				out.add(m.optI("style", 0) == 0 ? compass[i] : "Facing: " + names[i]);
			}
			case "clock" -> {
				boolean sec = m.optB("sec", false);
				String pattern = m.optI("fmt", 0) == 0 ? (sec ? "HH:mm:ss" : "HH:mm") : (sec ? "h:mm:ss a" : "h:mm a");
				out.add(LocalTime.now().format(DateTimeFormatter.ofPattern(pattern, Locale.ENGLISH)));
			}
			case "memory" -> {
				Runtime rt = Runtime.getRuntime();
				long used = rt.totalMemory() - rt.freeMemory();
				long max = rt.maxMemory();
				String text = m.optI("unit", 0) == 0
					? "Mem: " + (used >> 20) + " / " + (max >> 20) + " MB"
					: String.format(Locale.ROOT, "Mem: %.1f / %.1f GB", used / 1073741824.0, max / 1073741824.0);
				if (m.optB("pct", true)) {
					text += " (" + Math.round(used * 100.0 / max) + "%)";
				}
				out.add(text);
			}
			case "speed" -> out.add(m.optI("unit", 0) == 0
				? String.format(Locale.ROOT, "%.1f b/s", State.speed)
				: String.format(Locale.ROOT, "%.1f km/h", State.speed * 3.6f));
			case "day" -> out.add("Day " + (mc.level.getGameTime() / 24000L + 1L));
			case "combo" -> out.add("Combo: " + State.combo);
			case "reach" -> {
				int d = Math.max(0, Math.min(2, m.optI("dec", 2)));
				out.add(String.format(Locale.ROOT, "%." + d + "f blocks", State.lastReach));
			}
			case "armor" -> armor(out, m, p);
			case "potions" -> potions(out, m, p);
			case "sprint" -> {
				if (State.sprintToggled) {
					out.add(m.optB("status", true) ? "[Sprinting (Toggled)]" : "Sprint");
				}
			}
			default -> {
				// not a text module
			}
		}
		return out;
	}

	private static void armor(List<String> out, Config.ModCfg m, LocalPlayer p) {
		EquipmentSlot[] slots = {EquipmentSlot.HEAD, EquipmentSlot.CHEST, EquipmentSlot.LEGS, EquipmentSlot.FEET};
		String[] names = {"Helm", "Chest", "Legs", "Boots"};
		int mode = m.optI("mode", 1);
		List<String> parts = new ArrayList<>();
		for (int i = 0; i < slots.length; i++) {
			ItemStack s = p.getItemBySlot(slots[i]);
			if (s.isEmpty()) {
				continue;
			}
			if (s.isDamageableItem()) {
				int left = s.getMaxDamage() - s.getDamageValue();
				int pct = Math.round(left * 100f / Math.max(1, s.getMaxDamage()));
				parts.add(switch (mode) {
					case 0 -> names[i] + " " + left;
					case 2 -> names[i] + " " + "|".repeat(Math.max(1, pct / 10));
					default -> names[i] + " " + pct + "%";
				});
			} else {
				parts.add(names[i]);
			}
		}
		if (parts.isEmpty()) {
			return;
		}
		if (m.optI("layout", 0) == 0) {
			out.addAll(parts);
		} else {
			out.add(String.join("   ", parts));
		}
	}

	private static void potions(List<String> out, Config.ModCfg m, LocalPlayer p) {
		for (MobEffectInstance e : p.getActiveEffects()) {
			if (e.isAmbient() && m.optB("ambient", false)) {
				continue;
			}
			String name = e.getEffect().value().getDisplayName().getString();
			int level = e.getAmplifier() + 1;
			if (level > 1) {
				name += " " + roman(level);
			}
			if (m.optB("timer", true)) {
				int d = e.getDuration();
				if (d < 0) {
					name += "  **:**";
				} else {
					int s = d / 20;
					name += String.format(Locale.ROOT, "  %d:%02d", s / 60, s % 60);
				}
			}
			out.add(name);
		}
	}

	private static String roman(int n) {
		String[] r = {"", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"};
		return n >= 0 && n < r.length ? r[n] : String.valueOf(n);
	}

	/* ---------- drawing ---------- */

	private static int alpha(Config.ModCfg m) {
		float a = Math.max(0.1f, Math.min(1f, m.opacity * Config.look.hudOpacity));
		return Math.round(255f * a);
	}

	private static int textColor(Config.ModCfg m) {
		int rgb = m.customColor ? m.color : (Config.look.chroma ? chroma() : Config.look.textColor);
		return alpha(m) << 24 | (rgb & 0xFFFFFF);
	}

	/** A rainbow that moves over time. */
	private static int chroma() {
		float speed = Math.max(0.1f, Config.look.chromaSpeed);
		float hue = (System.currentTimeMillis() % (long) (8000 / speed)) / (8000f / speed);
		float h = hue * 6f;
		float x = 1f - Math.abs(h % 2f - 1f);
		float r, gr, b;
		switch ((int) h) {
			case 0 -> { r = 1; gr = x; b = 0; }
			case 1 -> { r = x; gr = 1; b = 0; }
			case 2 -> { r = 0; gr = 1; b = x; }
			case 3 -> { r = 0; gr = x; b = 1; }
			case 4 -> { r = x; gr = 0; b = 1; }
			default -> { r = 1; gr = 0; b = x; }
		}
		return Math.round(r * 255) << 16 | Math.round(gr * 255) << 8 | Math.round(b * 255);
	}

	private static boolean wantsBg(Config.ModCfg m) {
		return m.bg == 1 || (m.bg == 0 && Config.look.bg);
	}

	private static boolean wantsShadow(Config.ModCfg m) {
		return m.shadow == 1 || (m.shadow == 0 && Config.look.textShadow);
	}

	private static int bgColor(Config.ModCfg m) {
		int a = Math.round(255f * Math.max(0f, Math.min(1f, Config.look.bgOpacity * m.opacity * Config.look.hudOpacity)));
		return a << 24 | (Config.look.bgColor & 0xFFFFFF);
	}

	private static void outline(GuiGraphicsExtractor g, int x1, int y1, int x2, int y2, int w, int color) {
		g.fill(x1, y1, x2, y1 + w, color);
		g.fill(x1, y2 - w, x2, y2, color);
		g.fill(x1, y1 + w, x1 + w, y2 - w, color);
		g.fill(x2 - w, y1 + w, x2, y2 - w, color);
	}

	private static void drawBox(GuiGraphicsExtractor g, Font font, List<String> lines, Config.ModCfg m) {
		int pad = Math.max(0, Math.round(Config.look.padding));
		int lh = font.lineHeight + 1;
		int w = 0;
		for (String line : lines) {
			w = Math.max(w, font.width(line));
		}
		int bw = w + pad * 2;
		int bh = lines.size() * lh - 1 + pad * 2;
		float s = Math.max(0.3f, m.scale * Config.look.hudScale);
		float x = Math.max(0f, Math.min(m.x * g.guiWidth(), g.guiWidth() - bw * s));
		float y = Math.max(0f, Math.min(m.y * g.guiHeight(), g.guiHeight() - bh * s));

		g.pose().pushMatrix();
		g.pose().scale(s);
		int lx = Math.round(x / s);
		int ly = Math.round(y / s);
		if (wantsBg(m)) {
			g.fill(lx, ly, lx + bw, ly + bh, bgColor(m));
		}
		if (Config.look.border) {
			int a = alpha(m) << 24 | (Config.look.borderColor & 0xFFFFFF);
			outline(g, lx, ly, lx + bw, ly + bh, Math.max(1, Math.round(Config.look.borderWidth)), a);
		}
		int color = textColor(m);
		int shadow = Math.round(alpha(m) * 0.6f) << 24;
		int ty = ly + pad;
		for (String line : lines) {
			if (wantsShadow(m)) {
				g.text(font, line, lx + pad + 1, ty + 1, shadow);
			}
			g.text(font, line, lx + pad, ty, color);
			ty += lh;
		}
		g.pose().popMatrix();
	}

	private static void drawKeystrokes(GuiGraphicsExtractor g, Minecraft mc, Config.ModCfg m) {
		Font font = mc.font;
		int layout = m.optI("layout", 1);
		int ks = Math.max(12, Math.round(m.opt("size", 28f) * 0.9f));
		int gap = 3;
		int width = ks * 3 + gap * 2;
		int height = ks * 2 + gap;
		int spaceH = Math.round(ks * 0.6f);
		int mouseH = Math.round(ks * 0.8f);
		if (layout >= 1) {
			height += spaceH + gap;
		}
		if (layout == 2) {
			height += mouseH + gap;
		}
		float s = Math.max(0.3f, m.scale * Config.look.hudScale);
		float x = Math.max(0f, Math.min(m.x * g.guiWidth(), g.guiWidth() - width * s));
		float y = Math.max(0f, Math.min(m.y * g.guiHeight(), g.guiHeight() - height * s));

		g.pose().pushMatrix();
		g.pose().scale(s);
		int ox = Math.round(x / s);
		int oy = Math.round(y / s);
		int idle = wantsBg(m) ? bgColor(m) : (0x5A << 24);
		int pressed = 0xD9 << 24 | (Config.look.accent & 0xFFFFFF);
		int color = textColor(m);

		key(g, font, "W", mc.options.keyUp.isDown(), ox + ks + gap, oy, ks, ks, idle, pressed, color);
		int y1 = oy + ks + gap;
		key(g, font, "A", mc.options.keyLeft.isDown(), ox, y1, ks, ks, idle, pressed, color);
		key(g, font, "S", mc.options.keyDown.isDown(), ox + ks + gap, y1, ks, ks, idle, pressed, color);
		key(g, font, "D", mc.options.keyRight.isDown(), ox + (ks + gap) * 2, y1, ks, ks, idle, pressed, color);
		int y2 = y1 + ks + gap;
		if (layout >= 1) {
			key(g, font, "", mc.options.keyJump.isDown(), ox, y2, width, spaceH, idle, pressed, color);
			g.fill(ox + width / 2 - ks / 3, y2 + spaceH / 2, ox + width / 2 + ks / 3, y2 + spaceH / 2 + 1, color);
			y2 += spaceH + gap;
		}
		if (layout == 2) {
			int half = (width - gap) / 2;
			key(g, font, "LMB", State.leftDown(), ox, y2, half, mouseH, idle, pressed, color);
			key(g, font, "RMB", State.rightDown(), ox + half + gap, y2, half, mouseH, idle, pressed, color);
		}
		g.pose().popMatrix();
	}

	private static void key(GuiGraphicsExtractor g, Font font, String label, boolean down, int x, int y, int w, int h, int idle, int pressed, int color) {
		g.fill(x, y, x + w, y + h, down ? pressed : idle);
		if (!label.isEmpty()) {
			g.centeredText(font, label, x + w / 2, y + (h - font.lineHeight) / 2 + 1, color);
		}
	}
}
