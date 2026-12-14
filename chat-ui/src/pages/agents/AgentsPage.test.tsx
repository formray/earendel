import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { PageView } from "../PageView";
import { fakeHost, renderPage } from "../testing";
import type { AgentsState } from "./api";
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

describe("Agents page", () => {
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
