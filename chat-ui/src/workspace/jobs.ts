import type { Job } from "@/contract";
import type { ConvState } from "@/state/conversation";
import { chatProject, projectIdOfDir } from "@/state/projects";

/** The shown chat's jobs, newest first. */
export const chatJobs = (conv: ConvState | null): Job[] => (conv ? Object.values(conv.jobs).sort((a, b) => b.started_at - a.started_at) : []);

/** Project menus and Changes follow a move. Historical cards still name their original job. */
export function latestProjectJob(conv: ConvState | null): Job | null {
  const project = conv && chatProject(conv.conversation);
  return chatJobs(conv).find((job) => !project || projectIdOfDir(job.project_dir) === project) ?? null;
}

export const isRunning = (job: Job) => job.status === "running" || job.status === "stopping";

/** The person's words that started `job`: the host's `request` (1.10.0), else the text of the message its answer replies to. */
export function jobRequest(conv: ConvState, job: Job): string {
  const answer = conv.messages[job.message_id];
  const asked = answer?.parent_id ? conv.messages[answer.parent_id] : undefined;
  const text = job.request ?? (asked?.parts ?? []).flatMap((p) => (p.type === "text" ? [p.text] : [])).join(" ");
  return text.replace(/\s+/g, " ").trim();
}

/** The folder of the chat's project, as its newest job worked in it (null: the chat has none yet). */
export const projectDir = (conv: ConvState | null): string | null => chatJobs(conv)[0]?.project_dir ?? null;
