package net.blitz.client;

import org.lwjgl.glfw.GLFW;

/** Turns the key names the launcher stores (A, F5, Insert ...) into GLFW key codes. */
final class Keys {
	private Keys() {}

	static int glfw(String name, int fallback) {
		if (name == null || name.isEmpty()) {
			return fallback;
		}
		if (name.length() == 1) {
			char c = Character.toUpperCase(name.charAt(0));
			if (c >= 'A' && c <= 'Z') {
				return GLFW.GLFW_KEY_A + (c - 'A');
			}
			if (c >= '0' && c <= '9') {
				return GLFW.GLFW_KEY_0 + (c - '0');
			}
		}
		if (name.length() >= 2 && name.length() <= 3 && (name.charAt(0) == 'F' || name.charAt(0) == 'f')) {
			try {
				int n = Integer.parseInt(name.substring(1));
				if (n >= 1 && n <= 12) {
					return GLFW.GLFW_KEY_F1 + (n - 1);
				}
			} catch (NumberFormatException ignored) {
				// not an F key
			}
		}
		return switch (name) {
			case "Insert" -> GLFW.GLFW_KEY_INSERT;
			case "Delete" -> GLFW.GLFW_KEY_DELETE;
			case "Home" -> GLFW.GLFW_KEY_HOME;
			case "End" -> GLFW.GLFW_KEY_END;
			case "PageUp" -> GLFW.GLFW_KEY_PAGE_UP;
			case "PageDown" -> GLFW.GLFW_KEY_PAGE_DOWN;
			case "Space" -> GLFW.GLFW_KEY_SPACE;
			case "Tab" -> GLFW.GLFW_KEY_TAB;
			default -> fallback;
		};
	}
}
