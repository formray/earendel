import type { PromptItem } from "@/contract";
import type { VariableField, VariableValue } from "./chatVariables";

// The composer's commands as today's (MessageInput.svelte, Commands/*.svelte): «/» lists the commands, the
// Prompts and the Skills; «#» the knowledge; «$» the Skills. A prompt's text replaces the «/word», its tags
// are filled in the page, and its own {{variables}} wait for the Input Variables form.

export type TriggerChar = "/" | "#" | "$";

/** The «/», «#» or «$» word the caret is in: today's suggestion starts at the line's start or after a space. */
export interface Trigger {
  char: TriggerChar;
  start: number;
  q: string;
}

export function triggerQuery(text: string, caret: number): Trigger | null {
  const before = text.slice(0, caret);
  const m = /(^|\s)([/#$])(\S*)$/.exec(before);
  if (!m) return null;
  const q = m[3]!;
  return { char: m[2] as TriggerChar, start: before.length - q.length - 1, q };
}

/** The text with the trigger word replaced by `insert`, and where the caret goes (just after it). */
export function replaceTrigger(text: string, t: Trigger, insert: string): { text: string; caret: number } {
  const end = t.start + 1 + t.q.length;
  return { text: text.slice(0, t.start) + insert + text.slice(end), caret: t.start + insert.length };
}

/**
 * Today's «/» commands in today's order (SlashCommands.svelte 54-70), matched on their start. Fork and Status
 * only on a chat with messages (MessageInput.svelte 1465-1468); Model and Settings always. Temporary waits for
 * the host's ephemeral chat (S2, 1.39.0); Compact is not listed because compaction is off today
 * (host chat_context.rs:153 pins `chat.context_compaction.enable` to false), so today's list hides it too.
 */
export const SLASH_COMMANDS = ["temporary", "fork", "status", "model", "settings"] as const;
export type SlashCommand = (typeof SLASH_COMMANDS)[number];
/** Temporary only on a new chat, on a host that has them (1.39.0); Fork and Status on a chat with messages. */
export interface CommandScope {
  temporary?: boolean;
  fork: boolean;
  status: boolean;
}
export const matchingCommands = (q: string, scope: CommandScope = { fork: false, status: false }): SlashCommand[] =>
  SLASH_COMMANDS.filter((c) => (c === "fork" || c === "status" || c === "temporary" ? !!scope[c] : true) && c.startsWith(q.toLowerCase()));

// --- The person's Prompts in «/» (Commands/SlashCommands.svelte 72-74; host 1.37.0 GET /prompts) -------------

export type { PromptItem, PromptList, SkillItem, SkillList } from "@/contract";

/** Today's filteredPrompts: the command contains the letters, by name. */
export const matchingPrompts = (prompts: PromptItem[], q: string): PromptItem[] =>
  prompts.filter((p) => p.command.toLowerCase().includes(q.toLowerCase())).sort((a, b) => a.name.localeCompare(b.name));

// --- Status: the chat's context usage (MessageInput.svelte 446-523) ------------------------------------------

/** Today's estimateTokens: a quarter of the characters, at least one for anything not empty. */
export const estimateTokens = (value: unknown): number => {
  if (value == null || value === "") return 0;
  const s = typeof value === "string" ? value : JSON.stringify(value);
  return Math.max(1, Math.floor(s.length / 4));
};

export interface CountedMessage {
  text: string;
  /** Everything else the message carries (tool calls, files): counted as its JSON, as today. */
  extra?: unknown;
  usage?: { prompt_tokens?: number | null; cached_tokens?: number | null; completion_tokens?: number | null } | null;
}

/**
 * Today's local context usage with compaction off: the last answer's counted tokens plus an estimate of what came
 * after it, or an estimate of the whole branch when no answer was counted. Null on an empty branch.
 */
export function contextUsage(branch: CountedMessage[]): number | null {
  if (!branch.length) return null;
  const estimate = (ms: CountedMessage[]) => ms.reduce((n, m) => n + 4 + estimateTokens(m.text) + estimateTokens(m.extra), 0);
  for (let i = branch.length - 1; i >= 0; i--) {
    const u = branch[i]!.usage;
    const counted = (u?.prompt_tokens ?? 0) + (u?.cached_tokens ?? 0) + (u?.completion_tokens ?? 0);
    if (counted) return counted + estimate(branch.slice(i + 1));
  }
  return estimate(branch);
}

/** Today's formatTokenCount: 950, 1.2k, 12k, 1.5m. */
export function formatTokens(n: number): string {
  const trim = (v: number) => (v >= 10 ? String(Math.round(v)) : v.toFixed(1).replace(/\.0$/, ""));
  if (n >= 1_000_000) return `${trim(n / 1_000_000)}m`;
  if (n >= 1_000) return `${trim(n / 1_000)}k`;
  return String(n);
}

// --- A prompt's {{variables}} (utils/index.ts: extractInputVariables, parseVariableDefinition) ---------------

/** Splits on `delimiter` outside quotes and brackets (today's splitProperties). */
function splitProperties(str: string, delimiter: string): string[] {
  const out: string[] = [];
  let current = "";
  let depth = 0;
  let inString = false;
  let escape = false;
  for (const ch of str) {
    if (escape) {
      current += ch;
      escape = false;
      continue;
    }
    if (ch === "\\") {
      current += ch;
      escape = true;
      continue;
    }
    if (ch === '"') {
      inString = !inString;
      current += ch;
      continue;
    }
    if (!inString) {
      if (ch === "{" || ch === "[") depth++;
      else if (ch === "}" || ch === "]") depth--;
      if (ch === delimiter && depth === 0) {
        out.push(current.trim());
        current = "";
        continue;
      }
    }
    current += ch;
  }
  if (current.trim()) out.push(current.trim());
  return out;
}

function parseJsonValue(value: string): unknown {
  if (value.startsWith('"') && value.endsWith('"')) return value.slice(1, -1);
  if (/^[[{]/.test(value)) {
    try {
      return JSON.parse(value);
    } catch {
      return value;
    }
  }
  return value;
}

function parseDefinition(definition: string): Record<string, unknown> {
  const [first = "", ...rest] = splitProperties(definition, ":");
  const props: Record<string, unknown> = { type: first.startsWith("type=") ? first.slice(5) : first };
  for (const part of rest) {
    const p = part.trim();
    if (!p) continue;
    const eq = splitProperties(p, "=");
    if (eq.length === 1) {
      if (eq[0]!.trim()) props[eq[0]!.trim()] = true;
      continue;
    }
    const [name, ...value] = eq;
    if (name) props[name.trim()] = parseJsonValue(value.join("=").trim());
  }
  return props;
}

const num = (v: unknown) => (typeof v === "number" || typeof v === "string" ? v : undefined);

/** The form's fields for a text's `{{key}}` and `{{key | type:prop=value…}}`, in order, each key once. */
export function promptFields(text: string): VariableField[] {
  const defs = new Map<string, Record<string, unknown>>();
  for (const m of text.matchAll(/{{\s*([^|}\s]+)\s*\|\s*([^}]+)\s*}}/g)) defs.set(m[1]!.trim(), parseDefinition(m[2]!.trim()));
  for (const m of text.matchAll(/{{\s*([^|}\s]+)\s*}}/g)) if (!defs.has(m[1]!.trim())) defs.set(m[1]!.trim(), { type: "text" });
  return [...defs].map(([key, d]) => {
    const f: VariableField = { key, type: String(d.type || "text"), required: d.required === true || d.required === "true" };
    if (typeof d.label === "string") f.label = d.label;
    if (typeof d.placeholder === "string") f.placeholder = d.placeholder;
    if (typeof d.default === "string" || typeof d.default === "number" || typeof d.default === "boolean") f.default = d.default;
    if (Array.isArray(d.options)) f.options = d.options.map(String);
    for (const k of ["min", "max", "step"] as const) if (num(d[k]) !== undefined) f[k] = num(d[k]);
    for (const k of ["minlength", "maxlength"] as const) if (d[k] !== undefined && Number.isFinite(Number(d[k]))) f[k] = Number(d[k]);
    return f;
  });
}

/** Today's replaceVariables: each `{{key}}` or `{{key | …}}` with a value becomes that value. */
export function replaceVariables(text: string, values: Record<string, VariableValue>): string {
  return text.replace(/{{\s*([^|}]+)(?:\|[^}]*)?\s*}}/g, (match, name: string) => {
    const key = name.trim();
    return Object.prototype.hasOwnProperty.call(values, key) ? String(values[key]) : match;
  });
}

