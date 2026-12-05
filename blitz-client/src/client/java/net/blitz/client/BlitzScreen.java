package net.blitz.client;

import net.minecraft.ChatFormatting;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;

/** The in-game mod menu: pick a category, click a module to switch it on or off. Changes save at once. */
final class BlitzScreen extends Screen {
	private static int tab;

	BlitzScreen() {
		super(Component.literal("Blitz Client"));
	}

	private static Component label(String name, boolean on) {
		return Component.literal(name + ": ")
			.append(Component.literal(on ? "ON" : "OFF").withStyle(on ? ChatFormatting.GREEN : ChatFormatting.RED));
	}

	@Override
	protected void init() {
		int tabs = Modules.CATEGORIES.size();
		int tabW = 76;
		int tabGap = 4;
		int tabsX = this.width / 2 - (tabs * tabW + (tabs - 1) * tabGap) / 2;
		for (int i = 0; i < tabs; i++) {
			final int index = i;
			Button b = Button.builder(Component.literal(Modules.CATEGORIES.get(i)), button -> {
				tab = index;
				this.rebuildWidgets();
			}).pos(tabsX + i * (tabW + tabGap), 34).size(tabW, 20).build();
			b.active = i != tab;
			this.addRenderableWidget(b);
		}

		int colW = 150;
		int colGap = 8;
		int left = this.width / 2 - colW - colGap / 2;
		int top = 66;
		int n = 0;
		String category = Modules.CATEGORIES.get(tab);
		for (Modules.Mod mod : Modules.ALL) {
			if (!mod.category().equals(category)) {
				continue;
			}
			addToggle(mod.name(), Config.on(mod.id()), left + (n % 2) * (colW + colGap), top + (n / 2) * 24, colW, on -> Config.setEnabled(mod.id(), on));
			n++;
		}
		if (category.equals("Visual")) {
			addToggle("Custom crosshair", Config.cross.enabled, left + (n % 2) * (colW + colGap), top + (n / 2) * 24, colW, Config::setCrosshair);
		}

		this.addRenderableWidget(Button.builder(Component.literal("Done"), button -> this.onClose())
			.pos(this.width / 2 - 60, this.height - 28)
			.size(120, 20)
			.build());
	}

	private void addToggle(String name, boolean initial, int x, int y, int w, java.util.function.Consumer<Boolean> apply) {
		final boolean[] state = {initial};
		this.addRenderableWidget(Button.builder(label(name, state[0]), button -> {
			state[0] = !state[0];
			apply.accept(state[0]);
			button.setMessage(label(name, state[0]));
		}).pos(x, y).size(w, 20).build());
	}

	@Override
	public void extractRenderState(GuiGraphicsExtractor graphics, int mouseX, int mouseY, float delta) {
		this.extractBackground(graphics, mouseX, mouseY, delta);
		super.extractRenderState(graphics, mouseX, mouseY, delta);
		graphics.centeredText(this.font, "Blitz Client", this.width / 2, 12, 0xFFFFFFFF);
		graphics.centeredText(this.font, "Click a module to switch it on or off. Fine-tuning is in the Blitz launcher.", this.width / 2, this.height - 46, 0xFFAAAAAA);
	}
}
