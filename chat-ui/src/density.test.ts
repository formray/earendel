import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import sidebar from "./ui/Sidebar.tsx?raw";
import places from "./pages/PlaceRows.tsx?raw";
import projectRows from "./ui/ProjectList.tsx?raw";
import message from "./ui/Message.tsx?raw";

// Read from disk: Vitest hands a stylesheet's `?raw` import over empty.
const css = readFileSync(resolve(__dirname, "index.css"), "utf8");

/** The custom properties the top-level rules for exactly `selector` set, by name. */
function tokens(selector: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of css.split("\n")) {
    if (!line.startsWith(`${selector} {`)) continue;
    for (const m of line.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) out[m[1]!] = m[2]!.trim();
  }
  return out;
}

describe("Settings › Appearance › Density", () => {
  it("uses smaller section breaks and the same readable line height across sidebar rows", () => {
    expect(tokens(":root")["--row-y"]).toBe("0.3125rem");
    for (const source of [sidebar, places, projectRows]) {
      const rowLines = source.split("\n").filter((line) => line.includes("py-(--row-y)"));
      expect(rowLines.length).toBeGreaterThan(0);
      for (const line of rowLines) expect(line).toContain("leading-[18px]");
    }
    for (const source of [sidebar, projectRows]) expect(source).toContain("mt-1.5");
    expect(projectRows).toContain("gap-0.5");
  });

  it("Compact tightens the sidebar's rows, the messages and the text's paragraphs, as 0.5 did", () => {
    // rc.12: useLook sets data-density on <html> and no rule read it; Compact changed nothing.
    const base = tokens(":root");
    const compact = tokens('[data-density="compact"]');
    // 0.5 (AppearanceSettings.swift): sidebar rows 4 px vertical padding, .25rem between messages, .3em around paragraphs.
    expect([compact["--row-y"], compact["--message-y"], compact["--prose-gap"]]).toEqual(["0.25rem", "0.125rem", "0.3em"]);
    for (const k of ["--row-y", "--message-y", "--prose-gap"]) expect(base[k], k).not.toBe(compact[k]);
    expect(css).toMatch(/\.prose-arc p, \.prose-arc ul, \.prose-arc ol, [^{]*\{ margin: var\(--prose-gap\) 0; \}/);
    // Every sidebar row (places, New chat, projects, chats, Archived, Settings) and every message use the tokens.
    expect(`${sidebar}${places}${projectRows}`.match(/px-2 py-1\.5/g) ?? []).toEqual([]);
    expect((`${sidebar}${places}${projectRows}`.match(/py-\(--row-y\)/g) ?? []).length).toBeGreaterThanOrEqual(6);
    expect((message.match(/data-message-id/g) ?? []).length).toBe((message.match(/py-\(--message-y\)" data-message-id|py-\(--message-y\)"\s+data-message-id/g) ?? []).length);
  });
});
