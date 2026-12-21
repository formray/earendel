import { create } from "zustand";
import { ApiError } from "@/api/client";
import type { ChatEvent } from "@/contract";
import { api, errorText, followAppEvents, toast, useStore } from "@/state/store";
import { DEFAULT_CUSTOM_ACCENT, isHexColor } from "./look";

// The person's own choices under today's UserDefaults keys (same names, so a file exported by today's app
// imports here). Settings the chat API keeps (language, light or dark, tool calls, avatar picture, voice) live
// in its `/settings`; Arc's job settings in the host's arc-settings.json. This store is the one adapter for the
// rest: the choices the shell and the host read without this page in the host's `/preferences` (gap B.4,
// protocol 1.21.0); the others in the browser's storage, and in the host's too as soon as its answer carries them.

type Kind = "string" | "number" | "bool" | "strings" | "map";
export type Value = string | number | boolean | string[] | Record<string, string>;

export type Spec<T extends Value = Value> = {
  kind: Kind;
  standard: T;
  /** The values a person can choose; anything else is refused. */
  choices?: readonly T[];
  /** The longest text (default 1000 characters): the host keeps some longer ones. */
  max?: number;
  /** A size's least and greatest value: a number outside is brought inside, as today's app clamps it. */
  range?: readonly [number, number];
  /** Travels in the settings file. The terminal's variables never do: a file from elsewhere must not
   *  choose what the person's shell runs. */
  travels?: false;
};

const choice = <T extends string | number>(kind: "string" | "number", standard: T, choices: readonly T[]): Spec<T> & { choices: readonly T[] } => ({ kind, standard, choices });
const text = (standard = ""): Spec<string> => ({ kind: "string", standard });
const flag = (standard: boolean): Spec<boolean> => ({ kind: "bool", standard });
const size = (standard: number, range: readonly [number, number]): Spec<number> => ({ kind: "number", standard, range });
const list = (): Spec<string[]> => ({ kind: "strings", standard: [] });

export const NOTICES = ["approval", "needsAnswer", "replyReady", "failed", "background"] as const;
export type Notice = (typeof NOTICES)[number];

