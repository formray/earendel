import { msg, translate, type Lang } from "@/i18n/i18n";
import { catalogText } from "./catalogText";
import type { Level } from "./downloads";
import { arr, bool, num, obj, str } from "./host";
import type { Machine } from "./machine";
import { downloadPercent, memory, size } from "./units";

// The model library of Models › On the Mac (LocalModelLibrary.swift, SettingsSections.swift `ModelChoice`,
// `ModelOffer`): the engine's `GET /earendel/models/catalog` gives `choices` (the models as this Mac would
// run them) and `offers` (what can be downloaded, with its state); actions are `POST /earendel/models/download`
// `{file}` (+ `/cancel`), `/models/remove {gguf}` and `/models/use {role, gguf…}` or `{role, reset}`.

export const CATALOG_PATH = "/models/catalog";
export type Role = "light" | "medium" | "heavy";
export const ROLES: Role[] = ["light", "medium", "heavy"];
const isRole = (v: unknown): v is Role => v === "light" || v === "medium" || v === "heavy";

/** «Light», «Medium», «Heavy». */
export const levelName = (role: string) => ({ light: "Light", medium: "Medium", heavy: "Heavy" })[role] ?? role;

export type Choice = {
  title: string;
  vision?: boolean;
  role: string;
  quant: string;
  rank?: number;
  window: number;
  gb: number;
  diskBytes?: number;
  file?: string;
  fits: boolean;
  lightBeside: boolean;
  isDefault: boolean;
  /** The window it would work at if chosen now (what macOS has free, what is loaded); `window` is the most it
   * gets on this Mac. Absent when it would not load now at any measured window. */
  windowNow?: number;
  /** The engine could read the memory now: `windowNow` says something. */
  nowKnown?: boolean;
  /** All its files are on disk (the engine looked: a level's model may have no offer, like Qwen4 35B-A3B). */
  onDisk: boolean;
  /** «external» or «mac», like an offer's `disk`, when on disk. */
  disk?: string;
  location?: string;
  /** Kept on a models folder whose disk is not connected now. */
  disconnected: boolean;
};
export type Transfer = { state: string; done: number; total: number; error?: string };
export type Offer = {
  recommended?: boolean;
  borrowed?: boolean;
  repo?: string;
  role: Role;
  name: string;
  about: string;
  file: string;
  sha256?: string;
  size: number;
  /** A publisher reference must go through the opt-in Hugging Face flow. */
  publisherState?: "checking" | "ready" | "pending" | "error";
  publisher?: { repo: string; revision: string; sha256: string };
  sample?: { passed: number; total: number; medianMs: number };
  needGB?: number;
  context?: number;
  quant?: string;
  license: string;
  params: string;
  fits?: boolean;
  /** The engine's badges, raw Italian («Consigliato»…): compared raw, shown through catalogText. */
  badges: string[];
  installed: boolean;
  path?: string;
  mmprojPath?: string;
  vision?: boolean;
  mtp: boolean;
  inUse: boolean;
  /** The level whose own model this is, in Arc's file: nothing to download. */
  arcLevel?: Role;
  download?: Transfer;
  /** «internal» or «external»: the folder its file is in (the external models folder or not). */
  location?: string;
  /** «external» or «mac»: the disk its file is on, also for a models folder chosen on an external disk. */
  disk?: string;
  /** Kept on the external models folder, whose disk is not connected now. */
  disconnected: boolean;
};

/** Settings › Models › External models folder: the folder chosen and whether its disk is plugged in. */
export type External = { path?: string; connected: boolean; modelsFolder?: { path: string; externalDisk: boolean } };

