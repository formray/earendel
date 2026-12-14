import { useEffect, useState } from "react";
import { Dialog } from "radix-ui";
import { MessageSquareText, Search } from "lucide-react";
import type { SearchHit } from "@/contract";
import { useLang, useT } from "@/i18n/i18n";
import { navigate } from "@/state/route";
import { api, errorText } from "@/state/store";
import { cx, Spinner, when } from "./common";

/**
 * One row per chat, as today's sidebar search and Open WebUI's search list it: the host answers a title hit and
 * each message hit apart (walk 2026-12-08 row 1.10, B3). A chat keeps the place of its first hit; its first
 * matching message, when there is one, gives the row its snippet and is the one opened.
 */
export function oneRowPerChat(hits: SearchHit[]): SearchHit[] {
  const rows = new Map<string, SearchHit>();
  for (const h of hits) {
    const kept = rows.get(h.conversation_id);
    if (!kept) rows.set(h.conversation_id, h);
    else if (!kept.message_id && h.message_id) rows.set(h.conversation_id, h);
  }
  return [...rows.values()];
}

/** Search across chats: titles, questions and Arc's answers (inventory 1.8), on the host's index. */
export function SearchDialog({ onClose }: { onClose: () => void }) {
  const t = useT();
  const lang = useLang();
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [sel, setSel] = useState(0);
  useEffect(() => {
    const query = q.trim();
    if (!query) return;
    let alive = true;
    const timer = setTimeout(async () => {
      setBusy(true);
      try {
        const r = await api().search(query, 30);
        if (alive) {
          setHits(oneRowPerChat(r.hits));
          setErr(null);
          setSel(0);
        }
      } catch (e) {
        if (alive) setErr(errorText(e));
      } finally {
        if (alive) setBusy(false);
      }
    }, 180);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [q]);
  const shown = q.trim() ? hits : null;
  const open = (h: SearchHit) => {
    onClose();
    navigate(h.conversation_id);
    if (h.message_id) setTimeout(() => window.dispatchEvent(new CustomEvent("earendel:reveal", { detail: h.message_id })), 400);
  };
  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-black/30" />
        <Dialog.Content className="fixed top-[12%] left-1/2 z-[41] w-[min(640px,calc(94vw/var(--ui-scale,1)))] -translate-x-1/2 overflow-hidden rounded-2xl border border-line bg-raised shadow-2xl outline-none">
          <Dialog.Title className="sr-only">{t("Search chats")}</Dialog.Title>
          <Dialog.Description className="sr-only">{t("Search titles, your questions and Arc's answers")}</Dialog.Description>
          <div className="flex items-center gap-2 border-b border-line px-4">
            <Search size={16} className="text-faint" />
            <input
              autoFocus
              value={q}
              onChange={(e) => setQ(e.target.value)}
              onKeyDown={(e) => {
                if (!shown?.length) return;
                if (e.key === "ArrowDown") {
                  e.preventDefault();
                  setSel((sel + 1) % shown.length);
                } else if (e.key === "ArrowUp") {
                  e.preventDefault();
                  setSel((sel - 1 + shown.length) % shown.length);
                } else if (e.key === "Enter") {
                  e.preventDefault();
                  open(shown[sel]!);
                }
              }}
              placeholder={t("Search titles, your questions and Arc's answers")}
              aria-label={t("Search chats")}
              autoComplete="off"
              autoCorrect="off"
              autoCapitalize="off"
              spellCheck={false}
              className="h-12 flex-1 bg-transparent text-[14.5px] outline-none placeholder:text-faint"
            />
            {busy && <Spinner className="text-faint" />}
          </div>
          <ul className="max-h-[calc(55vh/var(--ui-scale,1))] overflow-y-auto p-1.5" role="listbox" aria-label={t("Results")}>
            {err && <li className="px-3 py-2 text-[13px] text-bad">{err}</li>}
            {shown?.map((h, i) => (
              <li key={h.conversation_id + (h.message_id ?? "") + i} role="option" aria-selected={i === sel}>
                <button type="button" onMouseEnter={() => setSel(i)} onClick={() => open(h)} className={cx("flex w-full items-start gap-2.5 rounded-lg px-3 py-2 text-left", i === sel && "bg-panel")}>
                  <MessageSquareText size={15} className="mt-0.5 shrink-0 text-faint" />
                  <span className="min-w-0 flex-1">
                    <span className="flex items-center gap-2">
                      <span className="truncate text-[13.5px] font-medium">{h.title}</span>
                      <span className="ml-auto shrink-0 text-[11.5px] text-faint">{when(h.at, lang)}</span>
                    </span>
                    {h.snippet && <span className="mt-0.5 line-clamp-2 block text-[12.5px] text-muted">{h.snippet}</span>}
                  </span>
                </button>
              </li>
            ))}
            {shown && !shown.length && !busy && <li className="px-3 py-3 text-[13px] text-faint">{t("Nothing found.")}</li>}
            {!q.trim() && <li className="px-3 py-3 text-[12.5px] text-faint">{t("Type to search every chat, archived ones included.")}</li>}
          </ul>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
