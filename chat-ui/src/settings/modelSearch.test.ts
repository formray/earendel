import { describe, expect, it } from "vitest";
import { pref, usePrefs } from "./prefs";
import {
  addPath,
  downloadBody,
  downloadTitle,
  filesPath,
  fitsRoles,
  inspectBody,
  levelUseFailure,
  measureBadges,
  mineDetail,
  parseFiles,
  parseMeasure,
  parseMine,
  parseRepos,
  readAdded,
  removedText,
  removeQuestion,
  repoBadges,
  searchPath,
  searchSaid,
  writeAdded,
} from "./modelSearch";

// The «Find more models» case of today's SettingsCheck.swift, with the same engine answers.

const sha = "b".repeat(64);
const revision = "a".repeat(40);

describe("Models › On the Mac › Find more models", () => {
  it("searches Hugging Face with the words and lists the repositories with their licence", () => {
    expect(searchPath(" some model ")).toBe("/models/search?q=some%20model");
    const repos = parseRepos({ repos: [{ repo: "org/Some-GGUF", license: "apache-2.0", license_ok: true }, { repo: "org/Other-GGUF", license: "llama3", license_ok: false }, { license: "mit" }] });
    expect(repos.map((r) => r.repo)).toEqual(["org/Some-GGUF", "org/Other-GGUF"]);
    expect(repoBadges(repos[1]!, "en")).toEqual([
      { text: "Not tested by Earendel", tone: "plain" },
      { text: "License llama3", tone: "warn" },
    ]);
    expect(repoBadges({ repo: "x", license: "", licenseOk: false }, "it")[1]!.text).toBe("Licenza non indicata");
    expect(parseRepos({ repos: Array.from({ length: 30 }, (_, i) => ({ repo: `r/${i}` })) })).toHaveLength(20);
    expect(searchSaid({ ok: true, repos }, "en")).toEqual({ text: "Not tested by Earendel: read the license before using them.", problem: false });
    expect(searchSaid({ ok: true, repos: [] }, "it").text).toBe("Nessun modello GGUF con queste parole.");
    expect(searchSaid({ ok: false }, "en")).toEqual({ text: "Hugging Face did not answer: try again", problem: true });
  });

  it("downloads a repository's file at its pinned revision with its SHA-256", () => {
    expect(filesPath("org/Some-GGUF")).toBe("/models/files?repo=org%2FSome-GGUF");
    expect(parseFiles("org/x", { files: [] })).toBeNull();
    const files = parseFiles("org/Some-GGUF", { repo: "org/Some-GGUF", revision, files: [{ file: "some-Q4_K_M.gguf", size_bytes: 5_000_000_000, sha256: sha }], projectors: [] })!;
    expect(downloadBody(files, "some-Q4_K_M.gguf")).toEqual({ repo: "org/Some-GGUF", revision, file: "some-Q4_K_M.gguf", size_bytes: 5_000_000_000, sha256: sha });
    expect(downloadBody({ ...files, projectors: [{ file: "mmproj.gguf" }] }, "some-Q4_K_M.gguf")?.mmproj).toEqual({ file: "mmproj.gguf" });
    expect(downloadBody(files, "other.gguf")).toBeUndefined();
    expect(downloadTitle(5_000_000_000, "it")).toBe("Scarica · 5,0 GB");
  });
});

