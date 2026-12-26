import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Approval, Conversation, Message, Part } from "@/contract";
import type { ChatApi } from "@/api/client";
import { applyEvent, fromSnapshot } from "@/state/conversation";
import { putLocalMessage, useStore } from "@/state/store";
import { MessageView } from "./Message";

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, model: "qwen3.6:35b-coding", reasoning: "high", current_message_id: "a1", seq: 1 };
const msg = (id: string, role: "user" | "assistant", parent: string | null, extra: Partial<Message> = {}): Message => ({
  id, conversation_id: "c1", parent_id: parent, role, status: "complete", created_at: id === "u1" ? 1 : 2, updated_at: 2,
  parts: [{ type: "text", text: role === "user" ? "Hi" : "Hello there." }], attachments: [], ...extra,
});

function setup(protocol: string, answer: Partial<Message> = {}, more: Message[] = [], approvals: Approval[] = []) {
  const calls = {
    contentUrl: (id: string) => `/content/${id}`,
    rate: vi.fn((id: string, r: { rating: string | null }) => Promise.resolve({ ...msg(id, "assistant", "u1"), feedback: r.rating ? { rating: r.rating, at: 3 } : null })),
    continueAnswer: vi.fn(() => Promise.resolve({ assistant: msg("a1", "assistant", "u1") })),
    editAnswer: vi.fn(() => Promise.resolve({ assistant: msg("a2", "assistant", "u1") })),
    fork: vi.fn(() => Promise.resolve({ ...conversation, id: "c2" })),
  };
  const messages = [msg("u1", "user", null), msg("a1", "assistant", "u1", answer), ...more];
  useStore.setState({
    api: calls as unknown as ChatApi,
    system: { protocol } as never,
    conv: fromSnapshot({ conversation, messages, jobs: [], approvals, seq: 1 }),
  });
  render(
    <Tooltip.Provider>
      <MessageView id="a1" />
    </Tooltip.Provider>,
  );
  return calls;
}

const openMore = async () => {
  const trigger = screen.getByRole("button", { name: "More" });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  await screen.findByRole("menu");
};

describe("Arc's project updates", () => {
  afterEach(cleanup);

  it("shows a live reply below its question and spontaneous updates below the card, including after reload", () => {
    const job = { id: "j1", conversation_id: "c1", message_id: "a1", project: "notes", project_dir: "/p/notes", status: "running" as const, started_at: 2, steps: [], changes: [] };
    const answer = msg("a1", "assistant", "u1", { status: "running", parts: [{ type: "job", job_id: "j1" }] });
    const question = msg("u2", "user", "a1", { parts: [{ type: "text", text: "How far along?" }] });
    const first = { at: 3, after_message_id: "a1", text: "I finished the import." };
    const reply = { at: 4, after_message_id: "u2", text: "Testing <img src=bad> **now**" };
    const snapshot = { conversation, messages: [answer, question], jobs: [{ ...job, updates: [first] }], approvals: [], seq: 1 };
    useStore.setState({ conv: fromSnapshot(snapshot) });
    const { container } = render(<Tooltip.Provider><MessageView id="a1" /><MessageView id="u2" /></Tooltip.Provider>);
    expect(screen.getByText(first.text).closest("[data-message-id]")?.getAttribute("data-message-id")).toBe("a1");
    const result = applyEvent(useStore.getState().conv!, {
      seq: 2, type: "job.update", conversation_id: "c1", at: 4, data: { job_id: "j1", update: reply },
    });
    if ("reload" in result) throw new Error(result.reload);
    act(() => useStore.setState({ conv: result.state }));
    const check = () => {
      const text = screen.getByText(reply.text);
      expect(text.closest("[data-message-id]")?.getAttribute("data-message-id")).toBe("u2");
      expect(text.closest('[aria-live="polite"]')?.textContent).toContain("Arc");
      expect(container.querySelector("img")).toBeNull();
      expect(container.textContent).toMatch(/I finished the import\..*How far along\?.*Testing/);
    };
    check();
    act(() => useStore.setState({ conv: fromSnapshot({ ...snapshot, jobs: [{ ...job, status: "stopped", updates: [first, reply] }], seq: 3 }) }));
    check();
    expect(screen.getAllByText("Progress update")).toHaveLength(2);
    act(() => useStore.setState({ conv: fromSnapshot({ ...snapshot, jobs: [{ ...job, status: "delivered", updates: [first, reply] }], seq: 4 }) }));
    check();
    expect(screen.getAllByText("Progress update")).toHaveLength(2);
  });
});

