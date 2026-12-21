import { displayModel } from "@/modelSlots";
import { translate, type Lang } from "@/i18n/i18n";
import { setupText } from "./text";

/**
 * The first-start screen's state (SetupModel.swift, design EAR-131-UX01): five steps, the download
 * with bytes, speed and time left, and the failure. Events are the `EARENDEL_SETUP` / `EARENDEL_MODEL`
 * bodies setup-runner emits: `stage`, `phase`, `message`, `detail`, `percent`, and on a model
 * download the engine's `model`, `label`, `done_bytes`, `total_bytes`. The setup writes Italian; the
 * screen shows its lines in the person's language as they arrive.
 */

export type StepId = "mac" | "engine" | "models" | "chat" | "search";
export type StepState = "waiting" | "active" | "done" | "warning" | "failed";
export type Step = { id: StepId; title: string; state: StepState };
export type SetupEvent = Record<string, unknown>;

/** One model download. Bytes and the percentage are the engine's; speed and time left are measured here. */
export type Download = {
  name: string;
  done?: number;
  total?: number;
  percent?: number;
  rate?: number;
  remaining?: number;
  /** Bytes already on this Mac when the download (re)started: a resume after a quit or a failure. */
  resumedFrom?: number;
};

type Sample = { time: number; bytes: number };

export type Setup = {
  lang: Lang;
  steps: Step[];
  heading: string;
  detail: string;
  download: Download | null;
  error: string | null;
  ready: boolean;
  samples: Sample[];
};

export const STEP_TITLES: Record<StepId, string> = { mac: "This Mac", engine: "AI engine", models: "Models", chat: "Your chat", search: "Web search" };

/** Setup stages onto the five steps. The native build reports "nessun Docker" under `docker`: still the Mac check. */
const STAGE_STEP: Record<string, StepId> = { check: "mac", docker: "mac", ollama: "engine", engine: "engine", models: "models", chat: "chat", search: "search" };

/** More than this within a second (or in a model's first line) is the partial file read back from the disk: 500 MB/s is beyond a home connection. */
export const FROM_DISK = 500_000_000;
/** The speed is measured over the last 20 s of samples, once they are 2 s apart. */
const WINDOW_S = 20;
const MIN_SPAN_S = 2;

export function start(lang: Lang): Setup {
  return {
    lang,
    steps: (Object.keys(STEP_TITLES) as StepId[]).map((id) => ({ id, title: translate(lang, STEP_TITLES[id]), state: "waiting" })),
    heading: translate(lang, "Let’s set up Earendel."),
    detail: translate(lang, "Checking this Mac."),
    download: null,
    error: null,
    ready: false,
    samples: [],
  };
}

/** The step in progress or the one that failed. */
export const current = (s: Setup) => {
  const i = s.steps.findIndex((x) => x.state === "active" || x.state === "failed");
  return i < 0 ? null : i;
};

const text = (v: unknown) => (typeof v === "string" ? v.trim() : "");
const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : undefined);
const withState = (steps: Step[], f: (step: Step, i: number) => StepState) => steps.map((x, i) => ({ ...x, state: f(x, i) }));

export function apply(s: Setup, event: SetupEvent, now: number): Setup {
  const stage = text(event.stage);
  const phase = text(event.phase) || "active";
  const message = setupText(s.lang, text(event.message));
  const detail = setupText(s.lang, text(event.detail));
  if (stage === "ready") {
    return {
      ...s,
      steps: withState(s.steps, (x) => (x.state === "warning" ? "warning" : "done")),
      ready: true,
      download: null,
      error: null,
      heading: message || translate(s.lang, "Earendel is ready."),
      detail: translate(s.lang, "Opening the work window."),
    };
  }
  // The engine's message is a heading ("Preparazione dei modelli interrotta."); its detail says what
  // happened and what to do. Setup's own failures carry only a message.
  if (phase === "error") return fail(s, detail || message || undefined);
  const index = s.steps.findIndex((x) => x.id === STAGE_STEP[stage]);
  if (index < 0) return message ? { ...s, detail: message } : s;
  const state: StepState = phase === "done" || phase === "installed" || phase === "ready" ? "done" : phase === "warning" ? "warning" : "active";
  const next: Setup = {
    ...s,
    steps: withState(s.steps, (x, i) => (i === index ? state : i < index && x.state !== "warning" ? "done" : x.state)),
    error: null,
    heading: message || s.heading,
    detail,
  };
  return measure(next, event, message, now);
}

export function fail(s: Setup, message?: string): Setup {
  const pick = [current(s), s.steps.findIndex((x) => x.state === "waiting"), s.steps.findIndex((x) => x.id === "chat")].find((i) => i !== null && i >= 0) ?? 0;
  const error = message ?? s.error ?? translate(s.lang, "I did not complete the step “{step}”. You can try again: what is already downloaded stays.", { step: s.steps[pick]?.title ?? "" });
  return {
    ...s,
    steps: withState(s.steps, (x, i) => (i === pick ? "failed" : x.state)),
    error,
    heading: translate(s.lang, "Setup stopped."),
    detail: "",
    download: null,
    ready: false,
    samples: [],
  };
}

/** "8,24 / 17,74 GB" → bytes. Older engines sent only `percent` with such a detail; both come from measured bytes. */
function gigabytePair(detail: string): [number, number] | null {
  const m = /([0-9]+(?:[.,][0-9]+)?)\s*\/\s*([0-9]+(?:[.,][0-9]+)?)\s*GB/.exec(detail);
  if (!m) return null;
  const [, done = "", total = ""] = m;
  return [Number(done.replace(",", ".")) * 1e9, Number(total.replace(",", ".")) * 1e9];
}

