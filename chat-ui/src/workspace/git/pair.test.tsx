import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { DropdownMenu } from "radix-ui";
import * as store from "@/state/store";
import { ProjectGitItems } from "@/ui/ProjectLanes";
import { closeWorktreeDialog, openWorktreeDialog } from "./store";
import { WorktreeDialog } from "./WorktreeDialog";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { ChatEvent, CreateConversation, GitWorktree, Job, Message, SendMessage, Snapshot } from "@/contract";
import { useStore } from "@/state/store";
import { git } from "./api";
import { clearPair, loadPair, updatePair } from "./pair";

vi.mock("./api", () => ({ git: { branches: vi.fn(), status: vi.fn(), worktrees: vi.fn(), addWorktree: vi.fn() } }));
const project = "chat/site";
const model = "local";
const plan = { tasks: ["Build the API", "Build the UI"] as [string, string], model };
const trees: GitWorktree[] = [];
const chats = new Map<string, Snapshot>();
const createConversation = vi.fn(async ({ id, project, model }: CreateConversation) => {
  const conversation = { id: id!, project, model, title: "", archived: false, pinned: false, variables: {}, personal_memory: true, params: {}, seq: 1, created_at: 1, updated_at: 1 };
  if (!chats.has(id!)) chats.set(id!, { conversation, messages: [], jobs: [], approvals: [], seq: 1 });
  return chats.get(id!)!.conversation;
});
const send = vi.fn(async (id: string, cmd: SendMessage) => {
  const snap = chats.get(id)!;
  const user: Message = { id: "u", conversation_id: id, role: "user", status: "complete", client_message_id: cmd.client_message_id, created_at: 1, updated_at: 1, parts: [{ type: "text", text: cmd.text }], attachments: [] };
  const assistant: Message = { ...user, id: "a", role: "assistant", client_message_id: null, status: "running", parent_id: "u", parts: [] };
  snap.messages.push(user, assistant);
  snap.conversation.current_message_id = assistant.id;
  return { user, assistant };
});
function finish(index: number, status: Job["status"] | "none" = "delivered") {
  const snap = [...chats.values()][index]!;
  snap.messages[1]!.status = status === "stopped" ? "stopped" : "complete";
  if (status !== "none") snap.jobs.push({
    id: "job", message_id: "a", conversation_id: snap.conversation.id, project: "lane", project_dir: "/projects/" + snap.conversation.project,
    started_at: 1, steps: [], status, changes: [{ path: "README", change: "added", diff: "+hello", diff_truncated: false }],
  });
}
beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(git.branches).mockResolvedValue({ branches: [{ name: "main", is_remote: false, is_default: true, checked_out: true, worktree_project: project }] });
  vi.mocked(git.status).mockImplementation(async (r) => {
    const tree = trees.find((w) => w.project === r.project);
    return { project: r.project!, repo: true, main_project: project, lane: !!tree, branch: tree?.branch ?? "main", changed: 0 } as Awaited<ReturnType<typeof git.status>>;
  });
  vi.mocked(git.worktrees).mockImplementation(async () => ({ worktrees: [...trees] }));
  vi.mocked(git.addWorktree).mockImplementation(async ({ branch }) => {
    const lane = project + "/.worktrees/" + branch!.replace("/", "-");
    const opened = { project: lane, path: "/projects/" + lane, branch: branch! };
    trees.push({ ...opened, is_main: false, detached: false });
    return opened;
  });
  useStore.setState({
    settings: undefined,
    models: { models: [{ id: model, available: true, name: "Local", cloud: false, reasoning: [], vision: false }] },
    api: { createConversation, send, snapshot: async (id: string) => structuredClone(chats.get(id)!) } as unknown as ChatApi,
  });
});
afterEach(() => {
  localStorage.clear();
  chats.clear();
  trees.length = 0;
  vi.restoreAllMocks();
});

