package net.blitz.client;

import java.util.List;

/** The modules this client implements. Ids match the ones the Blitz launcher writes into the config. */
final class Modules {
	record Mod(String id, String name, String category, boolean hud, boolean defaultOn, float x, float y) {}

	static final List<Mod> ALL = List.of(
		new Mod("fps", "FPS display", "Info", true, true, 0.02f, 0.03f),
		new Mod("cps", "CPS counter", "Info", true, true, 0.02f, 0.11f),
		new Mod("coords", "Coordinates", "Info", true, true, 0.02f, 0.27f),
		new Mod("direction", "Direction", "Info", true, false, 0.44f, 0.03f),
		new Mod("clock", "Clock", "Info", true, false, 0.88f, 0.03f),
		new Mod("memory", "Memory usage", "Info", true, false, 0.02f, 0.35f),
		new Mod("speed", "Speed", "Info", true, false, 0.02f, 0.43f),
		new Mod("day", "Day counter", "Info", true, false, 0.88f, 0.11f),
		new Mod("armor", "Armor status", "Combat", true, true, 0.87f, 0.45f),
		new Mod("potions", "Potion effects", "Combat", true, false, 0.84f, 0.19f),
		new Mod("combo", "Combo counter", "Combat", true, false, 0.44f, 0.40f),
		new Mod("reach", "Reach display", "Combat", true, false, 0.44f, 0.47f),
		new Mod("keystrokes", "Keystrokes", "Movement", true, true, 0.02f, 0.60f),
		new Mod("sprint", "Toggle sprint", "Movement", true, true, 0.02f, 0.92f),
		new Mod("zoom", "Zoom", "Movement", false, true, 0f, 0f)
	);

	static final List<String> CATEGORIES = List.of("Info", "Combat", "Movement", "Visual");

	static Mod find(String id) {
		for (Mod m : ALL) {
			if (m.id().equals(id)) {
				return m;
			}
		}
		return null;
	}
}
