import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Models } from "./pages/Models";
import { ModelLibrary } from "./ModelLibrary";
import { historicalLightScore, joinLibrary, parseCatalog } from "./library";
import { LightComparison } from "./LightComparison";
import google from "./model-icons/google.svg";
import qwen from "./model-icons/qwen.svg";
import { saveRanking } from "./popularity";
import { pref, usePrefs } from "./prefs";
import type { LightTrial25 } from "./lightTrials25";

// Models › On the Mac › the library and Find more models, against the engine answers of today's
// SettingsCheck.swift. Every host route is faked here: nothing is downloaded, searched or measured.

const host = vi.hoisted(() => ({
  trials: [] as LightTrial25[],
  reads: new Map<string, unknown>(),
  parsed: new Map<unknown, unknown>(),
  missing: false,
  sent: [] as [string, string, unknown][],
  answers: new Map<string, { ok: boolean; value?: unknown; reason?: string; status?: number }>(),
  /** Measures held until the test lets each one answer. */
  held: null as (() => void)[] | null,
}));
vi.mock("./lightTrials25", () => ({ lightTrials25: host.trials }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: (path: string, parse: (v: unknown) => unknown) => {
    const raw = host.reads.get(path);
    if (raw !== undefined && !host.parsed.has(raw)) host.parsed.set(raw, parse(raw));
    return { data: raw === undefined ? undefined : host.parsed.get(raw), missing: host.missing, loading: false, reload: () => {} };
  },
  hostSend: async (method: string, path: string, body?: unknown) => {
    host.sent.push([method, path, body]);
    const a = host.answers.get(path.split("?")[0]!) ?? { ok: true, value: {} };
    if ((path === "/models/inspect" || path === "/models/use") && host.held) await new Promise<void>((go) => host.held!.push(go));
    return a.ok ? { ok: true, value: a.value } : { ok: false, reason: a.reason ?? "refused", missing: false, answer: {}, status: a.status ?? 400 };
  },
}));
vi.mock("@/state/store", async (real) => ({ ...(await real<typeof import("@/state/store")>()), refreshModels: async () => {} }));

const offer = (o: Record<string, unknown>) => ({ fits: true, badges: [], installed: false, ...o });
const catalog = (coderInstalled = false) => ({
  offers: [
    offer({ role: "heavy", name: "Qwen3-Coder 30B-A3B", file: "coder.gguf", size_bytes: 18_000_000_000, badges: ["Ci sta sul tuo Mac", "Contesto 256K pieno", "Consigliato"], license: "apache-2.0", installed: coderInstalled, path: "/m/coder.gguf", mtp: true }),
    offer({ role: "heavy", name: "Big One", file: "big.gguf", size_bytes: 91_900_000_000, fits: false, badges: ["Troppo grande per questo Mac"] }),
    offer({ role: "heavy", name: "GLM-4.7-Flash", file: "glm.gguf", size_bytes: 18_000_000_000, download: { state: "downloading", done: 9_000_000_000, total: 18_000_000_000 } }),
    offer({ role: "medium", name: "Qwen3.6 27B", file: "q27.gguf", size_bytes: 19_000_000_000, installed: true, path: "/m/q27.gguf", mmproj_path: "/m/p.gguf" }),
    offer({ role: "light", name: "Granite 4.2 8B", file: "g8.gguf", size_bytes: 5_000_000_000, installed: true, path: "/m/g8.gguf", in_use: true }),
  ],
});
const status = { downloads: { models: [{ name: "qwen3.5:9b", label: "Arc Light", role: "light", state: "loaded", usable: true, model: "Granite 4.2 8B", path: "/m/g8.gguf" }] } };
const machine = { memory_gb: 68.7, budget_gb: 41.2, available_gb: 18.0, used_gb: 23.1, runtime: "llama.cpp b11960", loaded: [{ label: "Arc Light", gb: 11.1 }], roles: [{ role: "light", file: "/m/g8.gguf" }] };

/** The library as the Settings window holds it (the app's one tooltip provider around it). */
const show = () => render(<ModelLibrary />, { wrapper: Tooltip.Provider });
const hub = () => render(<Models sub={4} title="Hugging Face" />, { wrapper: Tooltip.Provider });
const posts = (path: string) => host.sent.filter(([m, p]) => m === "POST" && p === path).map(([, , b]) => b);
const click = (name: string | RegExp, scope: HTMLElement = document.body) => act(async () => fireEvent.click(within(scope).getByRole("button", { name })));
const selectBand = async (name: RegExp) => {
  const tab = screen.getByRole("tab", { name });
  await act(async () => { fireEvent.keyDown(tab, { key: "Enter" }); });
  expect(tab.getAttribute("aria-selected")).toBe("true");
};
const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
async function chooseMenu(trigger: string, name: string) {
  fireEvent.keyDown(screen.getByRole("button", { name: trigger }), { key: "Enter" });
  const item = await screen.findByRole("menuitem", { name });
  await act(async () => fireEvent.click(item));
}
const showMac = () => {
  const view = show();
  press("This Mac");
  return view;
};
const openComparison = () => { press("Library"); press("Compare models"); };
const showComparison = () => {
  const view = show();
  openComparison();
  return view;
};
const compared = () => Array.from(document.querySelectorAll<HTMLElement>("tbody[data-model-id]"), el => el.dataset.modelId);
function row(name: string) {
  const title = "Model details: " + name;
  const trigger = screen.getByRole("button", { name: label => label === title || label.startsWith(title + " ") });
  if (trigger.getAttribute("aria-expanded") === "false") fireEvent.click(trigger);
  expect(trigger.getAttribute("aria-expanded")).toBe("true");
  const detail = document.getElementById(trigger.getAttribute("aria-controls")!)!;
  expect(detail.closest("tbody")).toBe(trigger.closest("tbody"));
  return detail;
}

// The historical measurements remain independently testable, outside the settings UI.
function showTrialArchive() {
  const parsed = parseCatalog(host.reads.get("/models/catalog"))!;
  const models = joinLibrary(parsed.choices, parsed.offers, {});
  render(<LightComparison models={models} />, { wrapper: Tooltip.Provider });
  return models;
}
const confirm = (name: string) => act(async () => fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name })));

afterEach(cleanup);
beforeEach(() => {
  host.trials.length = 0;
  host.reads = new Map<string, unknown>([
    ["/models/catalog", catalog()],
    ["/machine", machine],
    ["/status", status],
    ["/models/found", { found: [] }],
  ]);
  host.parsed.clear();
  host.missing = false;
  host.sent = [];
  host.answers.clear();
  host.held = null;
  localStorage.clear();
  usePrefs.getState().load();
  delete (window as { earendelShell?: unknown }).earendelShell;
});

