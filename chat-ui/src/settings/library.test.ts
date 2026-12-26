import { describe, expect, it } from "vitest";
import { levels, parseDownloads } from "./downloads";
import {
  actionTitle,
  assignment,
  badges,
  compatible,
  contextNow,
  contextNowIfLess,
  filterLibrary,
  historicalLightScore,
  installed,
  joinLibrary,
  levelChangeText,
  loaded,
  metric,
  offerState,
  pairing,
  parseCatalog,
  reason,
  selected,
  sortLibrary,
  type LibraryModel,
} from "./library";
import { parseMachine } from "./machine";

// The library case of today's SettingsCheck.swift, with the same engine answers.

const catalog = {
  offers: [
    { role: "heavy", name: "Qwen3-Coder 30B-A3B", file: "coder.gguf", size_bytes: 18_000_000_000, fits: true, badges: ["Ci sta sul tuo Mac", "Contesto 256K pieno", "Consigliato"], license: "apache-2.0", installed: false, path: "/m/coder.gguf", mtp: true },
    { role: "heavy", name: "Big One", file: "big.gguf", size_bytes: 91_900_000_000, fits: false, badges: ["Troppo grande per questo Mac"], installed: false },
    { role: "heavy", name: "GLM-4.7-Flash", file: "glm.gguf", size_bytes: 18_000_000_000, params: "31,2 miliardi, esperti misti", fits: true, badges: [], download: { state: "downloading", done: 9_000_000_000, total: 18_000_000_000 } },
    { role: "medium", name: "Qwen3.6 27B", file: "q27.gguf", size_bytes: 19_000_000_000, fits: true, badges: [], installed: true, path: "/m/q27.gguf", mmproj_path: "/m/p.gguf", in_use: false },
    { role: "light", name: "Granite 4.2 8B", file: "g8.gguf", size_bytes: 5_000_000_000, fits: true, badges: [], installed: true, path: "/m/g8.gguf", in_use: true },
    { role: "vision", name: "not a level", file: "v.gguf" },
  ],
};
const machine = parseMachine({ memory_gb: 68.7, roles: [{ role: "light", file: "/m/g8.gguf" }, { role: "medium", file: "" }, { role: "heavy" }] });
const status = {
  downloads: {
    models: [
      { name: "qwen3.5:9b", label: "Arc Light", role: "light", state: "loaded", usable: true, model: "Granite 4.2 8B", path: "/m/g8.gguf" },
      { name: "qwen3.8:27b", label: "Arc Medium", role: "medium", state: "downloaded", usable: true, model: "qwen3.8:27b", path: "/own/qwen3.8-27b.gguf" },
    ],
  },
};
const { choices, offers } = parseCatalog(catalog)!;
const rows = joinLibrary(choices, offers, {});
const model = (id: string) => rows.find((m) => m.id === id)!;
const lvls = levels(parseDownloads(status, "en"), "en");

