import { useEffect } from "react";
import type { Conversation } from "@/contract";
import { shouldMarkRead } from "@/state/read";
import { api, patchLocalConversation } from "@/state/store";
import { isTemporaryId } from "@/state/temporary";

/** A focus and a visibility change often come together: one mark is enough for both. */
const AGAIN_AFTER = 5000;
const last = new Map<string, number>();

function mark(id: string) {
  // A temporary chat is never in the list, so it has nothing to mark (today's markRead skips it too).
  if (document.hidden || isTemporaryId(id)) return;
  const at = Date.now();
  if (at - (last.get(id) ?? 0) < AGAIN_AFTER) return;
  last.set(id, at);
  patchLocalConversation(id, { last_read_at: at });
  api()
    .patchConversation(id, { last_read_at: at })
    .catch(() => {});
}

/**
 * The chat on screen is read (inventory 1.11): when it opens, when the window comes back (focus, or the
 * page shown again) and, while it stays on screen, when something new arrives. The host's automatic archive
 * (contract 1.26.1, B.6) leaves alone a chat read in the last 10 minutes, so the one being looked at stays.
 */
export function useMarkRead(conv: Conversation | undefined) {
  const id = conv?.id;
  useEffect(() => {
    if (!id) return;
    mark(id);
    const again = () => mark(id);
    window.addEventListener("focus", again);
    document.addEventListener("visibilitychange", again);
    return () => {
      window.removeEventListener("focus", again);
      document.removeEventListener("visibilitychange", again);
    };
  }, [id]);
  // Something new while it is on screen: marked once the update settles.
  useEffect(() => {
    if (!conv || !shouldMarkRead(conv) || document.hidden) return;
    const timer = setTimeout(() => {
      last.delete(conv.id);
      mark(conv.id);
    }, 1200);
    return () => clearTimeout(timer);
  }, [conv]);
}

/** Tests only: forget the marks made so far. */
export const forgetMarks = () => last.clear();
