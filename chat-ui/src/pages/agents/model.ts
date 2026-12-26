import type { AgentRow, AgentsState } from "./api";

/** «8 s», «1 min 12 s», «1 h 03 min». */
export function elapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min ${s % 60} s`;
  return `${Math.floor(s / 3600)} h ${String(Math.floor((s % 3600) / 60)).padStart(2, "0")} min`;
}

const CHAT_ID = /^[A-Za-z0-9-]{1,64}$/;

/** Recheck the identity and parent shown for confirmation. Never reinterpret a vanished
 * command as a job, a chat answer or a helper, even if a different row has its id. */
export function currentCommand(state: AgentsState, jobId: string, row: AgentRow): boolean {
  if (!row.id || !jobId || !row.role_text || state.chat?.some(c => c.id === row.id)) return false;
  if (state.jobs.some(j => j.id === row.id || j.agents?.some(a => a.id === row.id))) return false;
  const found = state.jobs.flatMap(j => (j.commands ?? []).filter(c => c.id === row.id).map(c => ({ job: j.id, command: c })));
  const match = found[0];
  return found.length === 1 && !!match && match.job === jobId && match.command.role_text === row.role_text &&
    match.command.status === "working" && match.command.stoppable === true;
}

/**
 * What a row's Stop stops (AgentsPanel.swift `agentStopChat`): a job's own row or a chat answer stops its
 * chat through the chat's Stop; any other row is a helper, stopped alone.
 */
export function stopTarget(id: string, state: AgentsState): { chat: string } | { helper: string } {
  const job = state.jobs.find((j) => j.id === id);
  const answer = id.startsWith("chat:") ? state.chat?.find((c) => c.id === id) : undefined;
  const chat = (job ?? answer)?.chat_id;
  return chat && CHAT_ID.test(chat) ? { chat } : { helper: id };
}

/** «model · 1 min 12 s · last step». */
export const metaLine = (row: AgentRow) => [row.model_text, elapsed(row.elapsed_ms ?? 0), row.last_step?.text].filter(Boolean).join(" · ");
