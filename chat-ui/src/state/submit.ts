import { newId } from "@/api/client";
import type { Conversation, Reference, SendResult } from "@/contract";
import { appLang, translate } from "@/i18n/i18n";
import { choiceOf, clearDraftChoice, useDraftChoice } from "./choice";
import { applyDraftVariables, takeDraftVariables, useDraftVariables } from "./chatVariables";
import { chipsOf, saveChips } from "./drafts";
import { applyDraftMemory, useDraftMemory } from "./personalMemory";
import { navigate, watchSelection } from "./route";
import { api, CLIENT_ID, useStore } from "./store";
import { readyPending, sentPending, useTemporary } from "./temporary";
import { sentModel, sentReasoning, turnModel } from "./turnModel";

/** `skills`: the Open WebUI skills named with «$» (1.37.0); always sent, empty when none (a host before 1.37.0 ignores it). */
export type Outgoing = { text: string; parentId?: string; checkJob?: string; projectJob?: boolean; attachments?: string[]; references?: Reference[]; skills?: string[]; webSearch?: boolean; webManual?: boolean; toolIds?: string[] | null };

// Claim both settings before the first await. A new draft can already be using the same stores
// while the host creates this conversation. A retry may restore only settings nobody has touched.
function takeDraftSettings() {
  const memory = useDraftMemory.getState();
  const values = takeDraftVariables();
  useDraftMemory.setState({ on: true });
  const nextMemory = useDraftMemory.getState();
  const nextVariables = useDraftVariables.getState();
  return {
    async apply(id: string) {
      await applyDraftMemory(id, memory.on);
      await applyDraftVariables(id, values);
    },
    restore() {
      if (useDraftMemory.getState() === nextMemory) useDraftMemory.setState(memory);
      if (useDraftVariables.getState() === nextVariables) useDraftVariables.setState({ values });
    },
  };
}

/**
 * One message from the person, as the composer and a voice call send it: to the chat on screen, or to a new
 * chat created first with the draft's model, level and project (then shown at its address). The model is the
 * one the turn answers with (state/turnModel.ts). With the temporary switch on (1.39.0), the new chat is a
 * temporary one: the one already made for its files, else made now (state/temporary.ts). A model the host does not list (a chat saved with a cloud
 * model before v1 listed any) is refused here in plain words, without sending (1.15.5).
 */
export async function submit(conversation: Conversation | null, out: Outgoing): Promise<{ conversationId: string; sent: SendResult }> {
  const stillSelected = watchSelection();
  const choice = conversation ? choiceOf(conversation) : useDraftChoice.getState();
  const use = turnModel(useStore.getState().models, choice.model);
  if (use?.kind === "cloud") throw new Error(translate(appLang(), "{model} is not available in this chat. Choose another model.", { model: use.id }));
  const reasoning = sentReasoning(use, choice.reasoning);
  let conversationId = conversation?.id ?? newId();
  const draft = conversation ? null : takeDraftSettings();
  const ownsDraft = () => stillSelected() && useDraftChoice.getState().project === choice.project;
  let sent: SendResult;
  try {
    if (draft) {
      if (useTemporary.getState().on) conversationId = await readyPending(choice.project);
      else await api().createConversation({ id: conversationId, model: choice.model, reasoning, project: choice.project });
      await draft.apply(conversationId);
    }
    sent = await api().send(conversationId, {
      client_message_id: out.checkJob && conversation ? `check_${out.checkJob}_${newId().slice(0, 24)}` : newId(),
      text: out.text,
      ...(out.parentId ? { parent_id: out.parentId } : {}),
      attachments: out.attachments ?? [],
      references: out.references ?? [],
      skills: out.skills ?? [],
      model: sentModel(use, choice.model),
      reasoning,
      tools: {
        web_search: out.webSearch ?? useStore.getState().settings?.web_search_default ?? true,
        ...(out.projectJob ? { project_job: true } : {}),
        ...(out.toolIds ? { ids: out.toolIds } : {}),
      },
      client_id: CLIENT_ID,
    });
  } catch (error) {
    if (draft && ownsDraft()) draft.restore();
    throw error;
  }
  if (!conversation) {
    // The web search toggle of its first message stays the new chat's, as a later message's stays its chat's (rc.20
    // gate: turned off in a new chat, it was on again in the chat the message made).
    const web = out.webSearch;
    if (typeof web === "boolean" && (out.webManual || web !== (useStore.getState().settings?.web_search_default ?? true))) {
      saveChips(conversationId, { ...chipsOf(conversationId), web, webManual: out.webManual });
    }
    sentPending(conversationId);
    // The host accepted this message. Only its original draft may follow it into the saved chat.
    if (ownsDraft()) {
      clearDraftChoice();
      navigate(conversationId);
    }
  }
  return { conversationId, sent };
}
