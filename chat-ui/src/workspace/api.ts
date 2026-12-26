import { api } from "@/state/store";
import type { CreateTerminal, ProjectFile, ProjectFileSaved, ProjectInfo, ProjectTree, TerminalInfo } from "@/contract";
import type { RedoResult, RestoreResult, Review } from "./types";
import type { UndoSource } from "./undo/source";

/**
 * The host routes of the workspace panels that the shared client does not have. Terminals are
 * contract 1.4.0 with 1.9.0's conversation, level and interrupt; the review is the v1 plan (`/jobs/{id}/review`, `undo`, `redo`, the shape of
 * today's `/earendel/projects/review`); the project routes are contract 1.7.0.
 */
const q = (params: Record<string, string | number | undefined>) => {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== "") p.set(k, String(v));
  const s = p.toString();
  return s ? "?" + s : "";
};

export type SessionKind = "shell" | "codex" | "claude" | "grok" | "hermes" | "ssh";
export type NewSession = { name: string; kind: SessionKind; host?: string; folder?: string };
export type TerminalSession = NewSession & { id: string; attached: boolean; exited?: boolean; exit_code?: number | null };
export type ProjectSessions = { tmux: boolean; agents: string[]; sessions: TerminalSession[] };

export const terminals = {
  create: (c: CreateTerminal) => api().request<TerminalInfo>("POST", "/terminals", c),
  sessions: (conversation_id: string) => api().request<ProjectSessions>("GET", "/terminals/sessions" + q({ conversation_id })),
  /** Reattaching sends only the opaque id. Neither the old CLI nor the SSH destination is relaunched. */
  attach: (conversation_id: string, session: TerminalSession | NewSession, cols: number, rows: number) =>
    api().request<TerminalInfo>("POST", "/terminals/sessions", { conversation_id, cols, rows, ...("id" in session ? { id: session.id } : session) }),
  endSession: (conversation_id: string, id: string) => api().request<{ ok: true }>("POST", "/terminals/sessions/stop", { conversation_id, id }),
  input: (id: string, data: string) => api().request<void>("POST", `/terminals/${id}/input`, { data }),
  resize: (id: string, cols: number, rows: number) => api().request<void>("POST", `/terminals/${id}/resize`, { cols, rows }),
  /** Ctrl-C to what runs in the foreground; 409 once the shell has ended. */
  interrupt: (id: string) => api().request<void>("POST", `/terminals/${id}/interrupt`),
  /**
   * Hangs the shell up. `keepalive` lets the request outlive the page, because closing the window
   * or reloading it closes every shell; the shared client's fetch would be cancelled there.
   */
  close: (id: string) =>
    fetch(`${api().base}/terminals/${id}`, {
      method: "DELETE",
      keepalive: true,
      credentials: "include",
      headers: api().endpoint.token ? { Authorization: `Bearer ${api().endpoint.token}` } : {},
    }).then(() => undefined),
  streamUrl: (id: string) => `${api().base}/terminals/${id}/stream`,
};

/** A chat file's bytes as text (the editor's read-only attachment, 3.11). */
export const attachments = {
  text: (id: string) => api().fetch("GET", `/attachments/${id}/content`).then((r) => r.text()),
};

export const project = {
  info: (conversation: string) => api().request<ProjectInfo>("GET", `/conversations/${conversation}/project`),
  /** One folder's entries ("" is the project folder). */
  folder: (conversation: string, path = "") => api().request<ProjectTree>("GET", `/conversations/${conversation}/project/tree${q({ path })}`),
  /** The files and folders whose path holds `query`, across the project. */
  find: (conversation: string, query: string) => api().request<ProjectTree>("GET", `/conversations/${conversation}/project/tree${q({ q: query })}`),
  read: (conversation: string, path: string) => api().request<ProjectFile>("GET", `/conversations/${conversation}/project/file${q({ path })}`),
  /** Writes `text` with the file's own line ends; `stamp` is what was read, so a change on disk answers 409. */
  write: (conversation: string, path: string, text: string, stamp: string) =>
    api().request<ProjectFileSaved>("PUT", `/conversations/${conversation}/project/file${q({ path })}`, { text }, { "If-Match": stamp }),
  contentUrl: (conversation: string, path: string) => `${api().base}/conversations/${conversation}/project/file/content${q({ path })}`,
};

