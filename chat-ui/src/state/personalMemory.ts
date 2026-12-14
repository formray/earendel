import { create } from "zustand";
import type { Conversation } from "@/contract";
import { appLang, translate } from "@/i18n/i18n";
import { api, errorText, patchLocalConversation, toast } from "./store";

/**
 * Personal memory for one chat (today's «+» › Personal memory, protocol 1.28.0): the person's confirmed
 * Memory entries reach this chat's answers; on by default (`Conversation.personal_memory`, always sent).
 */
export const memoryOf = (c: Conversation | null | undefined, draft: boolean): boolean => (c ? c.personal_memory : draft);

/** The new chat's switch until it is created (the host creates every chat with it on). */
export const useDraftMemory = create<{ on: boolean }>(() => ({ on: true }));

/** A saved chat's switch is shown at once and put back if the host refuses, with the reason. */
export function setMemory(conversation: Conversation | null, on: boolean) {
  if (!conversation) return useDraftMemory.setState({ on });
  const id = conversation.id;
  const before = memoryOf(conversation, true);
  patchLocalConversation(id, { personal_memory: on });
  api()
    .patchConversation(id, { personal_memory: on })
    .catch((e) => {
      patchLocalConversation(id, { personal_memory: before });
      toast(translate(appLang(), "Personal memory was not changed: {reason}", { reason: errorText(e) }));
    });
}

/** A new chat just created with the switch off: the host made it on, so it is turned off before the first turn. */
export async function applyDraftMemory(id: string) {
  const { on } = useDraftMemory.getState();
  useDraftMemory.setState({ on: true });
  if (!on) await api().patchConversation(id, { personal_memory: false });
}
