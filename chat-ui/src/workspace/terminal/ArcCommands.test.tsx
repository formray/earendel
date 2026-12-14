import { cleanup, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, Job } from "@/contract";
import { fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { ArcCommands } from "./ArcCommands";

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, current_message_id: null, seq: 1 };
const job = (id: string, status: Job["status"], request: string): Job => ({
  id, request, conversation_id: "c1", message_id: "a1", project: "hello", project_dir: "/p/hello", status, started_at: 1, steps: [], changes: [],
}) as Job;

const draw = (jobs: Job[]) => {
  useStore.setState({ conv: fromSnapshot({ conversation, messages: [], jobs, approvals: [], seq: 1 }) });
  return render(
    <Tooltip.Provider>
      <ArcCommands onStop={() => {}} />
    </Tooltip.Provider>,
  );
};

/** The section headings in their order, as the panel shows them. */
const headings = () => screen.getAllByRole("heading").map((h) => h.textContent);

describe("Arc's commands (TerminalPage.swift, in the panel)", () => {
  afterEach(cleanup);

  // An open card reads every command Arc ran; the host has none here.
  beforeEach(() => useStore.setState({ api: { request: vi.fn(() => Promise.resolve({ commands: [] })) } as unknown as ChatApi }));

  it("while Arc is idle: «In progress», «Arc is not working.», then this session's jobs", () => {
    draw([job("j1", "delivered", "Make a page")]);
    expect(headings()).toEqual(["In progress", "This session's jobs"]);
    expect(screen.getByText("Arc is not working.")).toBeTruthy();
  });

  it("a running job sits under «In progress», the others under the session's jobs", () => {
    draw([job("j2", "running", "Add a title"), job("j1", "delivered", "Make a page")]);
    expect(screen.queryByText("Arc is not working.")).toBeNull();
    const running = within(screen.getByRole("region", { name: "In progress" }));
    const done = within(screen.getByRole("region", { name: "This session's jobs" }));
    expect(running.getByText("Add a title")).toBeTruthy();
    expect(running.queryByText("Make a page")).toBeNull();
    expect(done.getByText("Make a page")).toBeTruthy();
    expect(done.queryByText("Add a title")).toBeNull();
  });

  it("a chat with no job yet keeps both headings and says where the commands will appear", () => {
    draw([]);
    expect(headings()).toEqual(["In progress", "This session's jobs"]);
    expect(screen.getByText("Arc has not run anything in this chat yet. Its commands appear here while it works.")).toBeTruthy();
  });
});
