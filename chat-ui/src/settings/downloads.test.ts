import { describe, expect, it } from "vitest";
import { canPause, canResume, cardFacts, cardState, chipText, chipVisible, downloadLine, levels, newlyUsable, parseDownloads, pending, readyNotice, withoutDownloadLine } from "./downloads";
import { freeGB, machineFacts, machineWarning, parseMachine } from "./machine";

// The cases of today's DownloadsCheck.swift and SettingsCheck.swift, with the same engine answers.

const engine = {
  downloads_on: true,
  active: "qwen3.6:35b-coding",
  models: [
    { name: "qwen3.5:9b", label: "Arc Light", role: "light", state: "loaded", usable: true, done_bytes: 6550000000, total_bytes: 6550000000, speed_bps: 0, eta_s: null, error: null },
    { name: "qwen3.6:35b-coding", label: "Arc Heavy", role: "heavy", state: "downloading", usable: false, done_bytes: 10180000000, total_bytes: 22620000000, speed_bps: 41000000, eta_s: 303, error: null },
    { name: "qwen3-vl:8b", label: "Immagini", role: "vision", state: "queued", usable: false, done_bytes: 0, total_bytes: null, speed_bps: 0, eta_s: null, error: null },
  ],
};
const at = (downloads: unknown, lang: "en" | "it" = "it") => parseDownloads({ line: "Arc pronto", downloads }, lang)!;
const heavy = (patch: Record<string, unknown>) => ({ ...engine, models: engine.models.map((m) => (m.role === "heavy" ? { ...m, ...patch } : m)) });

describe("Background downloads (the chip)", () => {
  it("shows a usable level's picture projector while it downloads (an install from before 2026-12-11)", () => {
    const upgrade = { downloads_on: true, active: "qwen3.5:9b", models: [
      { name: "qwen3.5:9b", label: "Arc Light", role: "light", state: "downloading", usable: true, done_bytes: 250000000, total_bytes: 1000000000, speed_bps: 41000000, eta_s: 18, error: null },
      { name: "qwen3.6:35b-coding", label: "Arc Heavy", role: "heavy", state: "loaded", usable: true, done_bytes: 22620000000, total_bytes: 22620000000, speed_bps: 0, eta_s: null, error: null },
    ] };
    const d = at(upgrade, "en");
    expect(chipVisible(d) && pending(d).map((m) => m.label)).toEqual(["Arc Light"]);
    expect(chipText(d, "en")).toBe("Arc Light · 25% · 41.0 MB/s · less than a minute");
    // Usable before its projector came and after: no «ready» notice for it.
    const before = { ...upgrade, models: upgrade.models.map((m) => ({ ...m, state: "downloaded", done_bytes: m.total_bytes })) };
    expect(newlyUsable(d, at(before, "en"))).toEqual([]);
  });

  it("has nothing to show without the engine's downloads", () => {
    expect(parseDownloads(null, "en")).toBeNull();
    expect(parseDownloads({ line: "Arc pronto" }, "en")).toBeNull();
  });

  it("says the active download, its speed and time, and how many follow, in both languages", () => {
    const d = at(engine);
    expect(d.models.map((m) => m.label)).toEqual(["Arc Light", "Arc Heavy", "Immagini"]);
    expect(chipVisible(d) && pending(d).map((m) => m.label)).toEqual(["Arc Heavy", "Immagini"]);
    expect(chipText(d, "it")).toBe("Arc Heavy · 45% · 41,0 MB/s · circa 5 min · altri 1");
    expect(chipText(at(engine, "en"), "en")).toBe("Arc Heavy · 45% · 41.0 MB/s · about 5 min · 1 more");
    expect(at(engine, "en").models.map((m) => m.label)).toEqual(["Arc Light", "Arc Heavy", "Images"]);
    expect(downloadLine(d.models[2]!, "it")).toBe("Immagini · in coda");
    expect(downloadLine(d.models[0]!, "it")).toBe("Arc Light · in memoria, pronto");
    expect([canPause(d), canResume(d)]).toEqual([true, false]);
  });

  it("offers resume while paused and says a failure with the engine's reason", () => {
    const paused = at({ ...heavy({ state: "paused", speed_bps: 0, eta_s: null }), paused: true });
    expect([canPause(paused), canResume(paused)]).toEqual([false, true]);
    expect(chipText(paused, "it")).toBe("Arc Heavy · in pausa al 45% · altri 1");
    expect(downloadLine(at(heavy({ state: "failed", speed_bps: 0, eta_s: null, error: "nessuna rete" })).models[1]!, "it")).toBe("Arc Heavy · riprovo tra un minuto: nessuna rete");
  });

  it("names the models that just became usable, once, and moves the chip on", () => {
    const d = at(engine);
    const ready = at({ ...heavy({ state: "loaded", usable: true, done_bytes: 22620000000 }), active: "qwen3-vl:8b" });
    expect(newlyUsable(ready, d).map((m) => m.label)).toEqual(["Arc Heavy"]);
    expect([newlyUsable(ready, ready), newlyUsable(ready, null)]).toEqual([[], []]);
    expect(readyNotice(ready.models[1]!, "it").title).toBe("Arc Heavy è pronto");
    expect(chipText(ready, "it")).toBe("Immagini · in coda");
  });

  it("leaves out the host's download line, in either language, only while the chip says it", () => {
    const d = at(engine);
    expect(withoutDownloadLine("Scarico Arc Heavy · 45% · circa 6 min", d)).toBe("");
    expect(withoutDownloadLine("Downloading Arc Heavy · 45% · about 6 min · Arc Light answers meanwhile", d)).toBe("");
    // The host puts the download line last and the cloud notice first: only the notice stays.
    expect(withoutDownloadLine("Data leaving the Mac for the cloud · Downloading Arc Heavy · 45%", d)).toBe("Data leaving the Mac for the cloud");
    expect(withoutDownloadLine("Loading Arc Medium", d)).toBe("Loading Arc Medium");
    expect(withoutDownloadLine("Scarico Arc Heavy · 45%", null)).toBe("Scarico Arc Heavy · 45%");
    expect(withoutDownloadLine(undefined, d)).toBe("");
  });

  it("gives no percent for counters that disagree", () => {
    const bad = at({ models: [{ name: "model", state: "downloading", done_bytes: -5, total_bytes: 1 }] });
    expect(downloadLine(bad.models[0]!, "en")).toBe("model");
  });
});

