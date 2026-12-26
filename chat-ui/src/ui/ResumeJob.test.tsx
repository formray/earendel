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
import { MessageView } from "./Message";

const en = "Resume the interrupted project job";
const itText = "Riprendi il lavoro interrotto sul progetto";
const head: Conversation = { id: "c1", title: "Work", project: "chat/work", current_message_id: "a1", pinned: false, archived: false, params: {}, variables: {}, personal_memory: true, model: "heavy", created_at: 1, updated_at: 2, seq: 1 };
const job: Job = { id: "j1", conversation_id: "c1", message_id: "a1", project: "work", project_dir: "/projects/chat/work", status: "failed", started_at: 1, steps: [], changes: [] };
const answer: Message = { id: "a1", conversation_id: "c1", parent_id: "u1", role: "assistant", status: "failed", created_at: 1, updated_at: 2, parts: [{ type: "job", job_id: "j1" }], attachments: [] };

describe("an automatic restart in the transcript", () => {
  const error = "Earendel restarted while this answer was being written.";
  const interrupted = { ...answer, error };
  const failed = { ...job, error };
  const resume: Message = {
    ...answer, id: "u2", role: "user", parent_id: "a1", client_message_id: "restart_j1", status: "complete",
    parts: [{ type: "text", text: itText }], created_at: 3, updated_at: 3,
  };
  const load = (m: Message, previous: Message = interrupted, j: Job = failed) => fromSnapshot({
    conversation: { ...head, current_message_id: m.id }, messages: [previous, m], jobs: [j], approvals: [], seq: 2,
  });
  afterEach(() => {
    cleanup();
    useStore.setState({ conv: null, settings: undefined });
  });

  it("keeps the original interruption and shows a system note without the person's avatar or edit controls after reload", () => {
    useStore.setState({ settings: { language: "it", avatar: "/account.png" } as never, conv: load(resume) });
    const { container } = render(<Tooltip.Provider><MessageView id="a1" /><MessageView id="u2" /></Tooltip.Provider>);
    expect(screen.getAllByText("Earendel si è riavviato mentre Arc scriveva questa risposta.")).toHaveLength(1);
    expect(screen.queryByText(error)).toBeNull();
    const note = screen.getByRole("note", { name: "Ripresa automatica" });
    expect(note.textContent).toContain("Earendel ha chiesto ad Arc di riprendere il lavoro interrotto sul progetto.");
    expect(note.dataset.messageId).toBe("u2");
    expect(screen.queryByText(itText)).toBeNull();
    expect(container.querySelector('[data-message-id="u2"] img, [data-message-id="u2"] button')).toBeNull();
    act(() => useStore.setState({ settings: { language: "en" } as never, conv: load(resume) }));
    expect(screen.getByText(error)).toBeTruthy();
    expect(screen.getByRole("note", { name: "Automatic resume" })).toBeTruthy();
    act(() => useStore.setState({ conv: load({ ...resume, parts: [{ type: "text", text: en }] }) }));
    expect(screen.getByRole("note", { name: "Automatic resume" })).toBeTruthy();
  });

  it("keeps a manual request or a broken link to the original failure as an ordinary user message", () => {
    const manual = { ...resume, client_message_id: "manual" };
    useStore.setState({ conv: load(manual) });
    render(<Tooltip.Provider><MessageView id="u2" /></Tooltip.Provider>);
    for (const conv of [
      load(manual), load({ ...resume, client_message_id: "restart_other" }), load({ ...resume, parent_id: null }),
      load(resume, { ...interrupted, error: "Other error" }),
      load(resume, { ...interrupted, parts: [...interrupted.parts, { type: "job", job_id: "later" }] }),
      load(resume, interrupted, { ...failed, conversation_id: "other" }),
      load(resume, interrupted, { ...failed, message_id: "other" }),
      load(resume, interrupted, { ...failed, error: "Other error" }),
    ]) {
      act(() => useStore.setState({ conv }));
      expect(screen.queryByRole("note")).toBeNull();
      expect(screen.getByText(itText)).toBeTruthy();
      expect(screen.getByRole("button", { name: "Edit" })).toBeTruthy();
    }
    act(() => useStore.setState({ conv: load({ ...resume, parts: [{ type: "text", text: "My own words" }] }) }));
    expect(screen.getByText("My own words")).toBeTruthy();
  });
});