describe("two independent worktree assignments", () => {
  it("prepares both lanes at the same base before the first turn and waits until it ends", async () => {
    const a = await updatePair(project, plan);
    expect(trees).toHaveLength(2);
    expect(trees[0]!.project).not.toBe(trees[1]!.project);
    expect(git.addWorktree).toHaveBeenNthCalledWith(2, expect.objectContaining({ base: trees[0]!.branch }));
    expect([...chats.values()].map(s => s.conversation.project)).toEqual(trees.map(t => t.project));
    expect(send.mock.invocationCallOrder[0]).toBeGreaterThan(createConversation.mock.invocationCallOrder[1]!);
    expect(a.rows.map(r => r.status)).toEqual(["running", "pending"]);
    expect(send).toHaveBeenCalledWith(expect.stringMatching(/^agent_a_[0-9a-f]{32}$/), expect.objectContaining({ client_message_id: expect.stringMatching(/^pair_a_[0-9a-f]{32}$/), text: plan.tasks[0], model, tools: { web_search: false } }));
    expect(JSON.stringify(loadPair(project))).not.toContain(plan.tasks[0]);
    await updatePair(project, "next");
    expect(send).toHaveBeenCalledTimes(1);
    finish(0);
    const reopened = await updatePair(project, "inspect");
    expect(reopened.rows[0]!.jobs[0]!.changes[0]!.diff).toBe("+hello");
    expect(send).toHaveBeenCalledTimes(1);
    await updatePair(project, "next");
    expect(send).toHaveBeenLastCalledWith([...chats.keys()][1], expect.objectContaining({ text: plan.tasks[1] }));
    finish(1);
    expect((await updatePair(project, "next")).rows.map(r => r.status)).toEqual(["delivered", "delivered"]);
    expect(send).toHaveBeenCalledTimes(2);
    expect(JSON.stringify(loadPair(project))).not.toContain(plan.tasks[1]);
  });
  it("recovers a worktree whose reply was lost without making a third branch", async () => {
    const add = vi.mocked(git.addWorktree).getMockImplementation()!;
    vi.mocked(git.addWorktree).mockImplementationOnce(async (input) => { await add(input); throw new Error("offline"); });
    await expect(updatePair(project, plan)).rejects.toThrow("offline");
    expect(send).not.toHaveBeenCalled();
    await updatePair(project, "next");
    expect(git.addWorktree).toHaveBeenCalledTimes(2);
    expect(send).toHaveBeenCalledOnce();
  });
  it("reconciles an accepted turn after a lost response and keeps its diff separate from later work", async () => {
    const accept = send.getMockImplementation()!;
    send.mockImplementationOnce(async (id, cmd) => { await accept(id, cmd); throw new Error("offline"); });
    await expect(updatePair(project, plan)).rejects.toThrow("offline");
    await updatePair(project, "next");
    expect(send).toHaveBeenCalledOnce();
    finish(0);
    const snap = [...chats.values()][0]!;
    snap.jobs.push({ ...snap.jobs[0]!, id: "late", message_id: "unrelated" });
    expect((await updatePair(project, "inspect")).rows[0]!.jobs.map(j => j.id)).toEqual(["job"]);
  });
  it.each(["failed", "stopped", "none"] as const)("requires confirmation before B if A ended with %s", async (status) => {
    await updatePair(project, plan);
    finish(0, status);
    const state = await updatePair(project, "next");
    expect(state.rows[0]!.status).toBe(status);
    expect(send).toHaveBeenCalledOnce();
    await updatePair(project, "after-stop");
    expect(send).toHaveBeenCalledTimes(2);
  });
  it.each(["moved", "deleted lane", "new message", "different branch", "cloud"] as const)("refuses dispatch to a changed destination (%s)", async (fault) => {
    await updatePair(project, plan);
    finish(0);
    const b = [...chats.values()][1]!;
    if (fault === "moved") b.conversation.project = project;
    if (fault === "deleted lane") trees.pop();
    if (fault === "new message") b.messages.push([...chats.values()][0]!.messages[0]!);
    if (fault === "different branch") trees[1]!.branch = "wrong";
    if (fault === "cloud") useStore.getState().models!.models[0]!.cloud = true;
    await expect(updatePair(project, "next")).rejects.toThrow();
    expect(send).toHaveBeenCalledOnce();
    expect(git.addWorktree).toHaveBeenCalledTimes(2);
  });
  it("never overwrites an existing pair and clears only its local queue", async () => {
    const original = await updatePair(project, plan);
    await expect(updatePair(project, plan)).rejects.toThrow();
    clearPair(project, original.pair.id);
    expect(loadPair(project)).toBeNull();
    expect(chats.size).toBe(2);
    expect(trees).toHaveLength(2);
  });
  it("does not create branches when the queue cannot be persisted", async () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("full"); });
    await expect(updatePair(project, plan)).rejects.toThrow();
    expect(git.addWorktree).not.toHaveBeenCalled();
  });
  it("refuses an unborn branch before the host could create an initial commit", async () => {
    vi.mocked(git.branches).mockResolvedValueOnce({ branches: [] });
    await expect(updatePair(project, plan)).rejects.toThrow();
    expect(git.addWorktree).not.toHaveBeenCalled();
  });
  it("refuses to continue on a different worktree's job", async () => {
    await updatePair(project, plan);
    finish(0);
    [...chats.values()][0]!.jobs[0]!.project_dir = trees[1]!.path;
    await expect(updatePair(project, "next")).rejects.toThrow();
    expect(send).toHaveBeenCalledOnce();
  });
  it("blocks B if a new turn is running in A after an interruption", async () => {
    await updatePair(project, plan);
    finish(0, "stopped");
    const a = [...chats.values()][0]!;
    a.messages.push({ ...a.messages[1]!, id: "resumed", parent_id: "new", status: "running" });
    await expect(updatePair(project, "after-stop")).rejects.toThrow();
    expect(send).toHaveBeenCalledOnce();
  });
  it("respects cancellation by another window while rechecking the lane", async () => {
    const { pair } = await updatePair(project, plan);
    finish(0);
    const status = vi.mocked(git.status).getMockImplementation()!;
    vi.mocked(git.status).mockImplementationOnce(async r => { clearPair(project, pair.id); return status(r); });
    await expect(updatePair(project, "next", pair.id)).rejects.toThrow();
    expect(send).toHaveBeenCalledOnce();
  });
  it("does not launch a replacement pair from an obsolete event", async () => {
    const { pair } = await updatePair(project, plan);
    clearPair(project, pair.id);
    const fresh = await updatePair(project, plan);
    finish(2);
    await expect(updatePair(project, "next", pair.id)).rejects.toThrow();
    expect(loadPair(project)?.id).toBe(fresh.pair.id);
    expect(send).toHaveBeenCalledTimes(2);
  });
});

