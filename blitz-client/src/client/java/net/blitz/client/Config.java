package net.blitz.client;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import net.fabricmc.loader.api.FabricLoader;

/**
 * The client's settings. The Blitz launcher writes {@code config/blitzclient.json}; this class reads it,
 * reloads it when it changes on disk, and writes back when a module is switched in the in-game menu.
 * Only the fields it changes are touched, so everything else in the file is kept as it was.
 */
final class Config {
	private static final Gson GSON = new GsonBuilder().setPrettyPrinting().create();

	static final class ModCfg {
		boolean enabled;
		float x;
		float y;
		float scale = 1f;
		float opacity = 1f;
		boolean customColor;
		int color = 0xFFFFFF;
		/** 0 = follow the global setting, 1 = always on, 2 = always off. */
		int bg;
		int shadow;
		final Map<String, Float> opts = new HashMap<>();

		float opt(String key, float def) {
			Float v = opts.get(key);
			return v == null ? def : v;
		}

		boolean optB(String key, boolean def) {
			return opt(key, def ? 1f : 0f) > 0.5f;
		}

		int optI(String key, int def) {
			return Math.round(opt(key, def));
		}
	}

	static final class Look {
		int accent = 0xF0345F;
		int textColor = 0xFFFFFF;
		boolean chroma;
		float chromaSpeed = 1f;
		float hudScale = 1f;
		float hudOpacity = 1f;
		boolean textShadow = true;
		boolean bg = true;
		int bgColor = 0x000000;
		float bgOpacity = 0.45f;
		float padding = 5f;
		boolean border;
		int borderColor = 0xFFFFFF;
		float borderWidth = 1f;
	}

	static final class Cross {
		boolean enabled;
		int style;
		int color = 0xFFFFFF;
		float opacity = 1f;
		float size = 6f;
		float thickness = 1.5f;
		float gap = 3f;
		boolean tShape;
		boolean centerDot;
		float dotSize = 2f;
		boolean outline = true;
		int outlineColor = 0x000000;
		float outlineWidth = 0.8f;
		boolean dynamic;
		float dynamicAmount = 6f;
		boolean hitFlash = true;
		int hitColor = 0xFF3B5C;
	}

	static Look look = new Look();
	static Cross cross = new Cross();
	static final Map<String, ModCfg> mods = new HashMap<>();
	static final Map<String, String> keys = new HashMap<>();

	private static Path path;
	private static long stamp = -1;
	private static JsonObject root = new JsonObject();

	private Config() {}

	static void init() {
		path = FabricLoader.getInstance().getConfigDir().resolve("blitzclient.json");
		if (Files.exists(path)) {
			load();
		} else {
			root = defaults();
			rebuild();
			save();
		}
	}

	/** Called a couple of times a second: pick up changes the launcher or another tool made. */
	static void poll() {
		try {
			if (path != null && Files.exists(path) && Files.getLastModifiedTime(path).toMillis() != stamp) {
				load();
			}
		} catch (IOException ignored) {
			// try again next time
		}
	}

	private static void load() {
		try {
			String text = Files.readString(path);
			JsonElement el = JsonParser.parseString(text);
			if (el.isJsonObject()) {
				root = el.getAsJsonObject();
			}
			stamp = Files.getLastModifiedTime(path).toMillis();
		} catch (Exception e) {
			BlitzClient.LOG.warn("Could not read {}: {}", path, e.toString());
		}
		rebuild();
	}

	private static JsonObject defaults() {
		JsonObject r = new JsonObject();
		JsonObject m = new JsonObject();
		for (Modules.Mod mod : Modules.ALL) {
			JsonObject o = new JsonObject();
			o.addProperty("enabled", mod.defaultOn());
			o.addProperty("x", mod.x());
			o.addProperty("y", mod.y());
			m.add(mod.id(), o);
		}
		r.add("modules", m);
		return r;
	}

	static void save() {
		try {
			Files.createDirectories(path.getParent());
			Files.writeString(path, GSON.toJson(root));
			stamp = Files.getLastModifiedTime(path).toMillis();
		} catch (IOException e) {
			BlitzClient.LOG.warn("Could not save {}: {}", path, e.toString());
		}
	}

	/* ---------- changing things from the in-game menu ---------- */

	static void setEnabled(String id, boolean on) {
		JsonObject modules = obj(root, "modules");
		JsonObject m = obj(modules, id);
		m.addProperty("enabled", on);
		rebuild();
		save();
	}

	static void setCrosshair(boolean on) {
		obj(root, "crosshair").addProperty("enabled", on);
		rebuild();
		save();
	}

	private static JsonObject obj(JsonObject parent, String key) {
		JsonElement e = parent.get(key);
		if (e != null && e.isJsonObject()) {
			return e.getAsJsonObject();
		}
		JsonObject o = new JsonObject();
		parent.add(key, o);
		return o;
	}

	/* ---------- reading ---------- */

	static boolean on(String id) {
		ModCfg m = mods.get(id);
		return m != null && m.enabled;
	}

