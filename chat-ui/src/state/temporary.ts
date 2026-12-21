import { create } from "zustand";
import { newId } from "@/api/client";
import type { Conversation } from "@/contract";
import { appLang, translate } from "@/i18n/i18n";
import { useDraftChoice } from "./choice";
import { chipsOf, draftKey, draftOf, saveChips, saveDraft } from "./drafts";
import { currentRoute, navigate } from "./route";
import { api, errorText, onConversationSaved, toast, useStore } from "./store";
import { forget, getTabs, setTabs } from "./tabs";
import { sentReasoning, turnModel } from "./turnModel";

/**
 * Today's temporary chat (MessageInput.svelte temporaryHandler, Chat.svelte loadChat; host 1.39.0, protocol §4.7):
 * a switch on the new chat (the top bar's button, «/temporary») that the page keeps while it shows new chats,
 * and that opening a saved chat turns off. A chat made while it is on is a `temporary:<id>` conversation the host
 * holds only in memory: never listed, never saved, gone when the host stops.
 *
 * The chat is made at the first thing that needs it, the send or a file attached (its file must name it), with
 * the new chat's model, level and project. The page ends every temporary chat it made with DELETE as today's page
 * drops it: when no tab shows it any more (a saved chat opened in its tab, its tab closed), when the switch goes
 * off before its first send, and when the page goes.
 */

export const isTemporaryId = (id: string | null | undefined): id is string => !!id && id.startsWith("temporary:");
export const isTemporary = (c: Conversation | null | undefined): boolean => !!c && (c.temporary === true || isTemporaryId(c.id));

type State = {
  /** The new chat's switch. */
  on: boolean;
  /** Before a first send, each project's draft owns its own temporary uploads. */
  pending: Record<string, { id: string; project: string | null }>;
  /** The temporary chats this page made or shows, by id, with their titles for the tabs. */
  live: Record<string, string>;
};

export const useTemporary = create<State>(() => ({ on: false, pending: {}, live: {} }));

const creating = new Map<string, Promise<string>>();
const keyFor = (project: string | null) => draftKey(null, project) ?? "";

/** An explicit project picker change moves the draft, unlike opening a different project's chat. */
export function movePendingDraft(from: string | null, to: string | null) {
  const source = keyFor(from);
  const target = keyFor(to);
  const { [source]: made, ...others } = useTemporary.getState().pending;
  if (others[target] || creating.has(source) || creating.has(target)) return false;
  if (made) useTemporary.setState({ pending: { ...others, [target]: made } });
  return true;
}

/** Concurrent files in one draft share one creation, even when another draft opens meanwhile. */
export function ensureTemporaryId(): Promise<string> {
  const choice = useDraftChoice.getState();
  const key = keyFor(choice.project);
  const pending = useTemporary.getState().pending[key];
  if (pending) return Promise.resolve(pending.id);
  const existing = creating.get(key);
  if (existing) return existing;
  const use = turnModel(useStore.getState().models, choice.model);
  const request = api().createConversation({
    temporary: true,
    model: choice.model,
    reasoning: sentReasoning(use, choice.reasoning),
    project: choice.project,
  } as Parameters<ReturnType<typeof api>["createConversation"]>[0]).then((made) => {
    if (creating.get(key) !== request) {
      void api().deleteConversation(made.id).catch(() => undefined);
      throw new Error("Temporary chat closed");
    }
    useTemporary.setState((s) => ({
      pending: { ...s.pending, [key]: { id: made.id, project: choice.project } },
      live: { ...s.live, [made.id]: made.title ?? "" },
    }));
    return made.id;
  }).finally(() => {
    if (creating.get(key) === request) creating.delete(key);
  });
  creating.set(key, request);
  return request;
}

/** Only an explicit move needs a project patch. A late reply cannot replace another pending chat. */
export async function readyPending(project: string | null): Promise<string> {
  const key = keyFor(project);
  const id = await ensureTemporaryId();
  const made = useTemporary.getState().pending[key];
  if (made?.id === id && made.project !== project) {
    await api().patchConversation(id, { project });
    const pending = useTemporary.getState().pending;
    if (pending[key] === made) useTemporary.setState({ pending: { ...pending, [key]: { id, project } } });
  }
  return id;
}

export function sentPending(id: string) {
  const pending = useTemporary.getState().pending;
  const key = Object.keys(pending).find((k) => pending[k]?.id === id);
  if (key === undefined) return;
  const { [key]: _sent, ...rest } = pending;
  useTemporary.setState({ pending: rest });
}

/** The composer writes its text when it goes or 500 ms after a change: this asks it to write now. */
export const FLUSH_DRAFT_EVENT = "earendel:flush-draft";

/** Files uploaded for the temporary chat leave only that draft when the chat ends. */
function dropNewChatFiles(key: string) {
  const c = chipsOf(key);
  if (c.files.length) saveChips(key, { ...c, files: [] });
}

/** Forgotten here without a request (the host has ended it, or ends it itself). */
export function forgetTemporary(id: string) {
  sentPending(id);
  useTemporary.setState((s) => {
    const { [id]: _gone, ...live } = s.live;
    return { live };
  });
}

/** Ends a temporary chat on the host and forgets it here, with its unsent text and files. */
export function endTemporary(id: string) {
  for (const [key, draft] of Object.entries(useTemporary.getState().pending)) if (draft.id === id) dropNewChatFiles(key);
  forgetTemporary(id);
  saveDraft(id, "");
  saveChips(id, { files: [], refs: [] });
  void api()
    .deleteConversation(id)
    .catch(() => undefined);
}