export function parseCatalog(v: unknown): { choices: Choice[]; offers: Offer[]; previewPrivate?: boolean; external: External | null } | null {
  const o = obj(v);
  if (!Array.isArray(o.offers)) return null;
  const choices = arr(o.choices).flatMap((c): Choice[] => {
    const r = obj(c);
    const [title, role] = [str(r.title), str(r.role)];
    if (!title || !role) return [];
    return [
      {
        title,
        role,
        quant: str(r.quant) ?? "",
        rank: num(r.rank),
        ...(num(obj(r.projector_cost).gb) !== undefined ? { vision: num(obj(r.projector_cost).gb)! > 0 } : {}),
        window: num(r.window) ?? 0,
        gb: num(r.gb) ?? 0,
        diskBytes: num(r.disk_bytes),
        file: str(r.file),
        fits: bool(r.fits) ?? false,
        lightBeside: bool(r.light_beside) ?? false,
        isDefault: bool(r.default) ?? false,
        windowNow: num(r.window_now),
        nowKnown: bool(r.now_known) ?? false,
        onDisk: bool(r.on_disk) ?? false,
        disk: str(r.disk),
        location: str(r.location),
        disconnected: bool(r.disconnected) ?? false,
      },
    ];
  });
  const curated = o.offers;
  const offers = [...curated, ...arr(o.publisher_models)].flatMap((x, index): Offer[] => {
    const r = obj(x);
    const [name, file] = [str(r.name), str(r.file)];
    if (!isRole(r.role) || !name || !file) return [];
    const sample = obj(r.light_sample);
    const passed = num(sample.passed), total = num(sample.total), medianMs = num(sample.median_ms);
    const publisher = index >= curated.length;
    const repo = str(r.repo) ?? "";
    const revision = str(r.revision) ?? "";
    const sha256 = str(r.sha256) ?? "";
    if (publisher && (!/^[\w.-]+\/[\w.-]+$/.test(repo) || !/^[a-f0-9]{40}$/.test(revision) || !/^[a-f0-9]{64}$/.test(sha256) || !str(r.license))) return [];
    const d = r.download === undefined || r.download === null ? undefined : obj(r.download);
    return [
      {
        role: r.role,
        name,
        about: str(r.about) ?? "",
        ...(str(r.repo) ? { repo: str(r.repo) } : {}),
        file,
        sha256: /^[a-f0-9]{64}$/.test(sha256) ? sha256 : undefined,
        size: num(r.size_bytes) ?? 0,
        sample: r.role === "light" && total === 12 && passed !== undefined && Number.isInteger(passed) && passed >= 0 && passed <= total && medianMs && medianMs > 0
          ? { passed, total, medianMs } : undefined,
        needGB: num(r.need_gb),
        context: num(r.context),
        // Older engines send the quantization only in the GGUF filename.
        quant: str(r.quant) || /-(I?Q[0-9][A-Z0-9_]*|MXFP4)(?:-\d{5}-of-\d{5})?\.gguf$/i.exec(file)?.[1]?.toUpperCase(),
        ...(publisher ? { publisher: { repo, revision, sha256 } } : {}),
        license: publisher ? str(r.license)! : (str(r.license) ?? "").toUpperCase().replace("APACHE-2.0", "Apache 2.0"),
        params: str(r.params) ?? "",
        fits: bool(r.fits),
        badges: arr(r.badges).filter((b): b is string => typeof b === "string"),
        ...(r.borrowed === true ? { borrowed: true } : {}),
        installed: bool(r.installed) ?? false,
        path: str(r.path),
        mmprojPath: str(r.mmproj_path),
        vision: bool(r.vision),
        ...(bool(r.recommended) !== undefined ? { recommended: bool(r.recommended) } : {}),
        mtp: bool(r.mtp) ?? false,
        inUse: bool(r.in_use) ?? false,
        arcLevel: isRole(r.arc_level) ? r.arc_level : undefined,
        download: d && { state: str(d.state) ?? "", done: num(d.done) ?? 0, total: num(d.total) ?? 0, error: str(d.error) },
        location: str(r.location),
        disk: str(r.disk),
        disconnected: bool(r.disconnected) ?? false,
      },
    ];
  });
  const x = o.external === undefined || o.external === null ? undefined : obj(o.external);
  // The models folder chosen in model-engine.json (`models_dir`), when one is: the page names where the models are.
  const f = o.models_folder === undefined || o.models_folder === null ? undefined : obj(o.models_folder);
  const modelsFolder = f && str(f.path) ? { path: str(f.path) as string, externalDisk: bool(f.external_disk) ?? false } : undefined;
  return { choices, offers, ...(o.preview_private === true ? { previewPrivate: true } : {}), external: x ? { path: str(x.path), connected: bool(x.connected) ?? false, ...(modelsFolder ? { modelsFolder } : {}) } : null };
}