describe("Models › On the Mac › the model library", () => {
  it("opens a short list in place, leaving every edition and its mark in the full library", async () => {
    const versions = ["Q4_K_M", "Q8_0"].map(quant => offer({
      file: "Gemma-" + quant + ".gguf", name: "Gemma 4 E4B", role: "light", quant,
    }));
    host.reads.set("/models/catalog", { offers: [...catalog().offers, ...versions] });
    show();
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.queryByRole("textbox", { name: "Find a model" })).toBeNull();
    await click(/Arc Light,/);
    const rows = screen.getAllByRole("listitem");
    expect(rows.map(r => r.dataset.modelId)).toEqual(["g8.gguf", "Gemma-Q4_K_M.gguf"]);
    expect(screen.queryByRole("button", { name: /Arc Heavy,/ })).toBeNull();
    await click("Compare models");
    expect(screen.getByRole("heading", { name: "Compare Light models" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Quick picks · 2" }).getAttribute("aria-pressed")).toBe("true");
    expect(compared().sort()).toEqual(["Gemma-Q4_K_M.gguf", "g8.gguf"]);
    await click("Light library · 3");
    expect(compared().sort()).toEqual(["Gemma-Q4_K_M.gguf", "Gemma-Q8_0.gguf", "g8.gguf"]);
    fireEvent.change(screen.getByRole("textbox", { name: "Find a model" }), { target: { value: "Gemma Q8" } });
    expect(compared()).toEqual(["Gemma-Q8_0.gguf"]);
    expect(screen.queryByText("Gemma-Q8_0.gguf")).toBeNull();
    expect(within(row("Gemma 4 E4B Q8_0")).getByText("Gemma-Q8_0.gguf")).toBeTruthy();
    await click("Model details: Gemma 4 E4B Q8_0");
    expect(screen.queryByText("Gemma-Q8_0.gguf")).toBeNull();
    await click("Back");
    expect(screen.getByRole("heading", { name: "Choose for Light" })).toBeTruthy();
    await click("Light library");
    const list = screen.getAllByRole("listitem");
    expect(list.map(r => r.dataset.modelId).sort()).toEqual(["Gemma-Q4_K_M.gguf", "Gemma-Q8_0.gguf", "g8.gguf"]);
    expect(list.every(r => r.querySelector('img[alt=""]'))).toBe(true);
    await click("Model details: Gemma 4 E4B Q8");
    expect(screen.getByText("Q8_0")).toBeTruthy();
    await click("Compare models");
    expect(screen.getByRole("button", { name: "Light library · 3" }).getAttribute("aria-pressed")).toBe("true");
    expect(compared().sort()).toEqual(list.map(r => r.dataset.modelId).sort());
    await click("Back");
    expect(screen.getByRole("heading", { name: "Library · Light" })).toBeTruthy();
    await click("Back");
    expect(screen.getByRole("heading", { name: "Choose for Light" })).toBeTruthy();
    await click("Back");
    expect(screen.getByRole("button", { name: /Arc Light,/ })).toBeTruthy();
    expect(host.sent).toEqual([]);
  });

  it.each(["Light", "Medium", "Heavy"])("sorts %s quick picks and the full library without changing the level", async (level) => {
    const role = level.toLowerCase();
    const [recommended, tooBig, , installed] = catalog().offers;
    host.reads.set("/models/catalog", { offers: [
      { ...recommended, role, need_gb: 12 },
      { ...installed, role, need_gb: 7 },
      { ...tooBig, role, need_gb: 97 },
    ] });
    show();
    await click(new RegExp("^Arc " + level + ","));
    await click("Compare models");
    expect(screen.getByRole("heading", { name: "Compare " + level + " models" })).toBeTruthy();
    expect(screen.getAllByRole("columnheader").map(h => h.textContent)).toEqual(["Model", "RAM", "Disk", "Context", "Images"]);
    expect(compared()).toEqual(["q27.gguf", "coder.gguf"]);
    await chooseMenu("Sort: Least RAM", "Recommended");
    expect(compared()).toEqual(["coder.gguf", "q27.gguf"]);
    expect(screen.getByText(/Compatible models first/)).toBeTruthy();
    await click(level + " library · 3");
    expect(compared()).toEqual(["coder.gguf", "q27.gguf", "big.gguf"]);
    await chooseMenu("Sort: Recommended", "Least RAM");
    expect(compared()).toEqual(["q27.gguf", "coder.gguf", "big.gguf"]);
    const header = screen.getByRole("columnheader", { name: "RAM" });
    expect(header.getAttribute("aria-sort")).toBe("ascending");
    await click("RAM", header);
    expect(header.getAttribute("aria-sort")).toBe("descending");
    expect(compared()).toEqual(["big.gguf", "coder.gguf", "q27.gguf"]);
    // A click in the Images cell must toggle only that row, even after sorting.
    const cells = screen.getAllByRole("cell");
    const detail = within(cells[0]!).getByRole("button");
    expect(detail.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(cells[4]!);
    expect(detail.getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(detail);
    expect(detail.getAttribute("aria-expanded")).toBe("false");
    expect(header.getAttribute("aria-sort")).toBe("descending");
    await click("Back");
    expect(screen.getByRole("heading", { name: "Choose for " + level })).toBeTruthy();
    expect(host.sent).toEqual([]);
  });

  it("retains the activity after reading details, and routes Settings search without losing the inspection queue", async () => {
    const gemma = offer({ file: "gemma-4-E4B-it-Q8_0.gguf", role: "light", name: "Gemma 4 E4B",
      sha256: "a".repeat(64), vision: true, quant: "Q8_0", license: "Google" });
    host.reads.set("/models/catalog", { offers: [gemma] });
    const view = show();
    await click("Help me choose");
    await click("Read images");
    await click("Details");
    expect(screen.getByText("Google")).toBeTruthy();
    await click("Back");
    expect(screen.getByRole("button", { name: "Read images" }).getAttribute("aria-pressed")).toBe("true");
    view.rerender(<ModelLibrary targetItem="addModelFile" />);
    expect(screen.getByText("Local GGUF file")).toBeTruthy();
    view.rerender(<ModelLibrary targetItem={null} />);
    expect(screen.getByText("Local GGUF file")).toBeTruthy();
    view.rerender(<ModelLibrary targetItem="modelLibrary" />);
    expect(screen.getByRole("textbox", { name: "Find a model" })).toBeTruthy();
    view.rerender(<ModelLibrary targetItem="modelGuide" />);
    expect(screen.getByRole("heading", { name: "What do you want to do?" })).toBeTruthy();
    expect(host.sent).toEqual([]);
  });

  it("shows imported level choices in the level where the user assigned the file", async () => {
    host.reads.set("/status", { downloads: { models: [{ ...status.downloads.models[0], model: "Qwen3.6 27B", path: "/m/q27.gguf" }] } });
    show();
    await click(/Arc Light,/);
    const first = screen.getAllByRole("listitem")[0]!;
    expect(first.dataset.modelId).toBe("q27.gguf");
    expect(within(first).getByText("Selected")).toBeTruthy();
    expect(host.sent).toEqual([]);
  });

  it("compares only the controlled trials, separates the library score and checks the exact file", async () => {
    const trial = { total: 20, size: "8B", paramsB: 8.49, bitsPerWeight: 5.3, matches: 13, medianMs: 1200, rssGB: 6.4, truncated: 2, strict: 8, tools: 1 };
    host.trials.push(
      { ...trial, name: "Other", sha256: "b".repeat(64), rssGB: 7 },
      { ...trial, name: "Slow", sha256: "c".repeat(64), medianMs: 1300, rssGB: 1 },
      { ...trial, name: "Exact", sha256: "a".repeat(64), matches: 14, medianMs: 1800, reasoningCount: 7, promptTokens: 410, avoidedTool: false },
      { ...trial, name: "Unknown", sha256: "d".repeat(64) },
      { ...trial, name: "Effective", sha256: "e".repeat(64), size: "E4B", paramsB: 7.52, matches: 20, strict: 12, tools: 2 },
      { ...trial, name: "Dense", sha256: "f".repeat(64), size: "4B", paramsB: 4.1, matches: 11 },
    );
    const legacy = { role: "light", need_gb: 7, context: 131072, light_sample: { passed: 6, total: 12, median_ms: 235 } };
    host.reads.set("/models/catalog", { offers: [
      offer({ ...legacy, file: "Other-Q8_0.gguf", name: "Other", sha256: "1".repeat(64) }),
      offer({ ...legacy, file: "Exact-Q4_K_M.gguf", name: "Exact", sha256: "a".repeat(64), badges: ["Consigliato"] }),
      offer({ ...legacy, file: "Exact-Q8_0.gguf", name: "Exact Q8_0", sha256: "2".repeat(64) }),
      offer({ role: "light", file: "Unknown-Q4_K_M.gguf", name: "Unknown" }),
    ] });
    const view = showComparison();
    const detail = row("Exact Q4_K_M");
    expect(detail.closest("tbody")!.textContent).toContain("Recommended");
    expect(within(detail).getByText(/Artificial Analysis/)).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/6\/12|14\/20|Earlier tests|Earlier formula|Compare results|Compare specs/);
    expect(screen.queryByRole("button", { name: /Compare 6 Light models/ })).toBeNull();
    view.unmount();

    const archive = showTrialArchive();
    const button = screen.getByRole("button", { name: /Compare 6 Light models/ });
    expect(button.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("14/20")).toBeNull();
    await click(/Compare 6 Light models/);
    const result = within(screen.getByRole("table", { name: "Light results at Q4_K_M" }));
    expect(screen.queryByRole("tablist", { name: "Quantization" })).toBeNull();
    expect(screen.getByText(/including the requested format/)).toBeTruthy();
    expect(result.getByText(/4B · Single model/)).toBeTruthy();
    expect(result.getByText(/E4B · Effective parameters · Single model/)).toBeTruthy();
    const entries = result.getAllByRole("row").filter((r) => within(r).queryByRole("button")).slice(-4);
    expect(entries.map((r) => within(r).getByRole("button").textContent)).toEqual(["Exact", "Unknown", "Other", "Slow"]);
    expect(entries[0]!.textContent).toContain("14/20");
    expect(entries[0]!.textContent).toContain("Same file · also Q8_0");
    expect(entries[1]!.textContent).toContain("File unverified");
    expect(entries[2]!.textContent).toContain("Other file · Q8_0");
    expect(entries[3]!.textContent).toContain("Outside library");
    await click("Exact", entries[0]);
    expect(result.getByText(/8.49B · 5.3 bits per weight/)).toBeTruthy();
    expect(result.getByText(/8\/12/)).toBeTruthy();
    expect(result.getByText(/Tool calls 1\/2 /)).toBeTruthy();
    expect(result.getByText(/2\/40/)).toBeTruthy();
    expect(result.getByText(/Called a tool despite the instruction/)).toBeTruthy();
    expect(result.getByText(/410 input tokens/)).toBeTruthy();
    expect(result.getByText(/Reasoning detected in 7\/40/)).toBeTruthy();
    expect(host.sent).toEqual([]);
    await click(/Compare 6 Light models/);
    expect(button.getAttribute("aria-expanded")).toBe("false");
    const exact = archive.find(m => m.id === "Exact-Q4_K_M.gguf")!;
    expect(exact.offer?.sample).toEqual({ passed: 6, total: 12, medianMs: 235 });
    expect(historicalLightScore(exact)).toBeCloseTo(0.5 * 6 / 12 + 0.25 / 1.235 + 0.25 / (1 + 7 / 8));
    expect(host.trials.find(t => t.sha256 === exact.offer?.sha256)).toMatchObject({ matches: 14, total: 20 });
  });

  it("counts unique Light names and compares only files of the selected quantization", async () => {
    const trial = { size: "8B", paramsB: 8.49, total: 20, medianMs: 1200, rssGB: 6.4, truncated: 2, strict: 8, tools: 1 };
    const q4 = { ...trial, bitsPerWeight: 5.3, matches: 13 };
    const q8 = { ...trial, quant: "Q8_0" as const, bitsPerWeight: 8.5, matches: 15 };
    host.trials.push(
      { ...q8, name: "Twin", sha256: "8".repeat(64) },
      { ...q8, name: "Unverified", sha256: "b".repeat(64) },
      { ...q4, name: "Twin", sha256: "4".repeat(64) },
      { ...q4, quant: "Q4_K_M", name: "Lightweight", sha256: "a".repeat(64) },
      { ...q4, name: "Unverified", sha256: "c".repeat(64) },
    );
    host.reads.set("/models/catalog", { offers: [
      offer({ role: "light", file: "Twin-Q8_0.gguf", name: "Twin", sha256: "8".repeat(64) }),
      offer({ role: "light", file: "Twin-Q4_K_M.gguf", name: "Twin Q4_K_M", sha256: "4".repeat(64) }),
      offer({ role: "light", file: "Unverified-Q8_0.gguf", name: "Unverified" }),
    ] });
    showTrialArchive();
    await click(/Compare 3 Light models/);
    const tabs = within(screen.getByRole("tablist", { name: "Quantization" }));
    expect(tabs.getByRole("tab", { name: /Q4_K_M.*3 files/ }).getAttribute("aria-selected")).toBe("true");
    const four = within(screen.getByRole("table", { name: "Light results at Q4_K_M" }));
    expect(four.getAllByText("13/20")).toHaveLength(3);
    expect(four.queryByText("15/20")).toBeNull();
    expect(four.getByText("Same file · also Q8_0")).toBeTruthy();
    expect(four.getByText("Other file · Q8_0")).toBeTruthy();
    await click("Twin", screen.getByRole("table", { name: "Light results at Q4_K_M" }));
    await selectBand(/^Q8_0.*2 files/);
    expect(screen.queryByRole("table", { name: "Light results at Q4_K_M" })).toBeNull();
    const eight = within(screen.getByRole("table", { name: "Light results at Q8_0" }));
    expect(eight.getAllByText("15/20")).toHaveLength(2);
    expect(eight.queryByText("13/20")).toBeNull();
    expect(eight.queryByText("Lightweight")).toBeNull();
    expect(eight.queryByText(/SHA-256/)).toBeNull();
    expect(eight.getByText("Same file · also Q4_K_M")).toBeTruthy();
    expect(eight.getByText("File unverified")).toBeTruthy();
    await click("Twin", screen.getByRole("table", { name: "Light results at Q8_0" }));
    expect(eight.getByText(/8.5 bits per weight/)).toBeTruthy();
    expect(host.sent).toEqual([]);
  });

  it("explains how the chat model stays available with nothing in RAM", () => {
    host.reads.set("/machine", { ...machine, used_gb: 0, loaded: [] });
    host.reads.set("/status", { downloads: { models: [{ ...status.downloads.models[0], state: "ready" }] } });
    showMac();
    expect(screen.queryByRole("button", { name: /Compare .* Light models/ })).toBeNull();
    expect(screen.getByText("No local model in RAM")).toBeTruthy();
    expect(screen.getByText(/The local model selected in chat loads when needed/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Free up RAM" })).toBeNull();
  });

  it("names the model in RAM, frees idle models on demand and leaves the downloads alone", async () => {
    const freeMemory = vi.fn(async () => ({ status: 200, answer: { unloaded: ["Arc Light"], freed_gb: 11.1 } }));
    (window as { earendelShell?: unknown }).earendelShell = { freeMemory };
    showMac();
    expect(screen.getByText(/In RAM · Granite 4.2 8B/)).toBeTruthy();
    expect(freeMemory).not.toHaveBeenCalled();
    await click("Free up RAM");
    expect(freeMemory).toHaveBeenCalledOnce();
    expect(screen.getByText("Freed 10.3 GB. Your files are still on disk.")).toBeTruthy();
    expect(screen.queryByText(/start the check/)).toBeNull();
    expect(host.sent).toEqual([]);
  });

  it("does not claim to have freed RAM if no model was idle", async () => {
    (window as { earendelShell?: unknown }).earendelShell = { freeMemory: async () => ({ status: 200, answer: { unloaded: [], freed_gb: 0 } }) };
    showMac();
    await click("Free up RAM");
    expect(screen.getByText(/No idle models/)).toBeTruthy();
    expect(host.sent).toEqual([]);
  });

  it("shows the levels, This Mac and every model by level, with its state", () => {
    show();
    expect(screen.getByRole("button", { name: "Arc Light, Granite 4.2 8B, Everyday tasks" }).getAttribute("aria-pressed")).toBeNull();
    press("This Mac");
    expect(screen.getByText("64.0 GB of memory")).toBeTruthy();
    expect(screen.getByText("llama.cpp b11960")).toBeTruthy();
    press("Back");
    openComparison();
    expect(screen.getByText("5 models · 2 on disk · 1 in memory")).toBeTruthy();
    const granite = row("Granite 4.2 8B");
    expect(within(granite).getByLabelText("Assigned to Light")).toBeTruthy();
    expect(within(granite.closest("tbody")!).getByRole("cell", { name: "No" })).toBeTruthy();
    expect(within(row("Big One")).getByRole("button", { name: "Compatibility: Big One" })).toBeTruthy();
    expect(within(row("GLM-4.7-Flash")).getByRole("progressbar", { name: "Downloading… 50%" })).toBeTruthy();
    const qwen = row("Qwen3.6 27B");
    expect(within(qwen).getByText("On disk")).toBeTruthy();
    expect(within(qwen.closest("tbody")!).getByRole("cell", { name: "Yes" })).toBeTruthy();
    expect(screen.getAllByRole("table")).toHaveLength(1);
    expect(compared().sort()).toEqual(["big.gguf", "coder.gguf", "g8.gguf", "glm.gguf", "q27.gguf"]);
    for (const label of ["All levels", "Light", "Medium", "Heavy"]) {
      expect(screen.getByRole("button", { name: label }).getAttribute("aria-pressed")).toBe(String(label === "All levels"));
    }
  });

  it("keeps NVIDIA Light sources opt-in, searchable, and separate from Heavy", async () => {
    const repo = "nvidia/NVIDIA-Nemotron-3-Nano-4B-GGUF";
    const file = "NVIDIA-Nemotron3-Nano-4B-Q4_K_M.gguf";
    const revision = "a".repeat(40);
    const sha256 = "b".repeat(64);
    const nano = { role: "light", name: "Nemotron 3 Nano 4B", license: "NVIDIA Nemotron Open Model License", file, repo, revision, sha256, size_bytes: 2_837_072_864, fits: true };
    host.reads.set("/models/catalog", { ...catalog(), publisher_models: [nano,
      { ...nano, name: "Nemotron 3.5 Bolt E4B", repo: "nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-4GB", file: "Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf" },
    ] });
    const { rerender } = showComparison();
    await click("Heavy");
    expect(screen.queryByText("Nemotron 3 Nano 4B")).toBeNull();
    await click("Light");
    expect(screen.getByText("Nemotron 3.5 Bolt E4B")).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "Find a model" }), { target: { value: "nano 4b" } });
    expect(screen.queryByText("No matching models")).toBeNull();
    expect(screen.queryByText("Nemotron 3.5 Bolt E4B")).toBeNull();
    expect(host.sent.some(([, path]) => path.startsWith("/models/files"))).toBe(false);
    await click("Review file", row("Nemotron 3 Nano 4B"));
    expect(screen.getByRole("alertdialog").textContent).toContain(nano.license);
    expect(posts("/models/download")).toEqual([]);
    await confirm("Download");
    expect(posts("/models/download")).toEqual([{ repo, revision, file, size_bytes: 2_837_072_864, sha256 }]);
    const path = "/models/" + file;
    host.answers.set("/models/inspect", { ok: true, value: { architecture: "nemotron", gb: 3.2, ctx: 32768, fits: { light: true } } });
    const setCopy = (digest: string) => host.reads.set("/models/found", { found: [{ repo, file, path, sha256: digest, size_bytes: nano.size_bytes }] });
    setCopy("c".repeat(64));
    await act(async () => rerender(<ModelLibrary />));
    expect(row(nano.name).textContent).toContain("Check failed");
    expect(within(row(nano.name)).queryByRole("button", { name: "Use as Light" })).toBeNull();
    setCopy(sha256);
    await act(async () => rerender(<ModelLibrary />));
    expect(posts("/models/use")).toEqual([]);
    host.reads.set("/models/catalog", { ...catalog(), publisher_models: [{ ...nano, fits: false }] });
    await act(async () => rerender(<ModelLibrary />));
    expect(within(row(nano.name)).queryByRole("button", { name: "Use as Light" })).toBeNull();
    host.reads.set("/models/catalog", { ...catalog(), publisher_models: [nano] });
    await act(async () => rerender(<ModelLibrary />));
    await click("Use as Light", row(nano.name));
    expect(posts("/models/use")).toEqual([{ role: "light", gguf: path }]);
  });

  it("does not claim the download list is empty during an independent Hugging Face transfer", async () => {
    host.reads.set("/models/found", { found: [], transfers: [{ key: "org/test/file.gguf", state: "downloading", done: 50, total: 100 }] });
    host.reads.set("/models/catalog", { ...catalog(), offers: [] });
    showComparison();
    await chooseMenu("Filter models", "Downloading");
    expect(screen.getByText("org/test/file.gguf")).toBeTruthy();
    expect(screen.queryByText("No downloads in progress")).toBeNull();
  });

  it("finds downloaded variants outside the catalog on disk and assigns only compatible levels with their projector", async () => {
    const file = "Nemotron-3.5-Bolt-E4B-Artemis-Q8_K_XL.gguf";
    const path = "/models/" + file;
    host.reads.set("/models/found", { found: [
      { path, file, repo: "turintech/bolt", mmproj_path: "/models/mmproj.gguf" },
      { path: "/m/q27.gguf", file: "q27.gguf" },
    ] });
    host.answers.set("/models/inspect", { ok: true, value: { architecture: "gemma4", gb: 9.5, ctx: 32768, fits: { light: true, medium: true, heavy: false } } });
    host.answers.set("/models/use", { ok: true, value: { applied: true } });
    showComparison();
    await chooseMenu("Filter models", "On disk");
    expect(screen.getByText("6 models · 3 on disk · 1 in memory")).toBeTruthy();
    expect(compared().sort()).toEqual([path, "g8.gguf", "q27.gguf"]);
    await click("Context");
    expect(compared()[0]).toBe(path);
    await click("Context");
    expect(compared()[0]).toBe(path); // unknown context remains last in either direction
    await click("Images");
    expect(compared()[0]).toBe(path);
    await click("Disk");
    expect(compared()).toEqual(["g8.gguf", "q27.gguf", path]);
    const artemis = row("Nemotron 3.5 Bolt E4B Artemis Q8_K_XL");
    expect(within(artemis).getByText(file)).toBeTruthy();
    expect(within(artemis).getByRole("button", { name: "Use for Light" })).toBeTruthy();
    expect(within(artemis).queryByRole("button", { name: "Use for Heavy" })).toBeNull();
    expect(screen.queryByText("q27.gguf")).toBeNull();
    fireEvent.change(screen.getByRole("textbox", { name: "Find a model" }), { target: { value: "bolt q8" } });
    expect(screen.queryByText("No matching models")).toBeNull();
    expect(compared()).toEqual([path]);
    await click("Back");
    expect(screen.getByRole("heading", { name: "Model library" })).toBeTruthy();
    await click("Heavy");
    expect(screen.queryByText(file)).toBeNull();
    await click("Light");
    expect(screen.getByText(file)).toBeTruthy();
    expect(screen.queryByText("Use for Heavy")).toBeNull();
    host.held = [];
    await click("Use for Light");
    expect(screen.getByText("Switching Arc Light…")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Remove from the Mac" }).hasAttribute("disabled")).toBe(true);
    await click("Use for Light");
    await act(async () => host.held!.shift()!());
    expect(posts("/models/use")).toEqual([{ role: "light", gguf: path, mmproj: "/models/mmproj.gguf" }]);
    expect(screen.getByText(/Arc Light uses Nemotron-3.5-Bolt/)).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "Find a model" }), { target: { value: "unrelated" } });
    expect(screen.getByText("No matching models")).toBeTruthy();
  });

  it("filters by level, by state and by words, and says when nothing matches", async () => {
    show();
    await click("Arc Heavy, Unassigned, Demanding tasks");
    expect(screen.getByRole("heading", { name: "Choose for Heavy" })).toBeTruthy();
    await click("Heavy library");
    await click("Compare models");
    expect(screen.getByRole("heading", { name: "Compare Heavy models" })).toBeTruthy();
    expect(compared().sort()).toEqual(["big.gguf", "coder.gguf", "glm.gguf"]);
    await click("Back");
    expect(screen.getByText("Library · Heavy")).toBeTruthy();
    await click("All levels");
    await click(/GLM-4.7-Flash · Downloading… 50%/);
    expect(screen.getByRole("button", { name: "Filter models" }).textContent).toContain("Downloading");
    expect(screen.getAllByRole("listitem").map(r => r.dataset.modelId)).toEqual(["glm.gguf"]);
    fireEvent.change(screen.getByRole("textbox", { name: "Find a model" }), { target: { value: "nothing" } });
    expect(screen.getByText("No matching models")).toBeTruthy();
  });

  it("gives a model on the Mac to its level at once, with its projector, and says so", async () => {
    host.answers.set("/models/use", { ok: true, value: { applied: true } });
    showComparison();
    await click("Use as Medium", row("Qwen3.6 27B"));
    expect(posts("/models/use")).toEqual([{ role: "medium", gguf: "/m/q27.gguf", mmproj: "/m/p.gguf" }]);
    expect(screen.getByText("Arc Medium uses Qwen3.6 27B from now on.")).toBeTruthy();
  });

  it("reads again when «Use as» got no answer, and names a refusal", async () => {
    host.answers.set("/models/use", { ok: false, status: 0 });
    showComparison();
    await click("Use as Medium", row("Qwen3.6 27B"));
    expect(screen.getByText("The engine did not answer in time: reading the models in use again.")).toBeTruthy();
  });

  it("asks before downloading, and once verified gives the model to its level", async () => {
    const { rerender } = showComparison();
    expect(within(row("Qwen3-Coder 30B-A3B")).getByRole("button", { name: "Use as Heavy" }).title).toBe("Download and use as Heavy");
    await click("Use as Heavy", row("Qwen3-Coder 30B-A3B"));
    expect(screen.getByText("18.0 GB from Hugging Face, checked against their SHA-256 fingerprint. Once downloaded, Arc Heavy uses this model.")).toBeTruthy();
    await confirm("Download and use");
    expect(posts("/models/download")).toEqual([{ file: "coder.gguf" }]);
    expect(posts("/models/use")).toEqual([]);
    host.reads.set("/models/catalog", catalog(true));
    await act(async () => rerender(<ModelLibrary />));
    expect(posts("/models/use")).toEqual([{ role: "heavy", gguf: "/m/coder.gguf", mtp: true }]);
    await act(async () => rerender(<ModelLibrary />));
    expect(posts("/models/use")).toHaveLength(1);
  });

  it("downloads only, never changing a level, and cancels a transfer", async () => {
    const { rerender } = showComparison();
    await click("Download", row("Qwen3-Coder 30B-A3B"));
    expect(screen.getByText("18.0 GB · Hugging Face")).toBeTruthy();
    await confirm("Download");
    host.reads.set("/models/catalog", catalog(true));
    await act(async () => rerender(<ModelLibrary />));
    expect([posts("/models/download"), posts("/models/use")]).toEqual([[{ file: "coder.gguf" }], []]);
    await click("Cancel download", row("GLM-4.7-Flash"));
    expect(posts("/models/download/cancel")).toEqual([{ file: "glm.gguf" }]);
  });

  it("asks before removing a model a level uses, and says the removal waits for the job", async () => {
    host.answers.set("/models/remove", { ok: true, value: { waiting: true } });
    showComparison();
    await click("Remove from the Mac", row("Granite 4.2 8B"));
    expect(screen.getByText(/This frees 5.0 GB on disk\. You can download it again whenever you want\. Arc Light is using it/)).toBeTruthy();
    await confirm("Remove");
    expect(posts("/models/remove")).toEqual([{ gguf: "/m/g8.gguf" }]);
    expect(screen.getByText("It is removed as soon as the current job finishes; meanwhile Arc Light goes back to Arc’s model.")).toBeTruthy();
  });

  it("takes a level back to Arc’s model", async () => {
    show();
    await click("Back to Arc’s model");
    expect(posts("/models/use")).toEqual([{ role: "light", reset: true }]);
    expect(screen.getByText("Arc Light goes back to Arc’s model from the next start of Earendel.")).toBeTruthy();
  });

  // rc.20 gate (800 px window): the filter used to shrink below its label and overlap Sort and Find.
  it("keeps comparison filters readable in a narrow window and lets Sort and Find wrap", async () => {
    showComparison();
    await chooseMenu("Filter models", "Downloading");
    const filter = screen.getByRole("button", { name: "Filter models" });
    expect(filter.textContent).toContain("Downloading");
    expect(filter.classList.contains("shrink-0")).toBe(true);
    expect(filter.classList.contains("whitespace-nowrap")).toBe(true);
    const toolbar = filter.parentElement!;
    expect(toolbar.classList.contains("flex-wrap")).toBe(true);
    expect(within(toolbar).getByRole("button", { name: "Sort: Least RAM" })).toBeTruthy();
    expect(within(toolbar).getByRole("textbox", { name: "Find a model" })).toBeTruthy();
    expect(compared()).toEqual(["glm.gguf"]);
  });

  it("says plainly when the host does not let this window read the library", () => {
    host.missing = true;
    show();
    expect(screen.getByRole("status").textContent).toContain("The model library: not reachable from this window yet");
  });
});

