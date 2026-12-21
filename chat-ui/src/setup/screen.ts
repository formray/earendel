import { translate, type Lang } from "@/i18n/i18n";
import { amountText, apply, current, fail, megabytes, paceText, percentText, start, type Setup, type SetupEvent, type StepState } from "./model";
import { setupText } from "./text";

/**
 * What the first-start screen holds beyond the setup's own state (SetupView.swift): the heartbeat's
 * time and quiet, the hint, the technical lines and the diagnostic report. Lines arrive as
 * setup-runner writes them: `EARENDEL_SETUP {json}`, `EARENDEL_MODEL {json}`,
 * `EARENDEL_HEARTBEAT {"elapsed_s","quiet_s"}`, `EARENDEL_DETAIL {"text"}`,
 * `EARENDEL_DIAGNOSTIC {"path","uncompressed"}`; then the shell's `:exit <code>` and its
 * `EARENDEL_SHELL {"state","reason"?}` lines while it waits for the host (shell/bridge.d.ts);
 * anything else is a technical line.
 */
export type Report = { path: string; uncompressed: boolean };
export type Screen = {
  setup: Setup;
  failed: boolean;
  /** Seconds without a byte while a download is shown (the heartbeat's quiet time), 0 when moving. */
  stalled: number;
  time: string;
  hint: string;
  lines: string[];
  report: Report | null;
};

const KEPT_LINES = 150;
/** The heartbeat speaks of a quiet download after 15 s, of a quiet step after 30 s. */
const STALLED_S = 15;
const QUIET_S = 30;

const RESUME_HINT = "You can quit the app: the next time it opens, the download resumes where it stopped.";
/** The same while no download runs (loading a model, the chat, web search): nothing is downloading then (Giuseppe, 2026-12-10). */
const QUIT_HINT = "You can quit the app: the next time it opens, setup starts again and keeps what is already downloaded.";

export function reset(lang: Lang): Screen {
  return { setup: start(lang), failed: false, stalled: 0, time: translate(lang, "Starting…"), hint: translate(lang, RESUME_HINT), lines: [], report: null };
}

/** The shell's wait for the host, as technical lines; `gave-up` ends it as a failure with the shell's reason. */
const SHELL_STATES: Record<string, string> = {
  "host-down": "The host is not running yet.",
  "not-answering": "The host does not answer yet.",
  "no-token": "The chat's key is not ready yet.",
  waiting: "The host is getting ready.",
  ready: "The host is ready: opening the chat.",
};

export function receive(s: Screen, line: string, now: number): Screen {
  const exit = /^:exit (-?\d+)$/.exec(line.trim());
  if (exit) {
    const code = Number(exit[1]);
    const ended = detail(s, translate(s.setup.lang, "Setup ended with code {code}.", { code }));
    return code === 0 ? ended : failed(ended);
  }
  const space = line.indexOf(" ");
  let event: unknown = null;
  try {
    event = space > 0 ? JSON.parse(line.slice(space + 1)) : null;
  } catch {
    // not an event: a technical line
  }
  if (!event || typeof event !== "object" || Array.isArray(event)) return detail(s, line);
  const body = event as SetupEvent;
  switch (line.slice(0, space)) {
    case "EARENDEL_SETUP":
    case "EARENDEL_MODEL":
      return applied(s, body, now);
    case "EARENDEL_HEARTBEAT":
      return heartbeat(s, typeof body.elapsed_s === "number" ? body.elapsed_s : 0, typeof body.quiet_s === "number" ? body.quiet_s : 0);
    case "EARENDEL_DETAIL":
      return detail(s, typeof body.text === "string" ? body.text : "");
    case "EARENDEL_DIAGNOSTIC":
      return typeof body.path === "string" ? failed(withReport(s, { path: body.path, uncompressed: body.uncompressed === true })) : s;
    case "EARENDEL_SHELL":
      return waited(s, typeof body.state === "string" ? body.state : "", typeof body.reason === "string" ? body.reason.trim() : "");
    default:
      return s;
  }
}

function waited(s: Screen, state: string, reason: string): Screen {
  const lang = s.setup.lang;
  if (state === "gave-up") return failed({ ...s, setup: fail(s.setup, reason ? setupText(lang, reason) : undefined) });
  if (state === "waiting" && reason) return detail(s, translate(lang, "The host is getting ready: {reason}", { reason: reasonText(lang, reason) }));
  const words = SHELL_STATES[state];
  return words ? detail(s, translate(lang, words)) : s;
}

/** The host's reason names (`GET /system` `reasons`), as words; any other reason is shown as sent. */
const HOST_REASONS: Record<string, string> = {
  no_chat_model: "no chat model is ready yet",
  engine_unreachable: "the model engine is not running yet",
  setup_running: "setup is still running",
};

function reasonText(lang: Lang, reason: string): string {
  const names = reason.split(/\s*,\s*/).filter(Boolean);
  if (!names.every((n) => n in HOST_REASONS)) return setupText(lang, reason);
  return names.map((n) => translate(lang, HOST_REASONS[n]!)).join("; ");
}

function applied(s: Screen, event: SetupEvent, now: number): Screen {
  const setup = apply(s.setup, event, now);
  const isFailed = s.failed || setup.error !== null;
  const hint = s.stalled > 0 && !s.report && !isFailed ? translate(s.setup.lang, RESUME_HINT) : s.hint;
  return { ...s, setup, failed: isFailed, stalled: 0, hint };
}