describe("files in a reply in progress", () => {
  afterEach(() => {
    cleanup();
    useStore.setState({ attachments: {} });
  });

  it.each(["complete", "stopped", "failed"] as const)("keeps the download available and removes the notice when %s", (status) => {
    const doc = { name: "notes.docx", media_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document", size: 120 };
    const question = msg("u1", "user", null, { attachments: [{ ...doc, attachment_id: "original" }] });
    const archive = { attachment_id: "zip", name: "files.zip", media_type: "application/zip", size: 200 };
    const answer = msg("a1", "assistant", "u1", {
      status: "running",
      parts: [{ type: "file", attachment_id: "doc" }, { type: "job", job_id: "j1" }, { type: "file", attachment_id: "image" }],
    });
    const output = { sha256: "", created_at: 2, source: "arc", text_status: "none", message_id: "a1" } as const;
    useStore.setState({
      api: { contentUrl: (id: string, download: boolean) => `/content/${id}?download=${download}` } as unknown as ChatApi,
      attachments: {
        doc: { ...output, ...doc, id: "doc" },
        image: { ...output, id: "image", name: "preview.png", media_type: "image/png", size: 300 },
      },
      conv: fromSnapshot({
        conversation, messages: [question, answer], approvals: [], seq: 1,
        jobs: [{ id: "j1", conversation_id: "c1", message_id: "a1", project: "notes", project_dir: "/p/notes", status: "delivered", started_at: 2, steps: [], changes: [],
          delivery: { summary: "Saved the archive.", files: [archive], commands: [], checks: [] } }],
      }),
    });
    render(<Tooltip.Provider><MessageView id="u1" /><MessageView id="a1" /></Tooltip.Provider>);
    const notice = "This file may change until Arc finishes replying.";
    const downloads = screen.getAllByRole("link", { description: notice });
    expect(downloads.map((link) => link.getAttribute("download"))).toEqual(["notes.docx", "files.zip", "preview.png"]);
    expect(downloads[0]!.getAttribute("href")).toBe("/content/doc?download=true");
    expect(screen.getAllByText(notice)).toHaveLength(3);
    act(() => putLocalMessage({ ...answer, status }));
    expect(screen.queryByText(notice)).toBeNull();
    expect(screen.getAllByRole("link", { name: /^Download/ })).toHaveLength(4);
    for (const link of downloads) expect(link.hasAttribute("aria-describedby")).toBe(false);
  });
});

describe("an answer's actions (1.14.0)", () => {
  beforeEach(() => (location.hash = "#/c/c1"));
  afterEach(cleanup);

  it("shows fresh and reused tokens separately and keeps a zero millisecond first token", async () => {
    setup("1.64.0", { usage: { prompt_tokens: 64, cached_tokens: 12250, first_token_ms: 0 } });
    fireEvent.focus(screen.getByRole("button", { name: "Usage" }));
    const tip = await screen.findByRole("tooltip");
    expect(tip.textContent).toContain("64 tokens read");
    expect(tip.textContent).toContain("12250 tokens reused");
    expect(tip.textContent).toContain("First token in 0 ms");
  });

  it("rates an answer, then sends the optional note with the same rating", async () => {
    const api = setup("1.14.0");
    fireEvent.click(screen.getByRole("button", { name: "Bad response" }));
    expect(api.rate).toHaveBeenLastCalledWith("a1", { rating: "bad", note: null });
    const box = await screen.findByLabelText("What went wrong? (optional)");
    fireEvent.change(box, { target: { value: "  It missed the file.  " } });
    fireEvent.click(screen.getByRole("button", { name: "Save the note" }));
    expect(api.rate).toHaveBeenLastCalledWith("a1", { rating: "bad", note: "It missed the file." });
    await waitFor(() => expect(useStore.getState().conv?.messages.a1?.feedback?.rating).toBe("bad"));
  });

  it("pressing the chosen rating again takes it away", async () => {
    const api = setup("1.14.0", { feedback: { rating: "good", at: 2 } });
    const good = screen.getByRole("button", { name: "Good response" });
    expect(good.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(good);
    expect(api.rate).toHaveBeenLastCalledWith("a1", { rating: null, note: null });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("an older host draws the ratings without acting and greys the other actions with the reason", async () => {
    const api = setup("1.13.0");
    fireEvent.click(screen.getByRole("button", { name: "Good response" }));
    expect(api.rate).not.toHaveBeenCalled();
    await openMore();
    expect(screen.getByRole("menuitem", { name: "Fork the chat from here" }).getAttribute("aria-disabled")).toBe("true");
    expect(screen.getByText("The greyed actions need a newer Earendel host.")).toBeTruthy();
  });

  it("continues the last answer of its branch with the chat's model and reasoning", async () => {
    const api = setup("1.14.0");
    await openMore();
    fireEvent.click(screen.getByRole("menuitem", { name: "Continue the answer" }));
    expect(api.continueAnswer).toHaveBeenCalledWith("a1", expect.objectContaining({ model: "qwen3.6:35b-coding", reasoning: "high" }));
  });

  it("offers no Continue on an answer that has replies after it", async () => {
    setup("1.14.0", {}, [msg("u2", "user", "a1", { created_at: 3 })]);
    await openMore();
    expect(screen.queryByRole("menuitem", { name: "Continue the answer" })).toBeNull();
  });

  it("forks the chat from the answer and opens the new chat", async () => {
    const api = setup("1.14.0");
    await openMore();
    fireEvent.click(screen.getByRole("menuitem", { name: "Fork the chat from here" }));
    expect(api.fork).toHaveBeenCalledWith("c1", expect.objectContaining({ message_id: "a1" }));
    await waitFor(() => expect(location.hash).toBe("#/c/c2"));
  });

  it("saves the person's own words for the answer with ⌘Enter, and Esc leaves it as it was", async () => {
    const api = setup("1.14.0");
    await openMore();
    fireEvent.click(screen.getByRole("menuitem", { name: "Edit the answer" }));
    const box = await screen.findByRole("textbox", { name: "Edit the answer" });
    expect((box as HTMLTextAreaElement).value).toBe("Hello there.");
    fireEvent.change(box, { target: { value: "Hello in my words." } });
    await act(async () => void fireEvent.keyDown(box, { key: "Enter", metaKey: true }));
    expect(api.editAnswer).toHaveBeenCalledWith("a1", expect.objectContaining({ text: "Hello in my words." }));
    await waitFor(() => expect(screen.queryByRole("textbox", { name: "Edit the answer" })).toBeNull());
  });
});

describe("editing a question (protocol 1.36.0: an edit replaces the question's references)", () => {
  beforeEach(() => (location.hash = "#/c/c1"));
  afterEach(cleanup);

  it("sends the question's chats and files again, as today's edit keeps the message's files", async () => {
    const edit = vi.fn(() => Promise.resolve({}));
    const refs = [{ conversation_id: "c7" }, { path: "src/app.js" }];
    const question = msg("u1", "user", null, { references: refs } as Partial<Message>);
    useStore.setState({ api: { edit } as unknown as ChatApi, system: { protocol: "1.36.0" } as never, conv: fromSnapshot({ conversation, messages: [question], jobs: [], approvals: [], seq: 1 }) });
    render(
      <Tooltip.Provider>
        <MessageView id="u1" />
      </Tooltip.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(edit).toHaveBeenCalledWith("u1", expect.objectContaining({ references: refs })));
  });

  it("sends the skills the question named with «$» again (1.37.0), and an empty list when it named none (the contract requires the field)", async () => {
    const edit = vi.fn(() => Promise.resolve({}));
    const question = msg("u1", "user", null, { skills: ["code-review"] } as Partial<Message>);
    useStore.setState({ api: { edit } as unknown as ChatApi, system: { protocol: "1.37.0" } as never, conv: fromSnapshot({ conversation, messages: [question], jobs: [], approvals: [], seq: 1 }) });
    render(
      <Tooltip.Provider>
        <MessageView id="u1" />
      </Tooltip.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(edit).toHaveBeenCalledWith("u1", expect.objectContaining({ skills: ["code-review"] })));
    cleanup();
    edit.mockClear();
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [msg("u1", "user", null)], jobs: [], approvals: [], seq: 1 }) });
    render(
      <Tooltip.Provider>
        <MessageView id="u1" />
      </Tooltip.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(edit).toHaveBeenCalled());
    expect((edit.mock.calls[0] as unknown[])[1]).toHaveProperty("skills", []);
  });
});