describe("Models › On the Mac › Find more models and Your models", () => {
  it("searches, lists a repository's files and downloads one with its SHA-256", async () => {
    host.answers.set("/models/search", { ok: true, value: { repos: [{ repo: "org/Some-GGUF", license: "apache-2.0", license_ok: true }, { repo: "org/Other-GGUF", license: "llama3", license_ok: false }] } });
    host.answers.set("/models/files", { ok: true, value: { revision: "a".repeat(40), files: [{ file: "some-Q4_K_M.gguf", size_bytes: 5_000_000_000, sha256: "b".repeat(64) }], projectors: [] } });
    hub();
    fireEvent.change(screen.getByRole("textbox", { name: "Search Hugging Face" }), { target: { value: "some model" } });
    await click("Search");
    expect(host.sent.at(-1)!.slice(0, 2)).toEqual(["GET", "/models/search?q=some%20model"]);
    expect(screen.getByText("To read: it is neither Apache 2.0 nor MIT.")).toBeTruthy();
    await act(async () => fireEvent.click(screen.getAllByRole("button", { name: "File…" })[0]!));
    await click("Download · 5.0 GB");
    expect(posts("/models/download")).toEqual([{ repo: "org/Some-GGUF", revision: "a".repeat(40), file: "some-Q4_K_M.gguf", size_bytes: 5_000_000_000, sha256: "b".repeat(64) }]);
    expect(screen.getByRole("button", { name: "Downloading…" })).toBeTruthy();
  });

  it("adds a file from the Mac, measures it, offers «Use for» only where it fits, and forgets it without deleting", async () => {
    (window as { earendelShell?: unknown }).earendelShell = { pickFiles: vi.fn(async () => ["/Users/x/m.gguf"]) };
    host.answers.set("/models/inspect", { ok: true, value: { architecture: "llama", gb: 9.5, ctx: 131_072, fits: { light: true, medium: true, heavy: false } } });
    const { rerender } = showMac();
    await click("Add model file…");
    expect(pref("EarendelAddedModels")).toEqual(["/Users/x/m.gguf"]);
    host.reads.set("/models/found", { found: [] });
    await act(async () => rerender(<ModelLibrary />));
    expect(posts("/models/inspect")).toEqual([{ gguf: "/Users/x/m.gguf" }]);
    expect(screen.getByText("8.8 GB loaded")).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /^Use for (Light|Medium|Heavy)$/ }).map((b) => b.textContent)).toEqual(["Use for Light", "Use for Medium"]);
    await click("Use for Medium");
    expect(posts("/models/use")).toEqual([{ role: "medium", gguf: "/Users/x/m.gguf" }]);
    await click("Remove from the list");
    expect(screen.getByText(/the file stays on the Mac, where you put it/)).toBeTruthy();
    await confirm("Remove from the list");
    expect([pref("EarendelAddedModels"), posts("/models/remove")]).toEqual([[], []]);
  });

  it("measures the engine's downloads one at a time", async () => {
    host.held = [];
    host.reads.set("/models/found", { found: [{ path: "/m/a.gguf", file: "a.gguf" }, { path: "/m/b.gguf", file: "b.gguf" }] });
    host.answers.set("/models/inspect", { ok: true, value: { architecture: "qwen3", gb: 6, ctx: 32768, fits: { light: true, medium: false, heavy: false } } });
    showMac();
    expect(posts("/models/inspect")).toEqual([{ gguf: "/m/a.gguf" }]);
    expect(screen.getAllByText("Reading it…")).toHaveLength(2);
    await act(async () => host.held!.shift()!());
    expect(posts("/models/inspect")).toEqual([{ gguf: "/m/a.gguf" }, { gguf: "/m/b.gguf" }]);
    expect(screen.getAllByText("Reading it…")).toHaveLength(1);
  });
});

