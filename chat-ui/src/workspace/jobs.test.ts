import { describe, expect, it } from "vitest";
import type { Job, Message } from "@/contract";
import type { ConvState } from "@/state/conversation";
import { chatJobs, jobRequest, projectDir } from "./jobs";

const msg = (id: string, parent: string | null, text: string): Message => ({
  id, conversation_id: "c", parent_id: parent, role: parent ? "assistant" : "user", status: "complete", created_at: 0, updated_at: 0,
  parts: text ? [{ type: "text", text }] : [], attachments: [],
});
const job = (id: string, message: string, started: number, dir: string): Job => ({
  id, conversation_id: "c", message_id: message, project: "p", project_dir: dir, status: "delivered", started_at: started, steps: [], changes: [],
});
const conv = (jobs: Job[], messages: Message[]) => ({ jobs: Object.fromEntries(jobs.map((j) => [j.id, j])), messages: Object.fromEntries(messages.map((m) => [m.id, m])) }) as unknown as ConvState;

describe("chat jobs", () => {
  const c = conv([job("j1", "a1", 10, "/p/old"), job("j2", "a2", 20, "/p/new")], [msg("u1", null, "make a  game\n now"), msg("a1", "u1", ""), msg("a2", "missing", "")]);

  it("newest first, and the project folder of the newest", () => {
    expect(chatJobs(c).map((j) => j.id)).toEqual(["j2", "j1"]);
    expect(projectDir(c)).toBe("/p/new");
    expect(projectDir(null)).toBeNull();
  });

  it("the request is the text the answer replies to, on one line", () => {
    expect(jobRequest(c, c.jobs.j1!)).toBe("make a game now");
    expect(jobRequest(c, c.jobs.j2!)).toBe("");
  });

  it("the host's own request comes first when it sends one (1.10.0)", () => {
    expect(jobRequest(c, { ...c.jobs.j1!, request: "build the  game" })).toBe("build the game");
  });
});