export function heartbeat(s: Screen, elapsed: number, quiet: number): Screen {
  if (s.failed) return s;
  const lang = s.setup.lang;
  const clock = `${Math.floor(elapsed / 60)}:${String(elapsed % 60).padStart(2, "0")}`;
  let time = translate(lang, "Time elapsed {time}", { time: clock });
  let hint = s.hint;
  if (quiet >= QUIET_S) {
    time += translate(lang, " · no update for {n} s", { n: quiet });
    // A download without bytes is the network, not a macOS request.
    hint = s.setup.download
      ? translate(lang, "The download has not moved for {n} s. Check the internet connection: it resumes from here once it is back.", { n: quiet })
      : translate(lang, "Still working. If macOS shows a request, complete it to continue.");
  }
  const stalled = s.setup.download && quiet >= STALLED_S ? quiet : s.stalled;
  return { ...s, time, hint, stalled };
}

/** A technical line (the script's own notes are Italian: in English the known ones show translated). */
export function detail(s: Screen, line: string): Screen {
  return { ...s, lines: [...s.lines, setupText(s.setup.lang, line)].slice(-KEPT_LINES) };
}

function withReport(s: Screen, report: Report): Screen {
  const hint = report.uncompressed
    ? "The diagnostic log is saved. Show report opens it in the Finder."
    : "I saved a diagnostic report. Show report opens it in the Finder: you can send it to us if you like.";
  return { ...s, report, hint: translate(s.setup.lang, hint) };
}

/** The setup ended without success (its exit, or the chat not coming up). */
export function failed(s: Screen): Screen {
  const setup = s.setup.steps.some((x) => x.state === "failed") ? s.setup : fail(s.setup);
  const hint = s.report ? s.hint : translate(s.setup.lang, "You can try again without losing the components already downloaded.");
  return { ...s, setup, failed: true, hint };
}

const STATE_WORDS: Record<StepState, string> = { waiting: "to do", active: "running", done: "done", warning: "to check", failed: "stopped" };

export type Meter = { percent: string; pace: string; fraction: number; label: string; value: string };
export type Shown = {
  eyebrow: string;
  failed: boolean;
  headline: string;
  amount: string;
  meter: Meter | null;
  time: string;
  hint: string;
  retry: boolean;
  enter: boolean;
  steps: { id: string; title: string; state: StepState; label: string }[];
};

/** Everything the setup part of the screen shows (SetupView.render). */
export function shown(s: Screen): Shown {
  const { setup } = s;
  const lang = setup.lang;
  const t = (text: string, vars?: Record<string, string | number>) => translate(lang, text, vars);
  const count = setup.steps.length;
  // There can be a gap between "done" and the next step starting.
  // Show the last step reached without marking it active again.
  const reached = current(setup) ?? setup.steps.reduce((last, x, i) => x.state === "waiting" ? last : i, 0);
  const eyebrow = s.failed ? t("ANOTHER ATTEMPT IS NEEDED") : setup.ready ? t("READY") : t("SETUP · {n} OF {count}", { n: reached + 1, count });
  const d = !s.failed ? setup.download : null;
  const amount = s.failed ? (setup.error ?? "") : d ? amountText(lang, d) : setup.detail;
  let meter: Meter | null = null;
  if (d) {
    const pace = s.stalled > 0 ? t("Stalled for {n} s", { n: s.stalled }) : paceText(lang, d) || (d.resumedFrom !== undefined ? t("Resuming from {mb} MB already downloaded…", { mb: megabytes(lang, d.resumedFrom) }) : t("Measuring the speed…"));
    meter = {
      percent: percentText(d),
      pace,
      fraction: Math.min(100, Math.max(0, d.percent ?? 0)) / 100,
      label: t("Downloading {name}", { name: d.name }),
      value: d.percent === undefined ? "" : t("{n} percent", { n: Math.floor(d.percent) }),
    };
  }
  return {
    eyebrow,
    failed: s.failed,
    headline: setup.heading,
    amount,
    meter,
    time: s.time,
    hint: !d && s.hint === t(RESUME_HINT) ? t(QUIT_HINT) : s.hint,
    retry: s.failed,
    // «Enter now» (founder, 2026-12-07): the chat opens while the models download; the setup goes on behind it.
    enter: !s.failed && !setup.ready && setup.steps.some((x) => x.id === "models" && x.state === "active"),
    steps: setup.steps.map((x, i) => ({ ...x, label: t("Step {n} of {count}, {title}: {state}", { n: i + 1, count, title: x.title, state: t(STATE_WORDS[x.state]) }) })),
  };
}

export const SETUP_SCREEN_STRINGS = [
  RESUME_HINT,
  QUIT_HINT,
  ...Object.values(SHELL_STATES),
  "The host is getting ready: {reason}",
  ...Object.values(HOST_REASONS),
  "Setup ended with code {code}.",
  "Starting…",
  "Time elapsed {time}",
  " · no update for {n} s",
  "The download has not moved for {n} s. Check the internet connection: it resumes from here once it is back.",
  "Still working. If macOS shows a request, complete it to continue.",
  "The diagnostic log is saved. Show report opens it in the Finder.",
  "I saved a diagnostic report. Show report opens it in the Finder: you can send it to us if you like.",
  "You can try again without losing the components already downloaded.",
  "ANOTHER ATTEMPT IS NEEDED",
  "READY",
  "SETUP · {n} OF {count}",
  "Stalled for {n} s",
  "Resuming from {mb} MB already downloaded…",
  "Measuring the speed…",
  "Downloading {name}",
  "{n} percent",
  "Step {n} of {count}, {title}: {state}",
  ...Object.values(STATE_WORDS),
];