// 2026-12-09 (founder: «se non abbiamo l'opzione per usare un SSD esterno, creiamola»): a second models
// folder on an external disk, chosen here; each model says where it is.
describe("Models › On the Mac › the external models folder", () => {
  const M2 = "/Volumes/M2 990 PRO/Earendel-models";
  const withExternal = (external: unknown, offers = catalog().offers) => host.reads.set("/models/catalog", { offers, external });

  it("is chosen with the Mac's folder panel and saved by the engine", async () => {
    const pickFiles = vi.fn(() => Promise.resolve([M2]));
    window.earendelShell = { pickFiles } as unknown as typeof window.earendelShell;
    withExternal({ path: null, connected: false });
    showMac();
    const folder = screen.getByText("External models folder").closest("[data-setting]") as HTMLElement;
    expect(within(folder).getByText("Not chosen: models stay on this Mac’s disk")).toBeTruthy();
    await click("Choose…", folder);
    expect(pickFiles).toHaveBeenCalledWith(expect.objectContaining({ directory: true }));
    expect(posts("/models/external")).toEqual([{ path: M2 }]);
  });

  it("shows the folder, says when its disk is not connected, and Remove forgets it", async () => {
    withExternal({ path: M2, connected: false });
    showMac();
    const folder = screen.getByText("External models folder").closest("[data-setting]") as HTMLElement;
    expect(within(folder).getByText(M2)).toBeTruthy();
    expect(within(folder).getByText("Disk not connected")).toBeTruthy();
    await click("Remove", folder);
    expect(posts("/models/external")).toEqual([{ path: null }]);
  });

  it("says where each model is and offers the external disk for a download", async () => {
    withExternal({ path: M2, connected: true }, [
      offer({ role: "medium", name: "Inkling 2 Mini", file: "ink.gguf", size_bytes: 27_820_099_264, installed: true, path: `${M2}/offers/x/ink.gguf`, location: "external" }),
      offer({ role: "medium", name: "Qwen3.6 27B", file: "q27.gguf", size_bytes: 19_000_000_000, installed: true, path: "/m/q27.gguf", location: "internal" }),
      offer({ role: "heavy", name: "Qwen3-Coder 30B-A3B", file: "coder.gguf", size_bytes: 18_000_000_000 }),
    ]);
    showComparison();
    expect(within(row("Inkling 2 Mini")).getByText("On external disk")).toBeTruthy();
    expect(within(row("Qwen3.6 27B")).getByText("On disk")).toBeTruthy();
    // The engine never deletes a file on the person's external disk, so no Remove is offered there.
    expect(within(row("Inkling 2 Mini")).queryByRole("button", { name: "Remove from the Mac" })).toBeNull();
    expect(within(row("Qwen3.6 27B")).getByRole("button", { name: "Remove from the Mac" })).toBeTruthy();
    await click("Download to external disk", row("Qwen3-Coder 30B-A3B"));
    await confirm("Download");
    expect(posts("/models/download")).toEqual([{ file: "coder.gguf", external: true }]);
  });

  // rc.15 (founder 2026-12-09): with `models_dir` on the SSD every model was there, and the page said
  // «Not chosen: models stay on this Mac's disk» and «On disk».
  it("says when the whole models folder is on an external disk", () => {
    host.reads.set("/models/catalog", {
      offers: [offer({ role: "heavy", name: "Qwen4 35B-A3B", file: "q4.gguf", size_bytes: 48_000_000_000, installed: true, path: `${M2}/offers/x/q4.gguf`, location: "internal", disk: "external" })],
      external: { path: null, connected: false },
      models_folder: { path: M2, external_disk: true },
    });
    showMac();
    const folder = screen.getByText("External models folder").closest("[data-setting]") as HTMLElement;
    expect(within(folder).getByText(`Not chosen. Every model is already on an external disk, in ${M2}`)).toBeTruthy();
    press("Back");
    openComparison();
    expect(within(row("Qwen4 35B-A3B")).getByText("On external disk")).toBeTruthy();
    // Its own folder: the engine can remove it, and the button says from where.
    expect(within(row("Qwen4 35B-A3B")).getByRole("button", { name: "Remove from the external disk" })).toBeTruthy();
  });

  // bug060 A1 (founder 2026-12-09): Qwen4 35B-A3B, Heavy's model, has no offer, so its row was «Not downloaded»
  // whenever it was not in memory, its files on the SSD. The engine says it of each choice.
  it("a catalog model without an offer reads «On external disk» when its files are there, loaded or not", () => {
    const qwen4 = { title: "Qwen4 35B-A3B", role: "heavy", quant: "Q8_0", window: 262_144, gb: 41.4, disk_bytes: 51_010_772_032, file: "Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf", fits: true, default: true };
    const ink = { title: "Inkling 2 Mini", role: "medium", quant: "Q8_0", window: 262_144, gb: 38.8, disk_bytes: 27_820_099_264, file: "Inkling-2-Mini-Q8_0.gguf", fits: true };
    host.reads.set("/models/catalog", {
      offers: [],
      choices: [
        { ...qwen4, on_disk: true, path: `${M2}/offers/ggml-org--Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf`, location: "internal", disk: "external" },
        { ...ink, on_disk: false },
      ],
      models_folder: { path: M2, external_disk: true },
    });
    showComparison();
    expect(within(row("Qwen4 35B-A3B")).getByText("On external disk")).toBeTruthy();
    expect(within(row("Inkling 2 Mini")).getByText("Not downloaded")).toBeTruthy();
    // Arc's own model: nothing to remove or download from its row.
    expect(within(row("Qwen4 35B-A3B")).queryByRole("button", { name: /Remove/ })).toBeNull();
  });

  it("a model kept on an unplugged disk is not available, not «Not downloaded», and offers no download", () => {
    withExternal({ path: M2, connected: false }, [offer({ role: "medium", name: "Inkling 2 Mini", file: "ink.gguf", size_bytes: 27_820_099_264, disconnected: true })]);
    host.reads.set("/status", { downloads: { models: [{ name: "qwen3.8:27b", label: "Arc Medium", role: "medium", state: "disconnected", usable: false, title: "Inkling 2 Mini" }] } });
    showComparison();
    expect(within(row("Inkling 2 Mini")).getByText("Disk not connected")).toBeTruthy();
    expect(within(row("Inkling 2 Mini")).queryByRole("button", { name: "Download" })).toBeNull();
    press("Back");
    expect(screen.getByRole("heading", { name: "Model library" })).toBeTruthy();
    press("Back");
    expect(screen.getByRole("button", { name: /Arc Medium, Inkling 2 Mini/ }).textContent).toContain("not available: disk not connected");
    expect(screen.queryByRole("button", { name: "Download and set up" })).toBeNull();
  });
});

