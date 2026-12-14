import { translate, type Lang } from "@/i18n/i18n";

/**
 * The presentation's pure part (Onboarding.swift): the steps and Arc's questions, the answers, the walk
 * (Continue, Back, Edit from the summary), the summary's words and the greeting (the host writes the
 * memory lines).
 */
export const STEPS = ["name", "accent", "theme", "layout", "apps", "language", "about", "folder", "voice", "summary"] as const;
export type StepName = (typeof STEPS)[number];

export const QUESTIONS: Record<StepName, string> = {
  name: "Hi, I’m Arc. I work on this Mac, even without the internet. What’s your name, and what should I call you?",
  accent: "Pick a color: I use it for buttons, links and selection. You see it right away.",
  theme: "Light, dark, or same as the Mac?",
  layout: "How do you want the window? You can change it any time from the bar at the top.",
  apps: "Do you want to connect the apps you use? I can look at the apps and tools installed on this Mac to suggest what to connect. I read only the names, and nothing leaves the Mac.",
  language: "Which language should I answer in?",
  about: "What do you do, and what do you want to do with Earendel? One or two lines are enough.",
  folder: "Where do you keep your projects? I start from there when you open one.",
  voice: "Do you want voice? I read answers aloud and you can dictate messages. All on the Mac.",
  summary: "Here is what I understood. You can change any line before saving.",
};

export const LABELS: Record<StepName, string> = {
  name: "Name",
  accent: "Color",
  theme: "Theme",
  layout: "Window",
  apps: "Connected apps",
  language: "Language",
  about: "What you do",
  folder: "Projects folder",
  voice: "Voice",
  summary: "Summary",
};

export const THEMES = [
  { id: "system", label: "Same as the Mac" },
  { id: "light", label: "Light" },
  { id: "dark", label: "Dark" },
] as const;
export type Theme = (typeof THEMES)[number]["id"];

export const LAYOUTS = [
  { id: "simple", label: "Simple", about: "Sessions and chat, to talk with Arc." },
  { id: "develop", label: "Develop", about: "Sessions, chat, the right panel and a full-width terminal at the bottom." },
  { id: "focus", label: "Focus", about: "Only the chat; the sessions reopen from the bar." },
] as const;
export type Layout = (typeof LAYOUTS)[number]["id"];

/** What the person chose. `folder` and `voice` stay null until chosen. */
export type Answers = {
  name: string;
  callName: string;
  accent: string;
  theme: Theme;
  layout: Layout;
  language: Lang;
  about: string;
  folder: string | null;
  voice: boolean | null;
  /** The connected services' titles, as the host last said (for the summary only, never saved). */
  connected: string[];
};

export const emptyAnswers = (): Answers => ({ name: "", callName: "", accent: "", theme: "dark", layout: "simple", language: "it", about: "", folder: null, voice: null, connected: [] });

export const ABOUT_LIMIT = 200;

/** One line, spaces folded, at most `limit` characters. */
export const oneLine = (text: string, limit: number) => text.replace(/\s+/g, " ").trim().slice(0, limit);

/** The name Arc uses: the one asked for, else the name. */
export const addressed = (a: Answers) => a.callName.trim() || a.name.trim();

/** `~/Code` for a folder in the home folder. */
export const displayPath = (path: string, home: string) => (path === home ? "~" : path.startsWith(home + "/") ? "~" + path.slice(home.length) : path);

export const shownSteps = (voice: boolean): StepName[] => STEPS.filter((s) => s !== "voice" || voice);

export type Flow = { steps: StepName[]; index: number; answers: Answers; editing: boolean; beforeEdit: Answers | null };

export const start = (voice: boolean, answers: Answers): Flow => ({ steps: shownSteps(voice), index: 0, answers, editing: false, beforeEdit: null });

const last = (f: Flow) => f.steps.length - 1;
export const stepOf = (f: Flow) => f.steps[f.index]!;

