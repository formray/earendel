import { msg } from "@/i18n/i18n";
// Appearance applied to the page: today's palettes and accents (Palette.swift) and the type, size,
// density and motion choices (AppearanceSettings.swift), as CSS variables on <html>. 6a's tokens
// (--bg, --panel, --raised, --line, --edge, --ink, --muted, --faint, --accent, --accent-soft) are set here;
// Tailwind's --font-sans and --font-mono follow the chosen fonts; new: --ui-scale, --chat-text-scale,
// --chat-line-height, --code-size, --fill, --on-fill (6a's message and code views read them).

export type Theme = "earendel" | "notte" | "carta" | "ardesia" | "catppuccin" | "solarized" | "everforest" | "nord" | "rosepine" | "tokyonight" | "one" | "helix" | "caldera";
export type PresetAccent = "earendel" | "indigo" | "sage" | "plum" | "graphite" | "orange" | "coral" | "raspberry" | "gold";
export type Accent = PresetAccent | "custom";
export const DEFAULT_CUSTOM_ACCENT = "#7C5CFC";
export const isHexColor = (s: unknown): s is string => typeof s === "string" && /^#[a-f0-9]{6}$/i.test(s);
type Colors = { page: number; side: number; panel: number; card: number; text: number; muted: number; accent: number; onFill: number };

const c = (page: number, side: number, panel: number, card: number, text: number, muted: number, accent: number, onFill: number): Colors => ({ page, side, panel, card, text, muted, accent, onFill });

