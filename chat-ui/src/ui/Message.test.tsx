import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Conversation, Message } from "@/contract";
import type { ChatApi } from "@/api/client";
import { fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { MessageView } from "./Message";

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, model: "qwen3.6:35b-coding", reasoning: "high", current_message_id: "a1", seq: 1 };
const msg = (id: string, role: "user" | "assistant", parent: string | null, extra: Partial<Message> = {}): Message => ({
  id, conversation_id: "c1", parent_id: parent, role, status: "complete", created_at: id === "u1" ? 1 : 2, updated_at: 2,
  parts: [{ type: "text", text: role === "user" ? "Hi" : "Hello there." }], attachments: [], ...extra,
});

function setup(protocol: string, answer: Partial<Message> = {}, more: Message[] = []) {
  const calls = {
    rate: vi.fn((id: string, r: { rating: string | null }) => Promise.resolve({ ...msg(id, "assistant", "u1"), feedback: r.rating ? { rating: r.rating, at: 3 } : null })),
    continueAnswer: vi.fn(() => Promise.resolve({ assistant: msg("a1", "assistant", "u1") })),
    editAnswer: vi.fn(() => Promise.resolve({ assistant: msg("a2", "assistant", "u1") })),
    fork: vi.fn(() => Promise.resolve({ ...conversation, id: "c2" })),
  };
  const messages = [msg("u1", "user", null), msg("a1", "assistant", "u1", answer), ...more];
  useStore.setState({
    api: calls as unknown as ChatApi,
    system: { protocol } as never,
    conv: fromSnapshot({ conversation, messages, jobs: [], approvals: [], seq: 1 }),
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

describe("an answer's actions (1.14.0)", () => {
  beforeEach(() => (location.hash = "#/c/c1"));
  afterEach(cleanup);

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
    expect(screen.getByRole("button", { name: "Thinking" })).toBeTruthy();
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
