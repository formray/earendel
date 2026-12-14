import { create } from "zustand";
import type { Approval, Attachment, ChatEvent, Conversation, Message, ModelList, PatchSettings, Settings, SystemInfo } from "@/contract";
import { ApiError, ChatApi, newId, resolveEndpoint } from "@/api/client";
import { EventStream, type StreamStatus } from "@/api/stream";
import { applyAppEvent, emptyApp, runningFrom, type AppData } from "./app";
import { supports } from "./supports";
import { applyEvents, fromSnapshot, type ConvState } from "./conversation";

/** One id per window or tab (chat-protocol §4.1), kept for the tab's life. */
export const CLIENT_ID = (() => {
  const k = "earendel.client_id";
  let v = sessionStorage.getItem(k);
  if (!v) sessionStorage.setItem(k, (v = newId()));
  return v;
})();

type Store = {
  api: ChatApi | null;
  boot: "starting" | "ready" | "error";
  bootError?: string;
  system?: SystemInfo;
  settings?: Settings;
  models?: ModelList;
  app: AppData;
  appStream: StreamStatus;
  activeId: string | null;
  conv: ConvState | null;
  convStream: StreamStatus;
  convError?: string;
  /** Attachments looked up by id (file parts carry only the id). */
  attachments: Record<string, Attachment>;
  /** Answered approvals the snapshot does not return (proposal 3), fetched once per open. */
  answered: Record<string, Approval>;
  toast?: { text: string; at: number; action?: { label: string; run: () => void } };
};

export const useStore = create<Store>(() => ({
  api: null,
  boot: "starting",
  app: emptyApp(),
  appStream: "closed",
  activeId: null,
  conv: null,
  convStream: "closed",
  attachments: {},
  answered: {},
}));

const set = useStore.setState;
const get = useStore.getState;
export const api = () => {
  const a = get().api;
  if (!a) throw new Error("not connected");
  return a;
};

/** A passing message; `action` adds one button to it (an Undo where undoing is cheap). */
export function toast(text: string, action?: { label: string; run: () => void }) {
  set({ toast: { text, at: Date.now(), ...(action ? { action } : {}) } });
}

export function errorText(e: unknown): string {
  if (e instanceof ApiError) return e.message;
  return e instanceof Error ? e.message : String(e);
}

/** Saves settings on the host, shown at once and put back if the host refuses (the menus' Appearance, Settings). */
export async function saveSettings(p: PatchSettings) {
  const before = get().settings;
  if (before) set({ settings: { ...before, ...(p as Partial<Settings>) } });
  try {
    set({ settings: await api().patchSettings(p) });
  } catch (e) {
    set({ settings: before });
    toast(errorText(e));
  }
}

let appStream: EventStream | null = null;
let convStream: EventStream | null = null;

export async function boot() {
  try {
    const endpoint = await resolveEndpoint();
    const a = new ChatApi(endpoint);
    if (endpoint.token) await a.openSession();
    const [system, settings, models] = await Promise.all([a.system(), a.settings(), a.models()]);
    set({ api: a, system, settings });
    setModels(models);
    const after = await reloadApp();
    set({ boot: "ready" });
    startAppStream(after);
  } catch (e) {
    set({ boot: "error", bootError: errorText(e) });
  }
}

export async function refreshSystem() {
  const system = await api().system();
  set({ system });
}

/**
 * Reads the app's lists. From 1.10.0 it reads the answers under way last, with the stream position
 * taken in the same transaction: the stream then follows from there, so no turn start or end is lost
 * or applied twice. Returns that position (null for an older host: the stream's hello sets it).
 */
async function reloadApp(): Promise<number | null> {
  const a = api();
  const [live, archived, folders, approvals, jobs] = await Promise.all([
    listAll(a, false),
    listAll(a, true),
    a.folders(),
    a.approvals(),
    a.jobs({ running: true }),
  ]);
  // The import's state is a notice, never a reason the lists cannot load.
  const imported = supports(get().system?.protocol, "import") ? await a.importStatus().then((r) => r.import, () => null) : null;
  const prev = get().app;
  set({
    app: {
      ...prev,
      import: imported ?? prev.import,
      conversations: Object.fromEntries([...live, ...archived].map((c) => [c.id, c])),
      folders: Object.fromEntries(folders.folders.map((f) => [f.id, f])),
      approvals: Object.fromEntries(approvals.approvals.map((x) => [x.id, x])),
      jobs: Object.fromEntries(jobs.jobs.map((j) => [j.id, j])),
    },
  });
  if (!supports(get().system?.protocol, "turns")) return null;
  const turns = await a.turns();
  set({ app: { ...get().app, running: runningFrom(turns.turns), seq: turns.seq } });
  return turns.seq;
}

