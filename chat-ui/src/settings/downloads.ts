import { displayModel } from "@/modelSlots";
import { translate, type Lang } from "@/i18n/i18n";
import { arr, bool, num, obj, str } from "./host";
import { engineLabel } from "./machine";
import { decimal, downloadPercent, gb, size } from "./units";

// The models (and toolchains) the engine downloads in the background (Downloads.swift): the host's
// `GET /earendel/status` → `downloads`. The chat's download chip and the level cards of Models › On the Mac
// read it. Pause and resume are `POST /earendel/downloads/pause|resume`.

export const STATUS_PATH = "/status";

export type ModelDownload = {
  name: string;
  /** The engine's label, in the page's language («Arc Heavy», «Images»). */
  label: string;
  role: string;
  /** queued, downloading, paused, failed, downloaded, loaded, missing, skipped, on_request, disconnected (kept on an unplugged disk) */
  state: string;
  usable: boolean;
  done: number;
  total?: number;
  speed: number;
  eta?: number;
  error?: string;
  note?: string;
  quant?: string;
  context?: number;
  slots?: number;
  path?: string;
  size?: number;
  model?: string;
  title?: string;
  /** «internal» or «external»: the disk its file is on. */
  location?: string;
};

export type Downloads = { models: ModelDownload[]; active?: string; paused: boolean; on: boolean; working?: string };

const text = (v: unknown) => str(v) || undefined;

/** Null when the host has no `downloads` (the engine did not answer): the chip hides. */
export function parseDownloads(status: unknown, lang: Lang): Downloads | null {
  const d = obj(status).downloads;
  if (typeof d !== "object" || d === null) return null;
  const o = obj(d);
  return {
    models: arr(o.models).flatMap((r) => {
      const m = obj(r);
      const name = text(m.name);
      if (!name) return [];
      return [
        {
          name,
          label: engineLabel(displayModel(text(m.label) ?? name), lang),
          role: str(m.role) ?? "",
          state: str(m.state) ?? "queued",
          usable: bool(m.usable) ?? false,
          done: num(m.done_bytes) ?? 0,
          total: num(m.total_bytes),
          speed: num(m.speed_bps) ?? 0,
          eta: num(m.eta_s),
          error: text(m.error),
          note: text(m.note),
          quant: text(m.quant),
          context: num(m.ctx),
          slots: num(m.slots),
          path: text(m.path),
          size: num(m.size_bytes),
          model: text(m.model),
          title: text(m.title),
          // Shown as the disk: «external» also for a models folder chosen on an external disk (`disk`).
          location: text(m.disk) === "external" ? "external" : text(m.location),
        },
      ];
    }),
    active: text(o.active),
    paused: bool(o.paused) ?? false,
    on: bool(o.downloads_on) ?? true,
    working: text(o.working),
  };
}

export const percentOf = (m: ModelDownload) => (m.total === undefined ? undefined : downloadPercent(m.done, m.total));

/** «about 6 min», as the setup screen says it. */
export function remaining(seconds: number, lang: Lang): string {
  if (seconds < 60) return translate(lang, "less than a minute");
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return translate(lang, "about {n} min", { n: minutes });
  const [hours, rest] = [Math.floor(minutes / 60), minutes % 60];
  return rest === 0 ? translate(lang, "about {h} h", { h: hours }) : translate(lang, "about {h} h {m} min", { h: hours, m: rest });
}

/** «Arc Heavy · 45% · 41.0 MB/s · about 5 min», or the state in words. */
export function downloadLine(m: ModelDownload, lang: Lang): string {
  const parts = [m.label];
  const p = percentOf(m);
  switch (m.state) {
    case "downloading":
      if (p !== undefined) parts.push(`${p}%`);
      if (m.speed > 0) parts.push(`${decimal(m.speed / 1e6, 1, lang)} MB/s`);
      if (m.eta !== undefined) parts.push(remaining(m.eta, lang));
      if (m.note) parts.push(m.note);
      break;
    case "paused":
      parts.push(p === undefined ? translate(lang, "paused") : translate(lang, "paused at {p}%", { p }));
      break;
    case "queued":
      parts.push(translate(lang, "queued"));
      break;
    case "failed":
      parts.push(translate(lang, "trying again in a minute") + (m.error ? `: ${m.error}` : ""));
      break;
    case "loaded":
      parts.push(translate(lang, "in memory, ready"));
      break;
    case "downloaded":
      parts.push(translate(lang, "downloaded, ready to use"));
      break;
    case "missing":
      parts.push(translate(lang, "downloads turned off"));
      break;
    case "skipped":
      parts.push(translate(lang, "too large for this Mac’s memory: not downloaded"));
      break;
    case "on_request":
      parts.push(translate(lang, "downloaded when you choose it"));
      break;
    case "disconnected":
      parts.push(translate(lang, "not available: disk not connected"));
      break;
    default:
      parts.push(m.state);
  }
  return parts.join(" · ");
}

/** On their way: not usable yet, and neither too large for this Mac nor waiting to be chosen; or a usable level
 * whose picture projector is arriving (an install from before 2026-12-11: the engine shows that download). */
const arriving = (m: ModelDownload) => ["downloading", "queued", "paused", "failed"].includes(m.state);
export const pending = (d: Downloads) =>
  d.models.filter((m) => (!m.usable || arriving(m)) && m.state !== "skipped" && m.state !== "on_request" && m.state !== "disconnected");
