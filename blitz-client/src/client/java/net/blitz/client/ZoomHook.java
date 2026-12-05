package net.blitz.client;

/** Lets the mixin (in another package) read the current zoom factor. */
public final class ZoomHook {
	private ZoomHook() {}

	public static float factor() {
		return State.zoomFactor();
	}
}
