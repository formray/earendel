import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, Job, Message, Part, Settings } from "@/contract";
import { setPref, usePrefs } from "@/settings/prefs";
import { emptyApp } from "@/state/app";
import { fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { setChatLevel } from "./appearance";
import { Composer } from "./Composer";
import { JobCard } from "./JobCard";
import { MessageView } from "./Message";
import { ChatMenu } from "./Sidebar";

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, model: null, reasoning: null, current_message_id: "a1", seq: 1 };
const settings = (tool_calls: Settings["tool_calls"]): Settings => ({ language: "en", appearance: "system", tool_calls, voice: { enabled: false, interruption: false }, web_search_default: false, params: {}, variables: {}, person: { name: "", call_name: "", about: "" }, onboarding_seen: true });

const thought: Part = { type: "thinking", text: "Weighing the options", duration_ms: 2000 };
const tool: Part = { type: "tool_call", call_id: "t1", name: "read_file", arguments: { path: "notes.txt" }, status: "ok", output: "hello", started_at: 1, finished_at: 2 };

function answer(parts: Part[], status: Message["status"] = "complete", tools: Settings["tool_calls"] = "technical") {
  const messages: Message[] = [
    { id: "u1", conversation_id: "c1", parent_id: null, role: "user", status: "complete", created_at: 1, updated_at: 1, parts: [{ type: "text", text: "Hi" }], attachments: [] },
    { id: "a1", conversation_id: "c1", parent_id: "u1", role: "assistant", status, created_at: 2, updated_at: 2, parts: [...parts, { type: "text", text: "Done." }], attachments: [] },
  ];
  useStore.setState({ api: {} as ChatApi, system: { protocol: "1.14.0" } as never, settings: settings(tools), conv: fromSnapshot({ conversation, messages, jobs: [], approvals: [], seq: 1 }) });
  render(
    <Tooltip.Provider>
      <MessageView id="a1" />
    </Tooltip.Provider>,
  );
}

const reset = () => {
  cleanup();
  localStorage.clear();
  usePrefs.getState().load();
  setChatLevel("c1", null);
};

