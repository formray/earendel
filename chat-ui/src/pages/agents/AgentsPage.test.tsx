import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { PageView } from "../PageView";
import { fakeHost, renderPage } from "../testing";
import type { AgentsState, ProcessOutput } from "./api";
import { POLL_MS } from "./AgentsPage";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const working: AgentsState = {
  active: true,
  jobs: [
    {
      id: "j1",
      role_text: "Arc",
      status: "working",
      status_text: "at work",
      goal: "Build the landing page",
      model_text: "Inkling 2 Mini",
      elapsed_ms: 72_000,
      stoppable: true,
      chat_id: "c1",
      agents: [
        { id: "a1", role_text: "Builder", status: "working", status_text: "at work", goal: "Write the CSS", stoppable: true, last_step: { text: "npm test" } },
        { id: "a2", role_text: "Builder", status: "done", status_text: "done", goal: "Write the HTML", summary: "index.html written" },
      ],
    },
  ],
};

const open = () => renderPage(<PageView name="agents" />);
const command = { id: "process-2", role_text: "Command #2", status: "working", status_text: "at work", elapsed_ms: 8400, stoppable: true };
const running = { ...working, jobs: [{ ...working.jobs[0]!, commands: [command] }] };
const outputPath = "/earendel/agents/process-2/output";
const output = { id: command.id, output: "<a>http://localhost</a>", truncated: true, redacted: true, running: true, exit_code: null, ports: [5070, 5111] };

