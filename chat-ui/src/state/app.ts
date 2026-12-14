import type { Approval, ChatEvent, Conversation, Folder, ImportStatus, Job, RunningTurn } from "@/contract";
import { undoneJobs } from "./conversation";

/** What the sidebar and notifications need, kept from `GET /conversations` and the app stream (§5.2). */
export type AppData = {
  conversations: Record<string, Conversation>;
  folders: Record<string, Folder>;
  /** conversation id → assistant message ids whose turn is running. */
  running: Record<string, string[]>;
  jobs: Record<string, Job>;
  approvals: Record<string, Approval>;
  /** The first-start import of a 0.5 install's chats (1.51.0): `GET /import`, then `import.updated`. */
  import: ImportStatus | null;
  seq: number;
};

export const emptyApp = (): AppData => ({ conversations: {}, folders: {}, running: {}, jobs: {}, approvals: {}, import: null, seq: 0 });

/** `running` from `GET /turns` (1.10.0): the answers under way when the page loads, oldest first per chat. */
export function runningFrom(turns: RunningTurn[]): AppData["running"] {
  const running: AppData["running"] = {};
  for (const t of [...turns].sort((x, y) => x.created_at - y.created_at)) (running[t.conversation_id] ??= []).push(t.message_id);
  return running;
}

export type AppApplied = { data: AppData; refresh?: "models" | "settings" } | { reload: string };

/** Applies one app-stream event. Pure. Its own seq numbering, separate from every conversation's. */
export function applyAppEvent(d: AppData, e: ChatEvent): AppApplied {
  if (e.seq == null) return { data: d };
  if (d.seq && e.seq <= d.seq) return { data: d };
  if (d.seq && e.seq > d.seq + 1) return { reload: "gap" };
  const n: AppData = { ...d, seq: e.seq };
  const conv = e.conversation_id ?? undefined;
  switch (e.type) {
    case "snapshot_required":
      return { reload: e.data.reason };
    case "conversation.created":
    case "conversation.updated":
      n.conversations = { ...d.conversations, [e.data.id]: e.data };
      return { data: n };
    case "conversation.deleted": {
      const { [e.data.id]: _gone, ...rest } = d.conversations;
      n.conversations = rest;
      return { data: n };
    }
    case "turn.started":
      if (conv) n.running = { ...d.running, [conv]: [...(d.running[conv] ?? []).filter((x) => x !== e.data.message_id), e.data.message_id] };
      return { data: n };
    case "turn.finished":
      if (conv) n.running = { ...d.running, [conv]: (d.running[conv] ?? []).filter((x) => x !== e.data.message_id) };
      return { data: n };
    case "job.started":
    case "job.finished":
      n.jobs = { ...d.jobs, [e.data.id]: e.data };
      return { data: n };
    case "job.undone":
      n.jobs = undoneJobs(d.jobs, e.data.job_ids, true);
      return { data: n };
    case "job.redone":
      n.jobs = undoneJobs(d.jobs, [e.data.job_id], false);
      return { data: n };
    case "approval.requested":
    case "approval.resolved":
      n.approvals = { ...d.approvals, [e.data.id]: e.data };
      return { data: n };
    case "import.updated":
      n.import = e.data;
      return { data: n };
    case "settings.updated":
      return { data: n, refresh: "settings" };
    case "models.updated":
      return { data: n, refresh: "models" };
    default:
      return { data: n };
  }
}

export const isRunning = (d: AppData, id: string) =>
  (d.running[id]?.length ?? 0) > 0 || Object.values(d.jobs).some((j) => j.conversation_id === id && (j.status === "running" || j.status === "stopping"));

export const pendingFor = (d: AppData, id: string) =>
  Object.values(d.approvals).filter((a) => a.conversation_id === id && a.status === "pending").length;
