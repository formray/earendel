import { useId, type ReactNode } from "react";
import { useT } from "@/i18n/i18n";
import type { Job } from "@/contract";
import { JobList, type JobCardProps } from "@/pages/activity/JobList";
import { chatProject, projectIdOfDir } from "@/state/projects";
import { isTemporary } from "@/state/temporary";
import { useRoute } from "@/state/route";
import { useStore } from "@/state/store";
import { useNow } from "@/ui/common";
import { chatJobs, isRunning, jobRequest } from "../jobs";
import { ProjectCheck } from "./ProjectCheck";

/**
 * «Arc's commands» (TerminalPage.swift): «In progress» with the shown chat's running jobs, or a line
 * saying Arc is not working; then «This session's jobs», newest first. Each job opens in 6d's shared
 * card to its steps and every command Arc ran, with its exit and its saved output (1.8.0).
 */
export function ArcCommands({ onStop }: { onStop: () => void }) {
  const t = useT();
  const conv = useStore((s) => s.conv);
  const route = useRoute();
  const jobs = chatJobs(conv);
  const running = jobs.filter(isRunning);
  const done = jobs.filter((j) => !isRunning(j));
  const now = useNow(running.length > 0);
  if (!conv) return <p className="p-4 text-ui text-muted">{t("Open a chat to see Arc's commands.")}</p>;
  const chat = conv.conversation;
  const project = route === chat.id && !isTemporary(chat) ? chatProject(chat) : null;
  const latest = project && chat.personal_memory && !chat.archived && !running.length
    ? done.find(j => !j.undone && projectIdOfDir(j.project_dir) === project) : undefined;
  // The host records test observations after job.finish and before turn completion.
  const source = latest && conv.messages[latest.message_id]?.status !== "running" ? latest : undefined;
  const list = (shown: Job[], action?: JobCardProps["commandAction"]) => <JobList jobs={shown} now={now} heading={(j) => jobRequest(conv, j)} density="compact" commands="all" onStop={onStop} commandAction={action} />;
  const past = (action?: JobCardProps["commandAction"]) => (
    <Section title={t("This session's jobs")}>{done.length ? list(done, action) : !jobs.length && <Quiet>{t("Arc has not run anything in this chat yet. Its commands appear here while it works.")}</Quiet>}</Section>
  );
  return (
    <div className="h-full space-y-4 overflow-y-auto p-2">
      <Section title={t("In progress")}>{running.length ? list(running) : <Quiet>{t("Arc is not working.")}</Quiet>}</Section>
      {project ? <ProjectCheck key={JSON.stringify([chat.id, project])} chat={chat.id} project={project} source={source}>{past}</ProjectCheck> : past()}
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
