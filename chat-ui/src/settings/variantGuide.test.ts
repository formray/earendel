import { describe, expect, it } from "vitest";
import { editions, profiles, suggested, imageChoice, resourceNote } from "./variantGuide";
import type { Machine } from "./machine";
import type { RepoFiles } from "./modelSearch";

const variant = (file: string, gb: number) => ({ file: file + ".gguf", size: gb * 1e9, sha256: "a".repeat(64) });
const projector = (file: string) => ({ file: file + ".gguf", size_bytes: 639e6, sha256: "b".repeat(64) });
const mac = (budgetGB: number): Machine => ({ budgetGB, changed: {}, loaded: [], usedGB: 0, swapAlmostFull: false });
const demo = [
  variant("Any-UD-IQ1_S", 3), variant("Any-UD-Q3_K_XL", 5), variant("Any-UD-Q4_K_M", 6),
  variant("Any-UD-Q4_K_XL", 6.4), variant("Any-Q8_0", 10), variant("Any-BF16", 19),
];
const guide = (files: RepoFiles["files"]) => profiles(editions(files)[0]!.options);
describe("Model download guidance", () => {
  it("uses one real model per profile, independently of listing order and of extreme compression", () => {
    for (const files of [demo, demo.toReversed()]) {
      const rows = guide(files);
      expect(rows.map(r => [r.kind, r.model.file])).toEqual([
        ["compact", demo[1]!.file], ["balanced", demo[2]!.file], ["quality", demo[4]!.file],
      ]);
      expect(suggested(rows, mac(12), 0)?.kind).toBe("balanced");
      expect(suggested(rows, mac(7), 0)?.kind).toBe("compact");
      expect(suggested(rows, mac(7), 1e9)).toBeUndefined();
      expect(suggested(rows, mac(0), 0)).toBeUndefined();
      expect(suggested(rows, null, 0)).toBeUndefined();
      expect(suggested(rows, { ...mac(12), diskFreeGB: 4 }, 0)).toBeUndefined();
    }
  });
  it("offers only distinct sizes as precision increases", () => {
    expect(guide([variant("B.Q4_K_M", 4), variant("B.Q8_0", 8)]).map(r => r.kind)).toEqual(["balanced","quality"]);
    expect(guide([variant("B-Q4_K_M", 4), variant("B-Q6_K", 6), variant("B-Q8_0", 8)]).map(r => r.kind)).toEqual(["compact","balanced","quality"]);
    expect(guide([variant("B-Q4_K_M", 4), variant("B-Q8_0", 3)]).map(r => r.kind)).toEqual(["balanced"]);
    expect(guide([variant("B-IQ2_XXS", 2)])[0]?.kind).toEqual("compact");
    expect(suggested(guide([variant("B-IQ2_XXS", 2)]), mac(12), 0)).toBeUndefined();
    expect(editions([variant("C-unknown", 22), variant("Qwen4-32B", 1)])).toHaveLength(0);
  });
  it("keeps distinct checkpoints apart, understands shards, and preserves integrated MTP", () => {
    const groups = editions([variant("Q4/Model-4B-UD-Q4_K_M-00001-of-00003", 18), variant("Model-4B-Q8_0", 26),
      variant("Model-4B-Q8_0-MTP", 26), variant("Model-8B-AD-Q4_K", 32)]);
    expect(groups.map(g => g.name).sort()).toEqual(["Model-4B","Model-4B-MTP","Model-8B"]);
    expect(groups.find(g => g.name === "Model-4B")?.options.length).toBe(2);
  });
  it("never silently pairs unrelated, unknown or ambiguous projectors", () => {
    const files = ["mmproj-F32","mmproj-BF16","mmproj-F16"].map(projector);
    expect(imageChoice(files, "B", false)?.file).toBe("mmproj-F16.gguf");
    expect(imageChoice(files, "B", true)).toBeUndefined();
    expect(imageChoice([projector("mmproj-Z-F16")], "B", false)).toBeUndefined();
    expect(imageChoice([projector("mmproj-Z-F16"), projector("B-mmproj-Q8_0")], "B", true)?.file).toBe("B-mmproj-Q8_0.gguf");
    expect(imageChoice([projector("mmproj-X-unknown")], "B", false)).toBeUndefined();
  });
  it("distinguishes disk, model budget, current pressure and unmeasured RAM", () => {
    expect(resourceNote(mac(10), 11e9)).toBe("budget");
    expect(resourceNote({ ...mac(10), diskFreeGB: 0 }, 1e9)).toBe("disk");
    expect(resourceNote({ ...mac(10), availableGB: 2 }, 3e9)).toBe("pressure");
    expect(resourceNote(mac(10), 9e9)).toBe("tight");
    expect(resourceNote(null, 3e9)).toBeUndefined();
  });
});