describe("a project interrupted during an answer", () => {
  afterEach(cleanup);

  const restart = "Earendel restarted while this answer was being written.";
  it.each([restart, "A separate project check failed."])("keeps Retry and shows each reason once when the job reports %s", (error) => {
    setup("1.64.0", { status: "failed", error: restart, parts: [{ type: "job", job_id: "j1" }] });
    act(() => useStore.setState(({ conv }) => ({ conv: { ...conv!, jobs: { j1: {
      id: "j1", conversation_id: "c1", message_id: "a1", project: "Reed", project_dir: "/p/Reed",
      status: "failed", started_at: 1, ended_at: 2, steps: [], changes: [], error,
    } } } })));
    expect(screen.getAllByText(restart)).toHaveLength(1);
    expect(screen.getAllByText(error)).toHaveLength(1);
    expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();
  });
});

describe("a failed answer with the engine unreachable (coordinator 2026-12-04: no raw code in front of the person)", () => {
  afterEach(cleanup);

  it("says the engine isn't running and how it comes back; «ValueError: local_model_failed» only inside a closed Details", () => {
    setup("1.45.0", { status: "failed", error: "ValueError: local_model_failed", parts: [] });
    act(() => useStore.setState({ system: { protocol: "1.45.0", ready: { engine: false }, reasons: ["engine_unreachable"] } as never }));
    expect(screen.getByText(/The model engine isn't running, so Arc couldn't answer/)).toBeTruthy();
    expect(screen.queryByText(/Arc could not answer\./)).toBeNull();
    const code = screen.getByText("ValueError: local_model_failed");
    const details = code.closest("details");
    expect(details).toBeTruthy();
    expect(details!.open).toBe(false);
    expect(details!.querySelector("summary")?.textContent).toBe("Details");
    expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();
  });
});

