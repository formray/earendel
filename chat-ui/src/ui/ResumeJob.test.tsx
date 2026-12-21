import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, Job, Message } from "@/contract";
import { emptyApp } from "@/state/app";
import { fromSnapshot } from "@/state/conversation";
import { saveChips } from "@/state/drafts";
import { useStore } from "@/state/store";
import { Composer } from "./Composer";
import { JobCard } from "./JobCard";

const en = "Resume the interrupted project job";
const itText = "Riprendi il lavoro interrotto sul progetto";
const head: Conversation = { id: "c1", title: "Work", project: "chat/work", current_message_id: "a1", pinned: false, archived: false, params: {}, variables: {}, personal_memory: true, model: "heavy", created_at: 1, updated_at: 2, seq: 1 };
const job: Job = { id: "j1", conversation_id: "c1", message_id: "a1", project: "work", project_dir: "/projects/chat/work", status: "failed", started_at: 1, steps: [], changes: [] };
const answer: Message = { id: "a1", conversation_id: "c1", parent_id: "u1", role: "assistant", status: "failed", created_at: 1, updated_at: 2, parts: [{ type: "job", job_id: "j1" }], attachments: [] };

function setup({ lang = "en", j = job, chat = head, m = answer, extra = [], pinned = false }:
  { lang?: string; j?: Job; chat?: Conversation; m?: Message; extra?: Message[]; pinned?: boolean } = {}) {
  location.hash = "#/c/c1";
  const send = vi.fn(() => new Promise<never>(() => {}));
  useStore.setState({
    api: { send, activity: async () => {}, host: () => ({ request: async () => {} }) } as unknown as ChatApi,
    settings: { language: lang, web_search_default: true } as never,
    activeId: "c1", app: { ...emptyApp(), conversations: { c1: chat } },
    conv: fromSnapshot({ conversation: chat, messages: [m, ...extra], jobs: [j], approvals: [], seq: 1 }),
  });
  render(<Tooltip.Provider><JobCard jobId="j1" approvals={[]} files={[]} pinned={pinned} /><Composer conversation={chat} /></Tooltip.Provider>);
  return send;
}

describe("resuming an interrupted job from its own card", () => {
  afterEach(() => {
    cleanup();
    localStorage.clear();
    useStore.setState({ activeId: null, conv: null, app: emptyApp(), settings: undefined });
  });

  it.each([true, false])("keeps the one-time restart choice with the live local job, pinned=%s", async (pinned) => {
    const send = setup({ pinned, j: { ...job, status: "running" }, m: { ...answer, status: "running", model: "qwen3.6:35b-coding" } });
    let saved = false;
    const jobRestart = vi.fn(async (_id: string, enabled?: boolean) => {
      if (enabled !== undefined) saved = enabled;
      return { enabled: saved };
    });
    await act(async () => { useStore.setState({ api: { ...useStore.getState().api, jobRestart } as unknown as ChatApi }); });
    const toggle = screen.getByRole("checkbox", { name: /Resume once after an unexpected restart/ });
    expect((toggle as HTMLInputElement).checked).toBe(false);
    await act(async () => { fireEvent.click(toggle); });
    expect(jobRestart).toHaveBeenCalledWith("j1", true);
    expect((toggle as HTMLInputElement).checked).toBe(true);
    await act(async () => { fireEvent.click(toggle); });
    expect(jobRestart).toHaveBeenCalledWith("j1", false);
    expect(send).not.toHaveBeenCalled();
  });

  it.each([["en", en, "failed"], ["it", itText, "stopped"]] as const)("sends one explicit child in %s with this chat's Web setting", (lang, text, status) => {
    saveChips("c1", { files: [], refs: [], web: false });
    const send = setup({ lang, j: { ...job, status } });
    const button = screen.getByRole("button", { name: text });
    fireEvent.click(button);
    fireEvent.click(button);
    expect(send).toHaveBeenCalledTimes(1);
    expect(send).toHaveBeenCalledWith("c1", expect.objectContaining({ text, parent_id: "a1", model: "heavy", attachments: [], references: [], skills: [], tools: { web_search: false } }));
  });

  it("does not touch live text even before draft storage catches up, or after a late failure", async () => {
    const send = setup();
    const box = screen.getByRole("textbox") as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "my draft" } });
    expect(screen.queryByRole("button", { name: en })).toBeNull();
    expect(box.value).toBe("my draft");
    fireEvent.change(box, { target: { value: "" } });
    let refuse!: (e: Error) => void;
    send.mockImplementationOnce(() => new Promise<never>((_, reject) => { refuse = reject; }));
    fireEvent.click(screen.getByRole("button", { name: en }));
    fireEvent.change(box, { target: { value: "new draft" } });
    await act(async () => { refuse(new Error("job refused")); });
    expect(box.value).toBe("new draft");
    expect(useStore.getState().toast?.text).toBe("job refused");
  });

  it("keeps an attachment-only draft separate", () => {
    saveChips("c1", { files: [{ id: "photo", name: "notes.txt", size: 12 }], refs: [] });
    setup();
    expect(screen.queryByRole("button", { name: en })).toBeNull();
  });

  it("rechecks the address at click time", () => {
    const send = setup();
    const button = screen.getByRole("button", { name: en });
    location.hash = "#/c/c2";
    fireEvent.click(button);
    expect(send).not.toHaveBeenCalled();
  });

  it.each([
    { j: { ...job, undone: true } },
    { j: { ...job, status: "delivered" as const } },
    { j: { ...job, status: "running" as const } },
    { chat: { ...head, project: "chat/other" } },
    { chat: { ...head, current_message_id: "other" } },
    { pinned: true },
    { m: { ...answer, parts: [...answer.parts, { type: "job" as const, job_id: "later" }] } },
    { extra: [{ ...answer, id: "child", parent_id: "a1" }] },
    { extra: [{ ...answer, id: "other", status: "queued" as const }] },
  ])("excludes stale or ineligible jobs %#", (options) => {
    setup(options);
    expect(screen.queryByRole("button", { name: en })).toBeNull();
  });
});