export const PREFS = {
  // General. The language the person chose, «Like the Mac» included; v1 keeps the resolved it or en.
  EarendelLanguage: { ...choice("string", "system", ["system", "it", "en"] as const), travels: false },
  EarendelPersonAvatar: choice("string", "initials", ["initials", "image"] as const),
  EarendelPersonInitials: text(),
  EarendelArcAvatar: choice("string", "circle", ["circle", "particles"] as const),
  notifyWhenArcFinishes: flag(true),
  keepMacAwakeWhileArcWorks: flag(true),
  // Appearance
  EarendelTheme: choice("string", "earendel", ["earendel", "helix", "caldera", "notte", "carta", "ardesia", "catppuccin", "solarized", "everforest", "nord", "rosepine", "tokyonight", "one"] as const),
  EarendelHighContrast: flag(false),
  EarendelAccent: choice("string", "earendel", ["earendel", "indigo", "sage", "plum", "graphite", "orange", "coral", "raspberry", "gold", "custom"] as const),
  EarendelCustomAccent: text(DEFAULT_CUSTOM_ACCENT),
  EarendelInterfaceFont: choice("string", "system", ["system", "rounded", "serif", "avenir", "charter"] as const),
  // 110 % unless chosen (Giuseppe, 2026-12-04: «100 è tutto piccolissimo»); a chosen 100 stays, as any choice.
  EarendelInterfaceScale: choice("number", 110, [90, 100, 110, 125, 150, 175] as const),
  EarendelChatTextSize: choice("number", 100, [85, 100, 115, 130, 150] as const),
  EarendelLineSpacing: choice("string", "normal", ["tight", "normal", "airy"] as const),
  EarendelCodeFont: choice("string", "sfMono", ["sfMono", "menlo", "monaco", "courier"] as const),
  EarendelCodeSize: choice("number", 14, [12, 13, 14, 15, 16, 18] as const),
  EarendelDensity: choice("string", "comfortable", ["comfortable", "compact"] as const),
  EarendelComposerStyle: choice("string", "claude", ["claude", "codex"] as const),
  EarendelChatWidth: choice("string", "medium", ["narrow", "medium", "full"] as const),
  // Reasoning by default, folded, as 0.5 (Open WebUI) shows it (6c, rc.1 3.14); Normal shows the same closed line (rc.5 3.14).
  EarendelTranscriptView: choice("string", "reasoning", ["normal", "reasoning", "detailed"] as const),
  EarendelReasoningOpen: flag(false),
  EarendelDiffView: choice("string", "open", ["open", "closed", "hidden"] as const),
  EarendelReduceMotion: flag(false),
  EarendelViewMode: choice("string", "simple", ["simple", "advanced"] as const),
  // The first-start screen's sky (SetupModel.swift `SetupSky`; Orbite is not an option)
  EarendelSetupSky: choice("string", "nebulosa", ["nebulosa", "polvere"] as const),
  // Notifications, one per kind (approvals and questions off unless chosen, as today)
  "EarendelNotify.approval": flag(false),
  "EarendelNotify.needsAnswer": flag(false),
  "EarendelNotify.replyReady": flag(true),
  "EarendelNotify.failed": flag(true),
  "EarendelNotify.background": flag(true),
  // Shortcuts: id → "command+45" ("" for none); a missing id is the default
  EarendelShortcuts: { kind: "map", standard: {} } as Spec<Record<string, string>>,
  // Sessions
  EarendelAutoArchiveDays: choice("number", 0, [0, 7, 14, 30, 60, 90] as const),
  // Workspace
  EarendelWorkFolder: { ...text(), max: 4096 },
  EarendelRepoRoots: { kind: "strings", standard: [] } as Spec<string[]>,
  EarendelRepoExcludes: { kind: "strings", standard: ["node_modules", ".build", "build", "target", "Library", ".Trash"] } as Spec<string[]>,
  EarendelTerminalFont: { ...text("JetBrainsMono Nerd Font Mono"), travels: false },
  EarendelTerminalEnv: { ...text(), max: 16 * 1024, travels: false },
  // Voice
  EarendelVoiceDictation: flag(true),
  EarendelVoiceLanguage: choice("string", "auto", ["auto", "it", "en"] as const),
  EarendelVoiceMaxSeconds: choice("number", 0, [0, 30, 60, 120, 300] as const),
  // The window's layout (6a's frame and 6c's panels read them)
  EarendelRightColumn: flag(false),
  EarendelWebSidebar: flag(false),
  EarendelSessionsHidden: flag(false),
  // PaneWidths in Workspace.swift
  EarendelSidebarWidth: size(260, [200, 420]),
  EarendelPanelWidth: size(320, [320, 760]),
  EarendelTerminalHeight: { ...size(220, [120, 640]), travels: false },
  // By project unless chosen (Giuseppe, 2026-12-10: the sidebar is organised by projects, as Claude desktop's).
  EarendelSessionGrouping: choice("string", "project", ["date", "project", "status"] as const),
  EarendelSessionOrder: choice("string", "recent", ["recent", "created", "title"] as const),
  EarendelSessionState: choice("string", "all", ["all", "working", "unread", "attention", "quiet"] as const),
  EarendelSessionArchived: flag(false),
  // The sidebar's projects: the person's order (ids), the names they gave (id → name; the folder keeps its own), the
  // sections they folded (ids, and "@chat" for chats with no project).
  EarendelProjectOrder: list(),
  EarendelProjectNames: { kind: "map", standard: {} } as Spec<Record<string, string>>,
  EarendelProjectsFolded: list(),
  // Every project lists all its chats (else its first few, then «Show all (n)»).
  EarendelProjectsShowAll: flag(false),
  EarendelTerminalBottom: { ...flag(false), travels: false },
  EarendelTerminalShown: { ...flag(true), travels: false },
  // The open chat tabs ("" is a new session's) and the shown one (SessionTabs); the side panel's (ChatPanelTabs)
  EarendelSessionTabs: { ...list(), travels: false },
  EarendelSessionSelected: { kind: "number", standard: 0, travels: false } as Spec<number>,
  EarendelPanelTabs: { ...list(), travels: false },
  EarendelPanelSelected: { ...choice("string", "", ["", "changes", "browser", "files", "terminal", "activity"] as const), travels: false },
  EarendelQuickEntryEnabled: { ...flag(true), travels: false },
  EarendelQuickEntryShortcut: { ...text(), travels: false },
  // Models: the GGUF files added from the Mac (ModelSearch), and the ChatGPT plan's one-time notice (ProviderAccounts)
  EarendelAddedModels: { ...list(), travels: false },
  EarendelChatGPTPlanWelcomed: { ...flag(false), travels: false },
  // This window
  settingsLastSection: { ...text(), travels: false },
} satisfies Record<string, Spec>;

