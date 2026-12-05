package net.blitz.client;

import net.minecraft.client.gui.GuiGraphicsExtractor;

/** A custom crosshair, drawn in place of the vanilla one when it is switched on. */
final class Crosshair {
	private Crosshair() {}

	static void draw(GuiGraphicsExtractor g) {
		Config.Cross c = Config.cross;
		int cx = g.guiWidth() / 2;
		int cy = g.guiHeight() / 2;
		boolean flash = c.hitFlash && System.currentTimeMillis() < State.flashUntil;
		int a = Math.round(255f * Math.max(0.05f, Math.min(1f, c.opacity)));
		int col = a << 24 | ((flash ? c.hitColor : c.color) & 0xFFFFFF);
		int ocol = a << 24 | (c.outlineColor & 0xFFFFFF);
		int ow = c.outline ? Math.max(1, Math.round(c.outlineWidth)) : 0;
		int th = Math.max(1, Math.round(c.thickness));
		int size = Math.max(1, Math.round(c.size));
		int gap = Math.round(c.gap + (c.dynamic ? c.dynamicAmount * State.spread() : 0f));
		int dot = Math.max(1, Math.round(c.dotSize));

		switch (c.style) {
			case 1 -> square(g, cx, cy, dot, ow, col, ocol);
			case 2 -> circle(g, cx, cy, size / 2 + gap, th, ow, col, ocol);
			case 3 -> frame(g, cx, cy, size / 2 + gap, th, ow, col, ocol);
			case 4 -> diamond(g, cx, cy, size / 2 + gap, th, ow, col, ocol);
			default -> cross(g, cx, cy, size, gap, th, ow, c.tShape, col, ocol);
		}
		if (c.centerDot && c.style != 1) {
			square(g, cx, cy, dot, ow, col, ocol);
		}
	}

	/** A filled square centred on (cx, cy), with an optional outline. */
	private static void square(GuiGraphicsExtractor g, int cx, int cy, int size, int ow, int col, int ocol) {
		int x1 = cx - size / 2;
		int y1 = cy - size / 2;
		if (ow > 0) {
			g.fill(x1 - ow, y1 - ow, x1 + size + ow, y1 + size + ow, ocol);
		}
		g.fill(x1, y1, x1 + size, y1 + size, col);
	}

	private static void rect(GuiGraphicsExtractor g, int x1, int y1, int x2, int y2, int ow, int col, int ocol) {
		if (ow > 0) {
			g.fill(x1 - ow, y1 - ow, x2 + ow, y2 + ow, ocol);
		}
		g.fill(x1, y1, x2, y2, col);
	}

	private static void cross(GuiGraphicsExtractor g, int cx, int cy, int size, int gap, int th, int ow, boolean tShape, int col, int ocol) {
		int h = th / 2;
		// outlines first so the arms never get covered by a neighbour's outline
		for (int pass = 0; pass < 2; pass++) {
			int o = pass == 0 ? ow : 0;
			int color = pass == 0 ? ocol : col;
			if (pass == 0 && ow == 0) {
				continue;
			}
			g.fill(cx + gap - o, cy - h - o, cx + gap + size + o, cy - h + th + o, color);
			g.fill(cx - gap - size - o, cy - h - o, cx - gap + o, cy - h + th + o, color);
			g.fill(cx - h - o, cy + gap - o, cx - h + th + o, cy + gap + size + o, color);
			if (!tShape) {
				g.fill(cx - h - o, cy - gap - size - o, cx - h + th + o, cy - gap + o, color);
			}
		}
	}

	private static void frame(GuiGraphicsExtractor g, int cx, int cy, int r, int th, int ow, int col, int ocol) {
		for (int pass = 0; pass < 2; pass++) {
			int o = pass == 0 ? ow : 0;
			int color = pass == 0 ? ocol : col;
			if (pass == 0 && ow == 0) {
				continue;
			}
			int x1 = cx - r - o;
			int y1 = cy - r - o;
			int x2 = cx + r + o;
			int y2 = cy + r + o;
			int t = th + o * 2;
			g.fill(x1, y1, x2, y1 + t, color);
			g.fill(x1, y2 - t, x2, y2, color);
			g.fill(x1, y1, x1 + t, y2, color);
			g.fill(x2 - t, y1, x2, y2, color);
		}
	}

	private static void circle(GuiGraphicsExtractor g, int cx, int cy, int r, int th, int ow, int col, int ocol) {
		int steps = Math.max(16, r * 8);
		for (int pass = 0; pass < 2; pass++) {
			int o = pass == 0 ? ow : 0;
			int color = pass == 0 ? ocol : col;
			if (pass == 0 && ow == 0) {
				continue;
			}
			int t = th + o * 2;
			for (int i = 0; i < steps; i++) {
				double ang = i * (Math.PI * 2.0 / steps);
				int x = cx + (int) Math.round(Math.cos(ang) * r) - t / 2;
				int y = cy + (int) Math.round(Math.sin(ang) * r) - t / 2;
				g.fill(x, y, x + t, y + t, color);
			}
		}
	}

	private static void diamond(GuiGraphicsExtractor g, int cx, int cy, int r, int th, int ow, int col, int ocol) {
		for (int pass = 0; pass < 2; pass++) {
			int o = pass == 0 ? ow : 0;
			int color = pass == 0 ? ocol : col;
			if (pass == 0 && ow == 0) {
				continue;
			}
			int t = th + o * 2;
			for (int i = 0; i <= r; i++) {
				int j = r - i;
				for (int[] q : new int[][] {{1, 1}, {1, -1}, {-1, 1}, {-1, -1}}) {
					int x = cx + q[0] * i - t / 2;
					int y = cy + q[1] * j - t / 2;
					g.fill(x, y, x + t, y + t, color);
				}
			}
		}
	}
}