describe("Settings › Appearance › Chat in the conversation", () => {
  beforeEach(() => (location.hash = "#/c/c1"));
  afterEach(reset);

  it("Transcript view: Reasoning (the default, as 0.5) and Normal show it as one closed line, Detailed opens it", () => {
    answer([thought]);
    expect(screen.getByRole("button", { name: /Thought for/ })).toBeTruthy();
    expect(screen.queryByText("Weighing the options")).toBeNull();
    // Normal keeps the closed «Thought for N s» line, as 0.5's app did beside its panels (coordinator, rc.5 3.14).
    act(() => void setPref("EarendelTranscriptView", "normal"));
    expect(screen.getByRole("button", { name: /Thought for/ })).toBeTruthy();
    expect(screen.queryByText("Weighing the options")).toBeNull();
    act(() => void setPref("EarendelTranscriptView", "detailed"));
    expect(screen.getByText("Weighing the options")).toBeTruthy();
  });

  it("Normal still shows a block that is thinking, so a slow model does not look stuck", () => {
    setPref("EarendelTranscriptView", "normal");
    answer([{ type: "thinking", text: "…", duration_ms: null }], "running");
    expect(screen.getByRole("button", { name: /Reasoning/ })).toBeTruthy();
  });

  it("a chat's own view from its header menu wins over Appearance's, and only for that chat", async () => {
    answer([thought]);
    // As in the app (App.tsx): the row's ⋯ has a tip, and tips need the provider.
    render(
      <Tooltip.Provider>
        <ChatMenu c={conversation} transcript onRename={() => {}} onDelete={() => {}} />
      </Tooltip.Provider>,
    );
    const trigger = screen.getByRole("button", { name: "Chat actions" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    expect((await screen.findByRole("menuitemradio", { name: "Reasoning" })).getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Detailed" }));
    expect(screen.getByText("Weighing the options")).toBeTruthy();
    expect(localStorage.getItem("earendel-transcript:c1")).toBe("detailed");
    expect(localStorage.getItem("earendel-transcript:c2")).toBeNull();
  });

  it("Show reasoning open opens the reasoning and Arc's steps; off, a step opens with a click", () => {
    setPref("EarendelTranscriptView", "reasoning");
    answer([thought, tool]);
    expect(screen.queryByText("Weighing the options")).toBeNull();
    expect(screen.queryByText("hello")).toBeNull();
    act(() => void setPref("EarendelReasoningOpen", true));
    expect(screen.getByText("Weighing the options")).toBeTruthy();
    expect(screen.getByText("hello")).toBeTruthy();
  });

  it("Tool calls: Technical names the tool and shows its data; Product says it in words, the data only in Detailed", () => {
    setPref("EarendelReasoningOpen", true);
    answer([tool], "complete", "simple");
    expect(screen.queryByText("read_file")).toBeNull();
    expect(screen.queryByText("hello")).toBeNull();
    act(() => void setPref("EarendelTranscriptView", "detailed"));
    expect(screen.getByText("hello")).toBeTruthy();
    cleanup();
    answer([tool], "complete", "technical");
    expect(screen.getAllByText("read_file").length).toBeGreaterThan(0);
    expect(screen.getByText("hello")).toBeTruthy();
  });
});

describe("File diffs in a job's changes", () => {
  afterEach(reset);
  const job: Job = {
    id: "j1", conversation_id: "c1", message_id: "a1", project: "greeter", project_dir: "/p/greeter", status: "delivered", started_at: 1,
    progress: { phase: "checking", checks_completed: 0, checks_passed: 0, checks_failed: 0 }, steps: [],
    changes: [{ path: "index.html", change: "added", diff: "+<h1>Hi</h1>", diff_truncated: false }],
  };
  const show = () => {
    useStore.setState({ conv: null, app: { ...emptyApp(), jobs: { j1: job } } });
    render(<JobCard jobId="j1" approvals={[]} files={[]} />);
  };
  const file = () => screen.getByRole("button", { name: /index\.html/ });

  it("open (the default) shows each file's diff", () => {
    show();
    expect(file().getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText(/<h1>Hi<\/h1>/)).toBeTruthy();
  });

  it("open also opens the diff of a file the running job changes later", () => {
    useStore.setState({ conv: null, app: { ...emptyApp(), jobs: { j1: { ...job, status: "running", changes: [] } } } });
    render(<JobCard jobId="j1" approvals={[]} files={[]} />);
    act(() => useStore.setState((s) => ({ app: { ...s.app, jobs: { j1: job } } })));
    expect(screen.getByText(/<h1>Hi<\/h1>/)).toBeTruthy();
  });

  it("an open diff shows its first 14 lines; «Show all» the rest", () => {
    const long = Array.from({ length: 20 }, (_, i) => `+line ${i + 1}`).join("\n");
    useStore.setState({ conv: null, app: { ...emptyApp(), jobs: { j1: { ...job, changes: [{ path: "a.txt", change: "added", diff: long, diff_truncated: false }, { path: "b.bin", change: "modified", diff: null, diff_truncated: false }] } } } });
    render(<JobCard jobId="j1" approvals={[]} files={[]} />);
    expect(screen.getByText(/line 14/)).toBeTruthy();
    expect(screen.queryByText(/line 15/)).toBeNull();
    expect(screen.queryByText("No diff for this file.")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show all (6 more lines)" }));
    expect(screen.getByText(/line 20/)).toBeTruthy();
  });

  it("closed shows the files closed on their names; a click opens the diff", () => {
    setPref("EarendelDiffView", "closed");
    show();
    expect(screen.queryByText(/<h1>Hi<\/h1>/)).toBeNull();
    fireEvent.click(file());
    expect(screen.getByText(/<h1>Hi<\/h1>/)).toBeTruthy();
  });

  it("hidden leaves «Changed 1 file»: its list names the files, with no diff to open", () => {
    setPref("EarendelDiffView", "hidden");
    show();
    expect(screen.queryByRole("button", { name: /index\.html/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Changed 1 file/ }));
    expect((file() as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(file());
    expect(screen.queryByText(/<h1>Hi<\/h1>/)).toBeNull();
  });
});

describe("Message width and Project selector in the composer", () => {
  afterEach(reset);
  const show = () => {
    useStore.setState({ api: {} as ChatApi, settings: settings("technical"), models: { models: [], default: null } as never, conv: null, app: emptyApp() });
    const { container } = render(
      <Tooltip.Provider>
        <Composer conversation={null} />
      </Tooltip.Provider>,
    );
    return container.firstElementChild as HTMLElement;
  };

  it("the composer is as wide as the messages: 58rem by default, 44rem narrow, the whole pane full (narrower only while a column slides)", () => {
    // --column-lock is set only during a slide of the sidebar or a panel (kit useSlideLock); otherwise the width is the setting's.
    expect(show().style.maxWidth).toBe("min(58rem, var(--column-lock, 58rem))");
    act(() => void setPref("EarendelChatWidth", "narrow"));
    expect(show().style.maxWidth).toBe("min(44rem, var(--column-lock, 44rem))");
    cleanup();
    setPref("EarendelChatWidth", "full");
    expect(show().style.maxWidth).toBe("min(100%, var(--column-lock, 100%))");
  });

  it("Below (Claude) puts the project under the box; Above (Codex) in a strip over it, on this Mac", () => {
    const root = show();
    const box = screen.getByRole("textbox", { name: "Message" });
    const project = () => screen.getByRole("button", { name: "Project: Auto" });
    expect(box.compareDocumentPosition(project()) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.queryByText("This Mac")).toBeNull();
    act(() => void setPref("EarendelComposerStyle", "codex"));
    expect(root.getAttribute("data-composer-style")).toBe("codex");
    expect(screen.getByText("This Mac")).toBeTruthy();
    expect(box.compareDocumentPosition(project()) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
  });
});