function setup({ lang = "en", j = job, chat = head, m = answer, extra = [], pinned = false }:
  { lang?: string; j?: Job; chat?: Conversation; m?: Message; extra?: Message[]; pinned?: boolean } = {}) {
  location.hash = "#/c/c1";
  const send = vi.fn(() => new Promise<never>(() => {}));
  useStore.setState({
    api: { send, request: async () => ({ tools: [], fields: [] }), activity: async () => {}, host: () => ({ request: async () => {} }) } as unknown as ChatApi,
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
    useStore.setState({ activeId: null, conv: null, app: emptyApp(), settings: undefined, models: undefined, system: undefined });
  });

  const hosted = { id: "cloud/xai/grok-4.7", name: "Grok 4.7", available: true, reasoning: [], vision: false, cloud: true };
  const brief: Message = { ...answer, role: "user", id: "u1", parent_id: null, status: "complete", parts: [{ type: "text", text: "Build a stage timer" }] };

  it.each(["cloud_project_failed", "developer: cloud_project_failed", "cloud_rate_limit", "create: cloud_rate_limit"])("explains %s and never offers a local recovery", (error) => {
    setup({ lang: "it", j: { ...job, error }, m: { ...answer, model: hosted.id }, chat: { ...head, model: hosted.id } });
    expect(screen.queryByText(error)).toBeNull();
    expect(screen.getByText(error.endsWith("cloud_rate_limit") ? /Il provider cloud segnala un limite/ : /Il modello cloud non ha completato il lavoro/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: itText })).toBeNull();
  });

  it("requests a fresh cloud project only once on click, with the original brief and no approval", async () => {
    saveChips("c1", { files: [], refs: [], web: false });
    useStore.setState({ system: { protocol: "1.67.0" } as never, models: { models: [hosted] } });
    const send = setup({ j: { ...job, error: "cloud_rate_limit" }, m: { ...answer, model: hosted.id }, chat: { ...head, model: hosted.id }, extra: [brief] });
    const button = await screen.findByRole("button", { name: "Retry with Grok 4.7" });
    expect(send).not.toHaveBeenCalled();
    fireEvent.click(button);
    fireEvent.click(button);
    expect(send).toHaveBeenCalledTimes(1);
    expect(send).toHaveBeenCalledWith("c1", expect.objectContaining({ text: "Build a stage timer", parent_id: "a1", model: hosted.id, tools: { web_search: false, project_job: true } }));
  });

  it.each(["changed", "attachments", "archived", "unsupported", "offline", "switched", "draft"])("suppresses unsafe cloud retry for %s", async (why) => {
    useStore.setState({ system: { protocol: why === "unsupported" ? "1.66.0" : "1.67.0" } as never, models: { models: [{ ...hosted, available: why !== "offline" }] } });
    const m = { ...answer, model: hosted.id };
    const j = { ...job, error: "cloud_project_failed", changes: why === "changed" ? [{ path: "index.html", change: "added" as const, diff_truncated: false }] : [] };
    const chat = { ...head, model: why === "switched" ? "heavy" : hosted.id, archived: why === "archived" };
    const extra = [{ ...brief, attachments: why === "attachments" ? [{ attachment_id: "doc", name: "notes.txt", media_type: "text/plain", size: 2 }] : [] }];
    const send = setup({ j, m, chat, extra });
    if (why === "draft") fireEvent.change(screen.getByRole("textbox"), { target: { value: "draft" } });
    await act(async () => {});
    expect(screen.queryByRole("button", { name: /Retry with|Resume the interrupted/ })).toBeNull();
    expect(send).not.toHaveBeenCalled();
  });

  it("localizes the restart error on a job card outside its original answer", () => {
    setup({ lang: "it", j: { ...job, error: "Earendel restarted while this answer was being written." } });
    expect(screen.getByText("Earendel si è riavviato mentre Arc scriveva questa risposta.")).toBeTruthy();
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