describe("the project menu’s two-agent queue", () => {
  afterEach(() => {
    cleanup();
    closeWorktreeDialog();
    vi.useRealTimers();
  });
  it("launches from the Git project menu and ignores other chats and old turns", async () => {
    let received!: (e: ChatEvent) => void;
    vi.spyOn(store, "followAppEvents").mockImplementation(cb => { received = cb; return () => {}; });
    render(<><DropdownMenu.Root defaultOpen>
      <DropdownMenu.Trigger>Project</DropdownMenu.Trigger>
      <DropdownMenu.Content><ProjectGitItems project={project} onMerge={() => {}} /></DropdownMenu.Content>
    </DropdownMenu.Root><WorktreeDialog /></>);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Coordinate two agents…" }));
    fireEvent.change(await screen.findByLabelText("Agent A"), { target: { value: plan.tasks[0] } });
    fireEvent.change(screen.getByLabelText("Agent B"), { target: { value: plan.tasks[1] } });
    const start = screen.getByRole("button", { name: "Start queue" });
    await act(async () => { fireEvent.click(start); fireEvent.click(start); });
    expect(send).toHaveBeenCalledOnce();
    finish(0);
    const chat = [...chats.keys()][0]!;
    const event = (id: string, message: string) => received({ type: "turn.finished", conversation_id: id, data: { message_id: message } } as ChatEvent);
    await act(async () => { event("unrelated", "a"); event(chat, "other"); });
    expect(send).toHaveBeenCalledOnce();
    await act(async () => { event(chat, "a"); event(chat, "a"); });
    expect(send).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole("button", { name: "Clear queue" }));
    fireEvent.click(screen.getByRole("button", { name: "Clear queue" }));
    expect((screen.getByLabelText("Agent A") as HTMLTextAreaElement).value).toBe("");
  });
  it("loads a missing diff on expansion only for the assigned job and worktree", async () => {
    await updatePair(project, plan);
    finish(0);
    await updatePair(project, "next");
    finish(1);
    for (const [i, chat] of [...chats.values()].entries()) {
      const job = chat.jobs[0]!;
      job.id = "task-" + i;
      job.changes = [{ path: "telemetry.py", change: "modified", plus: i ? 73 : 21, minus: 1, diff_truncated: false }];
    }
    const file = (text: string) => [{ path: "telemetry.py", op: "modified", diff: "+" + text }];
    const request = vi.fn()
      .mockResolvedValueOnce({ project_id: trees[0]!.project, job_id: "task-0", files: file("from A") })
      .mockResolvedValueOnce({ project_id: trees[1]!.project, job_id: "later", files: file("wrong turn") });
    useStore.getState().api!.request = request;
    render(<WorktreeDialog />);
    act(() => openWorktreeDialog(project, { pair: true }));
    const paths = await screen.findAllByText("telemetry.py");
    expect(screen.getByText("+21")).toBeTruthy();
    expect(screen.getByText("+73")).toBeTruthy();
    expect(request).not.toHaveBeenCalled();
    fireEvent.click(paths[0]!);
    expect(await screen.findByText("from A")).toBeTruthy();
    expect(request).toHaveBeenCalledWith("GET", "/jobs/task-0/review");
    fireEvent.click(paths[1]!);
    expect(await screen.findByText("Open the chat to review the current changes.")).toBeTruthy();
    expect(screen.queryByText("wrong turn")).toBeNull();
    expect(request).toHaveBeenCalledTimes(2);
  });
  it("continues after closing the dialog, checks a missed finish event, and shows each diff", async () => {
    render(<WorktreeDialog />);
    act(() => openWorktreeDialog(project, { pair: true }));
    const launch = await screen.findByRole("button", { name: "Start queue" }) as HTMLButtonElement;
    expect(launch.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("Agent A"), { target: { value: plan.tasks[0] } });
    fireEvent.change(screen.getByLabelText("Agent B"), { target: { value: plan.tasks[1] } });
    vi.useFakeTimers();
    const turns = vi.fn(async () => ({ turns: [], seq: 1 }));
    useStore.getState().api!.turns = turns;
    await act(async () => { fireEvent.click(launch); });
    expect(send).toHaveBeenCalledOnce();
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    finish(0);
    await act(async () => { await vi.advanceTimersByTimeAsync(15000); });
    expect(turns).toHaveBeenCalled();
    expect(send).toHaveBeenCalledTimes(2);
    finish(1);
    await act(async () => { await vi.advanceTimersByTimeAsync(15000); });
    await act(async () => openWorktreeDialog(project, { pair: true }));
    expect(screen.getAllByText("Delivered")).toHaveLength(2);
    expect(screen.getAllByText("README")).toHaveLength(2);
    expect(screen.getAllByRole("button", { name: "Open chat" })).toHaveLength(2);
    expect(screen.getAllByText("hello")).toHaveLength(2);
    fireEvent.click(screen.getByRole("button", { name: "Clear queue" }));
    fireEvent.click(screen.getByRole("button", { name: "Clear queue" }));
    expect(loadPair(project)).toBeNull();
    expect(chats.size).toBe(2);
  });
  it("restores a stopped pair in Italian without dispatching B until explicitly selected", async () => {
    await updatePair(project, plan);
    finish(0, "stopped");
    useStore.setState({ settings: { language: "it" } as never });
    render(<WorktreeDialog />);
    act(() => openWorktreeDialog(project, { pair: true }));
    const proceed = await screen.findByRole("button", { name: "Avvia solo B" });
    expect(send).toHaveBeenCalledOnce();
    await act(async () => { fireEvent.click(proceed); });
    expect(send).toHaveBeenCalledTimes(2);
    expect(screen.getByText("In corso")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Svuota coda" }));
    fireEvent.click(screen.getByRole("button", { name: "Svuota coda" }));
  });
});
