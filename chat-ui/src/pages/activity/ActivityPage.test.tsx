import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import type { Job } from "@/contract";
import { emptyApp } from "@/state/app";
import { useStore } from "@/state/store";
import { PageView } from "../PageView";
import { choose, fakeHost, renderPage } from "../testing";
import { conversation, job } from "./fixtures";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  useStore.setState({ app: emptyApp() });
});

const delivered = job({
  id: "done-1",
  project: "todo-app",
  steps: [
    { seq: 1, at: 1, kind: "note", title: "Wrote the list and its tests", status: "ok" },
    { seq: 2, at: 2, kind: "check", title: "The tests ran", status: "error", exit_code: 1 },
  ],
  changes: [{ path: "app.py", change: "added", diff_truncated: false }],
  delivery: { summary: "Done", files: [], commands: [{ command: "python3 -m unittest", exit_code: 0, output_tail: "Ran 3 tests\nOK" }, { command: "ls", exit_code: 0 }], checks: [{ name: "Tests pass", ok: true }] },
});
const running = job({ id: "run-1", conversation_id: "chat-2", project: "weather", status: "running", started_at: Date.now() - 8000, finished_at: null, steps: [{ seq: 1, at: 1, kind: "note", title: "Reading the forecast API", status: "running" }] });
const failed = job({ id: "fail-1", project: "todo-app", status: "failed", started_at: delivered.started_at + 1000, error: "The build stopped: cargo is missing." });

const host = (jobs: Job[]) => fakeHost((m, p) => (p.startsWith("/jobs") ? [200, { jobs }] : m === "POST" ? [200, { stopped: true }] : undefined));
const open = (lang: "en" | "it" = "en") => renderPage(<PageView name="activity" />, lang);

describe("Arc's activity page", () => {
  it("puts the work in progress on top and the history by project, newest first", async () => {
    useStore.setState({ app: { ...emptyApp(), conversations: { "chat-1": conversation("chat-1", "A to-do list in Python") } } });
    host([delivered, running, failed]);
    open();
    const now = await screen.findByRole("region", { name: "In progress" });
    expect(within(now).getByRole("group", { name: /Reading the forecast API/ })).toBeTruthy();
    const project = screen.getByRole("region", { name: "todo-app" });
    const cards = within(project).getAllByRole("group");
    expect(cards).toHaveLength(2);
    expect(cards[0]!.textContent).toContain("The build stopped: cargo is missing.");
    expect(within(cards[1]!).getByText("A to-do list in Python")).toBeTruthy();
    expect(within(cards[1]!).getByText(/Finished · .* · 1 min 12 s · Wrote 1 file/)).toBeTruthy();
    expect(within(cards[1]!).getByText("Wrote the list and its tests")).toBeTruthy();
    expect(within(cards[1]!).getByText("Tests pass")).toBeTruthy();
    expect(within(cards[1]!).getByText("Ran the tests: 3 passed")).toBeTruthy();
  });

  it("heads a job with the person's request when the host sends it, else with its chat's title", async () => {
    useStore.setState({ app: { ...emptyApp(), conversations: { "chat-1": conversation("chat-1", "A to-do list in Python") } } });
    host([{ ...delivered, request: "Make me a to-do list in Python with tests" }, { ...failed, conversation_id: "chat-1" }]);
    open();
    const cards = within(await screen.findByRole("region", { name: "todo-app" })).getAllByRole("group");
    expect(cards.map((c) => c.getAttribute("aria-label")?.split(".")[0])).toEqual(["A to-do list in Python", "Make me a to-do list in Python with tests"]);
  });

  it("shows a command and its output only on request", async () => {
    host([delivered]);
    open();
    const show = await screen.findByRole("button", { name: "Show the command of: Ran the tests: 3 passed" });
    expect(screen.queryByText(/Ran 3 tests/)).toBeNull();
    fireEvent.click(show);
    expect(screen.getByText(/Ran 3 tests/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Show the command of: Ran a command" }));
    expect(screen.getByText(/^\$ ls\s+No output\.$/)).toBeTruthy();
  });

  it("filters by state and by project", async () => {
    host([delivered, running, failed]);
    open();
    await screen.findByRole("region", { name: "todo-app" });
    choose("Filter by state", "Failed");
    expect(screen.queryByRole("region", { name: "In progress" })).toBeNull();
    expect(within(screen.getByRole("region", { name: "todo-app" })).getAllByRole("group")).toHaveLength(1);
    choose("Filter by project", "weather");
    expect(screen.getByText("No work with these filters.")).toBeTruthy();
  });

  it("says Arc is thinking while a running job has no step yet", async () => {
    host([{ ...running, steps: [] }]);
    open();
    expect(await screen.findByText("Thinking…")).toBeTruthy();
  });

  it("asks before stopping a running job, then stops its chat", async () => {
    const calls = host([running]);
    open();
    fireEvent.click(await screen.findByRole("button", { name: /^Stop / }));
    fireEvent.click(within(screen.getByRole("alertdialog", { name: "Stop this work of Arc?" })).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls).toContain("POST /conversations/chat-2/stop"));
  });

  it("hangs a running job's helpers under its card, each with its own Stop", async () => {
    const agents = { active: true, jobs: [{ id: "t1", status: "working", chat_id: "chat-2", agents: [{ id: "h1", role_text: "Builder", status: "working", goal: "Write the CSS", stoppable: true }] }] };
    const calls = fakeHost((m, p) => (p.startsWith("/jobs") ? [200, { jobs: [running] }] : p === "/earendel/agents" ? [200, agents] : m === "POST" ? [200, {}] : undefined));
    open();
    const card = await screen.findByRole("group", { name: /Reading the forecast API/ });
    await within(card).findByText(/1 helper/);
    fireEvent.click(within(card).getByRole("button", { name: "Stop Builder: Write the CSS" }));
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls).toContain("POST /earendel/agents/h1/stop"));
    expect(calls).not.toContain("POST /conversations/chat-2/stop");
  });

  it("lists a chat answer in progress with its own Stop", async () => {
    useStore.setState({ app: { ...emptyApp(), running: { "chat-9": ["m1"] }, conversations: { "chat-9": conversation("chat-9", "Explain closures") } } });
    const calls = host([]);
    open();
    const row = await screen.findByRole("group", { name: /Explain closures/ });
    expect(within(row).getByText("Answering in the chat")).toBeTruthy();
    fireEvent.click(within(row).getByRole("button", { name: /^Stop / }));
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls).toContain("POST /conversations/chat-9/stop"));
  });

  it("opens a job's chat", async () => {
    host([delivered]);
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Open the chat" }));
    expect(location.hash).toBe("#/c/chat-1");
  });

  it("says when Arc has not worked yet, and when the host does not answer", async () => {
    host([]);
    open();
    expect(await screen.findByText("Arc is not working.")).toBeTruthy();
    expect(screen.getByText("Arc has not worked on a project yet.")).toBeTruthy();
    cleanup();
    fakeHost(() => [503, { error: { code: "unavailable", message: "" } }]);
    open("it");
    expect(await screen.findByText("Il modulo locale non risponde: lavori in corso non disponibili.")).toBeTruthy();
  });
});