it("refreshes Hugging Face only on request, keeps the offline ranking and never changes the model", async () => {
  const path = "/models/search?ranking=downloads";
  host.answers.set("/models/search", { ok: true, value: { repos: [{ repo: "org/small", downloads: 123, parameters: 4e9 }] } });
  const first = hub();
  expect(host.sent).toEqual([]);
  await click("Refresh ranking");
  const rankedFirst = () => {
    const row = within(screen.getByRole("article", { name: "org/small" }));
    expect(row.getByText("1")).toBeTruthy();
    expect(row.getByText("org")).toBeTruthy();
    expect(row.getByText("small")).toBeTruthy();
  };
  rankedFirst();
  expect(screen.getByText("123 downloads")).toBeTruthy();
  expect(screen.getByText(/^Updated /)).toBeTruthy();
  first.unmount();
  hub();
  rankedFirst();
  host.answers.set("/models/search", { ok: false });
  await click("Refresh ranking");
  expect(screen.getByText(/Could not update the ranking/)).toBeTruthy();
  rankedFirst();
  expect(host.sent).toEqual([["GET", path, undefined], ["GET", path, undefined]]);
});

it("separates exploration from the Mac and only lists files after a click", async () => {
  const local = show();
  expect(screen.queryByText("Refresh ranking")).toBeNull();
  local.unmount();
  host.answers.set("/models/search", { ok: true, value: { repos: [
    { repo: "org/Bolt-4B-GGUF", downloads: 123, parameters: 4e9, kind: "text-generation", architecture: "gemma4" },
    { repo: "other/Test-5B", downloads: 100, parameters: 5e9 },
  ] } });
  const sha256 = "a".repeat(64);
  const revision = "f".repeat(40);
  host.answers.set("/models/files", { ok: true, value: { revision, files: [
    { file: "a-Q8.gguf", size_bytes: 3e9, sha256 },
    { file: "mtp-draft.gguf", size_bytes: 4e9, sha256 },
    { file: "a-00001-of-00003.gguf", size_bytes: 4e9, sha256 },
  ] } });
  hub();
  await click("Refresh ranking");
  expect(host.sent).toHaveLength(1);
  expect(screen.getByText("gemma4")).toBeTruthy();
  await click("View files · org/Bolt-4B-GGUF");
  expect(host.sent.at(-1)?.[1]).toBe("/models/files?repo=org%2FBolt-4B-GGUF");
  expect(screen.queryByText("mtp-draft.gguf")).toBeNull();
  expect(screen.queryByText("a-00001-of-00003.gguf")).toBeNull();
  expect(posts("/models/download")).toEqual([]);
  await click("Download · 3.0 GB");
  expect(posts("/models/download")).toEqual([{ repo: "org/Bolt-4B-GGUF", revision, file: "a-Q8.gguf", size_bytes: 3e9, sha256 }]);
  expect(posts("/models/use")).toEqual([]);
});