export const downloading = (o?: Offer) => o?.download?.state === "downloading" || o?.download?.state === "verifying";
/** The level its action gives it: Arc's own model goes back to its level, any other to its own. */
export const target = (o: Offer) => o.arcLevel ?? o.role;
export const recommended = (o?: Offer) => o?.recommended ?? !!o?.badges.includes("Consigliato");

/** The body of «Use as»: the file, its projector and its MTP head. */
export function assignment(o: Offer, role: Role): Record<string, unknown> | undefined {
  if (!o.path) return undefined;
  return { role, gguf: o.path, ...(o.mmprojPath ? { mmproj: o.mmprojPath } : {}), ...(o.mtp ? { mtp: true } : {}) };
}

/** One row of the library: the model as this Mac would run it, what can be done with it, the last word said on it. */
export type LibraryModel = { id: string; name: string; role: string; choice?: Choice; offer?: Offer; note?: { text: string; problem: boolean } };

/** A title can identify several quantizations. Never transfer one file's sample to another. */
export function joinLibrary(choices: Choice[], offers: Offer[], notes: Record<string, { text: string; problem: boolean }>): LibraryModel[] {
  const used = new Set<string>();
  const rows: LibraryModel[] = choices.map((choice) => {
    const matches = choice.file ? offers.filter((o) => o.file === choice.file)
      : offers.filter((o) => o.name === choice.title && o.role === choice.role && (!choice.quant || !o.quant || o.quant === choice.quant));
    const offer = matches.length === 1 ? matches[0] : undefined;
    if (offer) used.add(offer.file);
    const id = offer?.file ?? choice.file ?? choice.title;
    return { id, name: offer?.name ?? choice.title, role: levelName(choice.role), choice, offer, note: offer && notes[offer.file] };
  });
  for (const offer of offers) if (!used.has(offer.file)) rows.push({ id: offer.file, name: offer.name, role: levelName(offer.role), offer, note: notes[offer.file] });
  return rows;
}

export const fits = (m: LibraryModel) => m.choice?.fits ?? m.offer?.fits;
export const compatible = (m: LibraryModel) => fits(m) !== false;

/** Prefer the Mac's specific plan. An offer alone describes its reference window. */
export const ramGB = (m: LibraryModel) => m.choice?.gb || m.offer?.needGB;
export const quantization = (m: LibraryModel) => m.choice?.quant || m.offer?.quant;
export type Metric = "ram" | "disk" | "context" | "quant";
export const METRICS: { id: Metric; title: string }[] = [
  { id: "ram", title: "RAM" },
  { id: "disk", title: msg("Disk") },
  { id: "context", title: msg("Context") },
  { id: "quant", title: "Quant." },
];
export function metric(m: LibraryModel, id: Metric, lang: Lang): string {
  switch (id) {
    case "ram": {
      const gb = ramGB(m);
      return gb && gb > 0 ? (m.choice?.gb ? "" : "≈") + memory(gb, lang) : "—";
    }
    case "disk": {
      const bytes = m.choice?.diskBytes ?? m.offer?.size;
      return bytes && bytes > 0 ? size(bytes, lang) : "—";
    }
    case "context": {
      const ctx = m.choice?.window || m.offer?.context;
      return ctx && ctx > 0 ? k(ctx) : "—";
    }
    case "quant":
      return quantization(m) || "—";
  }
}

const k = (ctx: number) => `${Math.floor(ctx / 1024)}K`;

/** «Adesso» (founder, 2026-12-11: the system says the most a model works at on this Mac, and now): the window it
 * would get if chosen now, «256K» or «does not fit now»; nothing for a model too large for this Mac, or when the
 * memory could not be read. */
export function contextNow(m: LibraryModel, lang: Lang): string | undefined {
  const c = m.choice;
  if (!c || !c.fits || !c.nowKnown) return undefined;
  return c.windowNow ? k(c.windowNow) : translate(lang, "does not fit now");
}

/** What the Context column adds under the most on this Mac when now is less: «now 128K», «does not fit now». */
export function contextNowIfLess(m: LibraryModel, lang: Lang): string | undefined {
  const c = m.choice;
  if (!c || c.windowNow === c.window) return undefined;
  const now = contextNow(m, lang);
  return now && c.windowNow ? `${translate(lang, "now")} ${now}` : now;
}

/** «Needs a larger Mac · 38.8 GB». */
export const reason = (m: LibraryModel, lang: Lang) => `${translate(lang, "Needs a larger Mac")} · ${metric(m, "ram", lang)}`;

