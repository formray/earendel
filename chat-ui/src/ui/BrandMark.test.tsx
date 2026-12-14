import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { BrandMark } from "./BrandMark";

const root = resolve(__dirname, "../../..");

describe("Earendel's mark (coordinator 2026-12-04: the official files as they are)", () => {
  afterEach(cleanup);

  it.each(["earendel-symbol-light.svg", "earendel-symbol-night.svg"])("%s is the final-1 master byte for byte, in the palette", (file) => {
    const copy = readFileSync(resolve(__dirname, "../assets/brand", file));
    expect(copy.equals(readFileSync(resolve(root, "assets/brand/final", file)))).toBe(true);
    const palette = JSON.parse(readFileSync(resolve(root, "assets/brand/final/brand.json"), "utf8")).palette as Record<string, string>;
    const fills = [...copy.toString().matchAll(/fill="(#[0-9A-Fa-f]{6})"/g)].map((m) => (m[1] ?? "").toUpperCase());
    expect(fills.length).toBeGreaterThan(0);
    for (const f of fills) expect(Object.values(palette).map((v) => v.toUpperCase())).toContain(f);
  });

  it("draws the Night symbol on a light window and the Ice one on a dark window, decorative beside the name", () => {
    const { container } = render(<BrandMark size={22} />);
    const [onLight, onDark] = [...container.querySelectorAll("img")] as [HTMLImageElement, HTMLImageElement];
    expect(onLight.className).toBe("block dark:hidden");
    expect(onDark.className).toBe("hidden dark:block");
    expect(container.firstElementChild?.getAttribute("aria-hidden")).toBe("true");
    expect(onLight.getAttribute("alt")).toBe("");
  });
});
