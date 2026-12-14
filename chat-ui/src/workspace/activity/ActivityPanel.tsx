import { useState } from "react";
import { ChevronRight } from "lucide-react";
import { useLang, useT, plural } from "@/i18n/i18n";
import { cx } from "@/kit";
import { JobCard } from "@/pages/activity/JobList";
import { useStore } from "@/state/store";
import { useNow } from "@/ui/common";
import { chatJobs, isRunning, jobRequest } from "../jobs";
import { StopArcConfirm } from "../StopArc";

/**
 * Background activity (TerminalPage.swift, compact): the open chat's jobs. «Running N» with a card
 * per running job and its Stop; then «Finished N · K failed», which opens the finished jobs.
 */
export function ActivityPanel() {
  const t = useT();
  const lang = useLang();
  const conv = useStore((s) => s.conv);
  const [finishedOpen, setFinishedOpen] = useState(false);
  const [asking, setAsking] = useState(false);
  const now = useNow(chatJobs(conv).some(isRunning));
  if (!conv) return <p className="p-4 text-ui text-muted">{t("Open a chat: its jobs appear here.")}</p>;
  const jobs = chatJobs(conv);
  const running = jobs.filter(isRunning);
  const finished = jobs.filter((j) => !isRunning(j));
  const failed = finished.filter((j) => j.status === "failed").length;
  const card = (j: (typeof jobs)[number], onStop?: () => void) => (
    <li key={j.id}>
      <JobCard job={j} heading={jobRequest(conv, j)} now={now} density="compact" commands="all" onStop={onStop} />
    </li>
  );
  return (
    <div className="h-full space-y-2 overflow-y-auto p-3">
      <h3 className="text-ui font-semibold">{t("Running {n}", { n: running.length })}</h3>
      {running.length ? (
        <ul className="space-y-1.5">
          {running.map((j) => (
            card(j, () => setAsking(true))
          ))}
        </ul>
      ) : (
        <p className="text-small text-muted">{t("Arc is not working in this chat.")}</p>
      )}
      {finished.length > 0 && (
        <>
          <button type="button" aria-expanded={finishedOpen} onClick={() => setFinishedOpen(!finishedOpen)} className="flex items-center gap-1 text-small text-muted hover:text-ink">
            <ChevronRight size={12} className={cx("transition-transform", finishedOpen && "rotate-90")} />
            {t("Finished {n}", { n: finished.length }) + (failed ? " · " + plural(lang, failed, "1 failed", "{n} failed") : "")}
          </button>
          {finishedOpen && (
            <ul className="space-y-1.5">
              {finished.map((j) => (
                card(j)
              ))}
            </ul>
          )}
        </>
      )}
      {asking && <StopArcConfirm conversation={conv.conversation.id} onClose={() => setAsking(false)} />}
    </div>
  );
}