export type PrefKey = keyof typeof PREFS;

/** Kept by the host (`GET`/`PATCH /preferences`): the shell's notices, keep-awake, menus and dictation, the
 *  host's archiving, repositories and terminal read them without this page. */
export const HOST_KEYS = [
  "notifyWhenArcFinishes",
  "EarendelNotify.approval",
  "EarendelNotify.needsAnswer",
  "EarendelNotify.replyReady",
  "EarendelNotify.failed",
  "EarendelNotify.background",
  "keepMacAwakeWhileArcWorks",
  "EarendelShortcuts",
  "EarendelAutoArchiveDays",
  "EarendelWorkFolder",
  "EarendelRepoRoots",
  "EarendelRepoExcludes",
  "EarendelVoiceDictation",
  "EarendelVoiceLanguage",
  "EarendelVoiceMaxSeconds",
  "EarendelTerminalEnv",
] as const satisfies readonly PrefKey[];
const HOSTED: ReadonlySet<string> = new Set(HOST_KEYS);
export const isHostKey = (k: string) => HOSTED.has(k);
/** Where the Settings window was left: this window's only, never the host's (the coordinator, 2026-12-04). */
const WINDOW_ONLY: ReadonlySet<string> = new Set(["settingsLastSection"]);
/** Every other choice is the host's once its answer carries the key (its next minors add them, gap B.5); until
 *  then, and on a host without them, it stays this window's. Either way a copy stays in the browser's storage, so
 *  the first paint has the person's look. */
const followsHost = (k: string) => !isHostKey(k) && !WINDOW_ONLY.has(k);
/** The saved choices; a key not there has its first choice. */
export type PrefValues = Partial<Record<PrefKey, Value>>;
/** A key's value type: its choices when it has them (a literal union), else string, number, boolean… */
export type PrefValue<K extends PrefKey> = (typeof PREFS)[K] extends { choices: readonly (infer C)[] } ? C : (typeof PREFS)[K]["standard"] extends infer T ? (T extends string ? string : T extends number ? number : T) : never;

const STORAGE = "earendel.prefs";

/** Lists and maps: as many entries as the host keeps (200), a path as long as the host takes (4096). */
const ENTRIES = 200;
const PATH = 4096;

/** The value when it has the key's type and is one of its choices; otherwise undefined. A value the host keeps
 *  is never cut here: these limits are at least the host's. */
export function checked(key: PrefKey, raw: unknown): Value | undefined {
  if (key === "EarendelCustomAccent") return isHexColor(raw) ? raw.toUpperCase() : undefined;
  const spec: Spec = PREFS[key];
  const ok =
    (spec.kind === "string" && typeof raw === "string" && raw.length <= (spec.max ?? 1000)) ||
    (spec.kind === "number" && typeof raw === "number" && Number.isFinite(raw)) ||
    (spec.kind === "bool" && typeof raw === "boolean") ||
    (spec.kind === "strings" && Array.isArray(raw) && raw.length <= ENTRIES && raw.every((s) => typeof s === "string" && s.length <= PATH)) ||
    (spec.kind === "map" &&
      typeof raw === "object" && raw !== null && !Array.isArray(raw) &&
      Object.entries(raw).length <= ENTRIES &&
      Object.entries(raw).every(([k, v]) => k.length <= 64 && typeof v === "string" && v.length <= 64));
  if (!ok) return undefined;
  if (spec.choices && !spec.choices.includes(raw as Value)) return undefined;
  if (spec.range) return Math.min(Math.max(raw as number, spec.range[0]), spec.range[1]);
  return raw as Value;
}

export const isKey = (k: string): k is PrefKey => Object.hasOwn(PREFS, k);