it("only offers measured local files from the exact ranked repository and leaves role choice to the person", async () => {
  host.reads.set("/models/found", { found: [
    { repo: "other/M", path: "/off/other/m.gguf", file: "m.gguf" },
    { repo: "org/M", path: "/off/org/m.gguf", file: "m.gguf", mmproj_path: "/off/org/mmproj.gguf" },
  ] });
  host.answers.set("/models/inspect", { ok: true, value: { architecture: "m", gb: 4, ctx: 32768, fits: { light: true } } });
  host.answers.set("/models/search", { ok: true, value: { repos: [{ repo: "org/M", downloads: 888, parameters: 4e9 }] } });
  hub();
  await click("Refresh ranking");
  expect(posts("/models/use")).toEqual([]);
  const entry = screen.getByRole("article", { name: "org/M" });
  expect(within(entry).queryByText("Use for Heavy")).toBeNull();
  await click("Use for Light", entry);
  expect(posts("/models/use")).toEqual([{ gguf: "/off/org/m.gguf", role: "light", mmproj: "/off/org/mmproj.gguf" }]);
});

it("puts the publisher, the reason for the lead and an experiment next to a known model, without guessing from a name alone", async () => {
  const name = "Nemotron-3.5-Bolt-E4B-Artemis-GGUF";
  host.answers.set("/models/search", { ok: true, value: { repos: [
    { repo: "turintech/" + name, downloads: 123, parameters: 7518069290 },
    { repo: "other/" + name, downloads: 100, parameters: 7518069290 },
    { repo: "turn/medium", downloads: 500, parameters: 9e9 },
  ] } });
  hub();
  await click("Refresh ranking");
  const lead = within(screen.getByRole("article", { name: "turintech/" + name }));
  expect(lead.getByText("Nemotron 3.5 Bolt E4B")).toBeTruthy();
  expect(lead.getByText("turintech")).toBeTruthy();
  expect(lead.getByText("123 downloads")).toBeTruthy();
  expect(lead.getByText(/NVIDIA/)).toBeTruthy();
  expect(within(screen.getByRole("article", { name: "other/" + name })).queryByText(/NVIDIA/)).toBeNull();
  expect(host.sent).toHaveLength(1);
  await click("View files · turintech/" + name);
  expect(lead.getByText(/23 more downloads/).hidden).toBe(false);
  expect(posts("/models/download")).toEqual([]);
});

