import { describe, expect, it } from "vitest";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

// Giuseppe, 2026-12-05 (0.6.0-rc.1): every control had a near-white outline on the dark themes, because controls
// drew the divider colour (--line, 1.6:1 on the lightest surface). Controls draw --edge; dividers, cards and
// dialogs keep --line.
const files = (dir: string): string[] =>
  readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    return statSync(p).isDirectory() ? files(p) : p.endsWith(".tsx") && !p.includes(".test.") ? [p] : [];
  });
const CONTROLS = ["button", "input", "textarea", "label", "kbd", "RadixSelect.Trigger"];

describe("controls draw their outline with --edge", () => {
  it("no button, field, select or key cap draws --line", () => {
    const found: string[] = [];
    for (const file of files("src")) {
      const text = readFileSync(file, "utf8");
      for (const m of text.matchAll(/border-line|var\(--line\)/g)) {
        const tags = [...text.slice(0, m.index).matchAll(/<([A-Za-z][\w.]*)/g)];
        const tag = tags.at(-1)?.[1];
        if (tag && CONTROLS.includes(tag)) found.push(`${file}:${text.slice(0, m.index).split("\n").length} <${tag}>`);
      }
    }
    expect(found).toEqual([]);
  });
  it("the kit's plain button, fields and choices", () => {
    for (const f of ["src/kit/Button.tsx", "src/kit/Field.tsx", "src/kit/Choice.tsx"]) expect(readFileSync(f, "utf8"), f).not.toMatch(/border-line|var\(--line\)/);
  });
});
