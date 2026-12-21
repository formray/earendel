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
