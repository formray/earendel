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

export const terminals = {
  create: (c: CreateTerminal) => api().request<TerminalInfo>("POST", "/terminals", c),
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

/** «Undo this job…» for a chat's job (the v1 plan, G2). */
export const jobUndo = (job: string): UndoSource => ({ review: () => review.get(job), undo: review.undo, redo: review.redo });

/** The session token for streams read with `fetch` (the shell's Bearer, §2). */
export const token = () => api().endpoint.token;