/** Only what differs from the default is kept, so a default stays a default. */
export function only(values: Record<string, unknown>): PrefValues {
  const out: PrefValues = {};
  for (const [k, raw] of Object.entries(values)) {
    if (!isKey(k)) continue;
    const v = checked(k, raw);
    if (v !== undefined && JSON.stringify(v) !== JSON.stringify(PREFS[k].standard)) out[k] = v;
  }
  return out;
}

/** Whether the host's part is known: until it answers, and when it cannot, those choices are not offered. */
export type HostPrefs = "waiting" | "ready" | "missing";

type PrefsState = {
  values: PrefValues;
  host: HostPrefs;
  /** The other choices the host's last answer carried: the host's, like those of HOST_KEYS. */
  shared: ReadonlySet<string>;
  load: () => void;
};

const part = (values: PrefValues, hosted: boolean): PrefValues => Object.fromEntries(Object.entries(values).filter(([k]) => isHostKey(k) === hosted));

function stored(): PrefValues {
  try {
    return part(only(JSON.parse(localStorage.getItem(STORAGE) ?? "{}")), false);
  } catch {
    return {};
  }
}

/** This window's part read from storage when the app starts; `load` reads it again (another window, a test). */
export const usePrefs = create<PrefsState>((set, get) => ({
  values: stored(),
  host: "waiting",
  shared: new Set(),
  load: () => set({ values: { ...stored(), ...part(get().values, true) } }),
}));

/** Keeps the values; only this window's part goes to the browser's storage. A storage that refuses (a private
 *  window, a full disk) keeps them for this window only: the choice still holds, and the host still gets its own. */
export function save(values: PrefValues) {
  usePrefs.setState({ values });
  try {
    localStorage.setItem(STORAGE, JSON.stringify(part(values, false)));
  } catch {
    // Nothing to do: the values above are this window's, and the host's part goes through its route.
  }
}

/** Whether a choice is written to the host: those of HOST_KEYS always, the others once its answer carried them. */
export function hostKeeps(key: string): boolean {
  const s = usePrefs.getState();
  return isHostKey(key) || (s.host === "ready" && s.shared.has(key));
}

/** Choices of the other keys made before the host answered: they win over its answer and are sent to it. */
const early = new Set<PrefKey>();

/** The host's answer (a whole Preferences): each key it carries checked like any other, beside this window's part. */
function receiveHost(answer: unknown) {
  const o = typeof answer === "object" && answer !== null ? (answer as Record<string, unknown>) : {};
  const shared: ReadonlySet<string> = new Set(Object.keys(o).filter((k) => isKey(k) && followsHost(k)));
  const values = usePrefs.getState().values;
  const mine = Object.fromEntries([...early].filter((k) => shared.has(k)).map((k) => [k, values[k] ?? PREFS[k].standard])) as PrefValues;
  early.clear();
  const fromHost = Object.fromEntries([...HOST_KEYS, ...shared].filter((k) => k in o).map((k) => [k, o[k]]));
  const here = Object.fromEntries(Object.entries(values).filter(([k]) => !isHostKey(k) && !shared.has(k)));
  usePrefs.setState({ host: "ready", shared });
  save(only({ ...here, ...fromHost, ...mine }));
  if (Object.keys(mine).length) void writeHostPrefs(mine).then((r) => r.ok || toast(r.reason));
}

const RETRY_MS = 5000;
let retry: ReturnType<typeof setTimeout> | undefined;

/** Reads the host's part: when the app starts and after the app stream missed events. A host before 1.21.0 has no
 *  such route (404): its part is not offered. Any other failure (a host restarting) is asked again shortly. */
export async function loadHostPrefs() {
  clearTimeout(retry);
  try {
    receiveHost(await api().request<unknown>("GET", "/preferences"));
  } catch (e) {
    if (e instanceof ApiError && (e.status === 404 || e.status === 405)) {
      early.clear();
      usePrefs.setState({ values: part(usePrefs.getState().values, false), host: "missing", shared: new Set() });
    }
    else retry = setTimeout(() => void loadHostPrefs(), RETRY_MS);
  }
}

/** Writes some of the host's keys: shown at once, then as the host answered; on a refusal they go back and the
 *  host's reason comes back (one bad value refuses the whole change). Only for keys the host keeps (`hostKeeps`). */
