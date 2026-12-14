import { useCallback, useEffect, useState } from "react";
import { ApiError } from "@/api/client";
import { api, errorText } from "@/state/store";
import { arr, bool, isMissingRoute, num, obj, str } from "./host";
import { COULD_NOT_ASK, shellCall } from "./shell";
import { msg } from "@/i18n/i18n";

// Arc's own choices, the host's arc-settings.json (host/crates/host/src/arc_settings.rs): read and
// written through the host, never kept in the browser: `GET/PATCH /arc-settings` on the chat API (session 2,
// contract 1.15.0; gap B.1). A PATCH sends only the keys it changes; an older host without the route is said plainly.

export const ARC_PATH = "/arc-settings";

export const PERSONALITIES = ["", "concisa", "calorosa", "didattica", "tecnica"] as const;
export const APPROVAL_MODES = ["never", "risky", "always"] as const;
export const TERMINAL_LEVELS = ["open", "protected", "ask"] as const;
export const HELPER_EFFORTS = ["off", "normal", "deep"] as const;

/** The limits with their range, default and step (arc_settings.rs LIMITS; steps as today's sliders). */
export const LIMITS = {
  max_turns: { min: 20, max: 200, standard: 80, step: 10 },
  generation_retries: { min: 0, max: 3, standard: 1, step: 1 },
  read_limit_kb: { min: 8, max: 128, standard: 32, step: 8 },
  output_excerpt_bytes: { min: 1024, max: 32768, standard: 16384, step: 1024 },
  max_helpers: { min: 1, max: 4, standard: 4, step: 1 },
  helper_turns: { min: 4, max: 40, standard: 10, step: 2 },
} as const;
export type LimitKey = keyof typeof LIMITS;

export type ArcSettings = {
  personality: (typeof PERSONALITIES)[number];
  time_zone: string;
  redact_secrets: boolean;
  /** The router keeps an answer in a format (JSON, YAML, a table) in the chat (host `router_system`). On by default since 0.6.0-rc.15. */
  format_answers_in_chat: boolean;
  approval_minutes: number;
  approval_mode: (typeof APPROVAL_MODES)[number];
  allow_commands: string[];
  terminal_level: (typeof TERMINAL_LEVELS)[number];
  helper_effort: (typeof HELPER_EFFORTS)[number];
  job_thinking: Record<string, string>;
} & Record<LimitKey, number>;

const oneOf = <T extends string>(choices: readonly T[], v: unknown, standard: T): T => (choices.includes(v as T) ? (v as T) : standard);
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** As the host reads the file: unknown values fall back to the default, numbers are clamped. */
export function parseArc(raw: unknown): ArcSettings {
  const v = obj(raw);
  const limits = Object.fromEntries(
    (Object.keys(LIMITS) as LimitKey[]).map((k) => [k, clamp(Math.round(num(v[k]) ?? LIMITS[k].standard), LIMITS[k].min, LIMITS[k].max)]),
  ) as Record<LimitKey, number>;
  return {
    personality: oneOf(PERSONALITIES, v.personality, ""),
    time_zone: str(v.time_zone) ?? "",
    redact_secrets: bool(v.redact_secrets) ?? true,
    format_answers_in_chat: bool(v.format_answers_in_chat) ?? true,
    approval_minutes: clamp(Math.round(num(v.approval_minutes) ?? 30), 2, 30),
    approval_mode: oneOf(APPROVAL_MODES, v.approval_mode, "never"),
    allow_commands: arr(v.allow_commands).filter((c): c is string => typeof c === "string"),
    terminal_level: oneOf(TERMINAL_LEVELS, v.terminal_level, "open"),
    helper_effort: oneOf(HELPER_EFFORTS, v.helper_effort, "normal"),
    job_thinking: Object.fromEntries(Object.entries(obj(v.job_thinking)).filter((e): e is [string, string] => typeof e[1] === "string")),
    ...limits,
  };
}

