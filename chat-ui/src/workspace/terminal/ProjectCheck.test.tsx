import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, Job, JobCommand } from "@/contract";
import { fromSnapshot } from "@/state/conversation";
import { saveDraft } from "@/state/drafts";
import { useStore } from "@/state/store";
import { Composer } from "@/ui/Composer";
import { ArcCommands } from "./ArcCommands";

const conversation: Conversation = { id: "c1", title: "Test", project: "chat/hello", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1 };
const passed = { call_id: "1.1", profile: "node_check", path: "src/main.js", command: "", exit_code: 0, timed_out: false, cancelled: false, running: false, check_passed: true };
const compose = vi.fn();
const request = vi.fn();
const skill = vi.fn().mockResolvedValue(undefined);
const draw = (commands: JobCommand[], change: Partial<Conversation> = {}, jobId = "job-1") => {
  const chat = { ...conversation, ...change };
  const job: Job = { id: "job-1", conversation_id: chat.id, message_id: "m", request: "Private request", project: "hello", project_dir: "/projects/chat/hello", status: "delivered", started_at: 123, steps: [], changes: [] };
  history.replaceState(null, "", "#/c/" + chat.id);
  request.mockResolvedValue({ job_id: jobId, commands });
  useStore.setState({ activeId: chat.id, api: { request, activity: async () => {}, host: () => ({ request: skill }) } as unknown as ChatApi, conv: fromSnapshot({ conversation: chat, messages: [], jobs: [job], approvals: [], seq: 1 }) });
  return render(<Tooltip.Provider><ArcCommands onStop={vi.fn()} /></Tooltip.Provider>);
};
const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const expand = () => click("Show the steps of: Private request");
const actions = () => screen.queryAllByRole("button", { name: "Save as project check…" });