// --- A prompt's tags (MessageInput.svelte: textVariableHandler) -----------------------------------------------

export interface TagContext {
  now: Date;
  /** The app's language as today's locale («en-US», «it-IT»). */
  language: string;
  person: { name?: string; email?: string; bio?: string; gender?: string; birth_date?: string };
  clipboard: () => Promise<string | null>;
  location: () => Promise<string | null>;
}

const pad = (n: number) => String(n).padStart(2, "0");
const date = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const time = (d: Date) => d.toTimeString().split(" ")[0]!;
const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** Today's getAge: whole years from a «YYYY-MM-DD» date to `now`. */
export function ageOn(birth: string, now: Date): string {
  const b = new Date(birth);
  let age = now.getFullYear() - b.getFullYear();
  const m = now.getMonth() - b.getMonth();
  if (m < 0 || (m === 0 && now.getDate() < b.getDate())) age--;
  return String(age);
}

/**
 * Fills a prompt's tags as today: the clipboard (CRLF as LF; left as it is when it cannot be read), the place
 * (LOCATION_UNKNOWN when refused), the person's fields (the name «User» when empty; the others are left as tags
 * when empty, so the form asks for them), the language and the clock. Returns the text and what could not be read.
 */
export async function fillTags(text: string, ctx: TagContext): Promise<{ text: string; failed: ("clipboard" | "location")[] }> {
  const failed: ("clipboard" | "location")[] = [];
  if (text.includes("{{CLIPBOARD}}")) {
    const clip = await ctx.clipboard().catch(() => null);
    if (clip == null) failed.push("clipboard");
    else text = text.replaceAll("{{CLIPBOARD}}", clip.replaceAll("\r\n", "\n"));
  }
  if (text.includes("{{USER_LOCATION}}")) {
    const place = await ctx.location().catch(() => null);
    if (place == null) failed.push("location");
    text = text.replaceAll("{{USER_LOCATION}}", place ?? "LOCATION_UNKNOWN");
  }
  const p = ctx.person;
  text = text.replaceAll("{{USER_NAME}}", p.name || "User");
  const own: [string, string | undefined][] = [
    ["{{USER_EMAIL}}", p.email],
    ["{{USER_BIO}}", p.bio],
    ["{{USER_GENDER}}", p.gender],
    ["{{USER_BIRTH_DATE}}", p.birth_date],
    ["{{USER_AGE}}", p.birth_date ? ageOn(p.birth_date, ctx.now) : undefined],
  ];
  for (const [tag, value] of own) if (value) text = text.replaceAll(tag, value);
  const d = ctx.now;
  return {
    text: text
      .replaceAll("{{USER_LANGUAGE}}", ctx.language)
      .replaceAll("{{CURRENT_DATE}}", date(d))
      .replaceAll("{{CURRENT_TIME}}", time(d))
      .replaceAll("{{CURRENT_DATETIME}}", `${date(d)} ${time(d)}`)
      .replaceAll("{{CURRENT_TIMEZONE}}", Intl.DateTimeFormat().resolvedOptions().timeZone)
      .replaceAll("{{CURRENT_WEEKDAY}}", WEEKDAYS[d.getDay()]!),
    failed,
  };
}