describe("Models › On the Mac › the level cards and This Mac", () => {
  it("draws each level from the engine's downloads", () => {
    const d = at({
      working: "qwen3.8:27b",
      models: [
        { name: "qwen3.5:9b", label: "Arc Light", role: "light", state: "loaded", usable: true, title: "Qwen3.5 9B", quant: "Q4_K_M", size_bytes: 5_700_000_000, ctx: 262144, slots: 1 },
        { name: "qwen3.8:27b", label: "Arc Medium", role: "medium", state: "downloaded", usable: true },
        { name: "qwen3.6:35b-coding", label: "Arc Heavy", role: "heavy", state: "paused", usable: false, title: "Inkling 2 Mini", quant: "Q4_K_M", ctx: 262144, slots: 2 },
      ],
    });
    const [light, medium, heavyLevel] = levels(d, "it");
    expect([light!.model, cardFacts(light!, "it"), cardState(light!, "it")]).toEqual(["Qwen3.5 9B", "5,7 GB · 256K", "in memoria"]);
    expect(light!.facts).toBe("Qwen3.5 9B · Q4_K_M · 5,7 GB · contesto 256K · 1 richiesta alla volta");
    expect([cardState(medium!, "it"), medium!.purpose]).toEqual(["scaricato", "livello di lavoro su questo Mac"]);
    expect([heavyLevel!.facts, cardState(heavyLevel!, "it"), heavyLevel!.canDownload]).toEqual(["Inkling 2 Mini · Q4_K_M · contesto 256K · 2 richieste insieme", "da scaricare", true]);
    expect(cardState(levels(null, "en")[0]!, "en")).toBe("Status not available");
  });

  // bug060 A4 (founder 2026-12-09): «68.7 GB of memory» on a 64 GB Mac. Memory is said as macOS says it (GB of
  // 2^30 bytes), every memory figure in that unit; disk space stays as Finder counts it (10^9).
  it("says This Mac's memory without counting more than the Mac, and warns when swap is almost full", () => {
    const m = parseMachine({ memory_gb: 68.72, budget_gb: 41.23, available_gb: 5.8, used_gb: 36.4, disk_free_gb: 166.2, loaded: [{ label: "Arc Medium", gb: 25.3 }], roles: [] })!;
    expect(machineFacts(m, "it").map((f) => f.text)).toEqual(["64,0 GB di memoria", "In uso dai modelli 33,9 GB", "Libera adesso 5,4 GB", "Disco libero 166,2 GB"]);
    const paged = parseMachine({ memory_gb: 68.72, available_gb: 48.8, used_gb: 36.4, loaded: [{ label: "Arc Light", gb: 11.09 }], roles: [], swap_used_gb: 37.74, swap_total_gb: 38.66, swap_almost_full: true })!;
    expect(freeGB(paged)).toBeCloseTo(32.32);
    expect(machineWarning(paged, "it")).toBe("Swap quasi pieno: macOS ne usa 35,1 GB su 36,0. Il Mac rallenta; chiudi qualche app o un modello.");
    expect(machineWarning(paged, "en")).toBe("Swap almost full: macOS uses 35.1 GB of 36.0. The Mac slows down; close some apps or a model.");
    expect(machineWarning(m, "en")).toBeUndefined();
    // The models folder on an external disk: its free space is said as the external disk's (founder 2026-12-09).
    const ssd = parseMachine({ memory_gb: 68.72, used_gb: 0, disk_free_gb: 837.2, models_disk: "external", loaded: [], roles: [] })!;
    expect(machineFacts(ssd, "it").at(-1)!.text).toBe("Libero sul disco esterno 837,2 GB");
    expect(machineFacts(ssd, "en").at(-1)!.text).toBe("Free on the external disk 837.2 GB");
    expect(parseMachine({})).toBeNull();
    expect(parseMachine({ roles: [{ role: "light", file: "/m/g8.gguf" }, { role: "heavy" }] })!.changed).toEqual({ light: "/m/g8.gguf" });
  });
});

it("keeps the protocol key but hides it in download and level labels without metadata", () => {
  const name = "qwen3.6:35b-coding";
  const d = at({ models: [{ name, role: "heavy", model: name }] });
  expect(d.models[0]?.name).toBe(name);
  expect(d.models[0]?.label).toBe("Arc Heavy");
  expect(levels(d, "it")[2]?.facts).toBe("Arc Heavy");
});