describe("the line under an answer names its model once (coordinator 2026-12-04: «Arc Light · Arc Light»)", () => {
  afterEach(cleanup);

  it.each([
    ["the engine down: the level's words alone", { id: "qwen3.5:9b", slot: "light", name: "Arc Light", available: false }, "Arc Light"],
    ["the engine up: level and model, as in the composer", { id: "qwen3.5:9b", slot: "light", name: "Gemma 4 E4B", label: "Arc Light", quant: "Q8_0", available: true }, "Arc Light · Gemma 4 E4B Q8"],
  ])("%s", (_, model, shown) => {
    useStore.setState({ models: { models: [{ reasoning: [], vision: false, cloud: false, ...model }], default: "qwen3.5:9b" } as never });
    setup("1.45.0", { model: "qwen3.5:9b" });
    const footer = screen.getByText(shown);
    expect(footer.textContent).toBe(shown);
    expect(document.body.textContent!.split("Arc Light").length - 1).toBe(1);
  });

  // 6c on rc.5: the line read «Arc Heavy · Qwen4 35B-A3B Q8», but its tooltip, which is also its name for
  // VoiceOver, was the caller's id «qwen3.6:35b-coding».
  it("the caller's id is nowhere: not in its text, its tooltip or its accessible name", () => {
    const model = { id: "qwen3.5:9b", slot: "light", name: "Gemma 4 E4B", label: "Arc Light", quant: "Q8_0", available: true };
    useStore.setState({ models: { models: [{ reasoning: [], vision: false, cloud: false, ...model }], default: "qwen3.5:9b" } as never });
    setup("1.52.0", { model: "qwen3.5:9b", reasoning: { chosen: "high", used: "high" } });
    expect(screen.getByText("Arc Light · Gemma 4 E4B Q8")).toBeTruthy();
    expect(document.body.textContent).not.toContain("qwen3.5:9b");
    expect(document.querySelector('[title*="qwen3.5:9b"], [aria-label*="qwen3.5:9b"]')).toBeNull();
  });
});

