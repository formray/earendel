import { useEffect } from "react";
import { isRunning, pendingFor, type AppData } from "@/state/app";
import { api, patchLocalConversation, useStore } from "@/state/store";
import { usePref } from "./prefs";

/** The chats to archive after `days` without activity (SessionSettings.toArchive): never a pinned one,
 *  one that is working or waiting for an answer, or the one on screen. At most ten at a time. */
export function toArchive(app: AppData, days: number, shown: string | null, now = Date.now()): string[] {
  if (days <= 0) return [];
  const limit = now - days * 86_400_000;
  return Object.values(app.conversations)
    .filter((c) => !c.archived && !c.pinned && c.updated_at > 0 && c.updated_at < limit && c.id !== shown && !isRunning(app, c.id) && pendingFor(app, c.id) === 0)
    .map((c) => c.id)
    .slice(0, 10);
}

/** Archives inactive chats as today's window does, at most once a minute (gap B.6: the host should). */
export function useAutoArchive() {
  const days = usePref("EarendelAutoArchiveDays");
  const app = useStore((s) => s.app);
  const shown = useStore((s) => s.activeId);
  useEffect(() => {
    if (days <= 0 || !useStore.getState().api) return;
    const id = setTimeout(() => {
      for (const c of toArchive(app, days, shown)) {
        patchLocalConversation(c, { archived: true });
        api().patchConversation(c, { archived: true }).catch(() => patchLocalConversation(c, { archived: false }));
      }
    }, 60_000);
    return () => clearTimeout(id);
  }, [app, days, shown]);
}