describe("Models › On the Mac › Your models", () => {
  it("adds a .gguf from the Mac once, and keeps it among the person's choices (EarendelAddedModels)", () => {
    localStorage.clear();
    usePrefs.getState().load();
    expect(readAdded()).toEqual([]);
    let added = addPath(readAdded(), "/Users/x/m.gguf");
    added = addPath(addPath(added, "/Users/x/m.gguf"), "/Users/x/notes.txt");
    writeAdded(added);
    expect(readAdded()).toEqual(["/Users/x/m.gguf"]);
    expect(pref("EarendelAddedModels")).toEqual(["/Users/x/m.gguf"]);
    expect(JSON.parse(localStorage.getItem("earendel.prefs")!)).toEqual({ EarendelAddedModels: ["/Users/x/m.gguf"] });
  });

  it("lists the engine's downloads and the added files, and measures each for every level", () => {
    const mine = parseMine({ found: [{ repo: "org/Some-GGUF", file: "some-Q4_K_M.gguf", path: "/m/offers/org--Some-GGUF/some-Q4_K_M.gguf", size_bytes: 5_200_000_000, mmproj_path: "/m/p.gguf" }] }, [
      "/Users/x/m.gguf",
      "/m/offers/org--Some-GGUF/some-Q4_K_M.gguf",
    ]);
    expect(mine.map((m) => [m.file, m.added])).toEqual([
      ["some-Q4_K_M.gguf", false],
      ["m.gguf", true],
    ]);
    expect([inspectBody(mine[0]!), inspectBody(mine[1]!)]).toEqual([{ gguf: "/m/offers/org--Some-GGUF/some-Q4_K_M.gguf", mmproj: "/m/p.gguf" }, { gguf: "/Users/x/m.gguf" }]);
    expect(mineDetail(mine[1]!, "en")).toBe("Reading it…");
    const measure = parseMeasure({ architecture: "llama", gb: 9.5, ctx: 131_072, fits: { light: true, medium: true, heavy: false } })!;
    expect(fitsRoles(measure)).toEqual(["light", "medium"]);
    expect(measureBadges(measure, "en").map((b) => b.text)).toEqual(["Fits on your Mac", "8.8 GB loaded", "Context up to 128K", "llama"]);
    expect(measureBadges({ ...measure, fits: { light: false, medium: false, heavy: false } }, "it")[0]).toEqual({ text: "Troppo grande per questo Mac", tone: "warn" });
    expect([parseMeasure({ error: "x" }), fitsRoles(undefined)]).toEqual([undefined, []]);
    expect(mineDetail({ ...mine[1]!, error: "cannot be read" }, "en")).toBe("cannot be read");
  });

  it("asks before removing: an added file only leaves the list, a downloaded one frees its GB", () => {
    const [downloaded, added] = parseMine({ found: [{ file: "d.gguf", path: "/m/d.gguf", size_bytes: 5_200_000_000 }] }, ["/Users/x/m.gguf"]);
    expect(removeQuestion(added!, undefined, "it").text).toContain("il file resta sul Mac");
    expect(removeQuestion(added!, "light", "en")).toEqual({
      title: "Remove m.gguf from the list?",
      text: "You only remove it from this list: the file stays on the Mac, where you put it. Arc Light is using it: first go back to Arc’s model.",
      action: "Remove from the list",
    });
    expect(removeQuestion(downloaded!, undefined, "it")).toEqual({ title: "Rimuovere d.gguf?", text: "Si liberano 5,2 GB sul disco.", action: "Rimuovi" });
    expect(removedText("d.gguf", { ok: true, value: { waiting: true } }, "en").text).toBe("d.gguf is removed as soon as the current job finishes.");
    expect(removedText("d.gguf", { ok: true, value: {} }, "en").text).toBe("d.gguf removed from the Mac.");
    expect(removedText("d.gguf", { ok: false, reason: "in_use" }, "en")).toEqual({ text: "Not removed: in_use", problem: true });
  });

  it("reads the models again when «Use for» got no answer, and names a refusal", () => {
    expect(levelUseFailure({ reason: "", status: 0 }, "it")).toBe("Il motore non ha risposto in tempo: rileggo i modelli in uso.");
    expect(levelUseFailure({ reason: "engine_unavailable", status: 502 }, "en")).toBe("Not chosen: engine_unavailable");
  });
});

it("keeps complete variants and verified projectors, excluding split files and separate draft weights", () => {
  const part = (file: string) => ({ file, size_bytes: 300, sha256: sha });
  const result = parseFiles("org/x", { revision, files: [
    ...["main-MTP-Q8.gguf", "MTP/draft.gguf", "x-DFlash2-Q8.gguf", "draft-x.gguf", "m-00001-of-00002.gguf", "mmproj.gguf"].map(part),
    { ...part("empty.gguf"), size_bytes: 0 }, { ...part("bad.gguf"), sha256: "!" },
  ], projectors: [part("mmproj-F16.gguf"), part("unrelated.gguf")] });
  expect(result?.files.map(f => f.file)).toEqual(["main-MTP-Q8.gguf"]);
  expect(result?.projectors).toEqual([part("mmproj-F16.gguf")]);
  expect(parseFiles("org/x", { revision, repo: "other/x", files: [part("x.gguf")] })).toBeNull();
});