/** Only the name needs something; the rest has a default or may stay empty. */
export const canContinue = (f: Flow) => stepOf(f) !== "name" || !!f.answers.name.trim();

/** Continue: the next step; after an Edit, back to the summary. */
export function next(f: Flow): Flow {
  if (!canContinue(f)) return f;
  if (f.editing) return { ...f, editing: false, beforeEdit: null, index: last(f) };
  return { ...f, index: Math.min(f.index + 1, last(f)) };
}

/** Back: the step before; during an Edit, the summary with the answer as it was. */
export function back(f: Flow): Flow {
  if (f.editing) return { ...f, answers: f.beforeEdit ?? f.answers, editing: false, beforeEdit: null, index: last(f) };
  return { ...f, index: Math.max(0, f.index - 1) };
}

export function edit(f: Flow, step: StepName): Flow {
  const at = f.steps.indexOf(step);
  if (stepOf(f) !== "summary" || step === "summary" || at < 0) return f;
  return { ...f, index: at, editing: true, beforeEdit: f.answers };
}

/** «2 of 8»: the question steps only. */
export const progress = (f: Flow): [number, number] => [Math.min(f.index + 1, last(f)), last(f)];

/** The summary's words for one answer. */
export function answersText(lang: Lang, a: Answers, step: StepName, accents: { id: string; name: string }[], home: string): string {
  const say = (s: string, v?: Record<string, string>) => translate(lang, s, v);
  const name = a.name.trim();
  const call = a.callName.trim();
  const about = oneLine(a.about, ABOUT_LIMIT);
  switch (step) {
    case "name":
      return !name ? say("Not given") : !call || call === name ? name : say("{name}, {call} to Arc", { name, call });
    case "accent":
      return say(accents.find((x) => x.id === a.accent)?.name ?? a.accent);
    case "theme":
      return say(THEMES.find((x) => x.id === a.theme)!.label);
    case "layout":
      return say(LAYOUTS.find((x) => x.id === a.layout)!.label);
    case "apps":
      return a.connected.length ? a.connected.join(", ") : say("None for now");
    case "language":
      return a.language === "en" ? say("English") : "Italiano";
    case "about":
      return about || say("Not given");
    case "folder":
      return a.folder ? displayPath(a.folder, home) : say("Not given");
    case "voice":
      return a.voice === null ? say("Not chosen") : a.voice ? say("Yes, reading aloud and dictation") : say("No");
    case "summary":
      return "";
  }
}

/** The fixed last line, in the answer's language, when no model answers in time. */
export function fixedGreeting(a: Answers): string {
  const name = addressed(a);
  if (a.language === "en") return name ? `Nice to meet you, ${name}. I'm ready when you are.` : "Nice to meet you. I'm ready when you are.";
  return name ? `Piacere, ${name}. Quando vuoi, sono qui.` : "Piacere di conoscerti. Quando vuoi, sono qui.";
}

/** A model's reply made safe to show: one line, no markup or quotes, 4 to 160 characters; else null. */
export function cleanGreeting(reply: string): string | null {
  const after = reply.includes("</think>") ? reply.slice(reply.indexOf("</think>") + "</think>".length) : reply;
  const line = after.split("\n").map((l) => l.trim()).find(Boolean) ?? "";
  const text = line.replace(/^["“”«»*_#` ]+|["“”«»*_#` ]+$/g, "");
  return text.length >= 4 && text.length <= 160 && !text.includes("<") ? text : null;
}

export const ONBOARDING_DATA_STRINGS = [
  ...Object.values(QUESTIONS),
  ...Object.values(LABELS),
  ...THEMES.map((t) => t.label),
  ...LAYOUTS.flatMap((l) => [l.label, l.about]),
  "Not given",
  "{name}, {call} to Arc",
  "None for now",
  "English",
  "Not chosen",
  "Yes, reading aloud and dictation",
  "No",
];
