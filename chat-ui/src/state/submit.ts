import { newId } from "@/api/client";
import type { Conversation, Reference, SendResult } from "@/contract";
import { appLang, translate } from "@/i18n/i18n";
import { choiceOf, clearDraftChoice, useDraftChoice } from "./choice";
import { applyDraftVariables } from "./chatVariables";
import { chipsOf, saveChips } from "./drafts";
import { applyDraftMemory } from "./personalMemory";
import { navigate } from "./route";
import { api, CLIENT_ID, useStore } from "./store";
import { readyPending, sentPending, useTemporary } from "./temporary";
import { sentModel, sentReasoning, turnModel } from "./turnModel";

/** `skills`: the Open WebUI skills named with «$» (1.37.0); always sent, empty when none (a host before 1.37.0 ignores it). */
export type Outgoing = { text: string; attachments?: string[]; references?: Reference[]; skills?: string[]; webSearch?: boolean; toolIds?: string[] | null };

/**
 * One message from the person, as the composer and a voice call send it: to the chat on screen, or to a new
 * chat created first with the draft's model, level and project (then shown at its address). The model is the
 * one the turn answers with (state/turnModel.ts). With the temporary switch on (1.39.0), the new chat is a
 * temporary one: the one already made for its files, else made now (state/temporary.ts). A model the host does not list (a chat saved with a cloud
 * model before v1 listed any) is refused here in plain words, without sending (1.15.5).
 */
export async function submit(conversation: Conversation | null, out: Outgoing): Promise<{ conversationId: string; sent: SendResult }> {
  const choice = conversation ? choiceOf(conversation) : useDraftChoice.getState();
  const use = turnModel(useStore.getState().models, choice.model);
  if (use?.kind === "cloud") throw new Error(translate(appLang(), "{model} is not available in this chat. Choose another model.", { model: use.id }));
  const reasoning = sentReasoning(use, choice.reasoning);
  let conversationId = conversation?.id;
  if (!conversationId) {
    if (useTemporary.getState().on) conversationId = await readyPending(choice.project);
    else {
      conversationId = newId();
      await api().createConversation({ id: conversationId, model: choice.model, reasoning, project: choice.project });
    }
    await applyDraftMemory(conversationId);
    await applyDraftVariables(conversationId);
  }
  const sent = await api().send(conversationId, {
    client_message_id: newId(),
    text: out.text,
    attachments: out.attachments ?? [],
    references: out.references ?? [],
    skills: out.skills ?? [],
    model: sentModel(use, choice.model),
    reasoning,
    tools: { web_search: out.webSearch ?? useStore.getState().settings?.web_search_default ?? true, ...(out.toolIds ? { ids: out.toolIds } : {}) },
    client_id: CLIENT_ID,
  });
  if (!conversation) {
    // The web search toggle of its first message stays the new chat's, as a later message's stays its chat's (rc.20
    // gate: turned off in a new chat, it was on again in the chat the message made).
    const web = out.webSearch;
    if (typeof web === "boolean" && web !== (useStore.getState().settings?.web_search_default ?? true)) saveChips(conversationId, { ...chipsOf(conversationId), web });
    sentPending();
    clearDraftChoice();
    navigate(conversationId);
  }
  return { conversationId, sent };
}