/** The chip shows only while something is on its way. */
export const chipVisible = (d?: Downloads | null) => !!d && d.on && pending(d).length > 0;
/** The one the chip is about: the active one, else one downloading or paused, else the first on its way. */
export function current(d: Downloads): ModelDownload | undefined {
  const left = pending(d);
  return d.models.find((m) => m.name === d.active) ?? left.find((m) => m.state === "downloading" || m.state === "paused") ?? left[0];
}
export function chipText(d: Downloads, lang: Lang): string {
  const c = current(d);
  if (!c) return "";
  const more = pending(d).length - 1;
  return downloadLine(c, lang) + (more > 0 ? translate(lang, " · {n} more", { n: more }) : "");
}
/** Where the host's download line starts: a segment beginning with these words, in the app's language. */
const DOWNLOAD_LINE = /(?:^| · )(?:Downloading|Scarico) /; // i18n: keep

/**
 * The host's activity line without its download part while the chip shows it (WorkspaceViews.swift
 * `renderDownloads`). The host puts that part last and the cloud notice first, so only what comes before
 * it stays: «Data leaving the Mac for the cloud · Downloading …» keeps «Data leaving the Mac for the cloud».
 */
export function withoutDownloadLine(activity: string | undefined, d?: Downloads | null): string {
  if (!activity || !chipVisible(d)) return activity ?? "";
  const at = activity.search(DOWNLOAD_LINE);
  return at < 0 ? activity : activity.slice(0, at);
}
export const canPause = (d: Downloads) => !d.paused && pending(d).some((m) => m.state === "downloading" || m.state === "queued");
export const canResume = (d: Downloads) => d.paused;

/** Models that became usable since `before`: one notice each (none on first sight). */
export function newlyUsable(now: Downloads, before?: Downloads | null): ModelDownload[] {
  if (!before) return [];
  const was = new Map(before.models.map((m) => [m.name, m.usable]));
  return now.models.filter((m) => m.usable && was.get(m.name) === false);
}

/** The notice's words when a model becomes usable. */
export function readyNotice(m: ModelDownload, lang: Lang): { title: string; body: string } {
  const body =
    m.role === "heavy"
      ? translate(lang, "From now on {name} answers in the chats and projects that ask for it.", { name: m.label })
      : m.role === "embedding"
        ? translate(lang, "Search in documents is ready.")
        : translate(lang, "{name} is ready to use.", { name: m.label });
  return { title: translate(lang, "{name} is ready", { name: m.label }), body };
}

// The three level cards of Models › On the Mac (SettingsSections.swift `localModelRows`).

export type Level = {
  role: "light" | "medium" | "heavy";
  title: string;
  purpose: string;
  /** Light or Medium stopped (paused, missing, failed, on request): «Download and set up» resumes it. */
  canDownload: boolean;
  /** «Inkling 2 Mini · Q4_K_M · context 256K · 2 requests at once», for the hover. */
  facts: string;
  path?: string;
  model: string;
  size?: number;
  context?: number;
  state?: string;
  percent?: number;
  /** «external» when the level's file is on the external models folder. */
  location?: string;
};

const LEVELS = [
  { role: "light", title: "Arc Light", usual: "small models for everyday tasks" },
  { role: "medium", title: "Arc Medium", usual: "jobs and long chats" },
  { role: "heavy", title: "Arc Heavy", usual: "the largest, hard jobs" },
] as const;

const contextText = (c: number) => (c >= 1024 ? `${Math.floor(c / 1024)}K` : `${c}`);

export function downloadTitle(m: ModelDownload): string {
  return displayModel(m.title?.trim() || m.model?.trim() || m.name);
}

export function modelFacts(m: ModelDownload, lang: Lang): string {
  const parts = [downloadTitle(m)];
  if (m.quant) parts.push(m.quant);
  if (m.size && m.size > 0) parts.push(size(m.size, lang));
  if (m.context && m.context > 0) parts.push(translate(lang, "context {c}", { c: contextText(m.context) }));
  if (m.slots !== undefined) parts.push(m.slots === 1 ? translate(lang, "1 request at a time") : translate(lang, "{n} requests at once", { n: m.slots }));
  return parts.join(" · ");
}

export function levels(d: Downloads | null | undefined, lang: Lang): Level[] {
  return LEVELS.map(({ role, title, usual }) => {
    const listed = d?.models.find((m) => m.role === role);
    const working = !!listed && listed.name === d?.working;
    return {
      role,
      title: listed?.label ?? title,
      purpose: translate(lang, working ? "working level on this Mac" : usual),
      canDownload: !!listed && !listed.usable && ["paused", "missing", "failed", "on_request"].includes(listed.state),
      facts: listed ? modelFacts(listed, lang) : "",
      path: listed?.path,
      model: listed ? downloadTitle(listed) : "",
      size: listed?.size,
      context: listed?.context,
      state: listed?.state,
      percent: listed ? percentOf(listed) : undefined,
      location: listed?.location,
    };
  });
}

/** «5.7 GB · 256K»: what is on disk and how much it reads at once. */
export function cardFacts(l: Level, lang: Lang): string {
  return [l.size && l.size > 0 ? gb(l.size / 1e9, lang) : undefined, l.context && l.context > 0 ? contextText(l.context) : undefined, l.location === "external" ? translate(lang, "external disk") : undefined].filter(Boolean).join(" · ");
}

/** «in memory», «downloaded», «downloading… 45 %», «to download». */
export function cardState(l: Level, lang: Lang): string {
  switch (l.state) {
    case "loaded":
      return translate(lang, "in memory");
    case "downloaded":
      return translate(lang, "downloaded");
    case "downloading":
      return l.percent === undefined ? translate(lang, "downloading…") : translate(lang, "downloading… {p} %", { p: l.percent });
    case "disconnected":
      return translate(lang, "not available: disk not connected");
    case undefined:
      return translate(lang, "Status not available");
    default:
      return translate(lang, "to download");
  }
}
