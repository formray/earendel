import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { CATALOG_ENGLISH, catalogText } from "./catalogText";

// The engine writes its catalog in Italian and each client translates it (coordinator, 2026-12-04). Today's app
// translates through packaging/en.lproj; this page's table must say the same and miss none of the engine's
// texts that table knows: the local catalog (offers.rs) and the cloud models' descriptions (cloud/prices.rs).
const REPO = join(import.meta.dirname, "../../..");
const read = (path: string) => readFileSync(join(REPO, path), "utf8");
const STRINGS = new Map([...read("packaging/en.lproj/Localizable.strings").matchAll(/^"((?:[^"\\]|\\.)*)" = "((?:[^"\\]|\\.)*)";$/gm)].map((m) => [m[1] ?? "", m[2] ?? ""]));
const literals = (path: string) => [...read(path).matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1] ?? "");
const ENGINE = ["host/crates/engine/src/offers.rs", "host/crates/engine/src/cloud/prices.rs"];

describe("the engine's catalog texts", () => {
  it("translates every local description even when both tables omitted it", () => {
    const descriptions = [...read(ENGINE[0]!).matchAll(/about: "([^"]+)"/g)].map((m) => m[1]!);
    expect(descriptions.length).toBeGreaterThan(30);
    expect([...new Set(descriptions)].filter((text) => !CATALOG_ENGLISH[text])).toEqual([]);
  });

  it("say in English what today's app says", () => {
    const apart = Object.entries(CATALOG_ENGLISH).filter(([it, en]) => STRINGS.get(it) !== en);
    expect(apart).toEqual([]);
  });

  it("miss none of the engine's texts today's app translates", () => {
    const known = new Set(ENGINE.flatMap(literals).filter((text) => STRINGS.has(text) && STRINGS.get(text) !== text));
    expect([...known].filter((text) => !(text in CATALOG_ENGLISH))).toEqual([]);
  });

  it("stay as they came on the Italian page, and unknown ones as they came", () => {
    expect(catalogText("Consigliato", "it")).toBe("Consigliato");
    expect(catalogText("Un testo nuovo", "en")).toBe("Un testo nuovo");
  });

  it("read the context badge with its number", () => {
    expect(catalogText("Contesto fino a 128K", "en")).toBe("Context up to 128K");
  });
});