it("shows the selected projector in the total and includes only that projector in the download", async () => {
  const revision = "f".repeat(40);
  const model = { file: "alpha.gguf", size_bytes: 3e9, sha256: "a".repeat(64) };
  const projector = { file: "mmproj-Q8.gguf", size_bytes: 5e8, sha256: "b".repeat(64) };
  host.answers.set("/models/search", { ok: true, value: { repos: [{ repo: "org/test", downloads: 8, parameters: 5e9 }] } });
  host.answers.set("/models/files", { ok: true, value: { revision, files: [model], projectors: [projector, { ...projector, file: "mmproj-F16.gguf", size_bytes: 1e9 }] } });
  hub();
  await click("Refresh ranking");
  await click("View files · org/test");
  expect(screen.getByText("Download · 3.0 GB")).toBeTruthy();
  await click("Advanced options");
  // jsdom provides the select semantics but has no layout or scrollIntoView.
  const scroll = Element.prototype.scrollIntoView;
  Element.prototype.scrollIntoView = () => undefined;
  try {
    await act(async () => fireEvent.click(screen.getByRole("combobox", { name: "Image projector" })));
    const option = screen.getByRole("option", { name: /mmproj-Q8.gguf/ });
    await act(async () => fireEvent.keyDown(option, { key: "Enter" }));
  } finally {
    Element.prototype.scrollIntoView = scroll;
  }
  await click("Download · 3.5 GB");
  expect(posts("/models/download")).toEqual([{ repo: "org/test", revision, ...model, mmproj: projector }]);
});

it("shows transfers from the host without rerunning the inspection when progress changes", async () => {
  const key = "org/M/m.gguf";
  const found = [{ repo: "org/S", file: "s.gguf", path: "/off/org/S/s.gguf" }];
  saveRanking({ updated: Date.now(), repos: [{ repo: "org/S", parameters: 4e9, downloads: 123 }] });
  host.answers.set("/models/inspect", { ok: true, value: { architecture: "m", gb: 4, ctx: 32768, fits: { light: true } } });
  host.reads.set("/models/found", { found, transfers: [{ key, state: "downloading", done: 50, total: 100 }] });
  const result = hub();
  expect(screen.getByText(/50%/)).toBeTruthy();
  expect(screen.getByText(/On the Mac · s.gguf/)).toBeTruthy();
  host.reads.set("/models/found", { found, transfers: [{ key, state: "failed", error: "Disk full" }] });
  await act(async () => result.rerender(<Models sub={4} title="Hugging Face" />));
  expect(screen.getByText(/Disk full/)).toBeTruthy();
  expect(posts("/models/inspect")).toHaveLength(1);
});

it("inspects only visible repositories and reuses the result on return to a band", async () => {
  const found = ["small", "large", "absent"].map((name) => ({ repo: "org/" + name, path: "/off/" + name + ".gguf" }));
  host.reads.set("/models/found", { found, transfers: [] });
  host.answers.set("/models/search", { ok: true, value: { repos: [
    { repo: "org/small", parameters: 4e9, downloads: 123 },
    { repo: "org/large", parameters: 32e9, downloads: 89 },
  ] } });
  host.answers.set("/models/inspect", { ok: true, value: { architecture: "m", gb: 4, ctx: 32768, fits: { light: true } } });
  await act(async () => { hub(); });
  expect(posts("/models/inspect")).toEqual([]);
  await click("Refresh ranking");
  expect(posts("/models/inspect")).toEqual([{ gguf: "/off/small.gguf" }]);
  await selectBand(/Heavy/);
  await selectBand(/Light/);
  expect(posts("/models/inspect")).toEqual([{ gguf: "/off/small.gguf" }, { gguf: "/off/large.gguf" }]);
  expect(posts("/models/use")).toEqual([]);
});

