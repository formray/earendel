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

export type AgentJob = AgentRow & { agents?: AgentRow[]; commands?: AgentRow[] };

export type ProcessOutput = {
  id: string;
  output: string;
  truncated: boolean;
  redacted: boolean;
  running: boolean;
  exit_code: number | null;
  ports: number[];
};

/** `chat`: live chat answers without a job (ids `chat:…`), counted as Arc at work. */
export type AgentsState = { active?: boolean; jobs: AgentJob[]; empty_text?: string; chat?: AgentRow[] };

export function agentsApi(api: ChatApi) {
  const host = hostApi(api);
  return {
    state: () => host.request<AgentsState>("GET", "/agents"),
    /** A filtered snapshot, independent of Arc's cursor. Use the host session with an abortable fetch. */
    async output(id: string, signal: AbortSignal): Promise<ProcessOutput | null> {
      const headers: Record<string, string> = host.endpoint.token ? { Authorization: `Bearer ${host.endpoint.token}` } : {};
      const res = await fetch(`${host.base}/agents/${encodeURIComponent(id)}/output`, {
        method: "GET", headers, credentials: "include", cache: "no-store", signal,
      });
      if (res.status === 404) return null;
      if (!res.ok) throw new Error("Output unavailable");
      const data: ProcessOutput = await res.json();
      if (data.id !== id || typeof data.output !== "string" || typeof data.truncated !== "boolean" ||
          typeof data.redacted !== "boolean" || typeof data.running !== "boolean" ||
          !(data.exit_code === null || Number.isInteger(data.exit_code)) ||
          !Array.isArray(data.ports) || !data.ports.every(p => Number.isInteger(p) && p > 0 && p <= 65535))
        throw new Error("Invalid process output");
      return data;
    },
    /** A helper or background process alone. Arc's job goes on. */
    stopHelper: (id: string) => host.request<unknown>("POST", `/agents/${encodeURIComponent(id)}/stop`),
    /** A job, or a chat answer: the chat's own Stop, which the host matches to its turn. */
    stopChat: (chat: string) => api.stop(chat),
  };
}

export type AgentsApi = ReturnType<typeof agentsApi>;
