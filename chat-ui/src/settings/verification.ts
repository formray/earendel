import { msg, translate, type Lang } from "@/i18n/i18n";
import { arr, bool, num, obj, str } from "./host";
import { engineLabel } from "./machine";
import { decimal, macosGB } from "./units";

// Diagnostics › Earendel check (VerificationWindow.swift): the host's verification runner,
// `GET /earendel/verification` (its report while it is this account's, `{"state":"idle"|"busy"}` otherwise;
// after a restart the latest saved report, `restored: true`, a run the restart cut `cancelled` with
// `stop_reason: host_restarted`, as the window restored it from `Verification/*/report.json`),
// `POST …/start {profile}` and `POST …/stop`, both tied to the window that sends `X-Earendel-Window`.
// «Free memory» (offered after a memory refusal) is the engine's `POST /earendel/models/unload-idle`,
// which the app sends for the page (bridge `freeMemory`).

export const VERIFICATION_PATH = "/verification";

export type Profile = "quick" | "extended";
export const PROFILES: { id: Profile; label: string }[] = [
  { id: "quick", label: msg("Quick · at most 10 minutes") },
  { id: "extended", label: msg("Extended · at most 60 minutes") },
];

export type CheckCase = { id: string; outcome: string; reason: string };
export type Verification = {
  runId?: string;
  state: string;
  profile: Profile;
  cases: CheckCase[];
  total: number;
  active?: string;
  repetition: number;
  elapsedMs: number;
  cleanupPending: boolean;
  /** The latest report saved on this Mac, read after a restart (no run in memory). */
  restored: boolean;
  stopReason?: string;
};

/** The runner's answer; a run of another account reads as `busy`, no run as `idle`. */
export function parseVerification(v: unknown): Verification {
  const o = obj(v);
  const text = (x: unknown) => (x === null || x === undefined ? "" : String(x));
  return {
    runId: str(o.run_id),
    state: str(o.state) ?? "unobservable",
    profile: str(o.profile) === "extended" ? "extended" : "quick",
    cases: arr(o.cases).map((c) => {
      const r = obj(c);
      return { id: text(r.id), outcome: text(r.outcome), reason: text(r.reason) };
    }),
    total: num(o.total_cases) ?? 15,
    active: str(o.active_case),
    repetition: num(o.active_repetition) ?? 0,
    elapsedMs: num(o.elapsed_ms) ?? 0,
    cleanupPending: bool(o.cleanup_pending) ?? false,
    restored: bool(o.restored) ?? false,
    stopReason: str(o.stop_reason),
  };
}

const STATE: Record<string, string> = {
  idle: msg("idle"),
  running: msg("running"),
  finished: msg("finished"),
  cancelled: msg("stopped|check"),
  error: msg("error"),
};

/** The run's state in the person's words; a run cut by a restart says so (the window said «partial»). */
export const stateWord = (state: string, stopReason?: string) =>
  state === "cancelled" && stopReason === "host_restarted" ? msg("stopped: Earendel restarted during the check") : (STATE[state] ?? msg("state not observable"));

export const running = (v?: Verification) => v?.state === "running";
/** Start is offered when nothing runs and no cleanup is pending; Stop while it runs or cleans up. */
export const canStart = (v?: Verification) => !!v && v.state !== "busy" && !running(v) && !v.cleanupPending;
export const canStop = (v?: Verification) => !!v && (running(v) || v.cleanupPending);

/** «Quick · running · 3/15 · case: chat-short · repetition 1 · 42 s», for a run of this account. */
export function statusLine(v: Verification, lang: Lang): string {
  return translate(lang, "{profile} · {state} · {done}/{total} · case: {active} · repetition {n} · {s} s", {
    profile: translate(lang, v.profile === "extended" ? "Extended" : "Quick"),
    state: translate(lang, stateWord(v.state, v.stopReason)),
    done: v.cases.length,
    total: v.total,
    active: v.active ?? "—",
    n: v.repetition,
    s: Math.trunc(v.elapsedMs / 1000),
  });
}

const REFUSED: Record<string, string> = {
  runtime_busy: msg("the runtime is busy"),
  runtime_busy_or_unobservable: msg("the runtime is busy or its state cannot be checked"),
  memory_unavailable: msg("not enough memory"),
  authentication_required: msg("chat access not available"),
};

/** Why a start was refused; for memory the engine's own reason when it gave one. */
export function refusalText(answer: unknown, lang: Lang): string {
  const o = obj(answer);
  const reason = str(o.reason) ?? "";
  const detail = str(o.detail);
  const why = reason === "memory_unavailable" && detail ? detail : translate(lang, REFUSED[reason] ?? msg("backend not available"));
  return translate(lang, "Check not started: {why}.", { why });
}

/** The reason in a refusal's body, or none (the host sends `{"reason": …}` with 400, 403 and 409). */
export const refusalReason = (answer: unknown) => str(obj(answer).reason);

/** What «Free memory» did, and whether the button stays for another try. */
export function freedText(answer: unknown, lang: Lang, page: "diagnostics" | "library" = "diagnostics"): { text: string; again: boolean } {
  const o = obj(answer);
  const names = (x: unknown) => arr(x).flatMap((n) => (typeof n === "string" ? [engineLabel(n, lang)] : []));
  const unloaded = names(o.unloaded).join(", ");
  const refused = names(o.not_unloaded).join(", ");
  // The engine reports decimal GB. Match the RAM readout in This Mac.
  const freed = decimal(macosGB(num(o.freed_gb) ?? 0), 1, lang);
  if (page === "library") {
    if (!Array.isArray(o.unloaded) || num(o.freed_gb) === undefined)
      return { text: translate(lang, "Could not confirm the change. Refresh memory usage."), again: true };
    if (refused) return { text: translate(lang, "Freed {gb} GB. Some models could not be unloaded.", { gb: freed }), again: true };
    if (!unloaded) return { text: translate(lang, "No idle models to unload. Try again when work has finished."), again: true };
    return { text: translate(lang, "Freed {gb} GB. Your files are still on disk.", { gb: freed }), again: false };
  }
  if (refused)
    return {
      text: unloaded
        ? translate(lang, "Freed {gb} GB: {names}. The engine did not unload {refused}: try again; if it happens again, restart Earendel.", { gb: freed, names: unloaded, refused })
        : translate(lang, "Memory not freed: the engine did not unload {refused}. Try again; if it happens again, restart Earendel.", { refused }),
      again: true,
    };
  if (!unloaded) return { text: translate(lang, "No idle model to unload from memory: close some apps and try again."), again: true };
  return { text: translate(lang, "Freed {gb} GB: {names}. You can start the check.", { gb: freed, names: unloaded }), again: false };
}
