import { useId, type ReactNode } from "react";
import { useT } from "@/i18n/i18n";
import type { Job } from "@/contract";
import { JobList } from "@/pages/activity/JobList";
import { useStore } from "@/state/store";
import { useNow } from "@/ui/common";
import { chatJobs, isRunning, jobRequest } from "../jobs";

/**
 * «Arc's commands» (TerminalPage.swift): «In progress» with the shown chat's running jobs, or a line
 * saying Arc is not working; then «This session's jobs», newest first. Each job opens in 6d's shared
 * card to its steps and every command Arc ran, with its exit and its saved output (1.8.0).
 */
export function ArcCommands({ onStop }: { onStop: () => void }) {
  const t = useT();
  const conv = useStore((s) => s.conv);
  const jobs = chatJobs(conv);
  const running = jobs.filter(isRunning);
  const done = jobs.filter((j) => !isRunning(j));
  const now = useNow(running.length > 0);
  if (!conv) return <p className="p-4 text-ui text-muted">{t("Open a chat to see Arc's commands.")}</p>;
  const list = (shown: Job[]) => <JobList jobs={shown} now={now} heading={(j) => jobRequest(conv, j)} density="compact" commands="all" onStop={onStop} />;
  return (
    <div className="h-full space-y-4 overflow-y-auto p-2">
      <Section title={t("In progress")}>{running.length ? list(running) : <Quiet>{t("Arc is not working.")}</Quiet>}</Section>
      <Section title={t("This session's jobs")}>{done.length ? list(done) : !jobs.length && <Quiet>{t("Arc has not run anything in this chat yet. Its commands appear here while it works.")}</Quiet>}</Section>
    </div>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <section aria-labelledby={id}>
      <h3 id={id} className="px-1 pb-1.5 text-[11px] font-semibold tracking-wide text-faint uppercase">
        {title}
      </h3>
      {children}
    </section>
  );
}

const Quiet = ({ children }: { children: ReactNode }) => <p className="px-1 text-ui text-muted">{children}</p>;