/** What can be said beside the model: whether Arc Light fits beside it, else its description. */
export function pairing(m: LibraryModel, lang: Lang): string {
  const c = m.choice;
  if (!c || !c.fits || c.role === "light") return m.offer ? catalogText(m.offer.about, lang) : "";
  return translate(lang, c.lightBeside ? "Arc Light beside it" : "alone, without Arc Light");
}

/** The files on the Mac (downloaded, a level's own model, or a catalog model whose files the engine found) and the ones in memory. */
export const installed = (rows: LibraryModel[]) => new Set(rows.flatMap((m) => ((m.offer && (m.offer.installed || m.offer.arcLevel)) || m.choice?.onDisk ? [m.id] : [])));
/** The row's files are on an external disk: its own external folder, or a models folder chosen on one. */
export const onExternalDisk = (m: LibraryModel) => [m.offer?.location, m.offer?.disk, m.choice?.location, m.choice?.disk].includes("external");
/** Kept on a disk that is not connected now. */
export const unplugged = (m: LibraryModel) => !!(m.offer?.disconnected || m.choice?.disconnected);
function levelModel(rows: LibraryModel[], level: Level) {
  const file = level.path?.split("/").at(-1);
  const matches = rows.filter((m) => file ? file === m.id : level.model === m.name);
  return matches.length === 1 ? matches[0] : undefined;
}
export const loaded = (rows: LibraryModel[], levels: Level[]) => new Set(levels.flatMap((l) => {
  const m = l.state === "loaded" && levelModel(rows, l);
  return m ? [m.id] : [];
}));

/** The level using an offer now: its own level, or the level whose file it is in This Mac's roles. */
export function usedBy(o: Offer, machine?: Machine | null): Role | undefined {
  if (!o.inUse) return undefined;
  if (o.arcLevel) return o.arcLevel;
  const hit = Object.entries(machine?.changed ?? {}).find(([, path]) => path === o.path)?.[0];
  return isRole(hit) ? hit : undefined;
}

/** «Light» → the id of the model each level uses now. */
export function selected(rows: LibraryModel[], levels: Level[], machine?: Machine | null): Record<string, string> {
  const out: Record<string, string> = {};
  for (const m of rows) {
    const by = m.offer && usedBy(m.offer, machine);
    if (by) out[levelName(by)] = m.id;
  }
  for (const l of levels) {
    const m = levelModel(rows, l);
    if (m) out[levelName(l.role)] = m.id;
  }
  return out;
}

/** What the offer's row says: in use, ready, the download's percent, or its error. */
export function offerState(o: Offer, machine: Machine | null | undefined, lang: Lang): string {
  if (o.inUse) return translate(lang, "In use as {level}", { level: levelName(usedBy(o, machine) ?? o.arcLevel ?? o.role) });
  if (o.arcLevel) return translate(lang, "Already on the Mac · Arc {level}", { level: levelName(o.arcLevel) });
  if (o.installed) return translate(lang, "Downloaded and verified");
  const d = o.download;
  if (d?.state === "verifying") return translate(lang, "Verifying and installing the downloaded files…");
  if (d?.state === "downloading") {
    const p = downloadPercent(d.done, d.total);
    return p === undefined ? translate(lang, "Downloading…") : translate(lang, "Downloading… {p}%", { p });
  }
  if (d?.state === "failed") return translate(lang, "Failed: {error}", { error: d.error ?? "" });
  if (d?.state === "cancelled") return translate(lang, "Cancelled");
  return o.fits === false ? translate(lang, "Too large") : o.fits === true ? translate(lang, "Fits") : "";
}

/** The one action's title, naming its effect; none while in use (the state says it). */
export function actionTitle(o: Offer, lang: Lang): string | undefined {
  if (o.inUse) return undefined;
  if (downloading(o) && o.download) {
    const p = downloadPercent(o.download.done, o.download.total);
    return p === undefined ? translate(lang, "Cancel") : translate(lang, "Cancel · {p} %", { p });
  }
  const level = levelName(target(o));
  return translate(lang, o.installed || o.arcLevel ? "Use as {level}" : "Download and use as {level}", { level });
}