/** Arc's first choices: what the host reads from an empty file. */
export const ARC_DEFAULTS: ArcSettings = parseArc({});

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** The file's `arc` (today's ArcHostSettings.json): what differs from the defaults, never the allowed commands. */
export function arcExport(a: ArcSettings): Record<string, unknown> {
  const thinking = Object.fromEntries(Object.entries(a.job_thinking).filter(([, v]) => v !== "auto"));
  const chosen: ArcSettings = { ...a, job_thinking: thinking };
  return Object.fromEntries(
    (Object.keys(ARC_DEFAULTS) as (keyof ArcSettings)[]).filter((k) => k !== "allow_commands" && !same(chosen[k], ARC_DEFAULTS[k])).map((k) => [k, chosen[k]]),
  );
}

/** A file's `arc`, read whole as the host reads it (what it leaves out is the default); «Always allowed» stays this Mac's. */
export function arcFromFile(raw: unknown): Partial<ArcSettings> {
  const { allow_commands: _kept, ...rest } = parseArc(raw);
  return rest;
}

const OPENNESS = { ask: 0, protected: 1, open: 2 } as const;
const LENIENCE = { always: 0, risky: 1, never: 2 } as const;

/** What in a change loosens Arc's limits (N12.31): a more open terminal, a less strict approval, or a
 *  command added to the always-allowed ones. Removing commands never loosens. */
export function loosens(now: ArcSettings, patch: Partial<ArcSettings>): string[] {
  const out: string[] = [];
  if (patch.terminal_level && OPENNESS[patch.terminal_level] > OPENNESS[now.terminal_level]) out.push("terminal_level");
  if (patch.approval_mode && LENIENCE[patch.approval_mode] > LENIENCE[now.approval_mode]) out.push("approval_mode");
  if (patch.allow_commands?.some((c) => !now.allow_commands.includes(c))) out.push("allow_commands");
  return out;
}

/** A change in two: what a page may apply alone, and what loosens (only the app's confirmation applies it). */
export function splitLoosening(now: ArcSettings, patch: Partial<ArcSettings>): { alone: Partial<ArcSettings>; loosening: Partial<ArcSettings> } {
  const wide = new Set(loosens(now, patch));
  const pick = (keep: boolean) => Object.fromEntries(Object.entries(patch).filter(([k]) => wide.has(k) === keep)) as Partial<ArcSettings>;
  return { alone: pick(false), loosening: pick(true) };
}

type Split<L> = { alone: L[]; confirmed: L[] };
/** `widening`: the levels from the strictest to the widest. */
const split = (all: readonly string[], widening: readonly string[], now: string): Split<string> => {
  const at = widening.indexOf(now);
  return { alone: all.filter((l) => widening.indexOf(l) <= at), confirmed: all.filter((l) => widening.indexOf(l) > at) };
};

/** A level's choices: the current one and the stricter ones a page may set alone, and the wider ones only
 *  the app's own confirmation may set (N12.31: a page can only tighten). */
export function choices(key: "terminal_level", now: ArcSettings["terminal_level"]): Split<ArcSettings["terminal_level"]>;
export function choices(key: "approval_mode", now: ArcSettings["approval_mode"]): Split<ArcSettings["approval_mode"]>;
export function choices(key: "terminal_level" | "approval_mode", now: string): Split<string> {
  return key === "terminal_level" ? split(TERMINAL_LEVELS, ["ask", "protected", "open"], now) : split(APPROVAL_MODES, ["always", "risky", "never"], now);
}

export const NEEDS_APP = msg("This change needs Earendel’s app: it asks you to confirm it in its own window.");

/** The change the host holds for the person to confirm: 409 `{error: {code: "needs_confirmation"}, change_id}`. */
export function heldChange(e: unknown): string | undefined {
  if (!(e instanceof ApiError) || e.status !== 409 || e.code !== "needs_confirmation") return undefined;
  return str(obj(e.body).change_id);
}

const NOT_CONFIRMED = msg("Not changed: it was not confirmed.");

/** The app's own dialog for a held change: null when the person allowed it and the host applied it, else why
 *  not. The bridge rejects while another confirmation is open, without the host's key or for a malformed id. */
async function askApp(confirm: (id: string) => Promise<boolean>, id: string): Promise<string | null> {
  try {
    return (await confirm(id)) ? null : NOT_CONFIRMED;
  } catch {
    return COULD_NOT_ASK;
  }
}

/** Every open page hears what the host saved, wherever it was written (a page, the footer's reset or import). */
const saved = new Set<(a: ArcSettings) => void>();
const told = (a: ArcSettings) => {
  saved.forEach((f) => f(a));
  return a;
};