/** Each theme, light then dark (ThemeChoice.colors). */
export const THEMES: Record<Theme, { name: string; about: string; licence: string; light: Colors; dark: Colors }> = {
  earendel: { name: "Earendel", about: msg("Night, Paper and Ice: the logo’s colors."), licence: "Earendel", light: c(0xffffff, 0xf0f0f3, 0xf2f5f7, 0xffffff, 0x081321, 0x3f4f5c, 0x1f5f7a, 0xffffff), dark: c(0x171717, 0x222226, 0x081321, 0x0f2236, 0xf2f5f7, 0xb7cbd6, 0xc7e6f3, 0x171717) },
  helix: { name: "Helix", about: msg("A cyan and violet spiral over ultramarine."), licence: "Earendel", light: c(0xf8f8ff, 0xe3e1ff, 0xebeaff, 0xffffff, 0x181442, 0x514f81, 0x5523c8, 0xffffff), dark: c(0x0a0b2c, 0x171750, 0x111440, 0x202058, 0xf4f5ff, 0xb6b8ee, 0x47f3fb, 0x080b2b) },
  caldera: { name: "Caldera", about: msg("An amber and coral ring over deep burgundy."), licence: "Earendel", light: c(0xfff8ec, 0xffdeca, 0xffeddb, 0xfffcf6, 0x411121, 0x7a3b3e, 0xab3304, 0xfffcf6), dark: c(0x220d1b, 0x43162b, 0x301222, 0x4a1f2c, 0xfff2d9, 0xebb6af, 0xff994d, 0x260d19) },
  notte: { name: msg("Night"), about: msg("Earendel’s Night blue as the background."), licence: "Earendel", light: c(0xf2f5f7, 0xdfe8ef, 0xe6edf2, 0xf9fbfc, 0x081321, 0x3f4f5c, 0x1f5f7a, 0xf2f5f7), dark: c(0x081321, 0x0e2034, 0x0b1a2b, 0x0f2236, 0xf2f5f7, 0xb7cbd6, 0xc7e6f3, 0x081321) },
  carta: { name: msg("Paper"), about: msg("Warm paper and ink, for long reading."), licence: "Earendel", light: c(0xfbf8f2, 0xefeadf, 0xf1ece2, 0xfffdf8, 0x2a2620, 0x5b5348, 0x55652a, 0xfbf8f2), dark: c(0x1d1b18, 0x292621, 0x26231f, 0x2c2924, 0xece6da, 0xb9b0a2, 0xd6cfa0, 0x1d1b18) },
  ardesia: { name: msg("Slate"), about: msg("Neutral grays, no extra color."), licence: "Earendel", light: c(0xf7f7f8, 0xe9e9ec, 0xececee, 0xffffff, 0x1c1c1e, 0x4a4a4f, 0x3f4f5c, 0xf7f7f8), dark: c(0x121214, 0x1f1f22, 0x1c1c1f, 0x232327, 0xececf0, 0xa8a8b0, 0xd3dde4, 0x121214) },
  catppuccin: { name: "Catppuccin", about: msg("Latte and Mocha: soft pastels."), licence: "MIT, github.com/catppuccin/catppuccin", light: c(0xeff1f5, 0xe6e9ef, 0xe6e9ef, 0xeff1f5, 0x4c4f69, 0x63667a, 0x8337e5, 0xeff1f5), dark: c(0x1e1e2e, 0x181825, 0x181825, 0x313244, 0xcdd6f4, 0xa6adc8, 0xcba6f7, 0x1e1e2e) },
  solarized: { name: "Solarized", about: msg("Ethan Schoonover’s palette."), licence: "MIT, github.com/altercation/solarized", light: c(0xfdf6e3, 0xeee8d5, 0xeee8d5, 0xfdf6e3, 0x546a70, 0x55676e, 0x1d6aa0, 0xfdf6e3), dark: c(0x002b36, 0x073642, 0x073642, 0x073642, 0x93a1a1, 0x8d9d9e, 0x51a2db, 0x002b36) },
  everforest: { name: "Everforest", about: msg("Warm greens and beige, low contrast for the eyes."), licence: "MIT, github.com/sainnhe/everforest", light: c(0xfdf6e3, 0xf4f0d9, 0xf4f0d9, 0xfdf6e3, 0x5c6a72, 0x636e62, 0x2c7096, 0xfdf6e3), dark: c(0x2d353b, 0x343f44, 0x343f44, 0x3d484d, 0xd3c6aa, 0xadb7af, 0xa7c080, 0x2d353b) },
  nord: { name: "Nord", about: msg("Cold arctic blues, from Nord."), licence: "MIT, github.com/nordtheme/nord", light: c(0xeceff4, 0xe5e9f0, 0xe5e9f0, 0xeceff4, 0x2e3440, 0x4c566a, 0x4b678a, 0xeceff4), dark: c(0x2e3440, 0x3b4252, 0x3b4252, 0x434c5e, 0xeceff4, 0xd8dee9, 0x92c5d4, 0x2e3440) },
  rosepine: { name: "Rosé Pine", about: msg("Dawn and Pine: rose, violet and pine."), licence: "MIT, github.com/rose-pine/rose-pine-theme", light: c(0xfaf4ed, 0xfffaf3, 0xf2e9e1, 0xfffaf3, 0x575279, 0x6a6781, 0x736287, 0xfaf4ed), dark: c(0x191724, 0x1f1d2e, 0x1f1d2e, 0x26233a, 0xe0def4, 0x908caa, 0xc4a7e7, 0x191724) },
  tokyonight: { name: "Tokyo Night", about: msg("Day and Night: electric blues at dusk."), licence: "Apache-2.0, github.com/folke/tokyonight.nvim", light: c(0xe1e2e7, 0xd0d5e3, 0xd0d5e3, 0xe9e9ed, 0x3358b0, 0x4a5786, 0x215aa8, 0xe1e2e7), dark: c(0x1a1b26, 0x16161e, 0x16161e, 0x24283b, 0xc0caf5, 0xa9b1d6, 0x7aa2f7, 0x1a1b26) },
  one: { name: "One", about: msg("One Light and One Dark, Atom’s themes."), licence: "MIT, github.com/atom/one-dark-syntax", light: c(0xfafafa, 0xf0f0f0, 0xf0f0f0, 0xffffff, 0x383a42, 0x696c77, 0x3665cb, 0xfafafa), dark: c(0x282c34, 0x21252b, 0x21252b, 0x2c313a, 0xabb2bf, 0x9da5b4, 0x61afef, 0x282c34) },
};