async function listAll(a: ChatApi, archived: boolean) {
  const out = [];
  let before: number | undefined;
  for (let page = 0; page < 50; page++) {
    const r = await a.listConversations({ archived, limit: 200, before });
    out.push(...r.conversations);
    if (!r.next) break;
    before = r.next;
  }
  return out;
}

function startAppStream(after: number | null) {
  appStream?.stop();
  const a = api();
  appStream = new EventStream({
    url: `${a.base}/stream`,
    after,
    token: a.endpoint.token,
    onStatus: (s) => set({ appStream: s }),
    onEvent: (e) => onAppEvent(e),
  });
  appStream.start();
}

const appEventListeners = new Set<(e: ChatEvent) => void>();

/** Called with each app-stream event once applied (Settings follows `preferences.updated`); returns the stop. */
export function followAppEvents(listener: (e: ChatEvent) => void): () => void {
  appEventListeners.add(listener);
  return () => void appEventListeners.delete(listener);
}

function onAppEvent(e: ChatEvent) {
  if (e.type === "hello") {
    // The lists were read just before the stream opened live: its position starts here.
    if (!get().app.seq) set({ app: { ...get().app, seq: e.data.seq } });
    return;
  }
  const r = applyAppEvent(get().app, e);
  if ("reload" in r) {
    // Missed events: read the lists again and follow the stream live from now.
    set({ app: { ...get().app, seq: 0 } });
    reloadApp().then(startAppStream, (err) => {
      // The lists could not be read again: follow the stream live anyway, as before 1.10.0.
      toast(errorText(err));
      startAppStream(null);
    });
    return;
  }
  set({ app: r.data });
  for (const listener of appEventListeners) listener(e);
  if (r.refresh === "models") void refreshModels();
  if (r.refresh === "settings" && e.type === "settings.updated") set({ settings: e.data });
}

let modelsPoll: ReturnType<typeof setTimeout> | undefined;

/** Keeps the model list; while a download runs, reads it again every few seconds (chat-protocol §4.2). */
function setModels(models: ModelList) {
  set({ models });
  clearTimeout(modelsPoll);
  if (models.models.some((m) => m.downloading)) modelsPoll = setTimeout(() => void refreshModels(), 3000);
}

/** Reads the model list again; `false` when it could not (the list kept is the one from before). */
export async function refreshModels(): Promise<boolean> {
  try {
    setModels(await api().models());
    return true;
  } catch {
    // The next models.updated or the next poll reads it again.
    return false;
  }
}

/** Opens a conversation: snapshot, then its stream after the snapshot's seq (§5). */
export async function openConversation(id: string | null) {
  convStream?.stop();
  convStream = null;
  set({ activeId: id, conv: null, convError: undefined, answered: {} });
  if (!id) return;
  try {
    const snap = await api().snapshot(id);
    if (get().activeId !== id) return;
    set({ conv: fromSnapshot(snap) });
    convStream = new EventStream({
      url: `${api().base}/conversations/${id}/stream`,
      after: snap.seq,
      token: api().endpoint.token,
      onStatus: (s, detail) => {
        if (get().activeId === id) set({ convStream: s });
        if (s === "failed" && detail === "404" && get().activeId === id) set({ convError: "not_found" });
      },
      onEvent: (e) => onConvEvent(id, e),
    });
    convStream.start();
    void loadAnswered(id);
  } catch (e) {
    if (get().activeId === id) set({ convError: e instanceof ApiError && e.status === 404 ? "not_found" : errorText(e) });
  }
}

async function loadAnswered(id: string) {
  try {
    const r = await api().approvals({ conversation: id, status: "all" });
    if (get().activeId !== id) return;
    set({ answered: Object.fromEntries(r.approvals.filter((a) => a.conversation_id === id && a.status !== "pending").map((a) => [a.id, a])) });
  } catch {
    // Only the look of old cards depends on it.
  }
}

