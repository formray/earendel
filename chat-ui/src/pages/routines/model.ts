import { translate, type Lang } from "@/i18n/i18n";
import type { Routine, RoutineList, RoutineRun, Schedule } from "./api";

/** The editor's frequency menu, in order. */
export const FREQUENCIES = [
  { id: "daily", label: "Every day" },
  { id: "weekdays", label: "Monday to Friday" },
  { id: "weekly", label: "Every week" },
  { id: "hours", label: "Every few hours" },
] as const;
export type Frequency = (typeof FREQUENCIES)[number]["id"];

/** Monday first, as the host counts (0 = Monday). */
export const WEEKDAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/** What the editor holds; `scheduleOf` turns it into the host's schedule. */
export type Plan = { kind: Frequency; minute: number; weekday: number; hours: number };

/** Ready-made routines (RoutinesView.swift `RoutineTemplate.all`): each fills the editor; the project stays the person's choice. */
export const TEMPLATES: { name: string; request: string; plan: Plan; monitor?: string }[] = [
  { name: "Tests every morning", request: "Run the project’s tests. If any fail, find the cause and fix it, then tell me what you changed.", plan: { kind: "weekdays", minute: 8 * 60, weekday: 0, hours: 2 } },
  { name: "Summary of the day’s changes", request: "Summarize in a few lines what changed today in the project’s files and what is left to do. Do not change any files.", plan: { kind: "weekdays", minute: 18 * 60, weekday: 0, hours: 2 } },
  { name: "Notify if test results change", request: "The test results have changed: tell me which tests changed and why, without changing any files.", plan: { kind: "hours", minute: 9 * 60, weekday: 0, hours: 2 }, monitor: "python3 -m unittest" },
  { name: "Notify if files change", request: "The list of the project’s files has changed: tell me what was added, removed or changed, without changing any files.", plan: { kind: "hours", minute: 9 * 60, weekday: 0, hours: 1 }, monitor: "ls -lR" },
  { name: "Open TODOs", request: "List the TODOs and FIXMEs in the project’s code with file and line, most important first. Do not change any files.", plan: { kind: "weekly", minute: 9 * 60, weekday: 0, hours: 2 } },
  { name: "Friday cleanup", request: "Look for duplicated or unused code and remove only what is safe to remove, with the tests passing before and after. Tell me what you removed.", plan: { kind: "weekly", minute: 16 * 60, weekday: 4, hours: 2 } },
];

/** «9», «09:30», «9.30» → minutes after midnight; `null` when it is not a time. */
export function minuteOf(text: string): number | null {
  const parts = text.trim().split(/[:.]/);
  if (parts.length < 1 || parts.length > 2 || !parts.every((p) => /^\d{1,2}$/.test(p))) return null;
  const hour = Number(parts[0]);
  const minute = parts.length === 2 ? Number(parts[1]) : 0;
  return hour < 24 && minute < 60 ? hour * 60 + minute : null;
}

export const clock = (minute: number) => `${String(Math.floor(minute / 60)).padStart(2, "0")}:${String(minute % 60).padStart(2, "0")}`;

export function scheduleOf(p: Plan): Schedule {
  if (p.kind === "hours") return { kind: "hours", hours: Math.min(168, Math.max(1, Math.round(p.hours) || 1)) };
  if (p.kind === "weekly") return { kind: "weekly", weekday: p.weekday, time: clock(p.minute) };
  return { kind: p.kind, time: clock(p.minute) };
}

export function planOf(s: Schedule): Plan {
  const plan: Plan = { kind: s.kind, minute: 9 * 60, weekday: 0, hours: 2 };
  if (s.kind === "hours") return { ...plan, hours: s.hours };
  const minute = minuteOf(s.time) ?? plan.minute;
  return s.kind === "weekly" ? { ...plan, minute, weekday: s.weekday } : { ...plan, minute };
}

/** «today at 09:00», «tomorrow at 09:00», «Friday 6 November at 18:00» (the year only when not this one). */
export function when(lang: Lang, seconds: number, now = new Date()): string {
  const d = new Date(seconds * 1000);
  const time = clock(d.getHours() * 60 + d.getMinutes());
  const shifted = (days: number) => {
    const x = new Date(now);
    x.setDate(now.getDate() + days);
    return x.toDateString();
  };
  if (d.toDateString() === now.toDateString()) return translate(lang, "today at {time}", { time });
  if (d.toDateString() === shifted(1)) return translate(lang, "tomorrow at {time}", { time });
  if (d.toDateString() === shifted(-1)) return translate(lang, "yesterday at {time}", { time });
  const date = new Intl.DateTimeFormat(lang === "it" ? "it-IT" : "en-GB", {
    weekday: "long",
    day: "numeric",
    month: "long",
    ...(d.getFullYear() === now.getFullYear() ? {} : { year: "numeric" }),
  })
    .format(d)
    .replace(",", "");
  return translate(lang, "{date} at {time}", { date, time });
}