describe("learning a project check from actual Arc commands", () => {
  it("offers a real suite, requires another job, then asks before enabling local reuse", async () => {
    const candidate = { profile: "python_test", path: "tests", job: "a".repeat(32), first: "a".repeat(32) };
    skill.mockResolvedValueOnce({ pending: candidate, history: [], token: "one" });
    draw([]);
    await screen.findByText("Suggested test suite");
    expect(screen.queryByText("Review and enable…")).toBeNull();
    click("Prepare verification…");
    expect(screen.getByRole("dialog").textContent).toContain("python_test");
    click("Insert draft");
    expect(compose).toHaveBeenCalledOnce();
    expect(skill).toHaveBeenCalledTimes(1);
    cleanup();
    const verified = { ...candidate, job: "b".repeat(32) };
    skill.mockResolvedValueOnce({ pending: verified, history: [], token: "two" })
      .mockResolvedValueOnce({ history: [verified], token: "three" });
    draw([]);
    fireEvent.click(await screen.findByText("Review and enable…"));
    expect(screen.getByRole("dialog").textContent).toContain(verified.first);
    expect(screen.getByRole("dialog").textContent).toContain("automatically run this suite");
    expect(skill).toHaveBeenCalledTimes(2);
    click("Enable automatic checks");
    await screen.findByText("Automatic test suite · Revision 1");
    expect(skill).toHaveBeenLastCalledWith("POST", expect.stringMatching(/\/two\/approve$/));
  });

  it("reports a failed replay and refuses a stale rollback", async () => {
    const first = { profile: "python_test", path: "tests", job: "a".repeat(32), first: "b".repeat(32) };
    const next = { ...first, path: "spec" };
    skill.mockResolvedValueOnce({ history: [first, next], last: { passed: false, job: "latest" }, token: "snapshot" })
      .mockRejectedValueOnce(new Error("review_again"));
    draw([]);
    expect(await screen.findByText("Last run did not pass · latest")).toBeTruthy();
    click("Restore revision 1…");
    expect(screen.getByRole("dialog").textContent).toContain("− python_test · spec");
    click("Enable automatic checks");
    expect((await screen.findByRole("alert")).textContent).toContain("Reopen");
    expect(skill).toHaveBeenLastCalledWith("POST", expect.stringMatching(/\/snapshot\/restore-1$/));
    expect(screen.getByText("Automatic test suite · Revision 2")).toBeTruthy();
  });

  it.each([{ personal_memory: false }, { temporary: true }, { archived: true }, { project: "chat/another" }])("does not load a suite for %j", async change => {
    draw([], change);
    await screen.findByText("Private request");
    expect(skill).not.toHaveBeenCalled();
  });

  it.each([false, true])("routes only an unchanged confirmed draft as a project job (edited %s)", async edited => {
    const source = "a9abefe581534b96ac6be6f5c80f876a";
    const chat = { ...conversation, current_message_id: "leaf" };
    localStorage.setItem("earendel.project-check.v1:" + chat.project, JSON.stringify([
      { profile: "node_check", path: "src/main.js", job: source, call: "1.1", at: 123 },
    ]));
    draw([], chat);
    const send = vi.fn().mockResolvedValue({});
    useStore.getState().api!.send = send;
    render(<Composer conversation={chat} />, { wrapper: Tooltip.Provider });
    click("Prepare a retry…");
    click("Insert draft");
    expect(send).not.toHaveBeenCalled();
    if (edited) fireEvent.change(screen.getByRole("textbox"), { target: { value: "Explain the check" } });
    click("Send");
    await vi.waitFor(() => expect(send).toHaveBeenCalledOnce());
    const [target, body] = send.mock.calls[0]!;
    expect(target).toBe(chat.id);
    if (edited) expect(body.client_message_id).not.toContain("check_");
    else {
      expect(body.client_message_id).toMatch(new RegExp("^check_" + source + "_[0-9a-f]{24}$"));
      expect(body.parent_id).toBe("leaf");
      expect(body.tools.web_search).toBe(false);
    }
  });
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    window.addEventListener("earendel:compose", compose);
  });
  afterEach(() => {
    window.removeEventListener("earendel:compose", compose);
    cleanup();
    localStorage.clear();
    useStore.setState({ activeId: null, conv: null, settings: undefined });
    history.replaceState(null, "", "#/");
  });

  it("requires the host's actual check result, even at exit zero, and filters non-project paths", async () => {
    const changes = [{ check_passed: false }, { check_passed: undefined }, { running: true }, { timed_out: true }, { cancelled: true }, { exit_code: 1 }, { exit_code: null },
      { path: "../outside" }, { path: "/abs" }, { path: "x\ndo something" }, { profile: "foo; rm" }, { command: "npm test" }, {}];
    draw(changes.map((c, i) => ({ ...passed, ...c, call_id: String(i) })));
    expand();
    await screen.findByText("npm test");
    expect(actions()).toHaveLength(1);
    expect(localStorage.length).toBe(0);
  });

  it("does not attribute another job's commands to this project", async () => {
    draw([passed], {}, "different-job");
    expand();
    expect(request).toHaveBeenCalledWith("GET", "/jobs/job-1/commands");
    await screen.findByText("Private request");
    expect(actions()).toHaveLength(0);
  });

  it("reviews a diff, saves only on confirmation, rolls back as a new revision and drafts without sending", async () => {
    const commands = [passed, { ...passed, call_id: "2.1", profile: "node_test", path: "tests" }];
    draw(commands);
    expand();
    await screen.findByText(/Host check: node_test/);
    fireEvent.click(actions()[0]!);
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText(/job-1/).textContent).toContain("1.1");
    expect(dialog.getByText(/\+ node_check/).textContent).toContain("src/main.js");
    expect(localStorage.length).toBe(0);
    click("Save revision 1");
    expect(actions()).toHaveLength(1);
    fireEvent.click(actions()[0]!);
    expect(screen.getByText(/− node_check/)).toBeTruthy();
    click("Save revision 2");
    expect(compose).not.toHaveBeenCalled();
    click("Revisions");
    click("Restore revision 1…");
    click("Save revision 3");
    expect(screen.getByText(/Project check · Revision 3/)).toBeTruthy();
    expect(JSON.stringify(localStorage)).not.toContain("Private request");
    click("Prepare a retry…");
    expect(compose).not.toHaveBeenCalled();
    click("Insert draft");
    expect(compose).toHaveBeenCalledTimes(1);
    const text = compose.mock.calls[0]![0].detail;
    expect(text).toContain("run_check");
    expect(text).toContain("src/main.js");
    expect(text).not.toContain("node_test");
    expect(request.mock.calls.map(c => c[0])).toEqual(["GET"]);
    cleanup();
    draw([], { id: "c2" });
    expect(screen.getByText(/Project check · Revision 3/)).toBeTruthy();
    saveDraft("c2", "my unsent text");
    click("Prepare a retry…");
    click("Insert draft");
    expect(screen.getByRole("alert").textContent).toMatch(/draft/);
    expect(compose).toHaveBeenCalledTimes(1);
    cleanup();
    draw([], { project: "chat/other" });
    expect(screen.queryByText(/Project check/)).toBeNull();
  });

  it.each([{ temporary: true }, { id: "temporary:abc" }, { project: "chat/other" }, { project: null }])("refuses a different or temporary scope %j", async change => {
    draw([passed], change);
    expand();
    await screen.findByText(/Host check: node_check/);
    expect(actions()).toHaveLength(0);
  });

  it("uses the current Italian composer, protects unsaved typing and lets the person forget the check", async () => {
    useStore.setState({ settings: { language: "it" } as never });
    draw([passed]);
    render(<Composer conversation={conversation} />, { wrapper: Tooltip.Provider });
    fireEvent.click(screen.getByText("Private request"));
    fireEvent.click(await screen.findByText("Salva come controllo del progetto…"));
    click("Salva revisione 1");
    const area = screen.getByRole<HTMLTextAreaElement>("textbox");
    fireEvent.change(area, { target: { value: "Da non perdere" } });
    click("Prepara una nuova prova…");
    click("Inserisci bozza");
    expect(area.value).toBe("Da non perdere");
    expect(compose).not.toHaveBeenCalled();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    fireEvent.change(area, { target: { value: "" } });
    click("Prepara una nuova prova…");
    click("Inserisci bozza");
    expect(area.value).toContain('run_check sui file attuali');
    expect(area.value).toContain('{"profile":"node_check","path":"src/main.js"}');
    click("Revisioni");
    click("Dimentica controllo…");
    click("Dimentica controllo");
    expect(screen.queryByText(/Controllo del progetto ·/)).toBeNull();
    expect(area.value).toContain("src/main.js");
    expect(request.mock.calls.every(c => c[0] === "GET")).toBe(true);
  });

  it("does not apply a proposal after navigation or a change from another window", async () => {
    draw([passed]);
    expand();
    fireEvent.click(await screen.findByText("Save as project check…"));
    localStorage.setItem("earendel.project-check.v1:chat/hello", JSON.stringify([{ job: "j", call: "2", at: 1, profile: "node_test", path: "" }]));
    click("Save revision 1");
    expect(screen.getByRole("alert").textContent).toContain("changed");
    click("Cancel");
    click("Prepare a retry…");
    history.replaceState(null, "", "#/c/c2");
    click("Insert draft");
    expect(compose).not.toHaveBeenCalled();
  });
});