/** "Scarico Arc Medium…" → "Arc Medium". The setup's words, in either language: matched, not shown. */
function modelName(lang: Lang, message: string): string {
  let name = message;
  for (const prefix of ["Scarico ", "Download di ", "Downloading "]) if (name.startsWith(prefix)) name = name.slice(prefix.length);
  name = name.replace(/^[.… ]+|[.… ]+$/g, "");
  return name || translate(lang, "Model");
}

/** A download with bytes or a percentage: the bar, and the speed from successive byte counts. */
function measure(s: Setup, event: SetupEvent, message: string, now: number): Setup {
  let done = num(event.done_bytes);
  let total = num(event.total_bytes);
  const percentField = num(event.percent);
  const pair = done === undefined ? gigabytePair(text(event.detail)) : null;
  if (pair) [done, total] = pair;
  if (text(event.phase) !== "downloading" || (done === undefined && percentField === undefined)) return { ...s, download: null, samples: [] };
  const label = typeof event.label === "string" ? setupText(s.lang, event.label) : undefined;
  const name = displayModel(label ?? (typeof event.model === "string" ? event.model : undefined) ?? (!message && s.download ? s.download.name : undefined) ?? modelName(s.lang, text(event.message)));
  const progress: Download = { name, done, total };
  if (done !== undefined && total !== undefined && total > 0) progress.percent = Math.min(100, Math.max(0, (100 * done) / total));
  else if (percentField !== undefined) progress.percent = Math.min(100, Math.max(0, percentField));
  if (done === undefined) return { ...s, download: progress };
  let samples = s.samples;
  const last = samples.at(-1);
  if (s.download?.name !== name || (last?.bytes ?? 0) > done) {
    samples = [];
    progress.resumedFrom = done > FROM_DISK ? done : undefined;
  } else {
    progress.resumedFrom = s.download.resumedFrom;
  }
  // A resume reads the partial file back at once: more than 500 MB within a second is the disk, not
  // the network, so the speed is measured from there (and the screen says so).
  const prev = samples.at(-1);
  if (prev && done - prev.bytes > FROM_DISK && now - prev.time < 1) {
    samples = [];
    progress.resumedFrom = done;
  }
  samples = [...samples, { time: now, bytes: done }].filter((x) => now - x.time <= WINDOW_S);
  const first = samples[0] ?? { time: now, bytes: done };
  const rate = now - first.time >= MIN_SPAN_S ? (done - first.bytes) / (now - first.time) : 0;
  if (rate > 0) {
    progress.rate = rate;
    if (total !== undefined && total > done) progress.remaining = (total - done) / rate;
  }
  return { ...s, download: progress, samples };
}

/** Whole megabytes (10^6 bytes) grouped in the screen's language: "17.740" ("17,740" in English); "—" when unmeasurable. */
export function megabytes(lang: Lang, bytes: number): string {
  const amount = Math.floor(bytes / 1_000_000);
  if (!Number.isSafeInteger(amount)) return "—";
  return String(amount).replace(/\B(?=(\d{3})+(?!\d))/g, lang === "en" ? "," : ".");
}

/** "21,3" ("21.3" in English). */
export const decimal = (lang: Lang, value: number, digits: number) => {
  const out = value.toFixed(digits);
  return lang === "en" ? out : out.replace(".", ",");
};

export function remainingText(lang: Lang, seconds: number): string {
  const s = Math.round(Math.max(0, seconds));
  if (!Number.isSafeInteger(s)) return "—";
  if (s < 60) return translate(lang, "less than a minute");
  if (s < 3600) return translate(lang, "about {n} min", { n: Math.floor((s + 30) / 60) });
  const hours = Math.floor(s / 3600);
  const minutes = Math.floor(((s % 3600) + 30) / 60);
  return minutes === 0 ? translate(lang, "about {h} h", { h: hours }) : translate(lang, "about {h} h {m} min", { h: hours, m: minutes });
}

/** "Arc Light · 3.200 di 6.550 MB" */
export function amountText(lang: Lang, d: Download): string {
  if (d.done === undefined) return d.name;
  if (d.total !== undefined && d.total > 0) return translate(lang, "{name} · {done} of {total} MB", { name: d.name, done: megabytes(lang, d.done), total: megabytes(lang, d.total) });
  return `${d.name} · ${megabytes(lang, d.done)} MB`;
}

/** "48%", or empty when nothing was measured. */
export const percentText = (d: Download) => (d.percent === undefined ? "" : `${Math.floor(d.percent)}%`);

/** "21,3 MB/s · circa 3 min" (KB/s below 1 MB/s), or empty until two samples are apart. */
export function paceText(lang: Lang, d: Download): string {
  const parts: string[] = [];
  if (d.rate && d.rate > 0) parts.push(d.rate < 1_000_000 ? `${Math.max(1, Math.round(d.rate / 1_000))} KB/s` : `${decimal(lang, d.rate / 1_000_000, 1)} MB/s`);
  if (d.remaining !== undefined) parts.push(remainingText(lang, d.remaining));
  return parts.join(" · ");
}

export const SETUP_MODEL_STRINGS = [
  ...Object.values(STEP_TITLES),
  "Let’s set up Earendel.",
  "Checking this Mac.",
  "Earendel is ready.",
  "Opening the work window.",
  "I did not complete the step “{step}”. You can try again: what is already downloaded stays.",
  "Setup stopped.",
  "Model",
  "less than a minute",
  "about {n} min",
  "about {h} h",
  "about {h} h {m} min",
  "{name} · {done} of {total} MB",
];
