import { describe, expect, it } from "vitest";
import { ACCENTS, contrast, lookVars, THEMES, type Accent, type Look, type Theme } from "./look";

// Giuseppe, 2026-12-05: contrast more marked, above all in light mode. Measured on the tokens every page reads
// (lookVars), each theme light and dark: body text AAA (7:1) on Earendel's own themes, AA (4.5:1) on the ported
// palettes' own text; secondary text, captions, the accent and the text on a filled button AA everywhere;
// dividers and the sidebar a visible step from the page.
const OWN: Theme[] = ["earendel", "notte", "carta", "ardesia"];
const look = (theme: Theme, accent: Accent = "earendel"): Look => ({ theme, accent, font: "system", scale: 100, chatText: 100, lineSpacing: "normal", codeFont: "sfMono", codeSize: 12.5 });
const n = (hex: string) => parseInt(hex.slice(1), 16);

function measure(theme: Theme, dark: boolean, accent: Accent = "earendel") {
  const v = lookVars(look(theme, accent), dark);
  const surfaces = [n(v["--bg"]!), n(v["--panel"]!), n(v["--raised"]!)];
  const worst = (fg: string) => Math.min(...surfaces.map((s) => contrast(n(fg), s)));
  return {
    ink: worst(v["--ink"]!),
    muted: worst(v["--muted"]!),
    faint: worst(v["--faint"]!),
    accent: worst(v["--accent"]!),
    onFill: contrast(n(v["--on-fill"]!), n(v["--fill"]!)),
    line: Math.min(...surfaces.map((s) => contrast(n(v["--line"]!), s))),
    // A control's outline (--edge) on the page and the side, where controls sit; the divider's on the page.
    edge: Math.min(contrast(n(v["--edge"]!), surfaces[0]!), contrast(n(v["--edge"]!), surfaces[1]!)),
    edgeOnPage: contrast(n(v["--edge"]!), surfaces[0]!),
    lineOnPage: contrast(n(v["--line"]!), surfaces[0]!),
    side: contrast(n(v["--panel"]!), n(v["--bg"]!)),
    selected: Math.min(contrast(n(v["--accent-soft"]!), n(v["--bg"]!)), contrast(n(v["--accent-soft"]!), n(v["--panel"]!))),
  };
}

describe("the design tokens' contrast, every theme light and dark", () => {
  const rows = (Object.keys(THEMES) as Theme[]).flatMap((t) => [false, true].map((dark) => ({ t, dark, m: measure(t, dark) })));
  it("prints the table (docs/0.6.0 contrast)", () => {
    const f = (x: number) => x.toFixed(2).padStart(6);
    console.log(["theme".padEnd(18), "ink", "muted", "faint", "accent", "onFill", "line", "side", "select"].join("\t"));
    for (const { t, dark, m } of rows) console.log([`${t} ${dark ? "dark" : "light"}`.padEnd(18), f(m.ink), f(m.muted), f(m.faint), f(m.accent), f(m.onFill), f(m.line), f(m.side), f(m.selected)].join("\t"));
  });
  it.each(rows.map((r) => [`${r.t} ${r.dark ? "dark" : "light"}`, r] as const))("%s", (_, { t, m }) => {
    expect(m.ink).toBeGreaterThanOrEqual(OWN.includes(t) ? 7 : 4.5);
    expect(m.muted).toBeGreaterThanOrEqual(4.5);
    expect(m.faint).toBeGreaterThanOrEqual(4.5);
    expect(m.accent).toBeGreaterThanOrEqual(4.5);
    expect(m.onFill).toBeGreaterThanOrEqual(4.5);
    expect(m.line).toBeGreaterThanOrEqual(1.6);
    // Giuseppe, 2026-12-05 (0.6.0-rc.1): the controls' outlines were near white on the dark themes. A control's
    // outline is a visible step, softer than a divider.
    expect(m.edge).toBeGreaterThanOrEqual(1.3);
    expect(m.edgeOnPage).toBeLessThan(m.lineOnPage);
    expect(m.edgeOnPage).toBeLessThanOrEqual(1.7);
    expect(m.selected).toBeGreaterThanOrEqual(1.15);
    if (OWN.includes(t)) expect(m.side).toBeGreaterThanOrEqual(1.12);
  });
  it.each(Object.keys(ACCENTS) as Accent[])("the %s accent stays AA on Earendel light and dark", (a) => {
    for (const dark of [false, true]) {
      const m = measure("earendel", dark, a);
      expect(m.accent).toBeGreaterThanOrEqual(4.5);
      expect(m.onFill).toBeGreaterThanOrEqual(4.5);
    }
  });
});