/**
 * A fast answer brings hundreds of events a second; each one rendered on its own (with the forced
 * layout of following the text) took the page 15 s for a 5 s stream. Events wait for the next frame
 * and are applied together; a timer stands in for frames that a hidden tab never gets.
 */
let queued: { id: string; events: ChatEvent[] } | null = null;
let frame: number | null = null;
let fallback: ReturnType<typeof setTimeout> | null = null;

/** Who moves the page when a temporary chat it reads is saved (temporary.ts; registered there, it imports this). */
let savedHandler: ((id: string, saved: Conversation) => void) | null = null;
export const onConversationSaved = (f: (id: string, saved: Conversation) => void) => void (savedHandler = f);

/** `conversation.saved` (1.41.0): a temporary chat's last event, then its stream ends. */
type SavedEvent = Extract<ChatEvent, { type: "conversation.saved" }>;
const asSaved = (e: ChatEvent): SavedEvent | null => (e.type === "conversation.saved" ? e : null);

function onConvEvent(id: string, e: ChatEvent) {
  const saved = asSaved(e);
  if (saved) {
    // The temporary id is gone: not asked again (a reconnect would get 404 and drop the chat for a new one).
    if (get().activeId === id) {
      convStream?.stop();
      convStream = null;
    }
    flushConvEvents();
    if (saved.data?.id === id && saved.data.conversation?.id) savedHandler?.(id, saved.data.conversation);
    return;
  }
  if (queued && queued.id !== id) flushConvEvents();
  (queued ??= { id, events: [] }).events.push(e);
  if (frame == null && typeof requestAnimationFrame === "function") frame = requestAnimationFrame(flushConvEvents);
  fallback ??= setTimeout(flushConvEvents, 100);
}

function flushConvEvents() {
  if (frame != null) cancelAnimationFrame(frame);
  if (fallback != null) clearTimeout(fallback);
  frame = null;
  fallback = null;
  const q = queued;
  queued = null;
  const st = get();
  if (!q || st.activeId !== q.id || !st.conv) return;
  let attachments = st.attachments;
  for (const e of q.events) if (e.type === "attachment.updated") attachments = { ...attachments, [e.data.id]: e.data };
  if (attachments !== st.attachments) set({ attachments });
  const r = applyEvents(st.conv, q.events);
  if ("reload" in r) {
    void reloadConversation(q.id);
    return;
  }
  if (r.state !== st.conv) set({ conv: r.state });
}

let reloading = false;
async function reloadConversation(id: string) {
  if (reloading) return;
  reloading = true;
  try {
    const snap = await api().snapshot(id);
    if (get().activeId !== id) return;
    set({ conv: fromSnapshot(snap) });
    convStream?.restart(snap.seq);
  } finally {
    reloading = false;
  }
}

/** Patches the local copy at once, then the host (the host's event confirms it). */
export function patchLocalConversation(id: string, patch: Partial<import("@/contract").Conversation>) {
  const st = get();
  const c = st.app.conversations[id];
  if (c) set({ app: { ...st.app, conversations: { ...st.app.conversations, [id]: { ...c, ...patch } } } });
  if (st.conv?.conversation.id === id) set({ conv: { ...st.conv, conversation: { ...st.conv.conversation, ...patch } } });
}

/** A message the host just returned (a rating): shown at once; its `message.updated` confirms it. */
export function putLocalMessage(m: Message) {
  const conv = get().conv;
  if (conv?.conversation.id === m.conversation_id) set({ conv: { ...conv, messages: { ...conv.messages, [m.id]: m } } });
}

const pendingLookups = new Set<string>();
export function lookupAttachment(id: string) {
  if (get().attachments[id] || pendingLookups.has(id)) return;
  pendingLookups.add(id);
  api()
    .attachment(id)
    .then((a) => set({ attachments: { ...get().attachments, [id]: a } }))
    .catch(() => {})
    .finally(() => pendingLookups.delete(id));
}

export function rememberAttachment(a: Attachment) {
  set({ attachments: { ...get().attachments, [a.id]: a } });
}