describe("Models › On the Mac › the library", () => {
  it("keeps the incompatible models and only the three levels, and says each offer's state in both languages", () => {
    expect(parseCatalog({})).toBeNull();
    expect(rows.map((m) => m.id)).toEqual(["coder.gguf", "big.gguf", "glm.gguf", "q27.gguf", "g8.gguf"]);
    expect(compatible(model("big.gguf"))).toBe(false);
    expect(offers.map((o) => offerState(o, machine, "it"))).toEqual(["Ci sta", "Troppo grande", "Scarico… 50%", "Scaricato e verificato", "In uso come Light"]);
    expect(offers.map((o) => offerState(o, machine, "en"))).toEqual(["Fits", "Too large", "Downloading… 50%", "Downloaded and verified", "In use as Light"]);
    expect(model("glm.gguf").offer!.download).toEqual({ state: "downloading", done: 9_000_000_000, total: 18_000_000_000, error: undefined });
    expect(offerState({ ...offers[2]!, download: { state: "verifying", done: 1, total: 1 } }, machine, "it")).toBe("Verifica e installazione dei file scaricati…");
    const bad = { ...offers[2]!, download: { state: "downloading", done: Number.MAX_SAFE_INTEGER, total: 1 } };
    expect([offerState(bad, machine, "en"), actionTitle(bad, "en")]).toEqual(["Downloading…", "Cancel"]);
  });

  it("names each action's effect, and Arc's own files are on the Mac, never to download", () => {
    expect(offers.map((o) => actionTitle(o, "en"))).toEqual(["Download and use as Heavy", "Download and use as Heavy", "Cancel · 50 %", "Use as Medium", undefined]);
    const own = parseCatalog({
      offers: [
        { role: "medium", name: "Qwen3.8 27B", file: "q38.gguf", size_bytes: 19_603_117_536, fits: true, badges: ["Consigliato"], installed: false, in_use: false, arc_level: "medium" },
        { role: "medium", name: "Qwen3.8 27B in uso", file: "q38-used.gguf", size_bytes: 19_603_117_536, fits: true, badges: [], installed: false, in_use: true, arc_level: "medium" },
      ],
    })!.offers;
    expect([...installed(joinLibrary([], own, {}))]).toEqual(["q38.gguf", "q38-used.gguf"]);
    expect(own.map((o) => offerState(o, null, "it"))).toEqual(["Già sul Mac · Arc Medium", "In uso come Medium"]);
    expect(actionTitle(own[0]!, "en")).toBe("Use as Medium");
  });

  it("shows the recommendation, the fit and the licence", () => {
    const coder = model("coder.gguf").offer!;
    expect(badges(coder, "en")).toEqual([
      { text: "Fits on your Mac", tone: "ok" },
      { text: "Full 256K context", tone: "plain" },
      { text: "Apache 2.0", tone: "plain" },
    ]);
    expect(badges(model("big.gguf").offer!, "it")).toEqual([{ text: "Troppo grande per questo Mac", tone: "warn" }]);
  });

  it("sorts by recommendation, size and name, with unknowns after the known", () => {
    const unknown: LibraryModel = joinLibrary([], parseCatalog({ offers: [{ role: "heavy", name: "Unmeasured", file: "unknown.gguf" }] })!.offers, {})[0]!;
    const group = [model("big.gguf"), unknown, model("glm.gguf"), model("coder.gguf")];
    expect(sortLibrary(group, "recommended", "en").map((m) => m.id)).toEqual(["coder.gguf", "glm.gguf", "unknown.gguf", "big.gguf"]);
    expect(sortLibrary(group, "size", "en").map((m) => m.id)).toEqual(["glm.gguf", "coder.gguf", "big.gguf", "unknown.gguf"]);
    expect(sortLibrary(group, "name", "en").map((m) => m.id)).toEqual(["big.gguf", "glm.gguf", "coder.gguf", "unknown.gguf"]);
  });

  it("keeps historical scores out of Light recommendations, keeps fit first and sorts unknown memory last", () => {
    const sample = (name: string, passed: number, median_ms: number, need_gb: number, fits = true) => ({
      name, file: name + ".gguf", role: "light", fits, need_gb, light_sample: { passed, total: 12, median_ms },
    });
    const parsed = parseCatalog({ offers: [
      sample("too big", 12, 50, 40, false),
      sample("slower", 8, 2000, 7),
      sample("lighter", 8, 400, 4),
      sample("heavier", 8, 400, 8),
      sample("less accurate", 1, 100, 4),
      sample("bad data", 15, -1, 3),
      { role: "light", name: "unknown", fits: true, file: "unknown.gguf" },
    ] })!;
    const group = joinLibrary([], parsed.offers, {});
    const previous = [...group].sort((a, b) => Number(!compatible(a)) - Number(!compatible(b))
      || (historicalLightScore(b) ?? -1) - (historicalLightScore(a) ?? -1));
    expect(previous.map((m) => m.name))
      .toEqual(["lighter", "heavier", "slower", "less accurate", "bad data", "unknown", "too big"]);
    expect(sortLibrary(group, "recommended", "en").map((m) => m.name))
      .toEqual(["bad data", "heavier", "less accurate", "lighter", "slower", "unknown", "too big"]);
    expect(sortLibrary(group, "ram", "en").map((m) => m.name))
      .toEqual(["bad data", "lighter", "less accurate", "slower", "heavier", "too big", "unknown"]);
  });

  it("keeps a sample, selected file and loaded file on the correct quantization when titles collide", () => {
    const make = (q: string, passed: number, digit: string) => ({
      role: "light", name: "Twin", file: "Twin-" + q + ".gguf", quant: q, sha256: digit.repeat(64),
      light_sample: { passed, total: 12, median_ms: 725 },
    });
    const q4 = make("Q4_K_M", 6, "a"), q8 = make("Q8_0", 8, "b");
    const { choices, offers } = parseCatalog({ offers: [q4, q8], choices: [
      { title: "Twin", role: "light", file: q8.file, quant: q8.quant },
    ] })!;
    const twins = joinLibrary(choices, offers, {});
    expect(twins.map((m) => [m.id, m.offer?.sample?.passed])).toEqual([[q8.file, 8], [q4.file, 6]]);
    const active = [{ ...lvls[0]!, role: "light" as const, model: "Twin", path: "/models/" + q4.file }];
    expect(selected(twins, active)).toEqual({ Light: q4.file });
    expect([...loaded(twins, active)]).toEqual([q4.file]);
    const unknown = [{ ...active[0]!, path: "/models/Twin-Q5.gguf" }];
    expect(selected(twins, unknown)).toEqual({});
    expect([...loaded(twins, unknown)]).toEqual([]);
    const changed = joinLibrary([{ ...choices[0]!, file: "other.gguf" }], offers, {});
    expect(changed[0]!.offer).toBeUndefined();
  });

  it("orders the Light library by fit, then recommendation and name regardless of earlier scores or engine ranks", () => {
    const file = (name: string, passed: number, preferred: boolean, fits = true) => ({
      name, file: name + ".gguf", role: "light", fits, need_gb: 7, badges: preferred ? ["Consigliato"] : [],
      light_sample: { passed, total: 12, median_ms: 100 },
    });
    const { choices, offers } = parseCatalog({ choices: [
      { role: "light", title: "Beta", file: "Beta.gguf", fits: true, rank: 100 },
    ], offers: [
      file("Beta", 12, false), file("Zeta", 1, true), file("Gamma", 12, true, false), file("Alpha", 2, false),
    ] })!;
    const rows = joinLibrary(choices, offers, {});
    expect(sortLibrary(rows, "recommended", "en").map((m) => m.name)).toEqual(["Zeta", "Alpha", "Beta", "Gamma"]);
    expect(sortLibrary(rows, "name", "en").map((m) => m.name)).toEqual(["Alpha", "Beta", "Gamma", "Zeta"]);
  });

  it("filters by level, search and state, and knows which file each level uses", () => {
    const onDisk = installed(rows);
    expect([...onDisk]).toEqual(["q27.gguf", "g8.gguf"]);
    const all = { query: "", filter: "all" as const, onDisk };
    expect(filterLibrary(rows, { ...all, role: "Heavy" }).map((m) => m.id)).toEqual(["coder.gguf", "big.gguf", "glm.gguf"]);
    expect(filterLibrary(rows, { ...all, query: "qwen" }).map((m) => m.id)).toEqual(["coder.gguf", "q27.gguf"]);
    expect(filterLibrary(rows, { ...all, filter: "disk" }).map((m) => m.id)).toEqual(["q27.gguf", "g8.gguf"]);
    expect(filterLibrary(rows, { ...all, filter: "downloads" }).map((m) => m.id)).toEqual(["glm.gguf"]);
    expect(filterLibrary(rows, { ...all, filter: "excluded" }).map((m) => m.id)).toEqual(["big.gguf"]);
    expect(selected(rows, lvls, machine)).toEqual({ Light: "g8.gguf" });
    expect([...loaded(rows, lvls)]).toEqual(["g8.gguf"]);
  });

  it("joins the engine's choices with their offers and measures them", () => {
    const joined = joinLibrary(
      [
        { title: "Qwen3.6 27B", role: "medium", quant: "Q8_0", window: 262144, gb: 38.04, diskBytes: undefined, file: undefined, fits: true, lightBeside: false, isDefault: true, onDisk: false, disconnected: false },
        { title: "Only a choice", role: "heavy", quant: "Q4_K_M", window: 65536, gb: 70, diskBytes: 40e9, file: "c.gguf", fits: false, lightBeside: false, isDefault: false, onDisk: false, disconnected: false },
      ],
      offers,
      { "q27.gguf": { text: "Arc Medium uses Qwen3.6 27B from now on.", problem: false } },
    );
    const [q27, choice] = joined;
    expect([q27!.id, q27!.offer?.file, q27!.note?.text, joined.length]).toEqual(["q27.gguf", "q27.gguf", "Arc Medium uses Qwen3.6 27B from now on.", 6]);
    expect((["ram", "disk", "context", "quant"] as const).map((k) => metric(q27!, k, "it"))).toEqual(["35,4 GB", "19,0 GB", "256K", "Q8_0"]);
    expect([choice!.id, compatible(choice!), reason(choice!, "en")]).toEqual(["c.gguf", false, "Needs a larger Mac · 65.2 GB"]);
    expect(pairing(q27!, "en")).toBe("alone, without Arc Light");
    expect(metric(model("big.gguf"), "ram", "en")).toBe("—");
  });

  it("shows catalog RAM, context and quantization even before download, preferring the Mac plan when known", () => {
    const offer = { name: "Qwen3.5 4B", role: "light", file: "Qwen3.5-4B-Q8_0.gguf", need_gb: 6.5, context: 32768, size_bytes: 4482403264 };
    const catalog = parseCatalog({ offers: [offer, { ...offer, name: "Second", file: "Second-UD-Q4_K_XL.gguf" }] })!;
    const [first, second] = joinLibrary([], catalog.offers, {});
    expect((["ram", "disk", "context", "quant"] as const).map((id) => metric(first!, id, "en"))).toEqual(["≈6.1 GB", "4.5 GB", "32K", "Q8_0"]);
    expect(metric(second!, "quant", "it")).toBe("Q4_K_XL");
    const planned = parseCatalog({ offers: [offer], choices: [{ title: offer.name, role: offer.role, gb: 8, window: 16384, quant: "Q4_K_M" }] })!;
    const [row] = joinLibrary(planned.choices, planned.offers, {});
    expect((["ram", "context", "quant"] as const).map((id) => metric(row!, id, "it"))).toEqual(["7,5 GB", "16K", "Q4_K_M"]);
  });

  it("says the most a model gets on this Mac and what it would get now", () => {
    const parsed = parseCatalog({
      offers: [],
      choices: [
        { title: "Qwen4 35B-A3B", role: "heavy", quant: "Q8_0", window: 262144, gb: 42.28, fits: true, window_now: 131072, now_known: true },
        { title: "Inkling 2 Mini", role: "medium", quant: "Q8_0", window: 262144, gb: 40.56, fits: true, window_now: 262144, now_known: true },
        { title: "Gemma 4 26B-A4B", role: "medium", quant: "Q8_0", window: 262144, gb: 32.67, fits: true, window_now: null, now_known: true },
        { title: "Gemma 4 12B", role: "medium", quant: "Q8_0", window: 262144, gb: 16.45, fits: true, now_known: false },
        { title: "Too big", role: "heavy", quant: "Q8_0", window: 262144, gb: 99, fits: false, now_known: true },
      ],
    })!;
    const rows = joinLibrary(parsed.choices, [], {});
    const at = (title: string) => rows.find((r) => r.name === title)!;
    expect(at("Qwen4 35B-A3B").choice?.windowNow).toBe(131072);
    expect([contextNow(at("Qwen4 35B-A3B"), "it"), contextNowIfLess(at("Qwen4 35B-A3B"), "it")]).toEqual(["128K", "adesso 128K"]);
    expect([contextNow(at("Inkling 2 Mini"), "en"), contextNowIfLess(at("Inkling 2 Mini"), "en")]).toEqual(["256K", undefined]);
    expect([contextNow(at("Gemma 4 26B-A4B"), "it"), contextNowIfLess(at("Gemma 4 26B-A4B"), "en")]).toEqual(["adesso non entra", "does not fit now"]);
    expect(contextNow(at("Gemma 4 12B"), "en")).toBeUndefined();
    expect(contextNow(at("Too big"), "en")).toBeUndefined();
  });

  it("says catalog descriptions in the page's language", () => {
    const light = joinLibrary([], parseCatalog({ offers: [{ file: "light.gguf", name: "Light", role: "light", about: "Il Light di prima: più lento del 4B e quasi il doppio della memoria." }] })!.offers, {})[0]!;
    expect(pairing(light, "en")).toBe("The previous Light: slower than the 4B and almost twice the memory.");
  });

  it("sends the file with its projector and MTP head, and says how the level changed", () => {
    expect(assignment(model("coder.gguf").offer!, "heavy")).toEqual({ role: "heavy", gguf: "/m/coder.gguf", mtp: true });
    expect(assignment(model("q27.gguf").offer!, "medium")).toEqual({ role: "medium", gguf: "/m/q27.gguf", mmproj: "/m/p.gguf" });
    expect(assignment(model("big.gguf").offer!, "heavy")).toBeUndefined();
    expect(levelChangeText({ applied: true }, "Medium", "Qwen3.6 27B", "it")).toBe("Arc Medium usa Qwen3.6 27B da ora.");
    expect(levelChangeText({ applied: false }, "Heavy", "m.gguf", "it")).toBe("Arc Heavy usa m.gguf: si applica appena finisce il lavoro in corso.");
    expect(levelChangeText(null, "Light", undefined, "it")).toBe("Arc Light torna al modello di Arc dal prossimo avvio di Earendel.");
    expect(levelChangeText({ applied: true }, "Light", undefined, "en")).toBe("Arc Light goes back to Arc’s model from now on.");
  });
});

it("preserves private preview restrictions and distinguishes its download disk from the shared disk", () => {
  const view = parseCatalog({ ...catalog, preview_private: true, offers: [{ ...catalog.offers[3], borrowed: true }] });
  expect(view?.previewPrivate).toBe(true);
  expect(view?.offers[0]?.borrowed).toBe(true);
  expect(parseMachine({ memory_gb: 64, disk_free_gb: 1200, hf_disk_free_gb: 35 })?.hfDiskFreeGB).toBe(35);
});