/** Arc's settings as the host has them, or null when it cannot say. */
export async function readArc(): Promise<ArcSettings | null> {
  try {
    return parseArc(await api().request<unknown>("GET", ARC_PATH));
  } catch {
    return null;
  }
}

/** Saves a change. The host holds a loosening one (409 `needs_confirmation`) until the person confirms it in
 *  the app's own dialog (`confirmChange`, N12.31). `saved` is the host's answer; `reason` why it was not applied. */
export async function writeArc(now: ArcSettings, patch: Partial<ArcSettings>): Promise<{ saved: ArcSettings | null; reason: string | null }> {
  const confirm = shellCall("confirmChange");
  if (loosens(now, patch).length && !confirm) return { saved: null, reason: NEEDS_APP };
  try {
    return { saved: told(parseArc(await api().request<unknown>("PATCH", ARC_PATH, patch))), reason: null };
  } catch (e) {
    const change = heldChange(e);
    if (!change) return { saved: null, reason: errorText(e) };
    if (!confirm) return { saved: null, reason: NEEDS_APP };
    const refused = await askApp(confirm, change);
    if (refused) return { saved: null, reason: refused };
    const applied = await readArc();
    return applied ? { saved: told(applied), reason: null } : { saved: null, reason: msg("Arc’s settings could not be read.") };
  }
}

/** A loosening change the host holds for the app's yes (a page's request, or «Allow always» on a command card):
 *  GET's `held`, each line in the host's own words. Held two minutes; a past one is not listed. */
export type HeldChange = { id: string; lines: { label: string; before: string; after: string }[] };

export function parseHeld(raw: unknown, now = Date.now()): HeldChange[] {
  return arr(obj(raw).held).flatMap((h) => {
    const o = obj(h);
    const id = str(o.change_id);
    if (!id || (num(o.expires_at) ?? 0) <= now) return [];
    const lines = arr(o.changes).map((c) => {
      const x = obj(c);
      return { label: str(x.label) ?? str(x.field) ?? "", before: str(x.before) ?? "", after: str(x.after) ?? "" };
    });
    return [{ id, lines }];
  });
}

export type ArcState = { data?: ArcSettings; held: HeldChange[]; missing: boolean; error?: string; loading: boolean };

/** Arc's settings from the host, and a save that keeps loosening behind the native confirmation. */
export function useArc() {
  const [state, setState] = useState<ArcState>({ held: [], missing: false, loading: true });
  useEffect(() => {
    let live = true;
    api()
      .request<unknown>("GET", ARC_PATH)
      .then((v) => live && setState({ data: parseArc(v), held: parseHeld(v), missing: false, loading: false }))
      .catch((e) => live && setState({ held: [], missing: isMissingRoute(e), error: isMissingRoute(e) ? undefined : errorText(e), loading: false }));
    const follow = (a: ArcSettings) => live && setState((s) => ({ ...s, data: a, missing: false, loading: false }));
    saved.add(follow);
    return () => {
      live = false;
      saved.delete(follow);
    };
  }, []);

  /** Shows the change at once, then the host's answer; back to before when it was not applied. */
  const save = useCallback(
    async (patch: Partial<ArcSettings>): Promise<string | null> => {
      const now = state.data;
      if (!now) return msg("Arc’s settings are not loaded yet.");
      if (!loosens(now, patch).length || shellCall("confirmChange")) setState((s) => ({ ...s, data: s.data && { ...s.data, ...patch } }));
      const r = await writeArc(now, patch);
      setState((s) => ({ ...s, data: r.saved ?? now }));
      return r.reason;
    },
    [state.data],
  );
  /** The app's own dialog for a held change; then the settings and the list as the host has them. */
  const confirmHeld = useCallback(async (id: string): Promise<string | null> => {
    const confirm = shellCall("confirmChange");
    if (!confirm) return NEEDS_APP;
    const refused = await askApp(confirm, id);
    try {
      const v = await api().request<unknown>("GET", ARC_PATH);
      setState((s) => ({ ...s, data: told(parseArc(v)), held: parseHeld(v) }));
    } catch (e) {
      return errorText(e);
    }
    return refused;
  }, []);
  return { ...state, save, confirmHeld };
}