export const OUTCOMES: Record<string, string> = {
  running: "Running",
  verified: "Verified",
  reserved: "Delivered with reservations",
  delivered: "Delivered",
  answered: "Answered in the chat",
  failed: "Failed",
  stopped: "Stopped",
  cancelled: "Cancelled",
  not_started: "Not started",
  unchanged: "No change",
};

const DETAILS: Record<string, string> = {
  app_not_open: "Earendel was not open",
  app_could_not_start: "the chat did not open",
  timeout: "over six hours",
  expired: "the request expired without an answer",
  baseline: "first reading saved",
};

export const outcomeName = (lang: Lang, code: string) => translate(lang, OUTCOMES[code] ?? "Unknown");

function detail(lang: Lang, code: string | null | undefined): string | null {
  if (!code) return null;
  if (code.startsWith("monitor_failed: ")) return translate(lang, "the check command did not answer ({reason})", { reason: code.slice("monitor_failed: ".length) });
  return DETAILS[code] ? translate(lang, DETAILS[code]) : null;
}

/** «Failed · today at 08:00 · run by hand · late · why». */
export function runLine(lang: Lang, run: RoutineRun, now = new Date()): string {
  const parts = [outcomeName(lang, run.outcome), when(lang, run.started ?? run.due, now)];
  if (run.manual) parts.push(translate(lang, "run by hand"));
  if (run.late) parts.push(translate(lang, "late"));
  const why = detail(lang, run.detail);
  if (why) parts.push(why);
  return parts.join(" · ");
}

/** The page asks the host again soon while a run waits, runs, or its last outcome is still «running». */
export function needsWatch(list: RoutineList): boolean {
  return !!list.running || !!list.starting || list.routines.some((r) => !!r.pending || r.last_run?.outcome === "running");
}

/** The list right after a save: the host's routine in place of the one with its id, or at the end. */
export function afterSave(list: Routine[], saved: Routine | undefined): Routine[] {
  if (!saved) return list;
  return list.some((r) => r.id === saved.id) ? list.map((r) => (r.id === saved.id ? saved : r)) : [...list, saved];
}

const FAILURES: Record<string, string> = {
  invalid_routine_name: "Write a name (at most 80 characters).",
  invalid_routine_request: "Write the request to repeat.",
  invalid_project: "Choose an existing project.",
  project_missing: "Choose an existing project.",
  invalid_schedule_time: "The time is not valid.",
  invalid_schedule_hours: "Choose from 1 to 168 hours.",
  too_many_routines: "This project already has 50 routines.",
  routine_missing: "The routine no longer exists.",
  invalid_monitor_command: "The check command goes on a single line, at most 500 characters.",
  invalid_routine_notes: "Notes can have at most 2000 characters.",
};

export const failure = (lang: Lang, reason: string | undefined) => translate(lang, FAILURES[reason ?? ""] ?? "It could not be saved. Try again shortly.");

export const ROUTINE_DATA_STRINGS = [
  ...FREQUENCIES.map((f) => f.label),
  ...WEEKDAYS,
  ...TEMPLATES.flatMap((t) => [t.name, t.request]),
  ...Object.values(OUTCOMES),
  ...Object.values(DETAILS),
  ...Object.values(FAILURES),
  "Unknown",
  "today at {time}",
  "tomorrow at {time}",
  "yesterday at {time}",
  "{date} at {time}",
  "the check command did not answer ({reason})",
  "run by hand",
  "late",
  "It could not be saved. Try again shortly.",
];

/** The editor's project list: a name more than one project shares gets the end of its id, so each row can be told apart. */
export function distinctNames(projects: { id: string; name: string }[]): { id: string; label: string }[] {
  const count = new Map<string, number>();
  for (const p of projects) count.set(p.name, (count.get(p.name) ?? 0) + 1);
  return projects.map((p) => ({ id: p.id, label: (count.get(p.name) ?? 0) > 1 ? `${p.name} · ${p.id.slice(-6)}` : p.name }));
}