describe("Agents page", () => {
  it("only requests the selected process on demand, as plain text, until its final snapshot", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const jobs = [{ ...running.jobs[0]!, commands: [command, { ...command, id: "p3", role_text: "Command #3" }] }];
    let result: ProcessOutput = output;
    const calls = fakeHost((_, p) => p === "/earendel/agents" ? [200, { jobs }] : p === outputPath ? [200, result] : undefined);
    open();
    const show = await screen.findByRole("button", { name: "Show output for Command #2" });
    expect(show.getAttribute("aria-expanded")).toBe("false");
    const reads = () => calls.filter(c => c.endsWith("/output"));
    expect(reads()).toEqual([]);
    fireEvent.click(show);
    const text = await screen.findByText(output.output);
    expect(text.tagName).toBe("PRE");
    expect(text.querySelector("a")).toBeNull();
    expect(screen.getByText("Listening ports: 5070, 5111")).toBeTruthy();
    expect(screen.getByText("Sensitive data hidden")).toBeTruthy();
    expect(screen.getByText("Showing the latest output only")).toBeTruthy();
    result = { ...output, output: "done", running: false, exit_code: 0, ports: [], truncated: false, redacted: false };
    await act(() => vi.advanceTimersByTimeAsync(POLL_MS * 3));
    expect(screen.getByText("done")).toBeTruthy();
    expect(screen.getByText("Exit code 0")).toBeTruthy();
    expect(screen.queryByText(/Listening ports/)).toBeNull();
    expect(screen.queryByText(output.output)).toBeNull();
    expect(reads()).toEqual(["GET " + outputPath, "GET " + outputPath]);
    fireEvent.click(screen.getByRole("button", { name: "Close output for Command #2" }));
    expect(screen.queryByText("done")).toBeNull();
  });

  it.each(["close", "gone", "unmount"])("aborts pending reads on %s, ignores late output and never overlaps", async (action) => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let state: AgentsState = running;
    fakeHost(() => [200, state]);
    const original = globalThis.fetch;
    let resolve!: (response: Response) => void;
    const delayed = vi.fn((_options: RequestInit) => new Promise<Response>(r => { resolve = r; }));
    vi.stubGlobal("fetch", (url: string, init: RequestInit) => url === outputPath ? delayed(init) : original(url, init));
    const view = open();
    fireEvent.click(await screen.findByRole("button", { name: "Show output for Command #2" }));
    await act(() => vi.advanceTimersByTimeAsync(POLL_MS * 3));
    expect(delayed).toHaveBeenCalledOnce();
    const options = delayed.mock.calls[0]![0];
    expect(options).toMatchObject({ cache: "no-store", credentials: "include", headers: { Authorization: "Bearer test" } });
    expect(options.signal?.aborted).toBe(false);
    if (action === "close") fireEvent.click(screen.getByRole("button", { name: "Close output for Command #2" }));
    if (action === "unmount") view.unmount();
    if (action === "gone") {
      state = working;
      await act(() => vi.advanceTimersByTimeAsync(POLL_MS));
    }
    expect(options.signal?.aborted).toBe(true);
    await act(async () => { resolve(Response.json(output)); });
    await act(() => vi.advanceTimersByTimeAsync(POLL_MS * 2));
    expect(screen.queryByText(output.output)).toBeNull();
    expect(delayed).toHaveBeenCalledOnce();
  });

  it.each([404, 200])("hides errors and output belonging to another process (%i)", async status => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const calls = fakeHost((_, p) => p === outputPath ? [status, { ...output, id: "p3", reason: "private details" }] : [200, running]);
    renderPage(<PageView name="agents" />, "it");
    fireEvent.click(await screen.findByRole("button", { name: "Mostra output di Command #2" }));
    await act(() => vi.advanceTimersByTimeAsync(POLL_MS * 2));
    expect(screen.getByText(status === 404 ? "Questo processo non è più disponibile." : "Output non disponibile.")).toBeTruthy();
    expect(calls.filter(c => c.endsWith("/output"))).toHaveLength(1);
    expect(document.body.textContent).not.toContain("private details");
    expect(document.body.textContent).not.toContain(output.output);
  });

  it("shows background processes separately and stops only the confirmed command", async () => {
    const calls = fakeHost((m) => m === "GET" ? [200, running] : [200, { stopped: true }]);
    open();
    const commands = await screen.findByRole("list", { name: "Background processes" });
    expect(within(commands).getByText("8 s")).toBeTruthy();
    expect(within(commands).getByText("Command #2 · at work")).toBeTruthy();
    expect(within(screen.getByRole("list", { name: "Helpers of Arc" })).getAllByRole("listitem")).toHaveLength(2);
    const stop = within(commands).getByRole("button", { name: "Stop Command #2" });
    fireEvent.click(stop);
    const dialog = screen.getByRole("alertdialog", { name: "Stop Command #2?" });
    expect(dialog.textContent).toContain("Arc will continue working");
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(calls.filter(c => c.startsWith("POST"))).toEqual([]);
    fireEvent.click(stop);
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls.filter(c => c.startsWith("POST"))).toEqual(["POST /earendel/agents/process-2/stop"]));
    expect((screen.getByRole("button", { name: "Stop Arc" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("asks in Italian without showing command details supplied in unrelated fields", async () => {
    const row = { ...command, role_text: "Comando #2", goal: "private command", last_step: { text: "private arguments" } };
    fakeHost(() => [200, { jobs: [{ ...working.jobs[0], commands: [row] }] }]);
    renderPage(<PageView name="agents" />, "it");
    const group = await screen.findByRole("list", { name: "Processi in background" });
    fireEvent.click(within(group).getByRole("button", { name: "Ferma Comando #2" }));
    const ask = screen.getByRole("alertdialog", { name: "Fermare Comando #2?" });
    expect(ask.textContent).toContain("Arc continua");
    expect(document.body.textContent).not.toContain("private");
  });

  it.each([
    { jobs: [{ ...working.jobs[0]!, id: command.id }] },
    { jobs: [{ ...working.jobs[0]!, agents: [command] }] },
    { jobs: [{ ...running.jobs[0]!, id: "other-job" }] },
    { jobs: [{ ...working.jobs[0]!, commands: [{ ...command, stoppable: false }] }] },
    { jobs: [{ ...running.jobs[0]!, agents: [command] }] },
  ])("rejects a stale or ambiguous process before the next poll (%#)", async (changed) => {
    let state: AgentsState = running;
    const calls = fakeHost(() => [200, state]);
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Stop Command #2" }));
    state = changed;
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Stop" }));
    expect(await screen.findByText(/This process is no longer available/)).toBeTruthy();
    expect(calls.filter(c => c.startsWith("POST"))).toEqual([]);
  });

  it("draws each job with its helpers, as the host words them", async () => {
    fakeHost(() => [200, working]);
    open();
    expect(await screen.findByText("Arc and its helpers, live.")).toBeTruthy();
    const helpers = screen.getByRole("list", { name: "Helpers of Arc" });
    expect(within(helpers).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.getByText("Inkling 2 Mini · 1 min 12 s")).toBeTruthy();
    expect(screen.getByText("index.html written")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Stop Builder: Write the HTML/ })).toBeNull();
  });

  it("asks before stopping; a helper stops alone, a job through its chat", async () => {
    const calls = fakeHost((m, p) => (p === "/earendel/agents" ? [200, working] : m === "POST" ? [200, {}] : undefined));
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Stop Builder: Write the CSS" }));
    const ask = screen.getByRole("alertdialog", { name: "Stop this work of Arc?" });
    fireEvent.click(within(ask).getByRole("button", { name: "Cancel" }));
    expect(calls.filter((c) => c.startsWith("POST"))).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Stop Builder: Write the CSS" }));
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls).toContain("POST /earendel/agents/a1/stop"));
    fireEvent.click(screen.getByRole("button", { name: "Stop Arc" }));
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls).toContain("POST /conversations/c1/stop"));
  });

  it("follows the host once a second while shown, and stops asking when closed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let state: AgentsState = working;
    const calls = fakeHost(() => [200, state]);
    open();
    await screen.findByText("Arc and its helpers, live.");
    state = { active: false, jobs: [{ ...working.jobs[0]!, status: "done", status_text: "done", stoppable: false, agents: [] }], empty_text: "No agent at work" };
    await act(() => vi.advanceTimersByTimeAsync(POLL_MS));
    expect(await screen.findByText("No agent at work. Below: Arc’s recent agents and how they went.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Stop Arc" })).toBeNull();
    cleanup();
    const before = calls.length;
    await act(() => vi.advanceTimersByTimeAsync(POLL_MS * 3));
    expect(calls.length).toBe(before);
  });

  it("says when nothing works and when the host has no agent state", async () => {
    fakeHost(() => [200, { active: false, jobs: [], empty_text: "No agent at work" }]);
    open();
    expect(await screen.findByText("When Arc hands part of the work to a helper, you see it here and can stop it.")).toBeTruthy();
    cleanup();
    fakeHost(() => [404, {}]);
    open();
    expect(await screen.findByText("Agent state not available")).toBeTruthy();
  });
});