/** Each accent, light and dark (AccentChoice). Vivid, with four warm ones (Giuseppe, 2026-12-05: today's read as
 *  dull, «aggiungi anche qualche colore più caldo»). Each is AA as text on the Earendel theme's surfaces and under
 *  its filled button's text, light (≥ 4.7) and dark (≥ 6.7); Graphite stays the neutral one. */
export const ACCENTS: Record<PresetAccent, { name: string; light: number; dark: number }> = {
  earendel: { name: "Earendel", light: 0x1f5f7a, dark: 0xc7e6f3 },
  indigo: { name: msg("Indigo"), light: 0x3b4fd8, dark: 0x9aa8ff },
  sage: { name: msg("Sage"), light: 0x16794d, dark: 0x4fd393 },
  plum: { name: msg("Plum"), light: 0x8a37b0, dark: 0xd596f5 },
  graphite: { name: msg("Graphite"), light: 0x3f4f5c, dark: 0xb4c6d4 },
  orange: { name: msg("Orange"), light: 0xb8460b, dark: 0xff9a4d },
  coral: { name: msg("Coral"), light: 0xc0392b, dark: 0xff8a7a },
  raspberry: { name: msg("Raspberry"), light: 0xb8175a, dark: 0xff7fb0 },
  gold: { name: msg("Gold"), light: 0x8a6200, dark: 0xf2c94c },
};
const ON_FILL = { light: 0xf2f5f7, dark: 0x081321 };

/**
 * The «Earendel» accent on Earendel's theme: three candidates within the Formray brand (Giuseppe, 2026-12-05: today's
 * accents read as anonymous), each AA as text on every surface and under its filled button's text, light and dark.
 * Amber is Formray's own primary (CRT amber, formray-foundation/visual/colors.md) on Earendel's Night; Ice is the
 * logo's blue made vivid; Phosphor the other CRT glow, a green-teal kept apart from the success green. «today» is
 * the accent before. Switched in the preview with `?accent=amber|ice|phosphor|today` (kept on this page) until
 * Giuseppe chooses; the stored «earendel» accent id does not change, so the host and the native app need nothing.
 */
type BrandSide = { text: number; fill: number; on: number };
export type BrandAccent = "amber" | "ice" | "phosphor" | "today";
export const BRAND_ACCENTS: Record<BrandAccent, { name: string; light: BrandSide; dark: BrandSide }> = {
  amber: { name: "Amber", light: { text: 0x9a5800, fill: 0xf2a516, on: 0x081321 }, dark: { text: 0xf8b93a, fill: 0xf5a524, on: 0x081321 } },
  ice: { name: "Ice", light: { text: 0x0a6992, fill: 0x0a6992, on: 0xffffff }, dark: { text: 0x7fd3f7, fill: 0x7fd3f7, on: 0x081321 } },
  phosphor: { name: "Phosphor", light: { text: 0x0b725f, fill: 0x0b725f, on: 0xffffff }, dark: { text: 0x52dcbc, fill: 0x52dcbc, on: 0x081321 } },
  today: { name: "Today", light: { text: 0x1f5f7a, fill: 0x081321, on: 0xf2f5f7 }, dark: { text: 0xc7e6f3, fill: 0xc7e6f3, on: 0x081321 } },
};
export const RECOMMENDED_BRAND: BrandAccent = "amber";
let brand: BrandAccent = RECOMMENDED_BRAND;
export const brandAccent = () => brand;
export function setBrandAccent(b: string | null | undefined) {
  if (b && Object.hasOwn(BRAND_ACCENTS, b)) brand = b as BrandAccent;
}

function luminance(rgb: number): number {
  const ch = [(rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255].map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * ch[0]! + 0.7152 * ch[1]! + 0.0722 * ch[2]!;
}

export function contrast(a: number, b: number): number {
  const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p);
  return (x! + 0.05) / (y! + 0.05);
}