describe("a sent question shows what it referred to (protocol 1.36.0 references; «#» knowledge 1.40.0)", () => {
  afterEach(cleanup);

  it("each reference is a chip: a knowledge base or file by its name, a chat by its title, a project file by its name", () => {
    const refs = [
      { kind: "collection", id: "kb1", name: "Warehouses" },
      { kind: "file", id: "f1", name: "codes.txt" },
      { conversation_id: "c7" },
      { path: "src/app.js" },
      { kind: "folder", id: "d1", name: "Warehouse notes" },
      { kind: "url", id: "https://example.com/", name: "Example Domain" },
    ];
    useStore.setState({ app: { conversations: { c7: { ...conversation, id: "c7", title: "Say hello" } } } as never });
    useStore.setState({ api: {} as ChatApi, system: { protocol: "1.40.0" } as never, conv: fromSnapshot({ conversation, messages: [msg("u1", "user", null, { references: refs } as Partial<Message>)], jobs: [], approvals: [], seq: 1 }) });
    render(
      <Tooltip.Provider>
        <MessageView id="u1" />
      </Tooltip.Provider>,
    );
    const chips = screen.getAllByTestId("reference").map((c) => [c.textContent, c.getAttribute("title")]);
    expect(chips).toEqual([
      ["Warehouses", "Collection"],
      ["codes.txt", "File"],
      ["Say hello", "Chat"],
      ["app.js", "src/app.js"],
      ["Warehouse notes", "Folder"],
      ["Example Domain", "https://example.com/"],
    ]);
  });
});

describe("the reasoning in the default view (6c, rc.1 3.14, as 0.5)", () => {
  beforeEach(() => {
    location.hash = "#/c/c1";
    localStorage.clear();
  });
  afterEach(cleanup);
  const thought = (ms: number) => ({ parts: [{ type: "thinking", text: "Let me see.", duration_ms: ms }, { type: "text", text: "Done." }] }) as Partial<Message>;

  it("shows the reasoning folded, opening on a click", () => {
    setup("1.14.0", thought(4200));
    const block = screen.getByRole("button", { name: /^Thought for 4/ });
    expect(screen.queryByText("Let me see.")).toBeNull();
    fireEvent.click(block);
    expect(screen.getByText("Let me see.")).toBeTruthy();
  });

  it("says «less than a second» for a short thought, not «0 s»", () => {
    setup("1.14.0", thought(400));
    expect(screen.getByRole("button", { name: "Thought for less than a second" })).toBeTruthy();
  });

  it("shows the reasoning live while the answer runs", () => {
    setup("1.14.0", { status: "running", parts: [{ type: "thinking", text: "Hmm" }] } as Partial<Message>);
    expect(screen.getByRole("button", { name: "Reasoning" })).toBeTruthy();
  });
});

// The coordinator on rc.4 (6c, rc.1 3.16): 0.5 says what Arc did in words, «Searched the web twice», where 0.6 wrote
// «Used 2 tools search_web». The step's line says it in words per kind, in every view; the opened list names the tool as
// it is only in the Technical view.
describe("a round's tool steps in words (6c, rc.1 3.16, as 0.5)", () => {
  beforeEach(() => {
    location.hash = "#/c/c1";
    localStorage.clear();
  });
  afterEach(cleanup);
  const call = (id: string, name: string, status = "ok") => ({ type: "tool_call", call_id: id, name, arguments: { q: id }, status, output: "found", started_at: 1, finished_at: 2 });
  const tools = (...calls: object[]) => ({ parts: [...calls, { type: "text", text: "Done." }] }) as Partial<Message>;
  const say = (lang: "en" | "it", tool_calls = "technical") => useStore.setState({ settings: { language: lang, tool_calls } as never });

  it("says «Searched the web twice», with no tool's name on the line, and lists the steps when opened", () => {
    say("en");
    setup("1.14.0", tools(call("t1", "search_web"), call("t2", "search_web")));
    const line = screen.getByRole("button", { name: "Searched the web twice" });
    expect(line.textContent).not.toContain("search_web");
    fireEvent.click(line);
    expect(screen.getAllByText("search_web")).toHaveLength(2);
  });

  it("names each kind once, in the order Arc used them, and in Italian", () => {
    say("en");
    setup("1.14.0", tools(call("t1", "search_web"), call("t2", "fetch_url"), call("t3", "fetch_url"), call("t4", "fetch_url"), call("t5", "run_command")));
    expect(screen.getByRole("button", { name: "Searched the web · Read 3 web pages · Ran a command" })).toBeTruthy();
    cleanup();
    say("it");
    setup("1.14.0", tools(call("t1", "search_web"), call("t2", "search_web"), call("t3", "run_command"), call("t4", "run_command")));
    expect(screen.getByRole("button", { name: "Ha cercato sul web due volte · Ha eseguito 2 comandi" })).toBeTruthy();
  });

  it("in the Product view the opened list names the steps in words too", () => {
    say("en", "simple");
    setup("1.14.0", tools(call("t1", "search_web")));
    fireEvent.click(screen.getByRole("button", { name: "Searched the web" }));
    expect(screen.queryByText("search_web")).toBeNull();
    expect(screen.getByText("Searching the web")).toBeTruthy();
  });

  it("a thought of one second says «1 second», in Italian «1 secondo»; more, «seconds»", () => {
    const thought = (ms: number) => ({ parts: [{ type: "thinking", text: "Hm.", duration_ms: ms }, { type: "text", text: "Done." }] }) as Partial<Message>;
    say("en");
    setup("1.14.0", thought(1200));
    expect(screen.getByRole("button", { name: "Thought for 1 second" })).toBeTruthy();
    cleanup();
    setup("1.14.0", thought(4200));
    expect(screen.getByRole("button", { name: "Thought for 4 seconds" })).toBeTruthy();
    cleanup();
    say("it");
    setup("1.14.0", thought(1200));
    expect(screen.getByRole("button", { name: "Ha pensato per 1 secondo" })).toBeTruthy();
  });
});

