import { describe, expect, it } from "vitest";
import { localSpec, sortSpecs, type Spec } from "./comparison";

const entry = (id: string, data: Partial<Pick<Spec, "ram" | "rank" | "suggested" | "fit" | "unavailable">>): Spec =>
  ({ id, name: id, file: { path: id, file: id, added: true }, fit: true, ...data });

describe("Comparison sorting", () => {
  it("uses fit, recommendation, catalog priority and memory with a deterministic fallback", () => {
    const rows = [
      entry("Unsuitable", { fit: false, suggested: true, rank: 120 }),
      entry("Unknown", { fit: undefined, rank: 120 }),
      entry("Missing", { unavailable: true, rank: 130 }),
      entry("Priority", { ram: 8, rank: 80 }),
      entry("Recommended", { suggested: true, ram: 9, rank: 40 }),
      entry("Alternative 10", { ram: 3 }),
      entry("Lighter", { ram: 2 }),
      entry("Alternative 2", { ram: 3 }),
    ];
    const order = (list: Spec[]) => sortSpecs(list, { key: "recommended" }, "en").map(r => r.id);
    expect(order(rows)).toEqual(["Recommended", "Priority", "Lighter", "Alternative 2", "Alternative 10", "Unknown", "Missing", "Unsuitable"]);
    expect(order(rows.slice().reverse())).toEqual(order(rows));
    expect(rows[0]!.id).toBe("Unsuitable");
  });

  it.each(["ram", "disk", "images", "context"] as const)("sorts %s in both directions and keeps unknowns last", key => {
    const rows = [entry("Unknown", {}), { ...entry("B", { ram: 1.24 }), disk: 4, images: false, context: 16384 },
      { ...entry("A", { ram: 1.23 }), disk: 3, images: true, context: 32768 }];
    const order = (reverse: boolean) => sortSpecs(rows, { key, reverse }, "it").map(r => r.id);
    expect(order(false)).toEqual(["A", "B", "Unknown"]);
    expect(order(true)).toEqual(["B", "A", "Unknown"]);
  });

  it("keeps the identity, precision, projector and measured fit of an independent download", () => {
    const file = { path: "/local/bolt.gguf", file: "quants/Nemotron-3.5-Bolt-E4B-Artemis-Q8_K_XL.gguf",
      mmprojPath: "/local/mmproj.gguf", size: 8100000000, added: false,
      measure: { architecture: "gemma4", gb: 6.6, ctx: 65536, fits: { light: true, medium: false, heavy: false } } };
    expect(localSpec(file, "Light")).toMatchObject({ id: file.path, file, name: "Nemotron 3.5 Bolt E4B Artemis",
      fit: true, quant: "Q8_K_XL", images: true, disk: file.size, ram: 6.6, context: 65536 });
    expect(localSpec(file, "Heavy").fit).toBe(false);
    expect(localSpec({ ...file, measure: undefined }).fit).toBeUndefined();
  });
});
