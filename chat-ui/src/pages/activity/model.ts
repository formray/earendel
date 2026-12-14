import type { FileChange, Job } from "@/contract";
import { translate, type Lang } from "@/i18n/i18n";
import type { AgentRow, AgentsState } from "../agents/api";
import { elapsed } from "../agents/model";

/** The page's states (WorkspaceLocal.swift `ActivityState`), in the filter's order. */
export const STATES = [
  { id: "running", label: "In progress" },
  { id: "done", label: "Finished|job" },
  { id: "stopped", label: "Stopped" },
  { id: "failed", label: "Failed" },
  { id: "undone", label: "Undone" },
] as const;
export type ActivityState = (typeof STATES)[number]["id"];

export const stateLabel = (s: ActivityState) => STATES.find((x) => x.id === s)!.label;

/** A job's state as the page groups it: the host's status, with «stopping» still in progress. */
export function stateOf(job: Job): ActivityState {
  // Undone wins over how it ended (ActivityState.swift: «an undone job still read "Finito"»); 1.56.0.
  if (job.undone === true && job.status !== "running" && job.status !== "stopping") return "undone";
  switch (job.status) {
    case "running":
    case "stopping":
      return "running";
    case "delivered":
      return "done";
    case "stopped":
      return "stopped";
    case "failed":
      return "failed";
  }
}

export function filterJobs(jobs: Job[], f: { project?: string; state?: ActivityState }): Job[] {
  return jobs.filter((j) => (!f.project || j.project === f.project) && (!f.state || stateOf(j) === f.state));
}

const newestFirst = (a: Job, b: Job) => b.started_at - a.started_at;

/** The history: one group per project, the project worked on last first, its newest job first. */
export function byProject(jobs: Job[]): { project: string; jobs: Job[] }[] {
  const groups = new Map<string, Job[]>();
  for (const j of [...jobs].sort(newestFirst)) groups.set(j.project, [...(groups.get(j.project) ?? []), j]);
  return [...groups].map(([project, list]) => ({ project, jobs: list }));
}

export const projectsOf = (jobs: Job[]) => byProject(jobs).map((g) => g.project);

/** How long the job took, or has been going (`now` in milliseconds, as the host counts). */
export function duration(job: Job, now: number): string {
  const end = stateOf(job) === "running" ? now : job.finished_at;
  return end ? elapsed(end - job.started_at) : "";
}

const CHANGES = {
  added: ["Wrote 1 file", "Wrote {n} files"],
  modified: ["Edited 1 file", "Edited {n} files"],
  deleted: ["Removed 1 file", "Removed {n} files"],
} as const;

/** «Wrote 2 files · Changed 1 file», from the job's file changes. */
export function changeLine(lang: Lang, changes: FileChange[]): string {
  return (Object.keys(CHANGES) as (keyof typeof CHANGES)[])
    .map((kind) => {
      const n = changes.filter((c) => c.change === kind).length;
      return n ? translate(lang, CHANGES[kind][n === 1 ? 0 : 1], { n }) : "";
    })
    .filter(Boolean)
    .join(" · ");
}

/**
 * The helpers to hang under a job (TerminalPage.swift `jobCard`): the agent tree of the job's chat, under
 * that chat's newest job, since the agent state names the chat and not the journal.
 */
export function helpersOf(job: Job, jobs: Job[], state: AgentsState | null | undefined): AgentRow[] {
  const tree = state?.jobs.find((t) => t.chat_id === job.conversation_id);
  const newest = jobs.filter((j) => j.conversation_id === job.conversation_id).sort(newestFirst)[0];
  return tree && newest?.id === job.id ? (tree.agents ?? []) : [];
}

export const ACTIVITY_DATA_STRINGS = [...STATES.map((s) => s.label), ...Object.values(CHANGES).flat()];
