import { useState } from "react";
import { SlidersHorizontal, X } from "lucide-react";
import { Dialog as RadixDialog } from "radix-ui";
import type { Conversation, PatchConversation } from "@/contract";
import { appLang, translate, useT } from "@/i18n/i18n";
import { IconButton } from "@/kit";
import { clean, type ChatParams } from "@/settings/chatControls";
import { Group, Row } from "@/settings/controls";
import { ModelParams, SystemPromptField } from "@/settings/ModelParams";
import { api, errorText, patchLocalConversation, toast, useStore } from "@/state/store";
import { supports } from "@/state/supports";

// Today's Top bar › Controls (Open WebUI's chat controls): one chat's own system prompt and model parameters.
// Host 1.31.0 keeps them on the conversation (`system_prompt`, `params`); a key the chat leaves out is the
// person's default from Settings › Chat, then the model's own.

// `params` is always sent since 1.31.0; a host before it sends neither field, whatever the type says.
export const controlsOf = (c: Conversation) => ({ system: c.system_prompt ?? "", params: (c.params as ChatParams | undefined) ?? {} });

/**
 * One change to the chat's controls: shown at once, sent as one PATCH, put back with a toast when the host
 * refuses it. `params` is the whole set (the host replaces it), built from what the store holds now.
 */
async function change(id: string, patch: { system_prompt?: string | null; params?: ChatParams }) {
  const c = useStore.getState().conv?.conversation;
  if (!c || c.id !== id) return;
  const before = controlsOf(c);
  const shown = (p: typeof patch) => ({ ...(p.system_prompt !== undefined && { system_prompt: p.system_prompt ?? "" }), ...(p.params && { params: p.params }) }) as Partial<Conversation>;
  patchLocalConversation(id, shown(patch));
  try {
    await api().patchConversation(id, patch as PatchConversation);
  } catch (e) {
    // Only what this change touched goes back: a save of the other field in between stays.
    patchLocalConversation(id, shown({ ...(patch.system_prompt !== undefined && { system_prompt: before.system }), ...(patch.params && { params: before.params }) }));
    toast(translate(appLang(), "The chat’s controls were not changed: {reason}", { reason: errorText(e) }));
  }
}

export function setChatSystem(id: string, text: string) {
  return change(id, { system_prompt: text.trim() === "" ? null : text });
}

export function setChatParam<K extends keyof ChatParams>(id: string, key: K, value: ChatParams[K] | undefined) {
  const c = useStore.getState().conv?.conversation;
  if (!c || c.id !== id) return Promise.resolve();
  return change(id, { params: clean({ ...controlsOf(c).params, [key]: value }) });
}

/** The top bar's Controls button and the panel it opens, on a host that keeps a chat's own values. */
export function ChatControls({ conversation }: { conversation: Conversation }) {
  const t = useT();
  const able = useStore((s) => supports(s.system?.protocol, "controls"));
  const [open, setOpen] = useState(false);
  if (!able) return null;
  const set = controlsOf(conversation);
  // An empty stop list is a key the chat sets, but changes nothing: not counted.
  const count = (set.system.trim() ? 1 : 0) + Object.values(set.params).filter((v) => !(Array.isArray(v) && v.length === 0)).length;
  return (
    <RadixDialog.Root
      open={open}
      onOpenChange={(o) => {
        // Escape or a click outside closes the panel without leaving the field being edited: leave it first, so
        // what was typed is saved as it is when the field is left.
        if (!o && document.activeElement instanceof HTMLElement) document.activeElement.blur();
        setOpen(o);
      }}
    >
      <RadixDialog.Trigger asChild>
        <IconButton label={count ? t("Controls · {n} set for this chat", { n: count }) : t("Controls")} className="relative data-[state=open]:bg-panel">
          <SlidersHorizontal size={16} />
          {count > 0 && <span aria-hidden="true" className="absolute top-1.5 right-1.5 h-1.5 w-1.5 rounded-full bg-accent" />}
        </IconButton>
      </RadixDialog.Trigger>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="fixed inset-0 z-40 animate-fade-in bg-black/20" />
        <RadixDialog.Content
          // The keyboard starts on the panel, not on Close: Close's tooltip would open on focus and take the first Escape.
          onOpenAutoFocus={(e) => {
            e.preventDefault();
            (e.currentTarget as HTMLElement).focus();
          }}
          className="fixed top-2 right-2 bottom-2 z-[41] flex w-[min(440px,calc(100vw-16px))] animate-sheet-in flex-col rounded-dialog border border-line bg-bg shadow-pop outline-none">
          <header className="flex shrink-0 items-start gap-3 border-b border-line px-4 pt-3.5 pb-3">
            <div className="min-w-0 flex-1">
              <RadixDialog.Title className="text-title font-semibold">{t("Controls")}</RadixDialog.Title>
              <RadixDialog.Description className="mt-0.5 truncate text-[12.5px] text-muted">{t("For “{title}” only", { title: conversation.title || t("New chat") })}</RadixDialog.Description>
            </div>
            <RadixDialog.Close asChild>
              <IconButton label={t("Close")}>
                <X size={16} />
              </IconButton>
            </RadixDialog.Close>
          </header>
          <div className="min-h-0 flex-1 space-y-5 overflow-y-auto px-3 py-4">
            <Group title={t("System prompt")}>
              <Row detail={t("Instructions Arc follows in this chat, in place of your default.")} below={<SystemPromptField label={t("This chat’s system prompt")} value={set.system} onSave={(v) => void setChatSystem(conversation.id, v)} />} />
            </Group>
            <Group title={t("Advanced parameters")} footnote={t("Default is your value in Settings › Chat, or the model’s own when you have none.")}>
              <ModelParams value={set.params} onSet={(key, value) => void setChatParam(conversation.id, key, value)} />
            </Group>
          </div>
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}
