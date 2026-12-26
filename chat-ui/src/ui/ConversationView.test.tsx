import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation } from "@/contract";
import { emptyApp } from "@/state/app";
import { fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { useHostProjects } from "@/state/projects";
import { FILES_EVENT } from "./Composer";
import { ConversationView } from "./ConversationView";

const trip: Conversation = { id: "c2", title: "Trip to Lisbon", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1, model: "light" };

it("returns from the composer to the pending delegation, focusing the group without answering it", async () => {
  const consent = vi.fn();
  const scroll = vi.fn();
  const original = Element.prototype.scrollIntoView;
  Element.prototype.scrollIntoView = scroll;
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(400);
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(600);
  vi.stubGlobal("IntersectionObserver", class {
    observe() {}
    disconnect() {}
  });
  const chat = { ...trip, current_message_id: "a" };
  useStore.setState({
    api: { answer: consent, patchConversation: vi.fn(() => Promise.resolve(chat)) } as unknown as ChatApi,
    models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
    app: { ...emptyApp(), conversations: { c2: chat } }, activeId: "c2", convError: undefined,
    conv: fromSnapshot({
      conversation: chat, seq: 1, jobs: [],
      messages: [{ id: "a", conversation_id: "c2", role: "assistant", status: "running",
        created_at: 100, updated_at: 300, attachments: [], parts: [
          { type: "text", text: "Long preamble ".repeat(120) },
          { type: "approval", approval_id: "ask" },
        ] }],
      approvals: [{ id: "ask", kind: "cloud_consent", reason: "delegate_edit", status: "pending",
        created_at: 200, expires_at: Date.now() + 90_000, message_id: "a", conversation_id: "c2", text: "Permission" }],
    }),
  });
  try {
    render(<ConversationView id="c2" />, { wrapper: Tooltip.Provider });
    const request = await screen.findByRole("group", { name: /Codex/ });
    const reveal = screen.getByRole("button", { name: "Show request" });
    reveal.focus();
    fireEvent.click(reveal);
    await waitFor(() => expect(document.activeElement).toBe(request));
    expect(scroll.mock.instances).toContain(request.querySelector("[data-delegation-actions]"));
    expect(consent).not.toHaveBeenCalled();
  } finally {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    Element.prototype.scrollIntoView = original;
  }
});

describe("switching chats never blinks the window's frame", () => {
  afterEach(cleanup);

  it("while a chat's history loads, its title and its composer are there at once; the spinner waits to show", () => {
    useStore.setState({
      api: { patchConversation: vi.fn(() => Promise.resolve(trip)) } as unknown as ChatApi,
      models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
      app: { ...emptyApp(), conversations: { c2: trip } },
      activeId: "c2",
      conv: null,
      convError: undefined,
    });
    render(
      <Tooltip.Provider>
        <ConversationView id="c2" />
      </Tooltip.Provider>,
    );
    expect(screen.getByRole("heading", { name: "Trip to Lisbon" })).toBeTruthy();
    expect(screen.getByPlaceholderText("Reply to Arc")).toBeTruthy();
    expect(document.querySelector(".arc-spin")?.parentElement?.className).toBe("appear-late");
  });

  it("a message typed and sent before the history comes goes to that chat (the host places it; nothing is read from the history)", async () => {
    const send = vi.fn(() => Promise.resolve({}));
    useStore.setState({
      api: { send, activity: () => Promise.resolve({}), host: () => ({ request: () => Promise.resolve({}) }) } as unknown as ChatApi,
      models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
      app: { ...emptyApp(), conversations: { c2: trip } },
      activeId: "c2",
      conv: null,
      convError: undefined,
    });
    render(
      <Tooltip.Provider>
        <ConversationView id="c2" />
      </Tooltip.Provider>,
    );
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Still there?" } });
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    await waitFor(() => expect(send).toHaveBeenCalled());
    expect((send.mock.calls[0] as unknown as [string, { text: string }])).toMatchObject(["c2", { text: "Still there?" }]);
  });
});

describe("a chat in the project its job made", () => {
  afterEach(cleanup);

  it("keeps a long chat title and the project badge on one line with both full names on hover", () => {
    const title = "A long chat title that leaves the project only part of the window";
    const name = "Test a New project with a long name that needs an ellipsis";
    const made = { ...trip, title, project: "chat/sample-123abc" };
    useHostProjects.setState({ names: { [made.project]: name } });
    useStore.setState({
      api: { patchConversation: vi.fn(() => Promise.resolve(made)) } as unknown as ChatApi,
      models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
      app: { ...emptyApp(), conversations: { c2: made } },
      activeId: "c2", conv: null, convError: undefined,
    });
    render(<ConversationView id="c2" />, { wrapper: Tooltip.Provider });
    const heading = screen.getByRole("heading", { name: title });
    const header = within(heading.closest("header")!);
    const badge = header.getByTitle(name);
    expect(heading.title).toBe(title);
    expect(heading.classList.contains("truncate")).toBe(true);
    expect(within(badge).getByText(name).classList.contains("truncate")).toBe(true);
    expect(badge.querySelector("svg")?.classList.contains("shrink-0")).toBe(true);
    useHostProjects.setState({ names: {} });
  });

  it("names that project in the header and in the composer's chip, as the sidebar files it", () => {
    // The host stores the project the job made on the chat (option A, 2026-12-10).
    const made = { ...trip, project: "chat/trip-ab12cd" };
    useHostProjects.setState({ jobs: { c2: { id: "chat/trip-ab12cd" } }, names: { "chat/trip-ab12cd": "Trip planner" } } as never);
    useStore.setState({
      api: { patchConversation: vi.fn(() => Promise.resolve(made)) } as unknown as ChatApi,
      models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
      app: { ...emptyApp(), conversations: { c2: made } },
      activeId: "c2",
      conv: null,
      convError: undefined,
    });
    render(
      <Tooltip.Provider>
        <ConversationView id="c2" />
      </Tooltip.Provider>,
    );
    expect(screen.getAllByText("Trip planner").length).toBe(2);
    useHostProjects.setState({ jobs: {}, names: {} } as never);
  });
});

// Giuseppe on 0.6.0-rc.1 (via 6c): «Drop files to attach them» stayed on after a drag that did not drop on the
// chat. dragleave comes from the element left (a child), and WebKit gives it no relatedTarget; the next child's
// dragenter comes before the previous one's dragleave.
describe("the drop overlay goes with the drag", () => {
  afterEach(cleanup);
  const files = { dataTransfer: { types: ["Files"], files: [] } };
  const show = (api = {}) => {
    useStore.setState({
      api: { patchConversation: vi.fn(() => Promise.resolve(trip)), ...api } as unknown as ChatApi,
      models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
      app: { ...emptyApp(), conversations: { c2: trip } },
      activeId: "c2",
      conv: null,
      convError: undefined,
    });
    render(
      <Tooltip.Provider>
        <ConversationView id="c2" />
      </Tooltip.Provider>,
    );
    return { title: screen.getByRole("heading", { name: "Trip to Lisbon" }), box: screen.getByPlaceholderText("Reply to Arc") };
  };
  const overlay = () => screen.queryByText("Drop files to attach them");

  it("sends a native menu selection and a drop together, with each upload ID exactly once", async () => {
    const upload = vi.fn((f: File) => Promise.resolve({ id: "id-" + f.name, name: f.name, size: f.size }));
    const send = vi.fn(() => Promise.resolve({}));
    const { box } = show({ upload, send, activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }) });
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    const picked = new File(["picked"], "a.txt");
    const dropped = new File(["dropped"], "b.txt");
    vi.spyOn(input, "click").mockImplementation(() => { fireEvent.change(input, { target: { files: [picked] } }); });
    act(() => void window.dispatchEvent(new CustomEvent("earendel:pick-files")));
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.drop(box, { dataTransfer: { types: ["Files"], files: [dropped] } });
    fireEvent.change(box, { target: { value: "Compare" } });
    const submit = screen.getByRole("button", { name: "Send" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    expect(upload.mock.calls).toEqual([[picked, "a.txt", "c2"], [dropped, "b.txt", "c2"]]);
    fireEvent.click(submit);
    await waitFor(() => expect(send).toHaveBeenCalledWith("c2", expect.objectContaining({ text: "Compare", attachments: ["id-a.txt", "id-b.txt"] })));
  });

  it("stays while the drag moves from child to child, goes when it leaves the chat from a child", () => {
    const { title, box } = show();
    fireEvent.dragEnter(title, files);
    expect(overlay()).toBeTruthy();
    // To the composer: its enter first, then the title's leave.
    fireEvent.dragEnter(box, files);
    fireEvent.dragLeave(title, files);
    expect(overlay()).toBeTruthy();
    // Out of the window (or Esc) over the composer: only the composer's leave.
    fireEvent.dragLeave(box, files);
    expect(overlay()).toBeNull();
  });

  it("goes when the window loses the drag (dropped in another app or panel)", () => {
    const { title } = show();
    fireEvent.dragEnter(title, files);
    expect(overlay()).toBeTruthy();
    fireEvent.blur(window);
    expect(overlay()).toBeNull();
    fireEvent.dragEnter(title, files);
    fireEvent.drop(window, files);
    expect(overlay()).toBeNull();
  });

  // The coordinator on rc.1's stuck overlay: the shell's WebKit may send no leave, drop or dragend at all (a drag
  // cancelled with Esc, released outside the window), so the overlay also goes once no drag event came for 1 s.
  it("goes 1 s after the last drag event (a drag cancelled or released outside with no event), stays while they come", () => {
    vi.useFakeTimers();
    try {
      const { title, box } = show();
      fireEvent.dragEnter(title, files);
      // A drag held still over the chat: the browser repeats dragover every 350 ms or so.
      for (let i = 0; i < 8; i++) {
        act(() => void vi.advanceTimersByTime(350));
        fireEvent.dragOver(box, files);
      }
      expect(overlay()).toBeTruthy();
      // Esc, or a release outside the window, with no event after it.
      act(() => void vi.advanceTimersByTime(999));
      expect(overlay()).toBeTruthy();
      act(() => void vi.advanceTimersByTime(2));
      expect(overlay()).toBeNull();
      // The next drag counts from zero: one leave takes it away.
      fireEvent.dragEnter(box, files);
      expect(overlay()).toBeTruthy();
      fireEvent.dragLeave(box, files);
      expect(overlay()).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("goes when a drag that started in the window ends outside it (dragend)", () => {
    const { title } = show();
    fireEvent.dragEnter(title, files);
    expect(overlay()).toBeTruthy();
    fireEvent.dragEnd(window, files);
    expect(overlay()).toBeNull();
  });

  it("never shows for a drag of text or a link, and a link's drop attaches nothing", () => {
    const { title, box } = show();
    const attached = vi.fn();
    window.addEventListener(FILES_EVENT, attached);
    try {
      for (const types of [["text/plain"], ["text/uri-list", "text/plain"], ["text/html", "text/plain"]]) {
        const data = { dataTransfer: { types, files: [] } };
        fireEvent.dragEnter(title, data);
        fireEvent.dragOver(box, data);
        expect(overlay()).toBeNull();
        fireEvent.drop(box, data);
        expect(overlay()).toBeNull();
      }
      expect(attached).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener(FILES_EVENT, attached);
    }
  });
});

describe("a new chat's «Suggested» (6c, rc.1 1.1, as 0.5)", () => {
  afterEach(cleanup);

  it("offers 0.5's three prompts; a click puts one in the composer, ready to edit or send", () => {
    useStore.setState({
      api: { activity: () => Promise.resolve({}), host: () => ({ request: () => Promise.resolve({}) }) } as unknown as ChatApi,
      models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
      app: emptyApp(),
      activeId: null,
      conv: null,
      convError: undefined,
    });
    render(
      <Tooltip.Provider>
        <ConversationView id={null} />
      </Tooltip.Provider>,
    );
    const suggested = screen.getByRole("region", { name: "Suggested" });
    expect([...suggested.querySelectorAll("button")].map((b) => b.textContent)).toEqual([
      "Summarize a textin a few sentences",
      "Search the weband give me the point",
      "Make a noteI can download",
    ]);
    fireEvent.click(screen.getByRole("button", { name: /^Make a note/ }));
    const box = screen.getByRole("textbox") as HTMLTextAreaElement;
    expect(box.value).toBe("Create a short note, with a title and three lines.");
    expect(document.activeElement).toBe(box);
  });
});
