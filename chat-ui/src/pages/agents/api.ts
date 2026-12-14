import type { ChatApi } from "@/api/client";
import { hostApi } from "../host";

/*
 * Arc's jobs and their helpers as the host computes them (`GET /earendel/agents`, task_loop), under the
 * chat API as proposed in gap G5 (docs/0.6.0/pages-progress.md). The host words every state; the page
 * only draws. These shapes move to the generated contract when session 2 mounts the route.
 */

/** `status`: queued, working, done, failed, stopped. A job's own row carries its `chat_id`. */
export type AgentRow = {
  id: string;
  role_text?: string;
  goal?: string;
  model_text?: string;
  status: string;
  status_text?: string;
  elapsed_ms?: number;
  last_step?: { text?: string } | null;
  summary?: string;
  stoppable?: boolean;
  chat_id?: string | null;
};

export type AgentJob = AgentRow & { agents?: AgentRow[] };

/** `chat`: live chat answers without a job (ids `chat:…`), counted as Arc at work. */
export type AgentsState = { active?: boolean; jobs: AgentJob[]; empty_text?: string; chat?: AgentRow[] };

export function agentsApi(api: ChatApi) {
  const host = hostApi(api);
  return {
    state: () => host.request<AgentsState>("GET", "/agents"),
    /** A helper alone: Arc's job goes on. */
    stopHelper: (id: string) => host.request<unknown>("POST", `/agents/${encodeURIComponent(id)}/stop`),
    /** A job, or a chat answer: the chat's own Stop, which the host matches to its turn. */
    stopChat: (chat: string) => api.stop(chat),
  };
}

export type AgentsApi = ReturnType<typeof agentsApi>;
