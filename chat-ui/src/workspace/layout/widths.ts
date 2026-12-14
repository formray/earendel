/**
 * The widths of the sessions column and the side panel, and the bottom terminal's height, as the
 * person dragged them. `fit` leaves the chat at least `CHAT_MIN`: the panel gives way first, then the
 * sidebar, neither below its minimum; when even that does not fit, the panel keeps its minimum and
 * covers the chat's right side.
 */
export type Range = readonly [number, number];
export const SIDEBAR: Range = [200, 420];
export const PANEL: Range = [320, 760];
export const TERMINAL: Range = [120, 640];
export const CHAT_MIN = 380;
/** The columns keep this much height above the bottom terminal. */
export const CHAT_MIN_HEIGHT = 420;

export const clamp = (v: number, [lo, hi]: Range) => (Number.isFinite(v) ? Math.min(Math.max(v, lo), hi) : lo);

/** The shown widths in a window `window` wide; a closed column (null) takes 0. */
export function fit(sidebar: number | null, panel: number | null, window: number) {
  let s = sidebar === null ? 0 : clamp(sidebar, SIDEBAR);
  let p = panel === null ? 0 : clamp(panel, PANEL);
  let over = s + p + CHAT_MIN - window;
  if (over > 0 && panel !== null) {
    const give = Math.min(over, p - PANEL[0]);
    p -= give;
    over -= give;
  }
  if (over > 0 && sidebar !== null) s -= Math.min(over, s - SIDEBAR[0]);
  return { sidebar: s, panel: p };
}

/** How much of the chat's minimum the open panel covers (0 when everything fits). */
export function covered(sidebar: number | null, panel: number | null, window: number) {
  if (panel === null) return 0;
  const f = fit(sidebar, panel, window);
  return Math.max(0, f.sidebar + f.panel + CHAT_MIN - window);
}

/** A drag of the panel's edge to `proposed`, leaving the chat its minimum. */
export const dragPanel = (proposed: number, sidebar: number, window: number) => clamp(Math.min(proposed, window - sidebar - CHAT_MIN), PANEL);

/** The bottom terminal's shown height in `room`: less when the columns would get too short, 0 when even its minimum does not fit. */
export function fitTerminal(height: number, room: number) {
  const most = room - CHAT_MIN_HEIGHT;
  return most < TERMINAL[0] ? 0 : Math.min(clamp(height, TERMINAL), most);
}

export const dragTerminal = (proposed: number, room: number) => clamp(Math.min(proposed, room - CHAT_MIN_HEIGHT), TERMINAL);
