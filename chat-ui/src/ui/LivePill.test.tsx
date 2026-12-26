import { useProposalOpener } from "@/state/idleComposer";
import { MessageView } from "./Message";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Conversation, Job, Message } from "@/contract";
import { applyEvent, fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { usePrefs } from "@/settings/prefs";
import { renderPage } from "@/pages/testing";
import { LivePill } from "./LivePill";

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1 };
const answer = (status: Message["status"], parts: Message["parts"]): Message => ({ id: "a1", conversation_id: "c1", parent_id: "u1", role: "assistant", status, created_at: 10_000, updated_at: 10_000, parts, attachments: [] });
const show = (m: Message, id = "c1") => {
  useStore.setState({ conv: fromSnapshot({ conversation, messages: [m], jobs: [], approvals: [], seq: 1 }) });
  render(<LivePill conversationId={id} />);
};

// The coordinator on rc.4 (6c, 050-3.15-web-live): above the composer 0.5 shows what Arc does now and for how long
// («Thinking… · 3 s»), seen even with the answer scrolled away.
describe("the live pill above the composer (6c, rc.1 3.15, as 0.5)", () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("matches the current agent’s clock even after a long confirmation", () => {
    vi.useFakeTimers({ now: 50_000 });
    try {
      useProposalOpener.setState({
        target: { id: "c1", project:"p", show: vi.fn() },
        feed: { conversation:"c1", project:"p", plans:{}, checks:{}, waiting:[], rows:[
          { id:"x",conversation_id:"c1",agent:"codex",task:"Build",mode:"edit",status:"running",result:"",started_at:43_000,finished_at:null,exit_code:null },
        ] },
      });
      show(answer("running", [{ type:"tool_call",call_id:"delegate-x",name:"delegate_edit",arguments:{},status:"running",started_at:43_000 }]));
      expect(screen.getByTestId("live-pill").textContent).toBe("Codex · Preparing changes in a copy · 7 s");
    } finally {
      useProposalOpener.setState({ target:null, feed:null });
    }
  });

  it("does not imply provider activity before a matching assignment is available", () => {
    vi.useFakeTimers({ now: 50_000 });
    show(answer("running", [{ type: "tool_call", call_id: "delegate-x", name: "delegate_edit", arguments: {},
      status: "running", started_at: 43_000 }]));
    const pill = screen.getByTestId("live-pill");
    expect(pill.textContent).toBe("Waiting for delegation status · 7 s");
    expect(pill.querySelector(".arc-spin, [data-orb]")).toBeNull();
  });

  it("shows the requested editor model and switches to actual connector activity", () => {
    vi.useFakeTimers({ now: 50_000 });
    try {
      useProposalOpener.setState({
        target: { id: "c1", project: "p", show: vi.fn() },
        feed: { conversation: "c1", project: "p", plans: {}, checks: {}, waiting: [], rows: [
          { id: "x", conversation_id: "c1", agent: "codex", task: "Build", mode: "edit", status: "running", result: "", started_at: 43_000, finished_at: null, exit_code: null },
        ] },
      });
      const turn = answer("running", [{ type: "tool_call", call_id: "delegate-x", name: "delegate_edit", arguments: {model: "gpt-6.3-astra"}, status: "running", started_at: 43_000 }]);
      show(turn);
      const pill = screen.getByTestId("live-pill");
      expect(pill.textContent).toBe("Codex · GPT-6.3 Astra · Preparing changes in a copy · 7 s");
      const next = answer("running", [...turn.parts, {
        type: "tool_call", call_id: "t", name: "delegate_connector", arguments: {
          agent: "codex", connector: "example", title: "Example", tool: "read_file", assignment_id: "x",
        }, status: "running", started_at: 48_000,
      }]);
      act(() => useStore.setState({ conv: fromSnapshot({ conversation, messages: [next], jobs: [], approvals: [], seq: 1 }) }));
      expect(pill.textContent).toBe("Codex · GPT-6.3 Astra · Example · read_file · 2 s");
      const waiting = answer("running", [...next.parts, { type: "approval", approval_id: "q" }]);
      act(() => useStore.setState({ conv: fromSnapshot({ conversation, messages: [waiting], jobs: [], approvals: [
        { id: "q", kind: "cloud_consent", reason: "delegate_connector", status: "pending", created_at: 49_000, expires_at: 99_000, conversation_id: "c1" },
      ], seq: 1 }) }));
      expect(pill.textContent).toContain("Waiting for your answer");
    } finally {
      useProposalOpener.setState({ target: null, feed: null });
    }
  });

  it("says what Arc does now and since when, while the answer runs", () => {
    vi.useFakeTimers({ now: 13_000 });
    show(answer("running", [{ type: "thinking", text: "Hm" }]));
    expect(screen.getByTestId("live-pill").textContent).toBe("Thinking · 3 s");
    act(() => void vi.advanceTimersByTime(2000));
    expect(screen.getByTestId("live-pill").textContent).toBe("Thinking · 5 s");
  });

  it("keeps the activity label and limits the small orb to the two special themes without high contrast", () => {
    vi.useFakeTimers({ now: 13_000 });
    vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
    vi.stubGlobal("IntersectionObserver", class { observe = vi.fn(); disconnect = vi.fn(); });
    const { values } = usePrefs.getState();
    try {
      show(answer("running", [{ type: "thinking", text: "Hm" }]));
      const pill = screen.getByTestId("live-pill");
      const apply = (theme: string, high = false) => act(() => {
        usePrefs.setState({ values: { ...values, EarendelTheme: theme, EarendelHighContrast: high } });
      });
      for (const theme of ["helix", "caldera"]) {
        apply(theme);
        const orb = pill.querySelector('[data-place="activity"]');
        expect(orb?.getAttribute("data-orb")).toBe(theme);
        expect(orb?.querySelector("circle")?.ownerSVGElement?.getAttribute("width")).toBe("21");
        expect(pill.textContent).toBe("Thinking · 3 s");
        apply(theme, true);
        expect(pill.querySelector("[data-orb]")).toBeNull();
      }
      apply("earendel");
      expect(pill.querySelector("[data-orb]")).toBeNull();
    } finally {
      cleanup();
      usePrefs.setState({ values });
      vi.unstubAllGlobals();
    }
  });

  it("follows the step: a web search running says so", () => {
    vi.useFakeTimers({ now: 11_000 });
    show(answer("running", [{ type: "tool_call", call_id: "t1", name: "search_web", arguments: {}, status: "running", started_at: 10_500 }]));
    expect(screen.getByTestId("live-pill").textContent).toBe("Searching the web · 1 s");
  });

  it("is not there once the answer is done, nor for another chat", () => {
    show(answer("complete", [{ type: "text", text: "Done." }]));
    expect(screen.queryByTestId("live-pill")).toBeNull();
    cleanup();
    show(answer("running", [{ type: "thinking", text: "Hm" }]), "c2");
    expect(screen.queryByTestId("live-pill")).toBeNull();
  });
});