/** The accent, the fill and the text on it (EarendelLook.resolve): another accent only when it is AA on
 *  every surface of the theme, so no combination is ever unreadable. */
export function resolveAccent(theme: Theme, accent: Accent, dark: boolean, custom = DEFAULT_CUSTOM_ACCENT): { accent: number; fill: number; onFill: number } {
  const colors = THEMES[theme][dark ? "dark" : "light"];
  if (accent === "custom") {
    const raw = parseInt((isHexColor(custom) ? custom : DEFAULT_CUSTOM_ACCENT).slice(1), 16);
    const surfaces = [colors.page, colors.side, colors.panel, colors.card];
    const readable = nearest(raw, dark ? 0xffffff : 0, (x) => worstOn(x, surfaces) >= 4.5);
    return { accent: readable, fill: readable, onFill: dark ? 0 : 0xffffff };
  }
  const onFill = dark ? ON_FILL.dark : ON_FILL.light;
  const a = ACCENTS[accent];
  if (theme === "earendel" && accent === "earendel") {
    const b = BRAND_ACCENTS[brand][dark ? "dark" : "light"];
    return { accent: b.text, fill: b.fill, onFill: b.on };
  }
  if (theme === "earendel") return { accent: dark ? a.dark : a.light, fill: dark ? a.dark : accent === "earendel" ? 0x081321 : a.light, onFill };
  const chosen = dark ? a.dark : a.light;
  if (accent !== "earendel" && [colors.page, colors.side, colors.panel, colors.card].every((s) => contrast(chosen, s) >= 4.5)) {
    return { accent: chosen, fill: chosen, onFill: contrast(chosen, onFill) >= 4.5 ? onFill : colors.onFill };
  }
  return { accent: colors.accent, fill: colors.accent, onFill: colors.onFill };
}

export const hex = (n: number) => `#${n.toString(16).padStart(6, "0")}`;
/** `a` over `b` at `t` (0…1). */
function mix(a: number, b: number, t: number): number {
  const ch = (s: number) => Math.round(((a >> s) & 255) * t + ((b >> s) & 255) * (1 - t));
  return (ch(16) << 16) | (ch(8) << 8) | ch(0);
}

/** The least contrast `fg` has on any of `surfaces`. */
const worstOn = (fg: number, surfaces: number[]) => Math.min(...surfaces.map((s) => contrast(fg, s)));

/**
 * The colour on the way from `from` to `to` closest to `from` (at least `min` of the way) that `ok` accepts, in 1%
 * steps; `to` itself when none does. `from` = the page: a divider or a highlight just strong enough; `from` = muted
 * text, `to` = the body text: muted text darkened only as far as AA needs.
 */
function nearest(from: number, to: number, ok: (x: number) => boolean, min = 0): number {
  for (let i = Math.round(min * 100); i <= 100; i++) {
    const x = mix(to, from, i / 100);
    if (ok(x)) return x;
  }
  return to;
}

export const UI_FONTS = {
  system: { name: msg("System"), css: '-apple-system, BlinkMacSystemFont, "SF Pro Text", system-ui, sans-serif' },
  rounded: { name: msg("Rounded"), css: 'ui-rounded, "SF Pro Rounded", -apple-system, system-ui, sans-serif' },
  serif: { name: msg("Serif"), css: 'ui-serif, "New York", Georgia, serif' },
  avenir: { name: "Avenir Next", css: '"Avenir Next", Avenir, -apple-system, sans-serif' },
  charter: { name: "Charter", css: 'Charter, "Bitstream Charter", Georgia, serif' },
} as const;
export const CODE_FONTS = {
  sfMono: { name: "SF Mono", css: 'ui-monospace, "SF Mono", Menlo, monospace' },
  menlo: { name: "Menlo", css: "Menlo, ui-monospace, monospace" },
  monaco: { name: "Monaco", css: "Monaco, ui-monospace, monospace" },
  courier: { name: "Courier New", css: '"Courier New", Courier, monospace' },
} as const;
export const LINE_SPACING = { tight: 1.35, normal: 1.55, airy: 1.8 } as const;

