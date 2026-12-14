import { useEffect, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import type { Message } from "@/contract";
import { useT } from "@/i18n/i18n";
import { contextUsage, formatTokens } from "@/state/commands";
import { useStore } from "@/state/store";
import { visibleBranch } from "@/state/tree";
import { copyText } from "./common";

// Today's «/status» panel above the composer (MessageInput.svelte 1816-1900): the chat's context usage (tokens,
// with no threshold since compaction is off today), the messages waiting their turn and the tasks running (each
// row only when there are some), and the chat's id, which a click copies.

const counted = (m: Message) => ({
  text: m.parts.flatMap((p) => (p.type === "text" ? [(p as { text: string }).text] : [])).join("\n\n"),
  extra: [...m.parts.filter((p) => p.type !== "text"), ...m.attachments],
  usage: m.usage,
});

export function StatusPanel({ conversationId, onClose }: { conversationId: string; onClose: () => void }) {
  const t = useT();
  const tokens = useStore((s) => {
    const c = s.conv;
    if (!c || c.conversation.id !== conversationId) return null;
    return contextUsage(visibleBranch(c.messages, c.conversation.current_message_id).map(counted));
  });
  const [queued, tasks] = useStore(
    useShallow((s) => {
      const messages = s.conv?.conversation.id === conversationId ? Object.values(s.conv.messages) : [];
      const waiting = new Set(messages.filter((m) => m.status === "queued").map((m) => m.id));
      // What runs in this chat: its answers under way and its developer jobs, each once.
      const running = new Set([
        ...(s.app.running[conversationId] ?? []),
        ...messages.filter((m) => m.status === "running").map((m) => m.id),
        ...Object.values(s.app.jobs).flatMap((j) => (j.conversation_id === conversationId && (j.status === "running" || j.status === "stopping") ? [j.message_id] : [])),
      ]);
      for (const id of waiting) running.delete(id);
      return [waiting.size, running.size];
    }),
  );
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(timer);
  }, [copied]);
  // Today's copyToClipboard falls back to a selected text area where the clipboard API is refused; so does copyText.
  const copy = () => void copyText(conversationId).then((ok) => ok && setCopied(true));
  const row = "flex min-h-5 items-center gap-3 text-muted";
  const value = "shrink-0 font-mono text-[10.5px] text-faint";
  return (
    <section aria-label={t("Status")} className="mx-1 mb-1.5 rounded-xl border border-line bg-bg text-[12px]">
      <div className="flex items-center justify-between px-3 py-1.5">
        <span className="text-ink">{t("Status")}</span>
        <button type="button" onClick={onClose} className="text-faint hover:text-ink">
          {t("Close")}
        </button>
      </div>
      <div className="space-y-0.5 px-3 pb-2">
        <div className={row}>
          <span className="min-w-0 flex-1 truncate">{t("Context usage")}</span>
          <span className={value}>{tokens == null ? t("unknown") : t("{n} tokens", { n: formatTokens(tokens) })}</span>
        </div>
        {queued > 0 && (
          <div className={row}>
            <span className="min-w-0 flex-1 truncate">{t("Queued messages")}</span>
            <span className={value}>{queued}</span>
          </div>
        )}
        {tasks > 0 && (
          <div className={row}>
            <span className="min-w-0 flex-1 truncate">{t("Tasks")}</span>
            <span className={value}>{tasks}</span>
          </div>
        )}
        <div className={row}>
          <span className="min-w-0 flex-1 truncate">{t("Chat ID")}</span>
          <button type="button" onClick={copy} className="max-w-72 min-w-0 truncate font-mono text-[10.5px] text-faint underline-offset-2 hover:text-ink hover:underline">
            {copied ? t("Copied") : conversationId}
          </button>
        </div>
      </div>
    </section>
  );
}