describe("activity in the conversation with its composer", () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  function showTurn(message: Message, jobs: Job[] = []) {
    vi.useFakeTimers({ now: 556_000 });
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [message], jobs, approvals: [], seq: 1 }) });
    return render(
      <>
        <MessageView id={message.id} />
        <LivePill conversationId="c1" />
      </>,
    );
  }

  it("keeps a queued question separate from the current answer without starting another clock", () => {
    vi.useFakeTimers({ now: 50_000 });
    const first = answer("running", [{ type: "thinking", text: "Planning" }]);
    const next = { ...answer("queued", []), id: "a2", parent_id: "u2", created_at: 48_000 };
    const load = (messages: Message[]) => useStore.setState({ conv: fromSnapshot({ conversation, messages, jobs: [], approvals: [], seq: 1 }) });
    load([first, next]);
    renderPage(<><MessageView id="a1" /><MessageView id="a2" /><LivePill conversationId="c1" /></>);
    expect(screen.getByTestId("live-pill").textContent).toBe("Thinking · 40 s");
    const description = "Arc will read this message after the previous answer.";
    const queue = screen.getByText(description).closest<HTMLElement>('[role="status"]')!;
    expect(queue.textContent).toContain("Queued");
    expect(queue.textContent).not.toContain("2 s");
    expect(queue.querySelector(".arc-spin, [data-orb]")).toBeNull();
    expect(screen.getByText(description).classList.contains("sr-only")).toBe(true);
    const label = within(queue).getByText("Queued");
    expect(label.tabIndex).toBe(0);
    act(() => label.focus());
    expect(screen.getByRole("tooltip").textContent).toBe(description);
    act(() => label.blur());
    act(() => load([{ ...first, status: "complete" }, { ...next, status: "running" }]));
    expect(screen.queryByText(/Arc will read/)).toBeNull();
    expect(screen.getByTestId("live-pill").textContent).toContain("Thinking");
  });

  it.each(["delegate_edit", "delegate_connector"] as const)("tracks the %s decision instead of the earlier step or a second timer", (reason) => {
    vi.useFakeTimers({ now: 50_000 });
    const observed: Element[] = [];
    let visibility: (ratio: number) => void;
    vi.stubGlobal("IntersectionObserver", class {
      constructor(notify: (entries: { isIntersecting: boolean; intersectionRatio: number }[]) => void) {
        visibility = ratio => notify([{ isIntersecting: ratio > 0, intersectionRatio: ratio }]);
      }
      observe(node: Element) { observed.push(node); visibility(1); }
      disconnect() {}
    });
    const m = answer("running", []);
    if (reason === "delegate_connector") {
      m.parts.push({ type: "tool_call", name: "delegate_edit", arguments: {}, status: "running",
        started_at: 20_000, call_id: "delegate-x" });
      useProposalOpener.setState({
        target: { id: "c1", project: "p", show: vi.fn() },
        feed: { conversation: "c1", project: "p", plans: {}, checks: {}, waiting: [], rows: [
          { id: "x", conversation_id: "c1", agent: "codex", task: "Build", mode: "edit", status: "running",
            result: "", started_at: 20_000, finished_at: null, exit_code: null },
        ] },
      });
    }
    m.parts.push({type: "approval", approval_id: "q"});
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [m], jobs: [], approvals: [
      { id: "q", kind: "cloud_consent", reason, status: "pending", created_at: 49_000, expires_at: 99_000,
        message_id: "a1", conversation_id: "c1", text: "Permission" },
    ], seq: 1 }) });
    try {
      renderPage(<><MessageView id="a1" /><LivePill conversationId="c1" /></>);
      expect(screen.queryByTestId("live-pill")).toBeNull();
      expect(observed.at(-1)?.hasAttribute("data-delegation-actions")).toBe(true);
      expect(document.body.textContent).not.toMatch(/30 s|40 s/);
      act(() => visibility(0.05));
      const pill = screen.getByTestId("live-pill");
      expect(pill.textContent).toBe("Waiting for your answer");
      expect(within(pill).getByRole("button", { name: "Show request" })).toBeTruthy();
      act(() => visibility(1));
      expect(screen.queryByTestId("live-pill")).toBeNull();
    } finally {
      cleanup();
      vi.unstubAllGlobals();
      useProposalOpener.setState({ target: null, feed: null });
    }
  });

  it("switches the observed row to the reviewer and ignores delayed visibility of a completed step", () => {
    vi.useFakeTimers({ now: 50_000 });
    const observers: { target: Element; change: (ratio: number) => void }[] = [];
    vi.stubGlobal("IntersectionObserver", class {
      constructor(readonly notify: (entries: { isIntersecting: boolean; intersectionRatio: number }[]) => void) {}
      observe(target: Element) {
        observers.push({ target, change: ratio => this.notify([{ isIntersecting: ratio > 0, intersectionRatio: ratio }]) });
      }
      disconnect() {}
    });
    const m = answer("running", [{ type: "tool_call", name: "delegate_edit", arguments: {},
      status: "running", started_at: 20_000, call_id: "delegate-x" }]);
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [m], jobs: [], approvals: [], seq: 1 }) });
    const editor = { id: "x", conversation_id: "c1", agent: "codex", task: "Build", mode: "edit", status: "running",
      result: "", started_at: 20_000, finished_at: null, exit_code: null } as const;
    const feed = { conversation: "c1", project: "p", plans: {}, checks: {}, waiting: [] };
    useProposalOpener.setState({ target: { id: "c1", project: "p", show: vi.fn() }, feed: { ...feed, rows: [editor] } });
    try {
      renderPage(<><MessageView id="a1" /><LivePill conversationId="c1" /></>);
      const first = observers.at(-1)!;
      act(() => first.change(1));
      expect(screen.queryByTestId("live-pill")).toBeNull();
      act(() => useProposalOpener.setState({ feed: { ...feed, rows: [
        { ...editor, status: "completed", finished_at: 45_000 },
        { ...editor, id: "y", mode: "review", agent: "claude", source_id: "x", started_at: 47_000 },
      ] } }));
      const review = observers.at(-1)!;
      expect(review.target).toBe(screen.getByText("Claude Code").closest("li"));
      expect(review.target.getAttribute("aria-current")).toBe("step");
      expect(first.target.hasAttribute("aria-current")).toBe(false);
      act(() => { review.change(0.1); first.change(1); });
      expect(screen.getByTestId("live-pill").textContent).toBe("Claude Code · Reviewing the copy · 3 s");
      act(() => review.change(1));
      expect(screen.queryByTestId("live-pill")).toBeNull();
    } finally {
      cleanup();
      vi.unstubAllGlobals();
      useProposalOpener.setState({ target: null, feed: null });
    }
  });

  it("shows one delegation clock and the latest reported event even when a follow-up is queued", () => {
    vi.useFakeTimers({ now: 150_000 });
    const first = answer("running", [{ type: "tool_call", name: "delegate_edit", arguments: { model: "gpt-6.3-astra" },
      status: "running", started_at: 20_000, call_id: "delegate-x" }]);
    const next = { ...answer("queued", []), id: "a2", parent_id: "u2", created_at: 148_000 };
    const show = vi.fn();
    let visibility: (visible: boolean) => void;
    const observed: Element[] = [];
    vi.stubGlobal("IntersectionObserver", class {
      constructor(notify: (entries: { isIntersecting: boolean; intersectionRatio: number }[]) => void) {
        visibility = visible => notify([{ isIntersecting: visible, intersectionRatio: Number(visible) }]);
      }
      observe(node: Element) { observed.push(node); visibility(true); }
      disconnect() {}
    });
    const reveal = vi.fn();
    window.addEventListener("earendel:reveal", reveal);
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [first, next], jobs: [], approvals: [], seq: 1 }) });
    useProposalOpener.setState({
      target: { id: "c1", project: "p", show },
      feed: { conversation: "c1", project: "p", plans: { x: "claude" }, checks: {}, waiting: [], rows: [
        { id: "x", conversation_id: "c1", agent: "codex", task: "Build", mode: "edit", status: "running", result: "", started_at: 20_000,
          finished_at: null, exit_code: null, activity: { last_event_at: 90_000, event_count: 7, last_event: "command_completed" } },
      ] },
    });
    try {
      const view = render(<><MessageView id="a1" /><MessageView id="a2" /><LivePill conversationId="c1" /></>, { wrapper: Tooltip.Provider });
      const card = within(screen.getByRole("region", { name: "Delegation" }));
      expect(card.getByText("Codex · GPT-6.3 Astra")).toBeTruthy();
      expect(observed.at(-1)).toBe(card.getByText("Codex · GPT-6.3 Astra").closest("li"));
      expect(card.getByText("Command completed")).toBeTruthy();
      expect(card.getByText("Last update 1 min 00 s ago")).toBeTruthy();
      expect(card.getByText(/Next, Claude Code will review/)).toBeTruthy();
      expect(card.getByText(/You decide whether to apply/)).toBeTruthy();
      expect(screen.getAllByText(/2 min 10 s/)).toHaveLength(1);
      expect(screen.queryByTestId("live-pill")).toBeNull();
      expect(screen.getByText(/Arc will read this message/)).toBeTruthy();
      fireEvent.click(card.getByRole("button", { name: "Open delegation" }));
      expect(show).toHaveBeenCalledExactlyOnceWith("x");
      act(() => void vi.advanceTimersByTime(6000));
      expect(card.getByText("Last update 1 min 06 s ago")).toBeTruthy();
      expect(document.body.textContent).not.toMatch(/stuck|blocked|Waiting for the previous answer|command_completed/i);
      act(() => visibility(false));
      fireEvent.click(within(screen.getByTestId("live-pill")).getByRole("button", { name: "Show progress" }));
      expect(reveal).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ detail: "a1" }));
      act(() => visibility(true));
      expect(screen.queryByTestId("live-pill")).toBeNull();
      view.rerender(<><MessageView id="a2" /><LivePill conversationId="c1" /></>);
      const pill = screen.getByTestId("live-pill");
      expect(pill.textContent).toContain("Codex · GPT-6.3 Astra");
      expect(pill.textContent).toContain("Command completed");
      expect(pill.textContent).toContain("Last update 1 min 06 s ago");
    } finally {
      window.removeEventListener("earendel:reveal", reveal);
      vi.unstubAllGlobals();
      useProposalOpener.setState({ target: null, feed: null });
    }
  });

  it("shows a single running timer, including when the message scrolls away", () => {
    const view = showTurn(answer("running", [{ type: "thinking", text: "Planning" }]));
    expect(screen.getAllByText(/9 min 06 s/)).toHaveLength(1);
    expect(screen.getByRole("status")).toBe(screen.getByTestId("live-pill"));
    expect(screen.getAllByText(/Thinking/)).toHaveLength(1);
    const disclosure = screen.getByRole("button", { name: "Reasoning" });
    expect(disclosure.getAttribute("aria-expanded")).toMatch(/^(true|false)$/);
    expect(disclosure.querySelector(".arc-pulse")).toBeNull();
    view.rerender(<LivePill conversationId="c1" />);
    act(() => void vi.advanceTimersByTime(1000));
    expect(screen.getByRole("status").textContent).toBe("Thinking · 9 min 07 s");
  });

  it("distinguishes actual file progress from the total time spent waiting", () => {
    vi.useFakeTimers({ now: 70_000 });
    const job: Job = {
      id: "j1", conversation_id: "c1", message_id: "a1", project: "greeter", project_dir: "/p/greeter",
      status: "running", started_at: 10_000, steps: [],
      progress: { phase: "preparing_file", round: 3 },
      changes: [{ path: "private.js", change: "added", diff_truncated: false }],
    };
    const m = answer("running", [{ type: "job", job_id: job.id }]);
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [m], jobs: [job], approvals: [], seq: 1 }) });
    render(<LivePill conversationId="c1" />);
    const pill = screen.getByTestId("live-pill");
    expect(pill.textContent).toContain("1 file changed");
    expect(pill.textContent).not.toContain("private.js");
    expect(pill.textContent).not.toContain("Last update");
    const progress = (seq: number, at: number, phase: string) => {
      const applied = applyEvent(useStore.getState().conv!, {
        type: "job.progress", seq, at, conversation_id: "c1",
        data: { job_id: "j1", progress: { phase, round: 3 } },
      });
      if ("reload" in applied) throw new Error(applied.reload);
      act(() => useStore.setState({ conv: applied.state }));
    };
    progress(2, 67_000, "preparing_file");
    expect(pill.textContent).toContain("Last update 3 s ago");
    act(() => void vi.advanceTimersByTime(9000));
    expect(pill.textContent).toContain("Last update 12 s ago");
    progress(3, 78_000, "preparing_edit");
    expect(pill.textContent).toContain("Last update 1 s ago");
    progress(4, 79_000, "check");
    expect(pill.textContent).not.toContain("Last update");
  });

  it("keeps a single project phase and its round above the input", () => {
    const job: Job = {
      id: "j1", conversation_id: "c1", message_id: "a1", project: "greeter", project_dir: "/p/greeter",
      status: "running", started_at: 10_000, steps: [], changes: [],
      progress: { phase: "first_action", round: 1, round_limit: 80, checks_completed: 0, checks_passed: 0, checks_failed: 0 },
    };
    showTurn(answer("running", [{ type: "job", job_id: job.id }]), [job]);
    expect(screen.getAllByText(/Starting work/)).toHaveLength(1);
    expect(screen.getAllByText(/9 min 06 s/)).toHaveLength(1);
    expect(screen.getByRole("status").textContent).toContain("round 1 of 80");
    expect(screen.getByTitle("Greeter")).toBeTruthy();
  });
});
