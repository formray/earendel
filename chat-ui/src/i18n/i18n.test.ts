import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it as test } from "vitest";
import { SECTIONS, SETTINGS_INDEX } from "@/settings/registry";
import { LIVE_LABELS, PHASE_LABEL, TOOL_DONE, TOOL_LABEL } from "@/state/blocks";
import { it as italian } from "./it";
import { LEVEL_HINT, LEVEL_NAMES, levelName, translate } from "./i18n";

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? files(p) : /\.tsx?$/.test(n) && !n.endsWith(".test.ts") ? [p] : [];
  });
}

/** The Settings window's registry texts reach t() as variables. */
function settingsTexts(): string[] {
  return [
    ...SECTIONS.flatMap((s) => [s.title, s.summary, ...s.subsections]),
    ...SETTINGS_INDEX.flatMap((i) => [i.title, i.detail]),
  ];
}

describe("i18n", () => {
  test("every string passed to t() or plural() has an Italian translation", () => {
    const missing = new Set<string>();
    const re2 = /\bplural\(\s*lang\s*,[^,]+,\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"/g;
    for (const f of files(join(__dirname, ".."))) {
      const src = readFileSync(f, "utf8");
      // msg() marks host texts in sources; a test's own msg() helper builds messages, not texts.
      const call = f.endsWith(".test.tsx") ? /\bt\(\s*"((?:[^"\\]|\\.)*)"/g : /\b(?:t|msg)\(\s*"((?:[^"\\]|\\.)*)"/g;
      for (const m of src.matchAll(call)) if (!(m[1]! in italian)) missing.add(m[1]!);
      for (const m of src.matchAll(re2)) for (const s of [m[1]!, m[2]!]) if (!(s in italian)) missing.add(s);
    }
    for (const s of [...Object.values(TOOL_LABEL), ...Object.values(TOOL_DONE).flat(), ...Object.values(PHASE_LABEL), ...LIVE_LABELS, ...Object.values(LEVEL_NAMES), ...Object.values(LEVEL_HINT), ...settingsTexts()]) if (!(s in italian)) missing.add(s);
    expect([...missing]).toEqual([]);
  });

  test("a key's |context picks the Italian where one English word needs two, and English never shows it", () => {
    expect(translate("en", "All|artifacts")).toBe("All");
    expect(translate("it", "All|artifacts")).toBe("Tutti");
    expect(translate("it", "All")).toBe("Tutte");
    expect(translate("en", "Finished|job")).toBe("Finished");
    expect(translate("it", "Finished|job")).toBe("Finito");
    expect(translate("en", "a | b")).toBe("a | b");
  });

  test("no Italian text carries a #marker left from a draft (Settings read «Ripristina #reset»)", () => {
    const marked = Object.entries(italian).filter(([, v]) => /(^|\s)#[a-z][a-z-]*$/.test(v));
    expect(marked).toEqual([]);
  });
});

describe("reasoning levels by the host's ids, in the app's language (6c, 4.14)", () => {
  test("the host's Italian ids read in English in the English app, and 0.5's words in the Italian one", () => {
    expect(levelName("en", { id: "spento", name: "Spento" })).toBe("Off");
    expect(levelName("en", { id: "acceso", name: "Acceso" })).toBe("On");
    expect(levelName("it", { id: "spento", name: "Off" })).toBe("Spento");
    expect(levelName("it", { id: "acceso", name: "On" })).toBe("Acceso");
    expect(levelName("it", { id: "on", name: "On" })).toBe("Acceso");
    expect(levelName("it", { id: "high", name: "High" })).toBe("Alto");
    expect(levelName("it", { id: "tuned", name: "Tuned" })).toBe("Tuned");
  });
});
