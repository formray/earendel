import { create } from "zustand";
import { api, errorText, followAppEvents } from "@/state/store";
import { chatOf, clearPair, loadPair, updatePair, type Pair, type PairAction, type PairView } from "./pair";
import { refreshWorktrees } from "./store";

type Panel = { pair?: Pair; rows?: PairView["rows"]; busy?: boolean; error?: string; cancelWatch?: () => void };
export const usePairQueue = create<Record<string, Panel>>(() => ({}));
const show = (project: string, value: Panel) => usePairQueue.setState({ [project]: value });

/** Watch the exact assistant turn even when the dialog is closed. /turns is a small fallback
 * for a missed event (including completion before the send returned), never a transcript poll. */
function watch(view: PairView, auto: boolean) {
  const { pair, rows } = view;
  const n = rows.findIndex(row => row.status === "running");
  if (n < 0) return;
  const chat = chatOf(pair, n);
  const answer = pair.tasks[n]!.answer;
  let timer: ReturnType<typeof setTimeout>;
  let active = true;
  const next = () => {
    if (active) void runQueue(pair.project, auto ? "next" : "inspect", pair.id);
  };
  const unsubscribe = followAppEvents(e => {
    if (e.type === "turn.finished" && e.conversation_id === chat && e.data.message_id === answer) next();
  });
  const poll = async () => {
    try {
      const { turns } = await api().turns();
      if (!turns.some(t => t.conversation_id === chat && t.message_id === answer)) return next();
    } catch {
      // The persisted queue remains available after reconnecting.
    }
    if (active) timer = setTimeout(poll, 15_000);
  };
  timer = setTimeout(poll, 1500);
  return () => {
    active = false;
    clearTimeout(timer);
    unsubscribe();
  };
}

export async function runQueue(project: string, action: PairAction, expected?: string) {
  const last = usePairQueue.getState()[project];
  if (last?.busy || (action === "inspect" && last?.cancelWatch && !expected)) return;
  last?.cancelWatch?.();
  show(project, { pair: last?.pair, rows: last?.rows, busy: true });
  try {
    if (action === "inspect" && !loadPair(project)) return show(project, {});
    const view = await updatePair(project, action, expected);
    if (typeof action === "object" || last?.pair?.tasks.some(t => !t.ready)) void refreshWorktrees(project);
    show(project, { ...view, cancelWatch: watch(view, action !== "inspect") });
  } catch (e) {
    let pair: Pair | null = null;
    try {
      pair = loadPair(project);
    } catch {
      // Report the original storage error without starting work.
    }
    show(project, { pair: pair ?? undefined, rows: pair?.id === last?.pair?.id ? last?.rows : undefined, error: errorText(e) });
  }
}

export function forgetQueue(project: string, id: string) {
  const state = usePairQueue.getState()[project];
  if (state?.busy) return;
  try {
    clearPair(project, id);
    state?.cancelWatch?.();
    show(project, {});
  } catch (e) {
    show(project, { ...state, error: errorText(e) });
  }
}