export type Badge = { text: string; tone: "ok" | "warn" | "plain" };
/** The badges under the row: green when it fits, orange when it does not, the facts quiet, the licence last. */
export function badges(o: Offer, lang: Lang): Badge[] {
  const out = o.badges
    .filter((b) => b !== "Consigliato")
    .map((b): Badge => ({ text: catalogText(b, lang), tone: b === "Ci sta sul tuo Mac" ? "ok" : b === "Troppo grande per questo Mac" ? "warn" : "plain" }));
  return o.license ? [...out, { text: o.license, tone: "plain" }] : out;
}

export type Order = "recommended" | "name" | "size" | "ram";
export const ORDERS: { id: Order; label: string }[] = [
  { id: "recommended", label: msg("Recommended for this Mac") },
  { id: "name", label: msg("Name A–Z") },
  { id: "size", label: msg("Download size") },
  { id: "ram", label: msg("Lowest memory first") },
];
// Historical per-file detail only. This mixed quants with a plan at each file’s
// own context. Never use it to rank the library or the controlled Light trials.
export function historicalLightScore(m: LibraryModel): number | undefined {
  const sample = m.offer?.sample;
  const gb = ramGB(m);
  if (!sample || !gb || gb < 0) return undefined;
  return 0.5 * sample.passed / sample.total + 0.25 / (1 + sample.medianMs / 1000) + 0.25 / (1 + gb / 8);
}

export function sortLibrary(rows: LibraryModel[], order: Order, lang: Lang): LibraryModel[] {
  const fit = (m: LibraryModel) => fits(m) === true ? 0 : fits(m) === undefined ? 1 : 2;
  const byRam = (a: LibraryModel, b: LibraryModel) => ((ramGB(a) || Infinity) - (ramGB(b) || Infinity)) || 0;
  const byName = (a: LibraryModel, b: LibraryModel) => a.name.localeCompare(b.name, lang, { numeric: true, sensitivity: "base" });
  const byRecommendation = (a: LibraryModel, b: LibraryModel) => Number(recommended(b.offer)) - Number(recommended(a.offer));
  const bytes = (m: LibraryModel) => m.offer?.size || m.choice?.diskBytes || Infinity;
  const compare = {
    recommended: (a: LibraryModel, b: LibraryModel) =>
      fit(a) - fit(b) || Number(b.role === "Light") - Number(a.role === "Light")
      || (a.role === "Light"
        ? byRecommendation(a, b) || byName(a, b)
        : (b.choice?.rank ?? 0) - (a.choice?.rank ?? 0) || byRecommendation(a, b) || byRam(a, b)),
    ram: byRam,
    name: byName,
    size: (a: LibraryModel, b: LibraryModel) => (bytes(a) === bytes(b) ? 0 : bytes(a) < bytes(b) ? -1 : 1),
  }[order];
  return [...rows].sort(compare);
}

export type Filter = "all" | "disk" | "downloads" | "excluded";
export const FILTERS: { id: Filter; label: string }[] = [
  { id: "all", label: msg("All models") },
  { id: "disk", label: msg("On disk") },
  { id: "downloads", label: msg("Downloading") },
  { id: "excluded", label: msg("Incompatible") },
];
export function filterLibrary(rows: LibraryModel[], f: { role?: string; query: string; filter: Filter; onDisk: Set<string> }): LibraryModel[] {
  const words = f.query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return rows.filter(
    (m) =>
      (!f.role || m.role === f.role) &&
      words.every(q => [m.name, m.role, quantization(m) ?? ""].some(s => s.toLocaleLowerCase().includes(q))) &&
      (f.filter === "all" || (f.filter === "disk" && f.onDisk.has(m.id)) || (f.filter === "downloads" && (downloading(m.offer) || m.offer?.publisherState === "pending")) || (f.filter === "excluded" && !compatible(m))),
  );
}

/** What «Use as» or «Back to Arc’s model» says after the engine's answer (`applied`). */
export function levelChangeText(answer: unknown, level: string, model: string | undefined, lang: Lang): string {
  const what = model ? translate(lang, "Arc {level} uses {model}", { level, model }) : translate(lang, "Arc {level} goes back to Arc’s model", { level });
  const applied = bool(obj(answer).applied);
  return what + translate(lang, applied === true ? " from now on." : applied === false ? ": it applies as soon as the current job ends." : " from the next start of Earendel.");
}
