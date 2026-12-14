import type { ChatApi } from "@/api/client";
import type { Job } from "@/contract";

/**
 * Arc's journals through chat API v1 (contract 1.5.0): every job with its steps, file changes and delivery
 * (`GET /jobs`), and the chat's Stop for work in progress. 6c's side panel reads the same module.
 */
export const activityApi = (api: ChatApi) => ({
  jobs: async (): Promise<Job[]> => (await api.jobs()).jobs,
  stop: (conversation: string) => api.stop(conversation),
});

export type ActivityApi = ReturnType<typeof activityApi>;
