import { useEffect } from "react";
import { create } from "zustand";
import type { Conversation } from "@/contract";
import { appLang, translate } from "@/i18n/i18n";
import { api, errorText, patchLocalConversation, toast, useStore } from "./store";
import { supports } from "./supports";

// A chat's variables (protocol 1.34.0; today's Open WebUI «Chat Variables»): the fields a Workspace model's own
// System Prompt defines with {{chat.variables.key | type:prop=value…}} (today's info.meta.chat_variables_schema,
// Chat.svelte 640-689; never the person's or the chat's prompt: host 1aeb8d1f2), and this chat's values for them. Today's rules (Chat.svelte, getChatVariablesForm): a field shows its stored
// value, else its default; sending waits for the form when no field has either, or a required one has neither.

export type VariableValue = string | number | boolean;

/**
 * One field as `GET /conversations/{id}/variable-fields` gives it (the contract's `VariableFields`, whose optional
 * properties it types as `unknown`): the kinds the form reads them as.
 */
export type VariableField = {
  key: string;
  type: string;
  required: boolean;
  label?: string;
  placeholder?: string;
  default?: VariableValue;
  options?: string[];
  min?: number | string;
  max?: number | string;
  step?: number | string;
  minlength?: number;
  maxlength?: number;
};

/** This chat's values (`Conversation.variables`, 1.34.0; a host before it sends none). */
export const variablesOf = (c: Conversation | null): Record<string, VariableValue> => (c?.variables as Record<string, VariableValue> | null | undefined) ?? {};

const has = (v: unknown) => v !== undefined && v !== null && v !== "";

/** Today's form: each field with the value it starts from, and whether sending must wait for it. */
export function formOf(fields: VariableField[], values: Record<string, VariableValue>) {
  const empty = fields.length > 0 && fields.every((f) => !has(values[f.key]) && !has(f.default));
  const missing = fields.some((f) => f.required && !has(values[f.key]) && !has(f.default));
  const start: Record<string, VariableValue> = {};
  for (const f of fields) start[f.key] = has(values[f.key]) ? values[f.key]! : has(f.default) ? f.default! : "";
  return { start, empty, missing, waits: empty || missing };
}

/** The fields of the chat on screen, fetched again when the prompt it uses changes. */
export const useVariableFields = create<{ key: string; fields: VariableField[] }>(() => ({ key: "", fields: [] }));

/**
 * Keeps `useVariableFields` on the fields of the model the composer's chat uses; returns them. A saved chat's come
 * from its own route, a new chat's from `GET /variable-fields?model=`; both are asked again when the model changes,
 * as today's form follows the selected model. `model`: the chat's choice, else the default that answers.
 */
/** One empty list, so a read before the fields come gives React the same value each time (a new `[]` per read
 *  is an uncached `useSyncExternalStore` snapshot: extra renders, a possible loop). */
const NO_FIELDS: VariableField[] = [];

export function useChatVariableFields(conversation: Conversation | null, model: string | null): VariableField[] {
  const able = useStore((s) => supports(s.system?.protocol, "variables"));
  const id = conversation?.id ?? null;
  const key = !able ? "" : `${id ?? "new"}\u0000${model ?? ""}`;
  useEffect(() => {
    if (!key) {
      useVariableFields.setState({ key: "", fields: [] });
      return;
    }
    if (useVariableFields.getState().key === key) return;
    useVariableFields.setState({ key, fields: [] });
    api()
      .request<{ fields: VariableField[] }>("GET", id ? `/conversations/${id}/variable-fields` : model ? `/variable-fields?model=${encodeURIComponent(model)}` : "/variable-fields")
      .then((r) => useVariableFields.getState().key === key && useVariableFields.setState({ fields: r.fields ?? [] }))
      .catch(() => undefined);
  }, [id, key, model]);
  return useVariableFields((s) => (s.key === key ? s.fields : NO_FIELDS));
}

/** A new chat's values, kept until its first send creates it (today sent them with that first message). */
export const useDraftVariables = create<{ values: Record<string, VariableValue> }>(() => ({ values: {} }));

/** The composer's values: the chat's, or a new chat's draft. */
export const valuesFor = (c: Conversation | null) => (c ? variablesOf(c) : useDraftVariables.getState().values);

/** Detach the values at Send so a later form starts empty even while the host is busy. */
export function takeDraftVariables() {
  const { values } = useDraftVariables.getState();
  useDraftVariables.setState({ values: {} });
  return values;
}

/** A new chat just created: its draft values are stored before the first turn reads the prompt. */
export async function applyDraftVariables(id: string, values = takeDraftVariables()) {
  if (Object.keys(values).length) await api().patchConversation(id, { variables: values } as never);
}

/** Today's save: the form's values over the chat's, the whole map in one PATCH; put back with a toast if refused. */
export async function saveVariables(id: string | null, values: Record<string, VariableValue>) {
  if (!id) return useDraftVariables.setState((d) => ({ values: { ...d.values, ...values } }));
  const c = useStore.getState().conv?.conversation;
  if (!c || c.id !== id) return;
  const before = variablesOf(c);
  const next = { ...before, ...values };
  patchLocalConversation(id, { variables: next } as Partial<Conversation>);
  try {
    await api().patchConversation(id, { variables: next } as never);
  } catch (e) {
    patchLocalConversation(id, { variables: before } as Partial<Conversation>);
    toast(translate(appLang(), "Failed to save chat variables: {reason}", { reason: errorText(e) }));
  }
}
