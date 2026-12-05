package net.blitz.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import net.blitz.client.ZoomHook;
import net.minecraft.client.Camera;

/** Narrows the field of view while the zoom key is held. */
@Mixin(Camera.class)
public class CameraMixin {
	// The method name comes from vanilla's Camera. If a Minecraft update renames it, this injection is skipped
	// (require = 0) and zoom simply does nothing instead of crashing the game.
	@Inject(method = "modifyFovBasedOnDeathOrFluid", at = @At("RETURN"), cancellable = true, require = 0)
	private void blitz$zoom(CallbackInfoReturnable<Float> cir) {
		float z = ZoomHook.factor();
		if (z > 1.001f) {
			cir.setReturnValue(cir.getReturnValue() / z);
		}
	}
}
