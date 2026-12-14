import { create } from "zustand";
import type { Conversation } from "@/contract";
import { appLang, translate } from "@/i18n/i18n";
import { currentRoute, useRoute } from "./route";
import { api, errorText, patchLocalConversation, toast, useStore } from "./store";

/** A chat's model, reasoning level and project, as the composer and the status bar's cloud chip read them. */
export type Choice = { model: string | null; reasoning: string | null; project: string | null };

const NONE: Choice = { model: null, reasoning: null, project: null };

/** The new chat's choice until it is created (then it is the conversation's own). */
export const useDraftChoice = create<Choice>(() => NONE);

export const choiceOf = (c: Conversation): Choice => ({ model: c.model ?? null, reasoning: c.reasoning ?? null, project: c.project ?? null });

/** The choice of the chat on screen: a saved chat's own, or the new chat's draft. */
export function useShownChoice(): Choice {
  const route = useRoute();
  const conv = useStore((s) => (route ? (s.conv?.conversation.id === route ? s.conv.conversation : s.app.conversations[route]) : undefined));
  const draft = useDraftChoice();
  return conv ? choiceOf(conv) : route ? NONE : draft;
}

/**
 * The one writer of a chat's choice (the composer's menus, the cloud chip): a new chat's draft changes in
 * place; a saved chat's is shown at once and put back if the host refuses, with the reason (N7.4).
 */
export function choose(conversation: Conversation | null, patch: Partial<Choice>) {
  if ("model" in patch) rememberModel(patch.model ?? null);
  if (!conversation) {
    useDraftChoice.setState(patch);
    return;
  }
  const before = Object.fromEntries(Object.keys(patch).map((k) => [k, choiceOf(conversation)[k as keyof Choice]]));
  patchLocalConversation(conversation.id, patch);
  api()
    .patchConversation(conversation.id, patch)
    .catch((e) => {
      patchLocalConversation(conversation.id, before);
      const reason = errorText(e);
      toast("project" in patch ? reason : translate(appLang(), "The model choice was not saved: {reason}", { reason }));
    });
}

/** After the new chat is created with the draft, the draft starts empty; the chat then shown sets its model. */
export const clearDraftChoice = () => useDraftChoice.setState(NONE);

/**
 * As 0.5's chat (Open WebUI 0.11.4, Chat.svelte `initNewChat` and `saveSessionSelectedModels`): a new chat
 * starts with the model of the chat last shown or picked, kept for this window's session; Auto stays Auto.
 * rc.17 walk (2026-12-09): he picked Inkling 2 Mini and every new chat was back on Auto.
 */
const LAST_MODEL = "earendel.chat.lastModel";

function rememberModel(model: string | null) {
  try {
    if (model) sessionStorage.setItem(LAST_MODEL, model);
    else sessionStorage.removeItem(LAST_MODEL);
  } catch {
    // No session storage (a locked-down page): a new chat starts on Auto, as before.
  }
}

function lastModel(): string | null {
  try {
    return sessionStorage.getItem(LAST_MODEL);
  } catch {
    return null;
  }
}

/** A saved chat shown records its model; the new chat takes the last one recorded (its level: the model's own). */
function onRoute() {
  const id = currentRoute();
  if (id) {
    const s = useStore.getState();
    const conv = s.conv?.conversation.id === id ? s.conv.conversation : s.app.conversations[id];
    if (conv) rememberModel(conv.model ?? null);
    return;
  }
  const model = lastModel();
  if (useDraftChoice.getState().model !== model) useDraftChoice.setState({ model, reasoning: null });
}

if (typeof window !== "undefined") window.addEventListener("hashchange", onRoute);