/** The switch: off, the chat made for files not yet sent goes. */
export function setTemporary(on: boolean) {
  const { pending } = useTemporary.getState();
  useTemporary.setState({ on });
  if (!on) {
    creating.clear();
    for (const draft of Object.values(pending)) endTemporary(draft.id);
  }
}

/** A temporary chat on screen is one of this page's (again after a reload, while the host still has it). */
export function adoptTemporary(id: string, title?: string) {
  const live = useTemporary.getState().live;
  if (live[id] === undefined || (title !== undefined && live[id] !== title)) useTemporary.setState({ live: { ...live, [id]: title ?? live[id] ?? "" } });
}

/** Every temporary chat this page made but that no tab shows and that is not the new chat's ends. */
export function endUnshown(shown: (string | null)[]) {
  const { live, pending } = useTemporary.getState();
  for (const id of Object.keys(live)) if (!shown.includes(id) && !Object.values(pending).some((draft) => draft.id === id)) endTemporary(id);
}

/** The page goes (closed, reloaded): its temporary chats end, with a request that outlives it. */
export function endAllOnLeave() {
  const { live, pending } = useTemporary.getState();
  creating.clear();
  const ids = new Set([...Object.keys(live), ...Object.values(pending).map((draft) => draft.id)]);
  for (const key of Object.keys(pending)) dropNewChatFiles(key);
  const a = useStore.getState().api;
  if (!a) return;
  for (const id of ids) {
    void fetch(`${a.base}/conversations/${encodeURIComponent(id)}`, {
      method: "DELETE",
      keepalive: true,
      credentials: "include",
      headers: a.endpoint.token ? { Authorization: `Bearer ${a.endpoint.token}` } : {},
    }).catch(() => undefined);
    saveDraft(id, "");
    saveChips(id, { files: [], refs: [] });
  }
}

/** The host no longer has it (it restarted, or this page ended it before a reload): its tab goes, and a new chat
 *  takes the screen (protocol §4.7). */
export function temporaryGone(id: string) {
  setTabs(forget(getTabs(), id));
  forgetTemporary(id);
  navigate(null);
}

/**
 * The temporary chat `id` is now the saved chat `saved` (Save Chat here, or its stream's `conversation.saved` when
 * another page saved it; host 1.41.0): forgotten here before its tab changes, so nothing sends it a DELETE; its tab,
 * its unsent text, references and skills go to the saved chat (its files not yet sent were the temporary chat's own
 * and stay behind); the switch goes off; and the saved chat opens where the temporary one was on screen.
 */
export function temporarySaved(id: string, saved: Conversation) {
  // The host's event and Save Chat's answer may both come, in either order: the second finds nothing left here.
  if (useTemporary.getState().live[id] === undefined && !getTabs().ids.includes(id) && currentRoute() !== id) return;
  forgetTemporary(id);
  setTemporary(false);
  // Before the saved chat's composer reads them.
  const text = draftOf(id);
  if (text) saveDraft(saved.id, text);
  saveChips(saved.id, { ...chipsOf(id), files: [] });
  useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, [saved.id]: saved } } }));
  const tabs = getTabs();
  if (tabs.ids.includes(id)) setTabs({ ids: tabs.ids.map((x) => (x === id ? saved.id : x)), active: tabs.active });
  if (currentRoute() !== id) {
    saveDraft(id, "");
    saveChips(id, { files: [], refs: [], skills: [] });
    return;
  }
  // The temporary chat's composer writes its text under the old id once more as it goes: emptied after that.
  window.addEventListener(
    "hashchange",
    () =>
      setTimeout(() => {
        saveDraft(id, "");
        saveChips(id, { files: [], refs: [], skills: [] });
      }, 0),
    { once: true },
  );
  navigate(saved.id);
}

/**
 * Today's «Save Chat» (Navbar.svelte, Chat.svelte onSaveTempChat; host 1.41.0): the temporary chat becomes a saved
 * one, whole (its messages, files, cards and jobs), under a new id, and opens. The host refuses while it answers, a
 * job runs or a card waits.
 */
export async function saveTemporary(id: string) {
  // What is typed now, even in the last 500 ms, is the draft that goes with it.
  window.dispatchEvent(new Event(FLUSH_DRAFT_EVENT));
  let saved: Conversation;
  try {
    saved = await api().request<Conversation>("POST", `/conversations/${id}/save`, { id: newId() });
  } catch (e) {
    toast(translate(appLang(), "Failed to save conversation: {reason}", { reason: errorText(e) }));
    return;
  }
  temporarySaved(id, saved);
  toast(translate(appLang(), "Conversation saved successfully"));
}

onConversationSaved(temporarySaved);

/**
 * After a start, the tabs (kept by the host) may name temporary chats that ended with the page before it (its
 * pagehide) or with the host: each one the host no longer has leaves. Another window's live ones stay.
 */
export async function pruneGoneTemporaries() {
  const ids = getTabs().ids.filter((x): x is string => isTemporaryId(x) && useTemporary.getState().live[x] === undefined);
  for (const id of ids) {
    try {
      await api().snapshot(id);
    } catch (e) {
      if ((e as { status?: number }).status === 404) setTabs(forget(getTabs(), id));
    }
  }
}