describe("Hugging Face model files", () => {
  const part = (file: string, size_bytes = 300, sha256 = sha) => ({ file, size_bytes, sha256 });
  const series = (stem: string, count = 2) => Array.from({ length: count }, (_, i) =>
    part(`${stem}-${String(i + 1).padStart(5, "0")}-of-${String(count).padStart(5, "0")}.gguf`, 200 + i, String(i % 10).repeat(64)));
  const parse = (files: unknown[], supports_split: unknown = true, projectors: unknown[] = []) =>
    parseFiles("org/x", { revision, files, supports_split, projectors })!;

  it("keeps complete models on older hosts while excluding separate helpers and split parts", () => {
    const good = ["Model-MTP-Q8.gguf", "My-LoRA-merged-Q4.gguf", "Model-imatrix-Q5_K_M.gguf", "Merged-LoRA-Q8_0.gguf", "MindSpark-Q4.gguf"];
    const helpers = ["dspark-Inkling-2-Mini-Q8_0_Old.gguf", "model-DSpark-F16.gguf", "a_dspark.gguf",
      "imatrix-Qwen4.gguf", "imatrix.gguf", "Inkling-2-Mini-Uncensored-LoRA.gguf", "adapter_model.gguf", "adapter.gguf"];
    const result = parse([...good.map(f => part(f)), ...helpers.map(f => part(f)), ...series("Model-Q8")], false);
    expect(result.files.map(f => f.file)).toEqual(good);
    expect(result.incomplete).toBe(true);
    expect(parse(series("Model-Q8"), "true").files).toEqual([]);
  });

  it("represents a full set by its first path and total size, pinning each part separately on download", () => {
    const stem = "UD-Q4_K_M/Qwen4-35B-A3B-UD-Q4_K_M";
    const parts = series(stem, 3);
    const first = parts[0]!;
    const projector = part("mmproj-F16.gguf");
    const small = part("Model-Q3.gguf");
    const result = parse([...parts].reverse().concat(small), true, [projector, part("nested/mmproj.gguf")]);
    expect(result.files).toEqual([
      { file: small.file, size: 300, sha256: sha },
      { file: first.file, size: 603, sha256: first.sha256, parts },
    ]);
    expect(result.incomplete).toBeUndefined();
    expect(result.projectors).toEqual([projector]);
    expect(downloadBody(result, first.file)).toEqual({ repo: "org/x", revision, ...first, parts, mmproj: projector });
    expect(downloadBody(result, parts[1]!.file)).toBeUndefined();
    expect(downloadBody(result, small.file)).toEqual({ repo: "org/x", revision, ...small, mmproj: projector });
    expect(parse(series("Root-Q4", 128)).files[0]?.parts).toHaveLength(128);
  });

  it("never fills a missing, invalid or ambiguous set with parts from another path", () => {
    const pair = series("a/Model");
    const first = pair[0]!, last = pair[1]!;
    for (const files of [
      [first], [last], [first, series("b/Model")[1]], [first, series("a/Other")[1]],
      [...pair, first], [...pair, { ...first, sha256: sha }], [...pair, ...series("a/Model", 3)],
      [...pair, ...series("b/model")], [first, { ...last, size_bytes: 0 }],
      [first, { ...last, sha256: "!" }], [first, { ...last, size_bytes: Number.MAX_SAFE_INTEGER }],
      series("x", 1), series("x", 129), [part("Model-1-of-2.gguf"), part("Model-2-of-2.gguf")],
    ]) {
      const result = parse([...files, part("fallback.gguf")]);
      expect(result.files.map(m => m.file)).toEqual(["fallback.gguf"]);
      expect(result.incomplete).toBe(true);
    }
  });

  it("rejects ambiguous filenames for models and projectors on case-insensitive disks", () => {
    const conflicting = parse([part("One.gguf"), part("one.gguf", 100), part("Two.gguf")], true,
      [part("mmproj-Q8.gguf"), part("mmproj-Q8.gguf", 50)]);
    expect(conflicting.files.map(m => m.file)).toEqual(["Two.gguf"]);
    expect(conflicting.projectors).toEqual([]);
  });

  it("accepts only safe paths, root single files and model weights", () => {
    for (const stem of ["https://example.org/M", "../M", "a//M", "a/./M", "a/%2e/M", "/M", ".x/M", "a\\M",
      "draft/M", "dspark/M", "M-DSpark", "imatrix-M", "mmproj-M", "a".repeat(221), "a/".repeat(515) + "M"]) {
      expect(parse(series(stem)).files, stem).toEqual([]);
    }
    expect(parse([part("dir/model.gguf"), part("https://example.org/M.gguf")]).files).toEqual([]);
  });
});