it("recognizes an installed catalog copy from the ranked publisher without probing unrelated catalog models", async () => {
  const local = { ...catalog().offers.at(-1), repo: "org/test", mmproj_path: "/m/projector.gguf" };
  host.reads.set("/models/catalog", { offers: [local, { ...catalog().offers[3], repo: "other/test" }] });
  host.answers.set("/models/search", { ok: true, value: { repos: [{ repo: "org/test", downloads: 123, parameters: 4e9 }] } });
  host.answers.set("/models/inspect", { ok: true, value: { architecture: "m", gb: 4, ctx: 32768, fits: { light: true } } });
  hub();
  expect(host.sent).toEqual([]);
  await click("Refresh ranking");
  const entry = screen.getByRole("article", { name: "org/test" });
  expect(within(entry).getByText(/g8.gguf/)).toBeTruthy();
  expect(posts("/models/inspect")).toEqual([{ gguf: "/m/g8.gguf", mmproj: "/m/projector.gguf" }]);
  expect(posts("/models/use")).toEqual([]);
  host.answers.set("/models/use", { ok: false, reason: "this file is busy" });
  host.held = [];
  await click("Use for Light", entry);
  expect(within(entry).getByText("Switching Arc Light…")).toBeTruthy();
  expect(within(entry).getByRole("button", { name: "Use for Light" }).hasAttribute("disabled")).toBe(true);
  await act(async () => host.held!.shift()!());
  expect(within(entry).getByText(/this file is busy/)).toBeTruthy();
  expect(within(entry).getByRole("button", { name: "Use for Light" }).hasAttribute("disabled")).toBe(false);
});

it("shows the installed catalog copy of a search result even when the ranking has never been fetched", async () => {
  const repo = "org/test";
  host.reads.set("/models/catalog", { offers: [{ ...catalog().offers.at(-1), repo }, { ...catalog().offers[3], repo: "other/test" }] });
  host.answers.set("/models/search", { ok: true, value: { repos: [{ repo }] } });
  host.answers.set("/models/inspect", { ok: true, value: { architecture: "m", gb: 4, ctx: 32768, fits: { light: true } } });
  hub();
  expect(host.sent).toEqual([]);
  fireEvent.change(screen.getByRole("textbox", { name: "Search Hugging Face" }), { target: { value: "test" } });
  await click("Search");
  expect(posts("/models/inspect")).toEqual([{ gguf: "/m/g8.gguf" }]);
  expect(screen.getByText(/g8.gguf/)).toBeTruthy();
  expect(posts("/models/use")).toEqual([]);
});

it("keeps a single inspection in flight across On the Mac and Hugging Face", async () => {
  const found = ["one", "two"].map((name) => ({ repo: "org/" + name, path: "/off/" + name + ".gguf" }));
  host.reads.set("/models/found", { found, transfers: [] });
  host.held = [];
  saveRanking({ updated: Date.now(), repos: [{ repo: "org/two", parameters: 4e9, downloads: 123 }] });
  host.answers.set("/models/inspect", { ok: true, value: { architecture: "m", gb: 4, ctx: 32768, fits: { light: true } } });
  const mac = <Models sub={0} title="On the Mac" />;
  const discover = <Models sub={4} title="Hugging Face" />;
  const view = render(mac, { wrapper: Tooltip.Provider });
  view.rerender(discover);
  expect(screen.getByRole("article", { name: "org/two" })).toBeTruthy();
  expect(posts("/models/inspect")).toEqual([{ gguf: "/off/one.gguf" }]);
  await act(async () => host.held!.shift()!());
  view.rerender(mac);
  view.rerender(discover);
  await act(async () => host.held!.shift()!());
  expect(screen.getByText("Use for Light")).toBeTruthy();
  view.rerender(mac);
  expect(posts("/models/inspect")).toEqual([{ gguf: "/off/one.gguf" }, { gguf: "/off/two.gguf" }]);
  expect(posts("/models/use")).toEqual([]);
});

it("waits for the running inspection before measuring another band, skipping files that left the page", async () => {
  const found = ["one", "two", "three"].map((name) => ({ repo: "org/" + name, path: "/off/" + name + ".gguf" }));
  host.reads.set("/models/found", { found, transfers: [] });
  host.held = [];
  saveRanking({ updated: Date.now(), repos: found.map(({ repo }, i) => ({ repo, parameters: i === 2 ? 32e9 : 4e9, downloads: 123 - i })) });
  host.answers.set("/models/inspect", { ok: true, value: { architecture: "m", gb: 4, ctx: 32768, fits: { heavy: true } } });
  hub();
  await selectBand(/Heavy/);
  expect(posts("/models/inspect")).toEqual([{ gguf: "/off/one.gguf" }]);
  await act(async () => host.held!.shift()!());
  expect(posts("/models/inspect")).toEqual([{ gguf: "/off/one.gguf" }, { gguf: "/off/three.gguf" }]);
  await act(async () => host.held!.shift()!());
  expect(screen.getByText("Use for Heavy")).toBeTruthy();
});

it("keeps the publisher and exact downloads beside a local mark, and opens files from the name", async () => {
  const repo = "turintech/gemma-4-E2B-it-Artemis-GGUF";
  saveRanking({ updated: Date.now(), repos: [{ repo, parameters: 2e9, downloads: 12345 }] });
  hub();
  const row = screen.getByRole("article", { name: repo });
  const button = within(row).getByRole("button", { name: "View files · " + repo });
  expect(button.querySelector("img")?.getAttribute("src")).toBe(google);
  expect(within(button).getByText("12,345 downloads")).toBeTruthy();
  expect(within(button).getByText("turintech")).toBeTruthy();
  expect(within(row).getByText(/A smaller Gemma/)).toBeTruthy();
  expect(host.sent).toEqual([]);
  await act(async () => fireEvent.click(within(button).getByText("Gemma 4 E2B")));
  expect(button.getAttribute("aria-expanded")).toBe("true");
  expect(document.getElementById(button.getAttribute("aria-controls")!)?.textContent).toContain("View repository");
  expect(host.sent).toEqual([["GET", "/models/files?repo=" + encodeURIComponent(repo), undefined]]);
});

it("searches all repositories separately and restores the selected ranking band without refreshing it", async () => {
  const repo = "unsloth/Inkling-2-Mini-GGUF";
  saveRanking({ updated: Date.now(), repos: [{ repo, parameters: 28e9, downloads: 777 }] });
  const result = "unsloth/Qwen3.5-4B-GGUF";
  host.answers.set("/models/search", { ok: true, value: { repos: [{ repo: result }] } });
  hub();
  await selectBand(/Medium/);
  const input = screen.getByRole("textbox", { name: "Search Hugging Face" });
  expect(input.compareDocumentPosition(screen.getByRole("article", { name: repo })) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  fireEvent.change(input, { target: { value: "Qwen" } });
  await click("Search");
  expect(screen.queryByRole("article", { name: repo })).toBeNull();
  const row = screen.getByRole("article", { name: result });
  expect(row.querySelector("img")?.getAttribute("src")).toBe(qwen);
  expect(within(row).getByText(result)).toBeTruthy();
  await click("Back to ranking");
  expect(screen.getByRole("tab", { name: /Medium/ }).getAttribute("aria-selected")).toBe("true");
  expect(screen.getByRole("article", { name: repo })).toBeTruthy();
  expect(host.sent).toEqual([["GET", "/models/search?q=Qwen", undefined]]);
});
