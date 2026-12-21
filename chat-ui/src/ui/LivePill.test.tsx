import { MessageView } from "./Message";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Conversation, Job, Message } from "@/contract";
import { fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { usePrefs } from "@/settings/prefs";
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
