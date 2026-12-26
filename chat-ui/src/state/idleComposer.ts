import { create } from "zustand";
import type { Delegations } from "./delegation";

// The visible composer lends this action only while empty. Its local selections are newer
// than the saved draft, and a card must never fill, clear or restore the person's input.
export const useIdleComposer = create<{ sender: { id: string; send: (text: string, parentId: string, projectJob?: boolean) => Promise<void> } | null }>(() => ({ sender: null }));

// Separate from the sender: an explicit addition goes to the live draft, even if it already has text.
export const useDraftAppender = create<{
  target: { id: string; project: string | null; append: (block: string) => void } | null;
}>(() => ({ target: null }));

// Only the active project composer can open a proposal. A receipt is a
// local reference, never a request to repeat a delegation or apply files.
export const useProposalOpener = create<{
  target: { id: string; project: string; show: (assignment: string) => void } | null;
  feed: Delegations | null;
  visibleMessage: string | null;
  direct: { conversation: string; project: string; id: string; busy: boolean; error?: string; apply: () => void } | null;
}>(() => ({ target: null, feed: null, visibleMessage: null, direct: null }));

// Search and delivery also reveal messages. Only the person's explicit jump from
// the composer should move keyboard focus to a running step or pending decision.
export class RevealProgress extends CustomEvent<string> {
  constructor(message: string) {
    super("earendel:reveal", { detail: message });
  }
}

export function delegationTarget(message: HTMLElement) {
  // The brief may be taller than the transcript. Observe the actual choices,
  // and focus their group without preselecting either answer.
  const approval = message.querySelector<HTMLElement>("[data-delegation-approval]");
  if (approval) return { focus: approval, watch: approval.querySelector<HTMLElement>("[data-delegation-actions]") ?? approval };
  const step = message.querySelector<HTMLElement>("[data-delegation-connector]")
    ?? message.querySelector<HTMLElement>("[data-delegation-step]");
  return step && { focus: step, watch: step };
}

// A terminal log or an external agent's answer must not be able to close its own code fence.
export function quoteOutput(heading: string, text: string) {
  function marks(pattern: RegExp) {
    let count = 2;
    for (const match of text.matchAll(pattern)) count = Math.max(count, match[0].length);
    return count + 1;
  }
  const ticks = marks(/`+/g), waves = marks(/~+/g);
  const fence = ticks <= waves ? "`".repeat(ticks) : "~".repeat(waves);
  // The host also recognizes @paths inside fences (at_references::tokens).
  // Escape only the trigger, keeping ordinary addresses and the original source intact.
  const quoted = text.replace(/(^|[\p{White_Space}([{"'])@/gu, "$1\\@");
  return [heading, fence, quoted, fence].join("\n");
}
