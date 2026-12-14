import type { PatchSettings, Settings } from "@/contract";
import { checked, hostKeeps, isKey, only, PREFS, save, usePrefs, type PrefKey, type PrefValues, type Spec } from "./prefs";
import { msg } from "@/i18n/i18n";

// The settings file, today's format (SettingsArchive in SettingsSections.swift):
// `{format, version: 1, settings: {UserDefaults key: value}, one_plan_per_round, arc}`.
// Some of today's keys now live in the chat API's settings: they are written from and read into v1,
// under today's names, so a file goes both ways between today's app and this one.

export const ARCHIVE_FORMAT = "earendel-settings";
/** Today's app writes the format in its own language. */
const FORMATS = [ARCHIVE_FORMAT, "earendel-impostazioni"];

/** What the host keeps outside the chat API (its own routes save it; progress file, gap B.1–B.2). */
export type HostChoices = { one_plan_per_round?: boolean; arc?: Record<string, unknown> };

/** «Consenti sempre» stays this Mac's: a file never adds commands to it. */
const withoutAllowed = (arc: Record<string, unknown>) => Object.fromEntries(Object.entries(arc).filter(([k]) => k !== "allow_commands"));

const LOCALE = { it: "it-IT", en: "en-US" } as const;

/** Today's keys for what v1 keeps. */
/** Who the person is: the host's `person` since 1.12.0, today's keys in the file. */
const PERSON = [
  ["EarendelPersonName", "name"],
  ["EarendelCallName", "call_name"],
  ["EarendelAbout", "about"],
  ["EarendelProjectsFolder", "projects_folder"],
] as const;

function fromV1(s: Settings): Record<string, unknown> {
  const out: Record<string, unknown> = {
    EarendelAppearance: s.appearance,
    chatLocale: s.language === "it" ? LOCALE.it : LOCALE.en,
    EarendelToolView: s.tool_calls === "technical" ? "technical" : "product",
    EarendelVoiceReadAloud: s.voice.enabled,
  };
  if (s.voice.voice) out.EarendelVoiceName = s.voice.voice;
  for (const [key, field] of PERSON) if (s.person[field]) out[key] = s.person[field];
  return out;
}

/** The v1 change a file's keys ask for; unknown values are left out. */
function toV1(settings: Record<string, unknown>, now?: Settings): PatchSettings {
  const p: PatchSettings = {};
  const { EarendelAppearance: a, chatLocale: l, EarendelToolView: tv, EarendelVoiceReadAloud: ra, EarendelVoiceName: vn } = settings;
  if (a === "system" || a === "light" || a === "dark") p.appearance = a;
  if (l === LOCALE.it || l === LOCALE.en) p.language = l === LOCALE.it ? "it" : "en";
  if (tv === "technical" || tv === "product") p.tool_calls = tv === "technical" ? "technical" : "simple";
  if (now && (typeof ra === "boolean" || typeof vn === "string")) {
    p.voice = { ...now.voice, ...(typeof ra === "boolean" ? { enabled: ra } : {}), ...(typeof vn === "string" ? { voice: vn } : {}) };
  }
  const person = Object.fromEntries(PERSON.filter(([key]) => typeof settings[key] === "string").map(([key, field]) => [field, settings[key] as string]));
  if (now && Object.keys(person).length) p.person = { ...now.person, ...person };
  return p;
}

/** The file: this window's choices, v1's under today's names, and the host's part when it could be read. */
export function exportArchive(v1?: Settings | null, host: HostChoices = {}): string {
  const values = usePrefs.getState().values;
  const own = Object.fromEntries((Object.keys(values) as PrefKey[]).filter((k) => (PREFS[k] as Spec).travels !== false).map((k) => [k, values[k]]));
  const all: Record<string, unknown> = { ...own, ...(v1 ? fromV1(v1) : {}) };
  const settings = Object.fromEntries(Object.keys(all).sort().map((k) => [k, all[k]]));
  const file: Record<string, unknown> = { format: ARCHIVE_FORMAT, version: 1, settings };
  if (host.one_plan_per_round !== undefined) file.one_plan_per_round = host.one_plan_per_round;
  if (host.arc) file.arc = withoutAllowed(host.arc);
  return JSON.stringify(file, null, 2);
}

export type ImportResult = { refused: string } | { applied: number; v1: PatchSettings; host: HostChoices; prefs: PrefValues };

/** Applies this window's listed keys with the right type; anything else in the file is left out. The v1 part,
 *  the choices the host keeps in /preferences (`prefs`, not yet counted) and the rest of the host's part come
 *  back for the caller to save. */
export function applyArchive(text: string, now?: Settings | null): ImportResult {
  const refused = { refused: msg("This file is not an export of Earendel’s settings.") };
  let file: unknown;
  try {
    file = JSON.parse(text);
  } catch {
    return refused;
  }
  if (typeof file !== "object" || file === null) return refused;
  const { format, settings, one_plan_per_round, arc } = file as Record<string, unknown>;
  if (!FORMATS.includes(format as string) || typeof settings !== "object" || settings === null || Array.isArray(settings)) return refused;
  let applied = 0;
  const next = { ...usePrefs.getState().values };
  const prefs: PrefValues = {};
  for (const [k, raw] of Object.entries(settings)) {
    if (!isKey(k) || (PREFS[k] as Spec).travels === false) continue;
    const v = checked(k, raw);
    if (v === undefined) continue;
    if (hostKeeps(k)) {
      prefs[k] = v;
      continue;
    }
    next[k] = v;
    applied++;
  }
  save(only(next));
  const v1 = toV1(settings as Record<string, unknown>, now ?? undefined);
  applied += Object.keys(v1).length;
  const host: HostChoices = {};
  if (typeof one_plan_per_round === "boolean") host.one_plan_per_round = one_plan_per_round;
  if (typeof arc === "object" && arc !== null && !Array.isArray(arc)) host.arc = withoutAllowed(arc as Record<string, unknown>);
  return { applied, v1, host, prefs };
}