	private static void rebuild() {
		JsonObject ap = sub(root, "appearance");
		Look l = new Look();
		l.accent = rgb(ap, "accent", l.accent);
		l.textColor = rgb(ap, "text_color", l.textColor);
		l.chroma = bool(ap, "chroma", l.chroma);
		l.chromaSpeed = num(ap, "chroma_speed", l.chromaSpeed);
		l.hudScale = num(ap, "hud_scale", l.hudScale);
		l.hudOpacity = num(ap, "hud_opacity", l.hudOpacity);
		l.textShadow = bool(ap, "text_shadow", l.textShadow);
		l.bg = bool(ap, "bg", l.bg);
		l.bgColor = rgb(ap, "bg_color", l.bgColor);
		l.bgOpacity = num(ap, "bg_opacity", l.bgOpacity);
		l.padding = num(ap, "padding", l.padding);
		l.border = bool(ap, "border", l.border);
		l.borderColor = rgb(ap, "border_color", l.borderColor);
		l.borderWidth = num(ap, "border_width", l.borderWidth);
		look = l;

		JsonObject ch = sub(root, "crosshair");
		Cross c = new Cross();
		c.enabled = bool(ch, "enabled", c.enabled);
		c.style = Math.round(num(ch, "style", c.style));
		c.color = rgb(ch, "color", c.color);
		c.opacity = num(ch, "opacity", c.opacity);
		c.size = num(ch, "size", c.size);
		c.thickness = num(ch, "thickness", c.thickness);
		c.gap = num(ch, "gap", c.gap);
		c.tShape = bool(ch, "t_shape", c.tShape);
		c.centerDot = bool(ch, "center_dot", c.centerDot);
		c.dotSize = num(ch, "dot_size", c.dotSize);
		c.outline = bool(ch, "outline", c.outline);
		c.outlineColor = rgb(ch, "outline_color", c.outlineColor);
		c.outlineWidth = num(ch, "outline_width", c.outlineWidth);
		c.dynamic = bool(ch, "dynamic", c.dynamic);
		c.dynamicAmount = num(ch, "dynamic_amount", c.dynamicAmount);
		c.hitFlash = bool(ch, "hit_flash", c.hitFlash);
		c.hitColor = rgb(ch, "hit_color", c.hitColor);
		cross = c;

		JsonObject modules = sub(root, "modules");
		Map<String, ModCfg> fresh = new HashMap<>();
		for (Modules.Mod mod : Modules.ALL) {
			JsonObject o = sub(modules, mod.id());
			ModCfg m = new ModCfg();
			m.enabled = bool(o, "enabled", mod.defaultOn());
			m.x = num(o, "x", mod.x());
			m.y = num(o, "y", mod.y());
			m.scale = num(o, "scale", 1f);
			m.opacity = num(o, "opacity", 1f);
			m.customColor = bool(o, "custom_color", false);
			m.color = rgb(o, "color", 0xFFFFFF);
			m.bg = Math.round(num(o, "bg", 0f));
			m.shadow = Math.round(num(o, "shadow", 0f));
			JsonObject opts = sub(o, "opts");
			for (Map.Entry<String, JsonElement> e : opts.entrySet()) {
				try {
					m.opts.put(e.getKey(), e.getValue().getAsFloat());
				} catch (Exception ignored) {
					// skip anything that is not a number
				}
			}
			fresh.put(mod.id(), m);
		}
		mods.clear();
		mods.putAll(fresh);

		keys.clear();
		JsonObject k = sub(root, "keys");
		for (Map.Entry<String, JsonElement> e : k.entrySet()) {
			try {
				keys.put(e.getKey(), e.getValue().getAsString());
			} catch (Exception ignored) {
				// skip
			}
		}
	}

	private static JsonObject sub(JsonObject parent, String key) {
		JsonElement e = parent.get(key);
		return e != null && e.isJsonObject() ? e.getAsJsonObject() : new JsonObject();
	}

	private static float num(JsonObject o, String key, float def) {
		try {
			JsonElement e = o.get(key);
			return e != null && e.isJsonPrimitive() ? e.getAsFloat() : def;
		} catch (Exception ex) {
			return def;
		}
	}

	private static boolean bool(JsonObject o, String key, boolean def) {
		try {
			JsonElement e = o.get(key);
			return e != null && e.isJsonPrimitive() ? e.getAsBoolean() : def;
		} catch (Exception ex) {
			return def;
		}
	}

	/** Colours are stored as [r, g, b]. */
	private static int rgb(JsonObject o, String key, int def) {
		try {
			JsonElement e = o.get(key);
			if (e != null && e.isJsonArray()) {
				JsonArray a = e.getAsJsonArray();
				if (a.size() >= 3) {
					return (a.get(0).getAsInt() & 255) << 16 | (a.get(1).getAsInt() & 255) << 8 | (a.get(2).getAsInt() & 255);
				}
			}
		} catch (Exception ex) {
			// fall through
		}
		return def;
	}
}
