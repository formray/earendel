import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Models } from "./pages/Models";
import { ModelLibrary } from "./ModelLibrary";
import { saveRanking } from "./popularity";
import { pref, usePrefs } from "./prefs";

// Models › On the Mac › the library and Find more models, against the engine answers of today's
// SettingsCheck.swift. Every host route is faked here: nothing is downloaded, searched or measured.

const host = vi.hoisted(() => ({
  reads: new Map<string, unknown>(),
  parsed: new Map<unknown, unknown>(),
  missing: false,
  sent: [] as [string, string, unknown][],
  answers: new Map<string, { ok: boolean; value?: unknown; reason?: string; status?: number }>(),
  /** Measures held until the test lets each one answer. */
  held: null as (() => void)[] | null,
}));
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
    if (path === "/models/inspect" && host.held) await new Promise<void>((go) => host.held!.push(go));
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
const row = (name: string) => screen.getByTitle(name).closest("tr")!;
const confirm = (name: string) => act(async () => fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name })));

afterEach(cleanup);
beforeEach(() => {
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
  it("shows the levels, This Mac and every model by level, with its state", () => {
    show();
    expect(screen.getByRole("button", { name: "Arc Light, Granite 4.2 8B, Quick routing" }).getAttribute("aria-pressed")).toBe("false");
    expect(screen.getByText("64.0 GB of memory")).toBeTruthy();
    expect(screen.getByText("llama.cpp b11960")).toBeTruthy();
    expect(screen.getByText("5 models · 2 on disk · 1 in memory")).toBeTruthy();
    expect(within(row("Granite 4.2 8B")).getByLabelText("Assigned to Light")).toBeTruthy();
    expect(within(row("Big One")).getByRole("button", { name: "Compatibility: Big One" })).toBeTruthy();
    expect(within(row("GLM-4.7-Flash")).getByRole("progressbar", { name: "Downloading… 50%" })).toBeTruthy();
    expect(within(row("Qwen3.6 27B")).getByText("On disk")).toBeTruthy();
    expect(screen.getAllByRole("region").map((r) => r.getAttribute("aria-label"))).toEqual(["Light", "Medium", "Heavy"]);
  });

  it("filters by level, by state and by words, and says when nothing matches", async () => {
    show();
    await click("Arc Heavy, Unassigned, Demanding tasks");
    expect(screen.getByText("Library · Heavy")).toBeTruthy();
    expect(screen.getAllByRole("region").map((r) => r.getAttribute("aria-label"))).toEqual(["Heavy"]);
    await click("Show all roles");
    await click(/GLM-4.7-Flash · Downloading… 50%/);
    expect(screen.getByRole("tab", { name: "Downloading" }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getAllByRole("row").length).toBe(2);
    fireEvent.change(screen.getByRole("textbox", { name: "Find a model" }), { target: { value: "nothing" } });
    expect(screen.getByText("No matching models")).toBeTruthy();
  });

  it("gives a model on the Mac to its level at once, with its projector, and says so", async () => {
    host.answers.set("/models/use", { ok: true, value: { applied: true } });
    show();
    await click("Use as Medium", row("Qwen3.6 27B"));
    expect(posts("/models/use")).toEqual([{ role: "medium", gguf: "/m/q27.gguf", mmproj: "/m/p.gguf" }]);
    expect(screen.getByText("Arc Medium uses Qwen3.6 27B from now on.")).toBeTruthy();
  });

  it("reads again when «Use as» got no answer, and names a refusal", async () => {
    host.answers.set("/models/use", { ok: false, status: 0 });
    show();
    await click("Use as Medium", row("Qwen3.6 27B"));
    expect(screen.getByText("The engine did not answer in time: reading the models in use again.")).toBeTruthy();
  });

  it("asks before downloading, and once verified gives the model to its level", async () => {
    const { rerender } = show();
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
    const { rerender } = show();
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
    show();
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

  // rc.20 gate (2026-12-11, 800 px window): the filter tabs' box could shrink below its labels, so «Sort» and «Find a
  // model» were drawn over «Downloading» and «Incompatible». The tabs keep their width and the row wraps instead.
  it("keeps the filter tabs whole in a narrow window, moving Sort and Find to the next line", () => {
    show();
    const tabs = screen.getByRole("tablist", { name: "Library filter" });
    const box = tabs.closest("div.flex-1")!;
    expect(box.className, "the tabs' box never shrinks below its labels").not.toContain("min-w-0");
    expect(box.className, "each label stays on one line").toContain("whitespace-nowrap");
    expect(box.parentElement!.className, "Sort and Find wrap below rather than overlap").toContain("flex-wrap");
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
    const { rerender } = show();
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
    show();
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
    show();
    const folder = screen.getByText("External models folder").closest("[data-setting]") as HTMLElement;
    expect(within(folder).getByText("Not chosen: models stay on this Mac’s disk")).toBeTruthy();
    await click("Choose…", folder);
    expect(pickFiles).toHaveBeenCalledWith(expect.objectContaining({ directory: true }));
    expect(posts("/models/external")).toEqual([{ path: M2 }]);
  });

  it("shows the folder, says when its disk is not connected, and Remove forgets it", async () => {
    withExternal({ path: M2, connected: false });
    show();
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
    show();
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
    show();
    const folder = screen.getByText("External models folder").closest("[data-setting]") as HTMLElement;
    expect(within(folder).getByText(`Not chosen. Every model is already on an external disk, in ${M2}`)).toBeTruthy();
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
    show();
    expect(within(row("Qwen4 35B-A3B")).getByText("On external disk")).toBeTruthy();
    expect(within(row("Inkling 2 Mini")).getByText("Not downloaded")).toBeTruthy();
    // Arc's own model: nothing to remove or download from its row.
    expect(within(row("Qwen4 35B-A3B")).queryByRole("button", { name: /Remove/ })).toBeNull();
  });

  it("a model kept on an unplugged disk is not available, not «Not downloaded», and offers no download", () => {
    withExternal({ path: M2, connected: false }, [offer({ role: "medium", name: "Inkling 2 Mini", file: "ink.gguf", size_bytes: 27_820_099_264, disconnected: true })]);
    host.reads.set("/status", { downloads: { models: [{ name: "qwen3.8:27b", label: "Arc Medium", role: "medium", state: "disconnected", usable: false, title: "Inkling 2 Mini" }] } });
    show();
    expect(within(row("Inkling 2 Mini")).getByText("Disk not connected")).toBeTruthy();
    expect(within(row("Inkling 2 Mini")).queryByRole("button", { name: "Download" })).toBeNull();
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
  expect(screen.getByText("1. org/small")).toBeTruthy();
  expect(screen.getByText("123 downloads")).toBeTruthy();
  expect(screen.getByText(/^Updated /)).toBeTruthy();
  first.unmount();
  hub();
  expect(screen.getByText("1. org/small")).toBeTruthy();
  host.answers.set("/models/search", { ok: false });
  await click("Refresh ranking");
  expect(screen.getByText(/Could not update the ranking/)).toBeTruthy();
  expect(screen.getByText("1. org/small")).toBeTruthy();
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
  expect(lead.getByText(/23 more downloads/)).toBeTruthy();
  expect(lead.getByText(/NVIDIA/)).toBeTruthy();
  expect(within(screen.getByRole("article", { name: "other/" + name })).queryByText(/NVIDIA/)).toBeNull();
  expect(host.sent).toHaveLength(1);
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
  await click("Use for Light", entry);
  expect(within(entry).getByText(/this file is busy/)).toBeTruthy();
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