export type Look = {
  theme: Theme;
  accent: Accent;
  customAccent?: string;
  highContrast?: boolean;
  font: keyof typeof UI_FONTS;
  scale: number;
  chatText: number;
  lineSpacing: keyof typeof LINE_SPACING;
  codeFont: keyof typeof CODE_FONTS;
  codeSize: number;
};

/** The CSS variables for a look in light or dark. */
export function lookVars(l: Look, dark: boolean): Record<string, string> {
  const t = THEMES[l.theme][dark ? "dark" : "light"];
  const a = resolveAccent(l.theme, l.accent, dark, l.customAccent);
  const strong = l.highContrast;
  const ink = dark ? 0xffffff : 0;
  const paper = dark ? 0 : 0xffffff;
  const selected = nearest(t.page, a.accent, (x) => Math.min(contrast(x, t.page), contrast(x, t.side)) >= 1.15, dark ? 0.2 : 0.12);
  // Keep the text readable even inside a selected row. On the lightest dark themes the
  // usual highlight can leave too little contrast even with white ink.
  const soft = strong ? nearest(selected, paper, (x) => contrast(x, ink) >= 8) : selected;
  const surfaces = [t.page, t.side, t.card];
  const all = [...surfaces, soft];
  const stronger = (color: number, min = 7) => nearest(color, ink, (x) => worstOn(x, all) >= min);
  const accent = strong ? stronger(a.accent) : l.accent === "custom" ? stronger(a.accent, 4.5) : a.accent;
  // Giuseppe, 2026-12-05: more marked contrast. The derived tokens are found, not fixed: captions as light as they
  // can be while AA on every surface, dividers and the selected row a visible step from each surface.
  const muted = strong ? stronger(t.muted, 7.5) : nearest(t.muted, t.text, (x) => worstOn(x, surfaces) >= 4.6);
  return {
    "--bg": hex(t.page),
    "--panel": hex(t.side),
    "--raised": hex(t.card),
    "--line": hex(strong ? stronger(t.page, 3.5) : nearest(t.page, t.text, (x) => worstOn(x, surfaces) >= 1.6)),
    // A control's outline (buttons, fields, the selected tab): a visible step on the page and the side, where controls
    // sit, softer than a divider; --line drawn round every control looked near white on the dark themes (rc.1).
    "--edge": hex(strong ? stronger(t.page, 3) : nearest(t.page, t.text, (x) => worstOn(x, [t.page, t.side]) >= 1.3)),
    "--ink": hex(strong ? ink : t.text),
    "--muted": hex(muted),
    "--faint": hex(strong ? stronger(t.page) : nearest(t.page, muted, (x) => worstOn(x, surfaces) >= 4.6, 0.72)),
    "--accent": hex(accent),
    "--accent-soft": hex(soft),
    "--fill": hex(strong ? accent : a.fill),
    "--on-fill": hex(strong ? paper : a.onFill),
    // Empty values remove the inline override when the person turns high contrast off.
    "--ok": strong ? hex(stronger(dark ? 0x6fcf97 : 0x276b42)) : "",
    "--bad": strong ? hex(stronger(dark ? 0xff8a80 : 0xb42318)) : "",
    "--warn": strong ? hex(stronger(dark ? 0xe6b450 : 0x845900)) : "",
    "--on-bad": strong ? hex(paper) : "",
    "--font-sans": UI_FONTS[l.font].css,
    "--ui-scale": String(l.scale / 100),
    "--chat-text-scale": String(l.chatText / 100),
    "--chat-line-height": String(LINE_SPACING[l.lineSpacing]),
    "--font-mono": CODE_FONTS[l.codeFont].css,
    "--code-size": `${l.codeSize}px`,
  };
}
