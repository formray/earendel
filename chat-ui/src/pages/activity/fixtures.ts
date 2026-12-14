import type { Conversation, Job } from "@/contract";

/** A job as the host lists it, with the fields a test changes. */
export const job = (over: Partial<Job> = {}): Job => ({
  id: "job-1",
  conversation_id: "chat-1",
  message_id: "msg-1",
  project: "todo-app",
  project_dir: "/Users/me/Earendel/chat/todo-app-a1b2c3",
  status: "delivered",
  started_at: Date.UTC(2026, 11, 4, 9, 0, 0),
  finished_at: Date.UTC(2026, 11, 4, 9, 1, 12),
  steps: [],
  changes: [],
  ...over,
});

/** A chat in the sidebar's list, by id and title. */
export const conversation = (id: string, title: string): Conversation => ({ id, title, created_at: 0, updated_at: 0, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 0 });