describe("a reply with interleaved steps", () => {
  const thought = (n: number): Part => ({ type: "thinking", text: "Round " + n, duration_ms: n * 1000 });
  const tool = (id: string, name: string, status: "ok" | "running" | "error" = "ok"): Part =>
    ({ type: "tool_call", call_id: id, name, status, arguments: {}, started_at: 1, output: "Result " + id });
  const steps = [thought(1), tool("1", "write_file"), thought(2), tool("2", "search_document"), thought(3)];
  beforeEach(() => {
    localStorage.clear();
    useStore.setState({ settings: { language: "en", tool_calls: "technical" } as never });
  });
  afterEach(() => {
    cleanup();
    useStore.setState({ attachments: {} });
  });

  it("counts actions once, keeps downloads and text visible, and restores each step in place", () => {
    useStore.setState({ attachments: {
      csv: { id: "csv", name: "hours.csv", media_type: "text/csv", size: 132, sha256: "", created_at: 2, source: "arc", text_status: "none", message_id: "a1" },
    } });
    setup("1.67.0", { parts: [
      ...steps.slice(0, 2), { type: "file", attachment_id: "csv" }, ...steps.slice(2), { type: "text", text: "15:05 | 255" },
    ] });
    const history = screen.getByRole("button", { name: "What Arc did · 2 steps", expanded: false });
    expect(screen.queryByRole("button", { name: /Thought for|Wrote a file|Searched the documents/ })).toBeNull();
    const file = screen.getByRole("link", { name: /^Download/ });
    expect(file.getAttribute("download")).toBe("hours.csv");
    const answer = screen.getByText("15:05 | 255");
    fireEvent.click(history);
    expect(history.getAttribute("aria-expanded")).toBe("true");
    const write = screen.getByRole("button", { name: "Wrote a file", expanded: false });
    const search = screen.getByRole("button", { name: "Searched the documents" });
    expect(write.compareDocumentPosition(file) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(file.compareDocumentPosition(search) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(search.compareDocumentPosition(answer) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    fireEvent.click(search);
    fireEvent.click(screen.getByRole("button", { name: "Thought for 3 seconds" }));
    expect(screen.getByText("Result 2")).toBeTruthy();
    expect(screen.getByText("Round 3")).toBeTruthy();
    fireEvent.click(history);
    expect(screen.queryByText("Round 3")).toBeNull();
    expect(screen.getByRole("link", { name: /^Download/ })).toBe(file);
    expect(screen.getByText("15:05 | 255")).toBe(answer);
  });

  it("leaves failures, notices, active tools, live reasoning and pending choices outside the summary", () => {
    setup("1.67.0", { status: "running", parts: [
      ...steps, tool("3", "search_web", "error"), { type: "notice", level: "warning", text: "Offline" },
      { type: "thinking", text: "Now" }, tool("4", "run_command", "running"), { type: "approval", approval_id: "ask" },
    ] }, [], [{ id: "ask", kind: "command", status: "pending", command: "pwd", created_at: 3, expires_at: Date.now() + 60_000, message_id: "a1", conversation_id: "c1" }]);
    expect(screen.getByRole("button", { name: "What Arc did · 2 steps", expanded: false })).toBeTruthy();
    expect(screen.getByRole("button", { name: /Error.*Searching the web/ })).toBeTruthy();
    expect(screen.getByText("Offline")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Reasoning" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Running a command" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Allow" })).toBeTruthy();
  });

  it("localizes the count and respects the explicit tool transcript", () => {
    useStore.setState({ settings: { language: "it", tool_calls: "simple" } as never });
    setup("1.67.0", { parts: [...steps.slice(0, 3), { type: "text", text: "Fatto." }] });
    expect(screen.getByRole("button", { name: "Cosa ha fatto Arc · 1 passo" })).toBeTruthy();
    act(() => useStore.setState({ settings: { language: "it", tool_calls: "transcript" } as never }));
    expect(screen.queryByRole("button", { name: /Cosa ha fatto Arc/ })).toBeNull();
    expect(screen.getByText("Result 1")).toBeTruthy();
  });
});

describe("the reasoning an answer ran with, beside its model (1.52.0)", () => {
  afterEach(cleanup);
  beforeEach(() => useStore.setState({ settings: { language: "en" } as never }));
  it("a chosen level by its name; Automatic says it chose; an older answer says nothing", () => {
    setup("1.52.0", { model: "qwen3.6:35b-coding", reasoning: { chosen: "high", used: "high" } });
    expect(screen.getByTitle("Reasoning").textContent).toBe(" · High");
    cleanup();
    setup("1.52.0", { model: "qwen3.6:35b-coding", reasoning: { chosen: null, used: "spento" } });
    expect(screen.getByTitle("Reasoning").textContent).toBe(" · Auto · Off");
    cleanup();
    useStore.setState({ settings: { language: "it" } as never });
    setup("1.52.0", { model: "qwen3.6:35b-coding", reasoning: { chosen: "auto", used: "acceso" } });
    expect(screen.getByTitle("Ragionamento").textContent).toBe(" · Acceso");
    cleanup();
    setup("1.52.0", { model: "qwen3.6:35b-coding" });
    expect(screen.queryByTitle("Reasoning")).toBeNull();
  });
});

describe("a question's «$» skills (B11)", () => {
  afterEach(cleanup);
  const show = (request: ReturnType<typeof vi.fn>) => {
    const question = msg("u1", "user", null, { skills: ["walk-pirate", "gone-skill"] } as Partial<Message>);
    useStore.setState({ api: { request } as unknown as ChatApi, system: { protocol: "1.37.0" } as never, conv: fromSnapshot({ conversation, messages: [question], jobs: [], approvals: [], seq: 1 }) });
    render(
      <Tooltip.Provider>
        <MessageView id="u1" />
      </Tooltip.Provider>,
    );
  };

  it("stay on the sent question as «$name» labels, as 0.5's chat showed its <$id|name> mentions", async () => {
    // 0.5: Open WebUI kept the skill in the text as <$id|label> and drew it as «$label» (mention-extension.ts).
    const request = vi.fn(() => Promise.resolve({ skills: [{ id: "walk-pirate", name: "Pirate talk", active: true }] }));
    show(request);
    await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/skills?q="));
    const labels = await screen.findAllByTestId("skill");
    await waitFor(() => expect(labels.map((l) => l.textContent)).toEqual(["$Pirate talk", "$gone-skill"]));
    expect(labels[0]!.getAttribute("title")).toBe("walk-pirate");
  });
});

describe("native command replies", () => {
  const command = "printf '%s' green";
  const detail = "`" + command + "` in the chat's folder (exit 0, 0.1 s). It created no files.";
  const receipt = (body: string, facts = detail, title = "Command run") =>
    body + "\n\n<details>\n<summary>" + title + "</summary>\n\n" + facts + "\n</details>";
  const tool = (output: string) => ({
    type: "tool_call", call_id: "one", name: "run_command", arguments: { command }, status: "ok", output, started_at: 20, finished_at: 120,
  } as const);
  const text = (value: string) => ({ type: "text" as const, text: value });
  const reply = () => document.querySelector(".prose-arc")!.textContent;
  const writeText = vi.fn<(text: string) => Promise<void>>().mockResolvedValue(undefined);
  beforeEach(() => {
    localStorage.clear();
    useStore.setState({ settings: { language: "en", tool_calls: "technical" } as never });
    vi.stubGlobal("navigator", Object.assign(Object.create(navigator), { clipboard: { writeText } }));
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    useStore.setState({ attachments: {} });
    writeText.mockClear();
  });

  it.each([
    ["Command run", detail],
    ["Comando eseguito", "`" + command + "` nella cartella della chat (uscita 0, 0.2 s). Non ha creato file."],
  ])("moves only a matching %s receipt to the real step and copies the result", async (title, facts) => {
    const answer = receipt("green", facts, title);
    setup("1.52.0", { parts: [tool(answer), { type: "notice", level: "warning", text: "Check input" }, text(answer)] });
    expect(reply()).toBe("green");
    expect(screen.getByText("Check input")).toBeTruthy();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Copy" })));
    expect(writeText).toHaveBeenCalledWith("green");
    fireEvent.click(screen.getByRole("button", { name: "Ran a command" }));
    expect(document.querySelector("li")!.textContent).toContain(facts);
    expect(document.body.textContent).not.toContain("<details>");
    expect(document.body.textContent).not.toContain("<summary>");
    expect(useStore.getState().conv?.messages.a1?.parts.at(-1)).toEqual(text(answer));
  });

  it.each(["Command exited with code 0. Attachments are disabled.", "Comando terminato con uscita 0. Allegati disattivati."])(
    "keeps fenced output inert, including inner backticks, and preserves %s in the step", async (note) => {
      const printed = "  <strong>green</strong>\n```\n**literal**";
      const answer = "````\n" + printed + "\n````\n\n" + note;
      setup("1.52.0", { parts: [tool(answer), text(answer)] });
      expect(reply()).toBe(printed);
      expect(document.querySelector(".prose-arc strong")).toBeNull();
      await act(async () => fireEvent.click(screen.getByRole("button", { name: "Copy" })));
      expect(writeText).toHaveBeenCalledWith(printed);
      fireEvent.click(screen.getByRole("button", { name: "Ran a command" }));
      expect(document.querySelector("li")!.textContent).toContain(note);
    },
  );

  it("preserves file delivery and the command's own text, including a literal tag", () => {
    useStore.setState({ attachments: { doc: { id: "doc", message_id: "a1", name: "result.csv", media_type: "text/csv", size: 12, sha256: "", created_at: 2, source: "arc", text_status: "none" } } });
    const files = "Files created: result.csv (12 B). Use Download to save them on the Mac.";
    const output = receipt(files + "\n\n\\<summary\\>green\\</summary\\>", detail.replace(" It created no files.", ""));
    setup("1.52.0", { parts: [tool(output), { type: "file", attachment_id: "doc" }, text(output)] });
    expect(screen.getByRole("link", { name: "Download" }).getAttribute("download")).toBe("result.csv");
    expect(reply()).toContain(files);
    expect(reply()).toContain("<summary>green</summary>");
    expect(reply()).not.toContain("Command run");
    expect(document.querySelector(".prose-arc summary")).toBeNull();
  });

  it("keeps the original copy for mismatched, edited, ambiguous and unsuccessful replies", async () => {
    const output = receipt("green");
    const note = "Command exited with code 0. Attachments are disabled.";
    const unrecognized = [
      receipt("green", detail.replace(command, "date")), receipt("green", detail + " Check the warning!"),
      receipt("green", detail, "A different summary"), output + "\nWarning: partial data.",
      "green\n\n" + note, "```\ngreen\n```\n\nWarning\n```\n\n" + note, note,
    ];
    const cases: Partial<Message>[] = [
      { parts: [text(output)] },
      { parts: [tool("other"), text(output)] },
      { parts: [{ ...tool(output), status: "error" }, text(output)] },
      { parts: [{ ...tool(output), name: "read_file" }, text(output)] },
      { parts: [tool(output), { ...tool(output), call_id: "two" }, text(output)] },
      { status: "stopped", parts: [tool(output), text(output)] },
      ...unrecognized.map((body) => ({ parts: [tool(body), text(body)] })),
    ];
    for (const message of cases) {
      setup("1.52.0", message);
      const buttons = screen.getAllByRole("button", { name: "Copy" });
      await act(async () => fireEvent.click(buttons.at(-1)!));
      expect(writeText).toHaveBeenLastCalledWith((message.parts!.at(-1) as { text: string }).text);
      cleanup();
    }
  });
});