export const review = {
  get: (job: string) => api().request<Review>("GET", `/jobs/${job}/review`),
  undo: (job: string, o: { skip_changed?: boolean; through_job_id?: string } = {}) => api().request<RestoreResult>("POST", `/jobs/${job}/undo`, o),
  redo: (job: string) => api().request<RedoResult>("POST", `/jobs/${job}/redo`, {}),
};

/** A job id locates the folder. Its review can name a different, more recent job. */
export const jobUndo = (job: string, folder?: string, selectedJob?: string): UndoSource => ({
  folder, selectedJob, review: () => review.get(job), undo: review.undo, redo: review.redo,
});

/** The session token for streams read with `fetch` (the shell's Bearer, §2). */
export const token = () => api().endpoint.token;

export type Agent = "codex-local" | "codex" | "claude" | "grok";
export type Reviewer = "claude" | "grok";
export type Verification = {
  status: "running" | "passed" | "failed" | "interrupted" | "stale" | "unsupported";
  exit_code: number | null;
  checked_at: number;
};
export type FileCheck = Verification & { details: string };
export type ReviewDispatch = {
  state: "queued" | "launched" | "blocked" | "interrupted";
  recovered: boolean;
  review_id?: string | null;
};
export type Proposal = {
  state: "pending" | "applied" | "undone";
  files: { path: string; before: string | null; after: string }[];
};
type RequestMode = { mode: "edit"; reviewer?: Reviewer; auto_repair?: true } | { mode: "review"; source_id: string };
export type AgentActivity = {
  last_event_at: number;
  event_count: number;
  last_event: "started" | "command_started" | "command_completed" | "tool_started" | "tool_completed" | "update" | "response" | "finished" | "error";
};
export type Assignment = {
  id: string; conversation_id: string; agent: Agent; model?: string | null; task: string;
  mode?: "edit" | "review"; source_id?: string | null; proposal?: Proposal | null;
  review_dispatch?: ReviewDispatch | null;
  repair_state?: "waiting" | "queued" | "launched" | "blocked" | "done" | null;
  revision_of?: string | null;
  verdict?: "changes_requested" | "clear" | "unknown" | null;
  status: "running" | "completed" | "failed" | "cancelled" | "interrupted";
  activity?: AgentActivity | null;
  result: string; started_at: number; finished_at: number | null; exit_code: number | null;
};
export type ProjectNote = { id: string; conversation_id: string; text: string; created_at: number };
export type ProjectDecision = {
  conversation_id: string;
  at: number;
} & ({
  category: "database" | "language" | "format" | "currency" | "time_unit" | "operation";
  choice: "SQLite" | "PostgreSQL" | "MySQL" | "Rust" | "Swift" | "Python" | "TypeScript" | "JavaScript"
    | "CSV" | "JSON" | "XLSX" | "PDF" | "EUR" | "USD" | "milliseconds" | "seconds" | "offline only";
} | { category: "rule"; choice: string });

// The host resolves the project from the saved chat. The displayed project guards against a simultaneous move.
export const assignments = {
  list: (conversation_id: string, project: string) => api().request<{
    assignments: Assignment[];
    plans?: Record<string, Reviewer>;
    checks?: Record<string, FileCheck>;
  }>("GET", "/assignments" + q({ conversation_id, project })),
  start: (conversation_id: string, project: string, agent: Agent, task: string, local_model?: string, mode?: RequestMode) =>
    api().request<Assignment>("POST", "/assignments", { conversation_id, project, agent, task, ...(agent === "codex-local" && { local_model }), ...mode }),
  change: (conversation_id: string, project: string, id: string, action: "apply" | "undo") =>
    api().request<Assignment>("POST", "/assignments/" + action, { conversation_id, project, id }),
  stop: (conversation_id: string, id: string) => api().request<Assignment>("POST", "/assignments/stop", { conversation_id, id }),
};
export const projectNotes = {
  list: (conversation_id: string, project: string) => api().request<{
    notes: ProjectNote[];
    decisions?: ProjectDecision[];
    history?: import("@/ui/ProjectHistory").ProjectHistoryEntry[];
  }>("GET", "/project-notes" + q({ conversation_id, project })),
  add: (conversation_id: string, project: string, text: string) => api().request<ProjectNote>("POST", "/project-notes", { conversation_id, project, text }),
  remove: (conversation_id: string, project: string, id: string) => api().request<{ ok: boolean }>("POST", "/project-notes/remove", { conversation_id, project, id }),
};
