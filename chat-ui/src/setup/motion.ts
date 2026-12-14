/**
 * The first-start screen's background (SetupModel.swift `SetupSky`, `BackdropMotion`; design
 * EAR-131-UX01). Decorative: nothing here reads or writes the setup's state.
 */

export type Sky = "nebulosa" | "polvere";

/** The approved shader's variant per sky (Orbite, 1, is not an option). */
export const SKIES: Record<Sky, { title: string; caption: string; mood: string; variant: number }> = {
  nebulosa: { title: "Nebula", caption: "ANALOG NEBULA", mood: "A slow drift, like a cosmic film.", variant: 0 },
  polvere: { title: "Stardust", caption: "STARDUST", mood: "A current of light, deep down.", variant: 2 },
};

/** When the background moves. Reduced motion (the system's or the screen's own) and pause give a static frame; a hidden window or a missing renderer stops it too. */
export type Motion = { systemReduced: boolean; manualReduced: boolean; paused: boolean; visible: boolean; renderer: boolean };

export const stillMotion = (over: Partial<Motion> = {}): Motion => ({ systemReduced: false, manualReduced: false, paused: false, visible: true, renderer: true, ...over });

export const reduced = (m: Motion) => m.systemReduced || m.manualReduced;
export const running = (m: Motion) => m.renderer && !m.paused && !reduced(m) && m.visible;
export const pauseEnabled = (m: Motion) => m.renderer && !reduced(m);
export const pauseTitle = (m: Motion) => (m.paused ? "Resume background" : "Pause background");

/** Whether a change of background crossfades (in the app's --motion-reveal; the native screen took 0.9 s): not with reduced motion. */
export const crossfades = (m: Motion, changing: boolean) => changing && m.renderer && !reduced(m);

export function motionStatus(m: Motion): string {
  if (!m.renderer) return "Static fallback background · animation not available";
  if (reduced(m)) return "Reduced motion · still composition";
  if (m.paused) return "Background paused";
  if (!m.visible) return "Animation paused while the window is not visible";
  return "Animated background";
}

export const MOTION_STRINGS = [
  ...Object.values(SKIES).flatMap((s) => [s.title, s.caption, s.mood]),
  "Resume background",
  "Pause background",
  "Static fallback background · animation not available",
  "Reduced motion · still composition",
  "Background paused",
  "Animation paused while the window is not visible",
  "Animated background",
];
