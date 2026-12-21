import { afterEach, describe, expect, it, vi } from "vitest";
import { parseRanking, rankedGroups, readRanking, saveRanking } from "./popularity";

const updated = Date.UTC(2026, 11, 14);
const row = (repo: string, downloads = 10, parameters = 9e9) => ({ repo, downloads, parameters });

describe("Hugging Face GGUF popularity", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it("ranks repositories once by downloads, keeping distinct publishers and stripping unrelated fields", () => {
    const low = row("abc/model-1.0", 0);
    const high = row("other/model-1.0", 100);
    const repos = [low, row("Other/Model-1.0", 3), { ...high, chat_template: "unused" }];
    expect(parseRanking({ repos }, updated)).toEqual({ updated, repos: [high, low] });
  });

  it("drops unsafe links, missing counts and invalid metadata without losing valid rows", () => {
    const bad = ["x", "org/../model", "./name", "a/.git", "a/model.git", "a/name?x", "a/b#c", "a/%2F", "a/b\\c", "a/b\n", "a/b..c", "a/" + "b".repeat(97)];
    const repos = [null, {}, ...bad.map((id) => row(id)), row("a/b", -1), row("b/c", 1.5), row("c/d", 1, 0), row("d/e", 1, Infinity), row("e/f", 1, 2 ** 53)];
    expect(parseRanking({ repos }, updated)).toBeNull();
    const valid = row("a-b/c_d");
    expect(parseRanking({ repos: [...repos, valid] }, updated)).toEqual({ updated, repos: [valid] });
    expect(parseRanking({ repos: [valid] }, NaN)).toBeNull();
    expect(parseRanking(null, updated)).toBeNull();
  });

  it("uses decimal GGUF parameter boundaries and limits each band independently", () => {
    const small = Array.from({ length: 7 }, (_, i) => row("org/s" + i, 20 - i, 8e9 - 1));
    const middle = [row("org/m", 4, 8e9), row("org/n", 3, 30e9 - 1)];
    const large = row("org/l", 2, 30e9);
    const r = parseRanking({ repos: [large, ...middle, ...small] }, updated)!;
    expect(rankedGroups(r)).toEqual([small.slice(0, 5), middle, [large]]);
    expect(rankedGroups({ updated, repos: [large] })).toEqual([[], [], [large]]);
    expect(r.repos).toHaveLength(10);
  });

  it("keeps the original observation time offline and revalidates the cache", () => {
    const ranking = { updated, repos: [row("org/model")] };
    expect(readRanking()).toBeNull();
    saveRanking(ranking);
    expect(readRanking()).toEqual(ranking);
    const key = localStorage.key(0)!;
    for (const raw of ["{", "null", JSON.stringify({ ...ranking, updated: "yesterday" }), JSON.stringify({ updated, repos: [row("bad")] })]) {
      localStorage.setItem(key, raw);
      expect(readRanking()).toBeNull();
    }
  });

  it("keeps conflicting model sizes out of the bands even in an older offline ranking", () => {
    // The Hub can return the parameter count of a speculative decoder from a multi-file repo.
    const conflicting = [
      row("org/Model-9B-GGUF", 99, 1_470_621_184),
      row("org/Model_27b_MTP", 88, 1_860_000_000),
      row("org/Other-35B-A3B", 77, 12e9),
      row("org/Model-7.5B", 72, 10e9),
    ];
    const small = Array.from({ length: 5 }, (_, i) => row("org/Model-" + (i + 1) + "B", 30 - i, (i + 1) * 1e9));
    const middle = row("publisher-70B/Model-26B-A4B", 20, 25.2e9);
    const large = row("org/Model-35B-A3B", 10, 35.5e9);
    const ranking = { updated, repos: [...conflicting, ...small, middle, large] };
    saveRanking(ranking);
    for (const list of [ranking, readRanking()!]) {
      expect(rankedGroups(list)).toEqual([small, [middle], [large]]);
    }
  });

  it("remains usable when browser storage is disabled", () => {
    const denied = () => { throw new Error("storage denied"); };
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(denied);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(denied);
    expect(() => saveRanking({ updated, repos: [row("org/model")] })).not.toThrow();
    expect(readRanking()).toBeNull();
  });
});