export async function writeHostPrefs(patch: PrefValues): Promise<{ ok: true } | { ok: false; reason: string }> {
  const before = usePrefs.getState().values;
  save(only({ ...before, ...patch }));
  try {
    receiveHost(await api().request<unknown>("PATCH", "/preferences", patch));
    return { ok: true };
  } catch (e) {
    const back: Record<string, unknown> = { ...usePrefs.getState().values };
    for (const k of Object.keys(patch)) back[k] = before[k as PrefKey];
    save(only(back));
    return { ok: false, reason: errorText(e) };
  }
}

followAppEvents((e: ChatEvent) => {
  if (e.type === "preferences.updated") receiveHost(e.data);
});
useStore.subscribe((now, before) => {
  // The app is ready, or the stream missed events and the lists are read again.
  if ((now.boot === "ready" && before.boot !== "ready") || (before.app.seq > 0 && now.app.seq === 0)) void loadHostPrefs();
});

export function pref<K extends PrefKey>(key: K): PrefValue<K> {
  return (usePrefs.getState().values[key] ?? PREFS[key].standard) as PrefValue<K>;
}

/** A choice as the person made it: a host choice only once the host's part is known, undefined before (and on a
 *  host without it). For what acts on the choice by itself (keep-awake, notices), never on a first choice. */
export function knownPref<K extends PrefKey>(key: K): PrefValue<K> | undefined {
  return isHostKey(key) && usePrefs.getState().host !== "ready" ? undefined : pref(key);
}

/** The value of `key`, following changes. */
export function usePref<K extends PrefKey>(key: K): PrefValue<K> {
  return usePrefs((s) => (s.values[key] ?? PREFS[key].standard) as PrefValue<K>);
}

/** Saves a choice; a value outside the key's choices is refused (returns false), and so is a host key while the
 *  host's part is not known. A host key the host then refuses goes back, with its reason said. */
export function setPref<K extends PrefKey>(key: K, value: PrefValue<K>): boolean {
  if (checked(key, value) === undefined) return false;
  const host = usePrefs.getState().host;
  if (hostKeeps(key)) {
    if (host !== "ready") return false;
    void writeHostPrefs({ [key]: value }).then((r) => r.ok || toast(r.reason));
    return true;
  }
  save(only({ ...usePrefs.getState().values, [key]: value }));
  if (host === "waiting" && followsHost(key)) early.add(key);
  return true;
}

/** Choosing a color also selects Custom. Keep them together through the host's whole-state reply. */
export function setCustomAccent(color: string) {
  if (!isHexColor(color)) return;
  const patch = { EarendelAccent: "custom", EarendelCustomAccent: color.toUpperCase() } as const;
  if (hostKeeps("EarendelCustomAccent") && hostKeeps("EarendelAccent")) {
    void writeHostPrefs(patch).then((r) => r.ok || toast(r.reason));
  } else {
    setPref("EarendelCustomAccent", patch.EarendelCustomAccent);
    setPref("EarendelAccent", patch.EarendelAccent);
  }
}

/** Back to the first choices (Reset to defaults): what the settings file carries, and the last section.
 *  What never travels stays (the terminal's variables and font, Quick Entry, the language choice), as today. */
export function resetPrefs() {
  const kept = Object.entries(usePrefs.getState().values).filter(([k]) => isKey(k) && (hostKeeps(k) || (!WINDOW_ONLY.has(k) && (PREFS[k] as Spec).travels === false)));
  save(Object.fromEntries(kept));
}

/** The host's part of Reset to defaults: each travelling key's first choice, sent as a value (`null` would leave it
 *  as it is); the terminal's variables stay. Nothing when the host's part is not known. */
export async function resetHostPrefs(): Promise<{ ok: true } | { ok: false; reason: string } | null> {
  const { host, shared } = usePrefs.getState();
  if (host !== "ready") return null;
  const travelling = ([...HOST_KEYS, ...shared] as PrefKey[]).filter((k) => (PREFS[k] as Spec).travels !== false);
  return writeHostPrefs(Object.fromEntries(travelling.map((k) => [k, PREFS[k].standard])));
}
