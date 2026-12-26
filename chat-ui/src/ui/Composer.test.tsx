import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, ModelChoice, ModelDefaults, SystemInfo } from "@/contract";
import { newChatIn } from "@/state/projects";
import { useTools } from "@/state/tools";
import { useDraftMemory } from "@/state/personalMemory";
import { emptyApp } from "@/state/app";
import { chipsOf, draftKey, draftOf, saveChips, saveDraft } from "@/state/drafts";
import { useStore } from "@/state/store";
import { onCommand } from "@/frame/shell";
import { usePrompts } from "@/state/prompts";
import { useSkills } from "@/state/skills";
import { useKnowledge } from "@/state/knowledge";
import { FLUSH_DRAFT_EVENT as FLUSH_DRAFT_EVENT_NAME, setTemporary, useTemporary } from "@/state/temporary";
import { useDraftChoice } from "@/state/choice";
import { CheckDraft } from "@/state/checkDraft";
import { COMPOSE_EVENT, Composer, FILES_EVENT } from "./Composer";

const model = (id: string, available: boolean): ModelChoice => ({ id, name: id, available, reasoning: [], vision: false, cloud: false });
const chat: Conversation = { id: "c1", title: "Greeter", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1, model: "light" };

function Shown() {
  return <Composer conversation={useStore((s) => s.app.conversations.c1 ?? null)} />;
}

function setup(api: Partial<ChatApi>) {
  useStore.setState({
    api: api as ChatApi,
    toast: undefined,
    models: { models: [model("light", true), model("medium", true), model("heavy", false)], default: "light" },
    app: { ...emptyApp(), conversations: { c1: chat } },
  });
  render(
    <Tooltip.Provider>
      <Shown />
    </Tooltip.Provider>,
  );
}

const pick = async (from: string, name: string) => {
  const trigger = screen.getByRole("button", { name: `Model: ${from}` });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: new RegExp(`^${name}`) }));
};

describe("the composer's model choice", () => {
  afterEach(cleanup);

  it("puts the chat's model back when the host does not save the choice, and says so (N7.4)", async () => {
    const patchConversation = vi.fn(() => Promise.reject(new Error("the engine refused")));
    setup({ patchConversation } as Partial<ChatApi>);
    await pick("light", "medium");
    expect(patchConversation).toHaveBeenCalledWith("c1", { model: "medium", reasoning: null });
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("The model choice was not saved: the engine refused"));
    expect(useStore.getState().app.conversations.c1?.model).toBe("light");
    expect(screen.getByRole("button", { name: "Model: light" })).toBeTruthy();
  });

  it("reads the levels again on each opening, so «in memory» names the model the engine holds now", async () => {
    const swapped = { models: [{ ...model("light", true), state: "loaded" }, { ...model("heavy", true), state: "downloaded" }], default: "light" };
    const models = vi.fn(() => Promise.resolve(swapped));
    setup({ models } as unknown as Partial<ChatApi>);
    const trigger = screen.getByRole("button", { name: "Model: light" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    await waitFor(() => expect(models).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(useStore.getState().models).toEqual(swapped));
  });

  it("shows no «in memory» from the list read before the opening until the fresh one arrives (rc.20, 2026-12-11)", async () => {
    // Live: «Qwen4 35B-A3B · in memory» after Qwen4 had left; the host's list takes up to 3 s (the reasoning table).
    let answer: (list: unknown) => void = () => {};
    const models = vi.fn(() => new Promise((resolve) => (answer = resolve)));
    setup({ models } as unknown as Partial<ChatApi>);
    act(() => useStore.setState({ models: { models: [{ ...model("light", true), state: "downloaded" }, { ...model("medium", true), state: "loaded" }], default: "light" } }));
    const trigger = screen.getByRole("button", { name: "Model: light" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    const medium = await screen.findByRole("menuitem", { name: /^medium/ });
    await waitFor(() => expect(models).toHaveBeenCalledTimes(1));
    expect(medium.textContent).not.toContain("in memory");
    expect(screen.getByRole("menu").textContent).not.toContain("ready, loads when used");
    // The fresh list: Medium left, Light holds the memory.
    await act(async () => answer({ models: [{ ...model("light", true), state: "loaded" }, { ...model("medium", true), state: "downloaded" }], default: "light" }));
    await waitFor(() => expect(screen.getByRole("menuitem", { name: /^light/ }).textContent).toContain("in memory"));
    expect(screen.getByRole("menuitem", { name: /^medium/ }).textContent).toContain("ready, loads when used");
  });

  it("never selects a model that is not installed: it asks to download it instead (N7.10)", async () => {
    const patchConversation = vi.fn(() => Promise.resolve(chat));
    const downloadModel = vi.fn(() => Promise.resolve({}));
    setup({ patchConversation, downloadModel, models: () => Promise.resolve(useStore.getState().models) } as unknown as Partial<ChatApi>);
    await pick("light", "heavy");
    await waitFor(() => expect(downloadModel).toHaveBeenCalledWith("heavy"));
    expect(patchConversation).not.toHaveBeenCalled();
    expect(useStore.getState().app.conversations.c1?.model).toBe("light");
  });

  it("the click that opens the menu never picks a model, even when its release lands on an item (Giuseppe, 2026-12-04)", async () => {
    // At 110% on a short window the menu opened over its button and the release of the opening click picked «Arc Heavy».
    const patchConversation = vi.fn(() => Promise.resolve(chat));
    setup({ patchConversation } as Partial<ChatApi>);
    fireEvent.pointerDown(screen.getByRole("button", { name: "Model: light" }), { button: 0, ctrlKey: false, pointerType: "mouse" });
    const item = await screen.findByRole("menuitem", { name: /^medium/ });
    fireEvent.pointerUp(item, { button: 0, pointerType: "mouse" });
    expect(patchConversation).not.toHaveBeenCalled();
    expect(screen.getByRole("menu")).toBeTruthy();
    // A click that starts on the item still picks it.
    fireEvent.pointerDown(item, { button: 0, pointerType: "mouse" });
    fireEvent.pointerUp(item, { button: 0, pointerType: "mouse" });
    fireEvent.click(item);
    expect(patchConversation).toHaveBeenCalledWith("c1", { model: "medium", reasoning: null });
  });

  it("a chat saved with a model the Mac does not have shows the default that will answer (N7.10)", async () => {
    setup({});
    act(() => useStore.setState({ app: { ...emptyApp(), conversations: { c1: { ...chat, model: "heavy" } } } }));
    expect(await screen.findByRole("button", { name: "Model: Auto · light" })).toBeTruthy();
  });

  const sendIn = async (saved: string) => {
    const send = vi.fn(() => Promise.resolve({}));
    const host = () => ({ request: () => Promise.resolve({}) });
    setup({ send, activity: () => Promise.resolve({}), host } as unknown as Partial<ChatApi>);
    act(() => useStore.setState({ app: { ...emptyApp(), conversations: { c1: { ...chat, model: saved } } } }));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Hello" } });
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    await waitFor(() => expect(send).toHaveBeenCalled());
    return (send.mock.calls[0] as unknown as [string, { model: string | null }])[1].model;
  };

  it("sends the default it shows, by name, for a model the Mac does not have (contract 1.15.4)", async () => {
    expect(await sendIn("heavy")).toBe("light");
  });

  it("names a cloud choice the list does not carry, and says it cannot answer instead of sending (1.15.5)", async () => {
    const send = vi.fn(() => Promise.resolve({}));
    setup({ send } as unknown as Partial<ChatApi>);
    act(() => useStore.setState({ app: { ...emptyApp(), conversations: { c1: { ...chat, model: "cloud/anthropic/x" } } } }));
    expect(screen.getByRole("button", { name: "Model: cloud/anthropic/x" })).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Hello" } });
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("cloud/anthropic/x is not available in this chat. Choose another model."));
    expect(send).not.toHaveBeenCalled();
    expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("Hello");
  });
});

describe("the chat's project (today's «Auto · Project» menu)", () => {
  afterEach(cleanup);
  const open = async (name: string) => {
    const trigger = screen.getByRole("button", { name });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    return screen.findByRole("menu");
  };

  // A new chat (no conversation yet): the chip chooses where it starts.
  const newChat = () => act(() => useStore.setState({ app: emptyApp() }));
  afterEach(() => useDraftChoice.setState({ project: null }));

  it("keeps a separate unsent draft for each project and the unassigned chat", async () => {
    localStorage.clear();
    const host = () => ({ request: () => Promise.resolve({ projects: [] }) });
    const upload = vi.fn(() => Promise.resolve({ id: "file-a", name: "only-a.txt", size: 1 }));
    useStore.setState({
      api: { host, upload, activity: () => Promise.resolve() } as unknown as ChatApi,
      settings: { web_search_default: true } as never,
      models: { models: [model("light", true)], default: "light" }, app: emptyApp(),
    });
    saveChips(draftKey(null, "project-a"), {
      files: [], refs: [{ conversation_id: "c2", title: "Reference A" }],
      skills: [{ id: "skill-a", name: "Skill A" }],
    });
    newChatIn("project-a");
    render(<Composer conversation={null} />, { wrapper: Tooltip.Provider });
    const box = () => screen.getByRole("textbox") as HTMLTextAreaElement;
    const web = () => screen.getByRole("button", { name: "Web search" });
    fireEvent.change(box(), { target: { value: "Only A" } });
    fireEvent.click(web());
    act(() => window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: [new File(["A"], "only-a.txt")] })));
    await waitFor(() => expect(upload).toHaveBeenCalledOnce());
    await waitFor(() => expect((screen.getByRole("button", { name: "Send" }) as HTMLButtonElement).disabled).toBe(false));
    act(() => newChatIn("project-b"));
    expect(box().value).toBe("");
    expect(screen.queryByText("only-a.txt")).toBeNull();
    expect(screen.queryByText("Reference A")).toBeNull();
    expect(screen.queryByText("Skill A")).toBeNull();
    expect(web().getAttribute("aria-pressed")).toBe("true");
    fireEvent.change(box(), { target: { value: "Only B" } });
    act(() => newChatIn(null));
    expect(box().value).toBe("");
    act(() => newChatIn("project-a"));
    expect(box().value).toBe("Only A");
    expect(screen.queryByText("only-a.txt")).toBeTruthy();
    expect(screen.queryByText("Reference A")).toBeTruthy();
    expect(screen.queryByText("Skill A")).toBeTruthy();
    expect(web().getAttribute("aria-pressed")).toBe("false");
    act(() => newChatIn("project-b"));
    expect(box().value).toBe("Only B");
    expect(web().getAttribute("aria-pressed")).toBe("true");
    cleanup();
    localStorage.clear();
  });

  it.each([false, true])("returns a delayed upload only to its own draft (back before completion: %s)", async (early) => {
    localStorage.clear();
    let finish!: () => void;
    const upload = vi.fn(() => new Promise((resolve) => {
      finish = () => resolve({ id: "late-a", name: "delayed-a.txt", size: 1 });
    }));
    useStore.setState({
      api: { host: () => ({ request: () => Promise.resolve({}) }), upload } as unknown as ChatApi,
      models: { models: [model("light", true)], default: "light" }, app: emptyApp(),
    });
    newChatIn("project-a");
    render(<Composer conversation={null} />, { wrapper: Tooltip.Provider });
    act(() => window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: [new File(["A"], "delayed-a.txt")] })));
    await waitFor(() => expect(upload).toHaveBeenCalledOnce());
    act(() => newChatIn("project-b"));
    expect(screen.queryByText("delayed-a.txt")).toBeNull();
    if (early) act(() => newChatIn("project-a"));
    await act(async () => finish());
    if (!early) {
      expect(screen.queryByText("delayed-a.txt")).toBeNull();
      act(() => newChatIn("project-a"));
    }
    expect(screen.queryByText("delayed-a.txt")).toBeTruthy();
    cleanup();
    expect(chipsOf(draftKey(null, "project-a")).files.map((f) => f.id)).toEqual(["late-a"]);
    expect(chipsOf(draftKey(null, "project-b")).files).toEqual([]);
    localStorage.clear();
  });

  it("retargets an unsent message from the picker without overwriting an occupied destination", async () => {
    localStorage.clear();
    const projects = [{ project_id: "a", name: "Alpha" }, { project_id: "b", name: "Beta" }];
    const host = () => ({ request: () => Promise.resolve({ projects }) });
    useStore.setState({
      api: { host, activity: () => Promise.resolve() } as unknown as ChatApi,
      settings: { web_search_default: true } as never,
      models: { models: [model("light", true)], default: "light" }, app: emptyApp(),
    });
    saveDraft(draftKey(null, "b"), "Existing B");
    newChatIn(null);
    render(<Composer conversation={null} />, { wrapper: Tooltip.Provider });
    const box = () => screen.getByRole("textbox") as HTMLTextAreaElement;
    fireEvent.change(box(), { target: { value: "Choose my project" } });
    await open("Project: Auto");
    fireEvent.click(await screen.findByRole("menuitem", { name: "Alpha" }));
    expect(box().value).toBe("Choose my project");
    expect(draftOf(null)).toBe("");
    await screen.findByRole("button", { name: "Project: Alpha" });
    await open("Project: Alpha");
    fireEvent.click(await screen.findByRole("menuitem", { name: "Beta" }));
    expect(box().value).toBe("Existing B");
    act(() => newChatIn("a"));
    expect(box().value).toBe("Choose my project");
    cleanup();
    localStorage.clear();
  });

  it("on a new chat, lists the Mac's projects from the host and keeps the one chosen for it, by its folder", async () => {
    const request = vi.fn(() => Promise.resolve({ projects: [{ project_id: "chat/site-1a2b3c", name: "site-1a2b3c" }, { project_id: "progetto-0123456789ab", name: "games" }] }));
    setup({ host: () => ({ request }) } as unknown as Partial<ChatApi>);
    newChat();
    await open("Project: Auto");
    expect(request).toHaveBeenCalledWith("GET", "/projects/choices", undefined, expect.objectContaining({ "X-Earendel-Window": expect.any(String) }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "games" }));
    expect(useDraftChoice.getState().project).toBe("progetto-0123456789ab");
    expect(await screen.findByRole("button", { name: "Project: games" })).toBeTruthy();
  });

  it("on a new chat, Auto lets Arc choose again, and a project the list no longer has still shows by its folder's name, made readable", async () => {
    const request = vi.fn(() => Promise.resolve({ projects: [] }));
    setup({ host: () => ({ request }) } as unknown as Partial<ChatApi>);
    newChat();
    act(() => useDraftChoice.setState({ project: "chat/old-9f9f9f" }));
    const menu = await open("Project: Old");
    expect(await screen.findByRole("menuitem", { name: "Old" })).toBeTruthy();
    expect(menu.textContent).not.toContain("No projects available");
    fireEvent.click(screen.getByRole("menuitem", { name: /^Auto/ }));
    expect(useDraftChoice.getState().project).toBe(null);
  });

  it("says when the list cannot be read, and reads it again on the next opening", async () => {
    const request = vi.fn().mockRejectedValueOnce(new Error("down")).mockResolvedValue({ projects: [] });
    setup({ host: () => ({ request }) } as unknown as Partial<ChatApi>);
    newChat();
    expect((await open("Project: Auto")).textContent).toContain("List unavailable. Reopen to retry.");
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    expect((await open("Project: Auto")).textContent).toContain("No projects available");
    expect(request).toHaveBeenCalledTimes(2);
  });

  it("on an existing chat only names its project, as Hermes' composer: the sidebar moves a chat", () => {
    const patchConversation = vi.fn();
    setup({ patchConversation } as unknown as Partial<ChatApi>);
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { c1: { ...chat, project: "chat/old-9f9f9f" } } } })));
    const chip = screen.getByLabelText("Project: Old");
    expect(chip.tagName).toBe("SPAN");
    fireEvent.click(chip);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(patchConversation).not.toHaveBeenCalled();
  });
});

describe("the host decides when a chat message needs project work", () => {
  const plan = { ...model("cloud/chatgpt/test", true), cloud: true };
  const custom = { ...model("workspace", true), base: "light" };
  const system = (protocol: string) => ({ protocol } as SystemInfo);
  const noProjectToggle = () => {
    expect(screen.queryByRole("button", { name: /Work in project|Lavora nel progetto/ })).toBeNull();
    expect(document.querySelector(".lucide-hammer")).toBeNull();
  };
  const show = (current = chat, language = "en") => {
    const send = vi.fn().mockResolvedValue({});
    useStore.setState({
      api: { send, upload: async () => { throw new Error("upload failed"); }, request: async () => ({ tools: [] }), host: () => ({ request: async () => ({}) }), activity: async () => ({}) } as unknown as ChatApi,
      settings: { language, web_search_default: false } as never, system: system("1.67.0"),
      app: { ...emptyApp(), conversations: { c1: current } }, conv: null,
      models: { models: [model("light", true), plan, custom], default: "light" },
    });
    render(<Shown />, { wrapper: Tooltip.Provider });
    return send;
  };
  const change = (current: Conversation, running = false) => act(() => useStore.setState({
    app: { ...emptyApp(), conversations: { c1: current }, running: running ? { c1: ["a"] } : {} },
  }));
  const enter = async (value: string) => {
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value } });
    await act(async () => fireEvent.keyDown(box, { key: "Enter" }));
  };
  beforeEach(() => {
    const before = useStore.getState();
    localStorage.clear();
    return () => {
      cleanup();
      useStore.setState(before, true);
      localStorage.clear();
    };
  });

  it("sends a request and a follow-up without forcing a job, keeping the cloud choice and attachments", async () => {
    saveChips("c1", { files: [{ id: "sheet", name: "stock.xlsx", size: 12 }, { id: "doc", name: "brief.pdf", size: 6 }], refs: [] });
    const send = show({ ...chat, model: plan.id });
    noProjectToggle();
    expect(screen.getByLabelText("Project: Auto")).toBeTruthy();
    expect(send).not.toHaveBeenCalled();
    await enter("Build the app");
    expect(send).toHaveBeenCalledWith("c1", expect.objectContaining({
      text: "Build the app", model: plan.id, attachments: ["sheet", "doc"], tools: { web_search: false },
    }));
    noProjectToggle();
    fireEvent.click(screen.getByRole("button", { name: "Web search" }));
    await enter("Explain");
    expect(send.mock.calls[1]?.[1]).toMatchObject({ text: "Explain", model: plan.id, attachments: [] });
    expect(send.mock.calls[1]?.[1].tools).toEqual({ web_search: true });
  });

  it("keeps the project's name in Italian without making the folder a command to work", async () => {
    const send = show({ ...chat, project: "chat/teatro-123456" }, "it");
    noProjectToggle();
    expect(screen.getByLabelText("Progetto: Teatro")).toBeTruthy();
    await enter("Descrivi il progetto");
    await enter("Correggi il calcolo del prezzo in biglietti.ts");
    expect(send.mock.calls.map(([, message]) => message.tools)).toEqual([{ web_search: false }, { web_search: false }]);
  });

  it("blocks an incomplete upload and restores a rejected draft without forcing a job on retry", async () => {
    const send = show({ ...chat, project: "chat/teatro-123456" });
    act(() => window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: [new File(["x"], "input.pdf")] })));
    await screen.findByTitle("upload failed");
    await enter("Build");
    expect(send).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toBe("Remove failed attachments before sending. You can then attach them again.");
    fireEvent.click(screen.getByRole("button", { name: "Remove input.pdf" }));
    send.mockRejectedValueOnce(new Error("Busy"));
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Send" })));
    expect(send.mock.calls[0]?.[1].tools).toEqual({ web_search: false });
    expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("Build");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Send" })));
    expect(send.mock.calls[1]?.[1].text).toBe("Build");
    expect(send.mock.calls[1]?.[1].tools).toEqual({ web_search: false });
  });

  it("never adds a project override across runs, model or project changes, temporary chats or old hosts", async () => {
    const send = show();
    change(chat, true);
    noProjectToggle();
    change({ ...chat, model: custom.id });
    noProjectToggle();
    await enter("Question for Workspace");
    expect(send.mock.calls[0]?.[1].model).toBe(custom.id);
    change({ ...chat, project: "chat/other" });
    noProjectToggle();
    await enter("Update the documentation");
    change({ ...chat, temporary: true });
    noProjectToggle();
    await enter("Question");
    act(() => useStore.setState({ system: system("1.66.0") }));
    change(chat);
    noProjectToggle();
    await enter("Read this");
    expect(send).toHaveBeenCalledTimes(4);
    for (const [, message] of send.mock.calls) expect(message.tools).toEqual({ web_search: false });
  });

  it("keeps a reviewed check separate and sends it through the existing local retry path", async () => {
    const send = show({ ...chat, project: "p" });
    act(() => window.dispatchEvent(new CheckDraft(COMPOSE_EVENT, "Run this check", { chat: "c1", project: "p", job: "previous" })));
    noProjectToggle();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Send" })));
    expect(send).toHaveBeenCalledWith("c1", expect.objectContaining({
      client_message_id: expect.stringMatching(/^check_previous_/), tools: { web_search: false },
    }));
  });
});

describe("the composer's models by the model each level holds (protocol 1.25.0)", () => {
  afterEach(cleanup);
  const lv = (...ids: string[]) => ids.map((id) => ({ id, name: id }));
  const medium = { ...model("qwen3.8:27b", true), slot: "medium", name: "Qwen3.8 27B", label: "Arc Medium", quant: "Q8_0", reasoning: lv("spento", "low", "medium", "xhigh") } as ModelChoice;
  const heavy = { ...model("qwen3.6:35b-coding", true), slot: "heavy", name: "Inkling 2 Mini", label: "Arc Heavy", quant: "Q8_0", reasoning: lv("spento", "low", "medium", "high", "max") } as ModelChoice;

  it("shows Low for a saved Off when the replacement model requires reasoning", async () => {
    const muse = { ...heavy, name: "Muse Glimmer 1.5 30B", reasoning: lv("low", "medium", "high", "xhigh") };
    useStore.setState({
      api: { host: () => ({ request: () => Promise.resolve({}) }) } as unknown as ChatApi,
      models: { models: [muse], default: muse.id },
      app: { ...emptyApp(), conversations: { c1: { ...chat, model: muse.id, reasoning: "spento" } } },
    });
    render(<Shown />, { wrapper: Tooltip.Provider });
    const trigger = screen.getByRole("button", { name: "Reasoning: Low" });
    fireEvent.keyDown(trigger, { key: "Enter" });
    expect((await screen.findByRole("menuitemradio", { name: "Low" })).getAttribute("aria-checked")).toBe("true");
    expect(screen.queryByRole("menuitemradio", { name: /^(Off|On)$/ })).toBeNull();
  });

  it("names the model as «Arc Medium · Qwen3.8 27B Q8» and carries the chat's level to the nearest one the next model has", async () => {
    const patchConversation = vi.fn(() => Promise.resolve(chat));
    useStore.setState({
      api: { patchConversation, host: () => ({ request: () => Promise.resolve({}) }) } as unknown as ChatApi,
      toast: undefined,
      models: { models: [medium, heavy], default: "qwen3.8:27b" },
      app: { ...emptyApp(), conversations: { c1: { ...chat, model: "qwen3.8:27b", reasoning: "xhigh" } } },
    });
    render(
      <Tooltip.Provider>
        <Shown />
      </Tooltip.Provider>,
    );
    const trigger = screen.getByRole("button", { name: "Model: Arc Medium · Qwen3.8 27B Q8" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    const row = await screen.findByRole("menuitem", { name: /^Arc Heavy/ });
    expect(row.textContent).toContain("Inkling 2 Mini · Q8");
    fireEvent.click(row);
    expect(patchConversation).toHaveBeenCalledWith("c1", { model: "qwen3.6:35b-coding", reasoning: "max" });
  });
});

describe("the person's Workspace models in the model menu (host 1.37.0)", () => {
  beforeEach(() => localStorage.clear());
  afterEach(cleanup);

  it("lists them after Arc's under «Workspace», each with its base and its description; one picked is the chat's model and fills its selection", async () => {
    const patchConversation = vi.fn(() => Promise.resolve(chat));
    const downloadModel = vi.fn(() => Promise.resolve({}));
    const writer = { id: "letter-writer", name: "Letter writer", available: true, reasoning: [], vision: false, cloud: false, base: "medium", description: "Writes formal letters.", defaults: { tools: [], skills: ["plain-english"], filters: [] } };
    const later = { ...writer, id: "later", name: "Later", available: false, reason: "not downloaded", base: "heavy", description: null };
    setup({ patchConversation, downloadModel, models: () => Promise.resolve(useStore.getState().models) } as unknown as Partial<ChatApi>);
    act(() => useStore.setState({ models: { models: [model("light", true), model("medium", true), model("heavy", false), writer, later] as ModelChoice[], default: "light" } }));
    const trigger = screen.getByRole("button", { name: "Model: light" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    const menu = await screen.findByRole("menu");
    const words = menu.textContent ?? "";
    expect(words.indexOf("Workspace")).toBeGreaterThan(words.indexOf("heavy"));
    const row = screen.getByRole("menuitem", { name: /^Letter writer/ });
    expect(row.textContent).toContain("on medium");
    expect(row.getAttribute("title")).toBe("Writes formal letters.");
    // One whose base is not on this Mac downloads its base.
    fireEvent.click(screen.getByRole("menuitem", { name: /^Later/ }));
    expect(downloadModel).toHaveBeenCalledWith("heavy");
    fireEvent.click(screen.getByRole("menuitem", { name: /^Letter writer/ }));
    expect(patchConversation).toHaveBeenCalledWith("c1", expect.objectContaining({ model: "letter-writer" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Model: Letter writer" })).toBeTruthy());
    cleanup();
    expect(chipsOf("c1").selection).toEqual({ tools: [], skills: ["plain-english"], filters: [] });
  });
});

describe("Web search when picking a model", () => {
  const local = { ...model("light", true), defaults: { skills: [], web_search: false } };
  const hosted = { ...model("cloud/one", true), name: "Hosted", cloud: true, defaults: { skills: [], web_search: true } };
  const models = { models: [local, hosted], default: local.id };
  const web = () => screen.getByRole("button", { name: "Web search" });
  const show = () => render(<Composer conversation={null} />, { wrapper: Tooltip.Provider });

  beforeEach(() => {
    localStorage.clear();
    useDraftChoice.setState({ project: null, model: null, reasoning: null });
    useDraftMemory.setState({ on: true });
    useStore.setState({
      api: {
        activity: async () => ({}), host: () => ({ request: async () => ({}) }),
        request: async () => ({ fields: [], tools: [] }), models: async () => models,
        createConversation: async () => ({ id: "temporary:one" }), patchConversation: vi.fn(async () => ({})),
        send: vi.fn(async () => ({ assistant: { id: "a1" } })),
      } as unknown as ChatApi,
      settings: { web_search_default: true } as never, system: { protocol: "1.67.0" } as SystemInfo,
      models, app: emptyApp(),
    });
  });
  afterEach(() => {
    cleanup();
    useDraftChoice.setState({ project: null, model: null, reasoning: null });
    useDraftMemory.setState({ on: true });
    useTemporary.setState({ on: false, pending: {}, live: {} });
    useStore.setState({ system: undefined });
    localStorage.clear();
    location.hash = "";
  });

  it("keeps explicit opt-outs through Auto → cloud and the first temporary send", async () => {
    const { send, patchConversation } = useStore.getState().api!;
    show();
    act(() => setTemporary(true));
    fireEvent.click(web());
    fireEvent.click(screen.getByRole("button", { name: /Personal memory on/ }));
    await pick("Auto · light", "Hosted");
    expect(web().getAttribute("aria-pressed")).toBe("false");
    expect(useDraftMemory.getState().on).toBe(false);
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value: "Hello" } });
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(send).toHaveBeenCalledOnce());
    expect(patchConversation).toHaveBeenCalledWith("temporary:one", { personal_memory: false });
    expect(patchConversation).toHaveBeenCalledBefore(vi.mocked(send));
    expect(send).toHaveBeenCalledWith("temporary:one", expect.objectContaining({ model: hosted.id, tools: { web_search: false } }));
    expect(chipsOf("temporary:one").web).toBe(false);
  });

  it("follows model defaults across a remount until the person makes a choice, even one equal to their global default", async () => {
    const view = show();
    await pick("Auto · light", "light");
    expect(web().getAttribute("aria-pressed")).toBe("false");
    view.unmount();
    const again = show();
    await pick("light", "Hosted");
    expect(web().getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(web());
    fireEvent.click(web());
    again.unmount();
    show();
    await pick("Hosted", "light");
    expect(web().getAttribute("aria-pressed")).toBe("true");
  });
});

describe("a new chat's local model after a restart", () => {
  const qwen: ModelChoice = { ...model("heavy", true), name: "Qwen4", slot: "heavy", quant: "Q8_0", reasoning: [{ id: "high", name: "High" }] };
  const send = vi.fn();
  const show = (choice = qwen) => {
    useStore.setState({
      api: { send, activity: async () => ({}), host: () => ({ request: async () => ({}) }), request: async () => ({ fields: [] }) } as unknown as ChatApi,
      models: { models: [model("light", true), choice], default: "light" }, app: emptyApp(),
      settings: { web_search_default: true } as never, system: { protocol: "1.39.0" } as SystemInfo,
    });
    return render(<Composer conversation={null} />, { wrapper: Tooltip.Provider });
  };
  const leaveDraft = (choice = qwen, text = "Build it locally") => {
    useDraftChoice.setState({ project: "a", model: choice.id, reasoning: "high" });
    const first = show(choice);
    fireEvent.change(screen.getByRole("textbox"), { target: { value: text } });
    fireEvent.click(screen.getByRole("button", { name: "Web search" }));
    first.unmount();
    useDraftChoice.setState({ model: null, reasoning: null });
    sessionStorage.clear();
  };
  beforeEach(() => localStorage.clear());
  afterEach(() => {
    cleanup();
    useTemporary.setState({ on: false });
    useDraftChoice.setState({ project: null, model: null, reasoning: null });
    useStore.setState({ system: undefined });
    localStorage.clear();
    expect(send).not.toHaveBeenCalled();
  });

  it("restores that draft's local model and effort without resetting Web or changing empty chats", () => {
    leaveDraft();
    show({ ...qwen, defaults: { skills: [], web_search: true } });
    expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("Build it locally");
    expect(screen.getByRole("button", { name: /Model: Arc Heavy · Qwen4/ })).toBeTruthy();
    expect(useDraftChoice.getState()).toMatchObject({ model: "heavy", reasoning: "high" });
    expect(screen.getByRole("button", { name: "Web search" }).getAttribute("aria-pressed")).toBe("false");
    expect(sessionStorage.getItem("earendel.chat.lastModel")).toBeNull();
    act(() => useDraftChoice.setState({ project: "b" }));
    expect(useDraftChoice.getState()).toMatchObject({ model: null, reasoning: null });
  });

  it("drops unsupported reasoning and ignores a different or unavailable model in the same slot", () => {
    leaveDraft();
    const changed = show({ ...qwen, reasoning: [{ id: "medium", name: "Medium" }] });
    expect(useDraftChoice.getState()).toMatchObject({ model: "heavy", reasoning: null });
    changed.unmount();
    const replaced = show({ ...qwen, name: "Another model" });
    expect(useDraftChoice.getState().model).toBeNull();
    replaced.unmount();
    leaveDraft();
    show({ ...qwen, available: false });
    expect(useDraftChoice.getState().model).toBeNull();
  });

  it.each(["temporary", "cloud", "blank"])("never persists the model of a %s draft", (which) => {
    useTemporary.setState({ on: which === "temporary" });
    leaveDraft(which === "cloud" ? { ...qwen, id: "cloud/model", cloud: true } : qwen, which === "blank" ? "  " : "Draft");
    expect(chipsOf(draftKey(null, "a"))).not.toHaveProperty("localModel");
  });
});

describe("the chat's draft, as today's tab draft (Chat.svelte saveDraft, restoreChatInput, setDefaults)", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => {
    cleanup();
    localStorage.clear();
    vi.useRealTimers();
  });
  const pinged = { activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), request: () => Promise.resolve({ fields: [] }) };
  const withDefaults = (id: string, defaults: ModelDefaults | null) => ({ ...model(id, true), ...(defaults ? { defaults } : {}) });
  const show = (api: object = {}, on = "light") => {
    useStore.setState({
      api: { ...pinged, ...api } as unknown as ChatApi,
      toast: undefined,
      settings: { web_search_default: false } as never,
      models: { models: [withDefaults("light", null), withDefaults("medium", { tools: ["web_fetch"], skills: ["code-review", "code-review"], filters: ["no-emoji"] })], default: "light" },
      app: { ...emptyApp(), conversations: { c1: { ...chat, model: on } } },
    });
    return render(
      <Tooltip.Provider>
        <Shown />
      </Tooltip.Provider>,
    );
  };

  it("leaves nothing that runs after it goes, a blur's closing of the pickers included", () => {
    // rc.6 check.sh (2026-12-07): the blur's 150 ms timer ran after the test file's window was gone, and React threw
    // «window is not defined» from setAt (Composer onBlur). The same here: the composer goes, then the window, then the timers.
    vi.useFakeTimers();
    const view = show();
    act(() => vi.runOnlyPendingTimers()); // what the mount queued (the draft's save, jsdom's selectionchange)
    fireEvent.focusOut(screen.getByRole("textbox", { name: "Message" })); // React's onBlur
    view.unmount();
    const g = globalThis as { window?: unknown };
    const w = g.window;
    delete g.window;
    try {
      expect(() => vi.runAllTimers()).not.toThrow();
    } finally {
      g.window = w;
    }
  });

  it("is written 500 ms after the last change, and at once when the composer goes", async () => {
    vi.useFakeTimers();
    const view = show();
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "Half a thought" } });
    act(() => vi.advanceTimersByTime(300));
    expect(draftOf("c1")).toBe("");
    act(() => vi.advanceTimersByTime(250));
    expect(draftOf("c1")).toBe("Half a thought");
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "Half a thought, then more" } });
    view.unmount();
    expect(draftOf("c1")).toBe("Half a thought, then more");
  });

  it("keeps the web search toggle with the chat and gives it back when the chat opens again", async () => {
    const view = show();
    expect(screen.getByRole("button", { name: "Web search" }).getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(screen.getByRole("button", { name: "Web search" }));
    view.unmount();
    expect(chipsOf("c1").web).toBe(true);
    show();
    expect(screen.getByRole("button", { name: "Web search" }).getAttribute("aria-pressed")).toBe("true");
  });

  it("retains a saved chat's Web choice when leaving before the host accepts the send", async () => {
    let finish!: () => void;
    const send = vi.fn(() => new Promise<void>((resolve) => { finish = resolve; }));
    const first = show({ send });
    fireEvent.click(screen.getByRole("button", { name: "Web search" }));
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value: "Send this" } });
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(send).toHaveBeenCalledOnce());
    first.unmount();
    await act(async () => finish());
    show();
    expect(screen.getByRole("button", { name: "Web search" }).getAttribute("aria-pressed")).toBe("true");
  });

  it("a model change sets the new model's tools, skills and filters, kept with the chat; a model without defaults selects no skills and leaves the rest", async () => {
    const patchConversation = vi.fn(() => Promise.resolve(chat));
    const view = show({ patchConversation });
    await pick("light", "medium");
    view.unmount();
    expect(chipsOf("c1").selection).toEqual({ tools: ["web_fetch"], skills: ["code-review"], filters: ["no-emoji"] });
    show({ patchConversation }, "medium");
    await pick("medium", "light");
    cleanup();
    expect(chipsOf("c1").selection).toEqual({ tools: ["web_fetch"], skills: [], filters: ["no-emoji"] });
  });
});

describe("a new chat's draft after its first message", () => {
  afterEach(() => {
    cleanup();
    localStorage.clear();
    location.hash = "";
    useDraftChoice.setState({ project: null });
  });

  const firstSend = (send: () => Promise<unknown>) => {
    useStore.setState({
      api: { activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), createConversation: () => Promise.resolve({}), send } as unknown as ChatApi,
      toast: undefined, models: { models: [model("light", true)], default: "light" }, app: emptyApp(),
    });
    newChatIn("project-a");
    const view = render(<Composer conversation={null} />, { wrapper: Tooltip.Provider });
    const box = screen.getByRole("textbox") as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "First" } });
    fireEvent.keyDown(box, { key: "Enter" });
    return { view, box };
  };

  it("restores the original draft and files when the send is refused in place", async () => {
    saveChips(draftKey(null, "project-a"), { files: [{ id: "f1", name: "notes.txt", size: 12 }], refs: [] });
    const { box } = firstSend(() => Promise.reject(new Error("refused")));
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("refused"));
    expect(box.value).toBe("First");
    expect(draftOf(draftKey(null, "project-a"))).toBe("First");
    expect(screen.getByText("notes.txt")).toBeTruthy();
    expect(chipsOf(draftKey(null, "project-a")).files[0]?.id).toBe("f1");
  });

  it.each(["accepted", "refused"])("keeps a second project's text after the first send is %s", async (result) => {
    let finish!: () => void;
    const send = vi.fn(() => new Promise((resolve, reject) => {
      finish = () => result === "accepted" ? resolve({}) : reject(new Error("refused"));
    }));
    const { view, box } = firstSend(send);
    await waitFor(() => expect(send).toHaveBeenCalledOnce());
    expect(box.value).toBe("");
    act(() => newChatIn("project-b"));
    const secondBox = screen.getByRole("textbox") as HTMLTextAreaElement;
    fireEvent.change(secondBox, { target: { value: "Second" } });
    act(() => window.dispatchEvent(new Event(FLUSH_DRAFT_EVENT_NAME)));
    await act(async () => finish());
    expect(secondBox.value).toBe("Second");
    expect(draftOf(draftKey(null, "project-b"))).toBe("Second");
    view.unmount();
    expect(draftOf(draftKey(null, "project-b"))).toBe("Second");
  });

  it("forgets the files it sent, though the new chat's address takes the composer away first", async () => {
    saveChips(null, { files: [{ id: "f1", name: "notes.txt", size: 12 }], refs: [] });
    let view: ReturnType<typeof render> | null = null;
    const send = vi.fn(() => {
      view?.unmount(); // the new chat's address shows its own composer
      return Promise.resolve({ assistant: { id: "a1" } });
    });
    useStore.setState({ api: { activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), createConversation: () => Promise.resolve({}), send } as unknown as ChatApi, toast: undefined, models: { models: [model("light", true)], default: "light" }, app: emptyApp() });
    view = render(
      <Tooltip.Provider>
        <Composer conversation={null} />
      </Tooltip.Provider>,
    );
    expect(screen.getByText("notes.txt")).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Read this" } });
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    await waitFor(() => expect(send).toHaveBeenCalled());
    await waitFor(() => expect(chipsOf(null)).toEqual({ files: [], refs: [] }));
    expect(draftOf(null)).toBe("");
  });

  it("keeps nothing it is sending when the composer goes before the send has returned (the page's navigation can come first)", async () => {
    saveChips(null, { files: [{ id: "f1", name: "notes.txt", size: 12 }], refs: [] });
    // The send has not answered yet when the new chat's address takes the composer away.
    const send = vi.fn(() => new Promise(() => {}));
    useStore.setState({ api: { activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), createConversation: () => Promise.resolve({}), send } as unknown as ChatApi, toast: undefined, models: { models: [model("light", true)], default: "light" }, app: emptyApp() });
    const view = render(
      <Tooltip.Provider>
        <Composer conversation={null} />
      </Tooltip.Provider>,
    );
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Read this" } });
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    await waitFor(() => expect(send).toHaveBeenCalled());
    view.unmount();
    expect(draftOf(null)).toBe("");
    expect(chipsOf(null)).toEqual({ files: [], refs: [] });
  });
});

describe("personal memory per chat (today's «+» › Personal memory, protocol 1.28.0)", () => {
  afterEach(() => {
    cleanup();
    useDraftMemory.setState({ on: true });
  });
  const system = (protocol: string) => ({ protocol, host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], voice: { dictation: false, speech: false } }) as SystemInfo;
  const openPlus = async () => {
    const trigger = screen.getByRole("button", { name: "Add" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    return screen.findByRole("menuitemcheckbox", { name: /Personal memory/ });
  };

  it("makes named apps, all connectors and an explicit opt-out distinguishable", async () => {
    const tools = [{ id: "earendel-connettori", name: "Connectors", description: "", kind: "server" as const, default_on: false, local_only: true }];
    const prev = useTools.getState().tools;
    try {
      setup({ request: async () => ({ tools }) } as unknown as Partial<ChatApi>);
      act(() => { useTools.setState({ tools }); useStore.setState({ system: system("1.53.0") }); });
      await openPlus();
      const entry = () => screen.getByRole("menuitem", { name: /Connectors/ });
      expect(entry().textContent).toContain("Named apps only");
      expect(screen.queryByRole("button", { name: "Connectors off", hidden: true })).toBeNull();
      fireEvent.keyDown(entry(), { key: "ArrowRight" });
      fireEvent.click(await screen.findByRole("menuitemradio", { name: "Off" }));
      const off = await screen.findByRole("button", { name: "Connectors off" });
      off.focus();
      fireEvent.keyDown(off, { key: "Enter" });
      expect((await screen.findByRole("menuitemradio", { name: "Off" })).getAttribute("aria-checked")).toBe("true");
      fireEvent.click(screen.getByRole("menuitemradio", { name: "Named apps only" }));
      await waitFor(() => expect(screen.queryByRole("button", { name: "Connectors off" })).toBeNull());
      await openPlus();
      expect(entry().textContent).toContain("Named apps only");
      fireEvent.keyDown(entry(), { key: "ArrowRight" });
      fireEvent.click(await screen.findByRole("menuitemradio", { name: "Off" }));
      await openPlus();
      expect(entry().textContent).toContain("Off");
      fireEvent.keyDown(entry(), { key: "ArrowRight" });
      fireEvent.click(await screen.findByRole("menuitemradio", { name: "All enabled connectors" }));
      await openPlus();
      expect(entry().textContent).toContain("On");
    } finally { act(() => useTools.setState({ tools: prev })); }
  });

  it("keeps Web search an icon-only circle matching Personal memory, even when toggled", () => {
    setup({});
    act(() => useStore.setState({ system: system("1.29.2") }));
    const web = screen.getByRole("button", { name: "Web search" });
    const memory = screen.getByRole("button", { name: "Personal memory on · Turn off for this chat" });
    if (web.getAttribute("aria-pressed") !== "true") fireEvent.click(web);
    expect(web.textContent).toBe("");
    expect(web.querySelector("svg")).toBeTruthy();
    expect(web.className).toBe(memory.className);
    fireEvent.click(web);
    expect(web.getAttribute("aria-pressed")).toBe("false");
    expect(web.classList.contains("rounded-full")).toBe(true);
    expect(web.textContent).toBe("");
    expect(memory.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(web);
    expect(web.getAttribute("aria-pressed")).toBe("true");
  });

  it("on by default with its chip; the row or the chip turns it off for this chat only", async () => {
    const patchConversation = vi.fn(() => Promise.resolve({}));
    setup({ patchConversation } as unknown as Partial<ChatApi>);
    act(() => useStore.setState({ system: system("1.29.2") }));
    expect(screen.getByRole("button", { name: "Personal memory on · Turn off for this chat" })).toBeTruthy();
    const row = await openPlus();
    expect(row.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(row);
    expect(patchConversation).toHaveBeenCalledWith("c1", { personal_memory: false });
    await waitFor(() => expect(screen.queryByRole("button", { name: "Personal memory on · Turn off for this chat" })).toBeNull());
    fireEvent.click(await openPlus());
    expect(patchConversation).toHaveBeenLastCalledWith("c1", { personal_memory: true });
    fireEvent.click(await screen.findByRole("button", { name: "Personal memory on · Turn off for this chat" }));
    expect(patchConversation).toHaveBeenLastCalledWith("c1", { personal_memory: false });
  });

  it("puts the switch back and says why when the host refuses it", async () => {
    setup({ patchConversation: () => Promise.reject(new Error("disk full")) } as unknown as Partial<ChatApi>);
    act(() => useStore.setState({ system: system("1.29.2") }));
    fireEvent.click(screen.getByRole("button", { name: "Personal memory on · Turn off for this chat" }));
    await waitFor(() => expect(useStore.getState().toast?.text).toMatch(/^Personal memory was not changed/));
    expect(screen.getByRole("button", { name: "Personal memory on · Turn off for this chat" })).toBeTruthy();
  });

  it("a new chat with it off is created, turned off, and only then sent", async () => {
    const calls: string[] = [];
    const api = {
      activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }),
      createConversation: () => (calls.push("create"), Promise.resolve({})),
      patchConversation: (_id: string, p: object) => (calls.push("patch " + JSON.stringify(p)), Promise.resolve({})),
      send: () => (calls.push("send"), Promise.resolve({ assistant: { id: "a1" } })),
    };
    useStore.setState({ api: api as unknown as ChatApi, toast: undefined, system: system("1.29.2"), models: { models: [model("light", true)], default: "light" }, app: emptyApp() });
    render(
      <Tooltip.Provider>
        <Composer conversation={null} />
      </Tooltip.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Personal memory on · Turn off for this chat" }));
    expect(screen.queryByRole("button", { name: "Personal memory on · Turn off for this chat" })).toBeNull();
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "No memory here" } });
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    await waitFor(() => expect(calls).toEqual(["create", 'patch {"personal_memory":false}', "send"]));
    expect(useDraftMemory.getState().on).toBe(true);
  });

  it("a host before 1.28.0 shows neither the row nor the chip", async () => {
    setup({});
    act(() => useStore.setState({ system: system("1.27.0") }));
    expect(screen.queryByRole("button", { name: "Personal memory on · Turn off for this chat" })).toBeNull();
    const trigger = screen.getByRole("button", { name: "Add" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    await screen.findByRole("menuitem", { name: /Upload files/ });
    expect(screen.queryByRole("menuitemcheckbox")).toBeNull();
  });
});

describe("the composer's «/» list (today's MessageInput.svelte 1427, Commands/SlashCommands.svelte)", () => {
  afterEach(() => {
    cleanup();
    useStore.setState({ conv: null, settings: undefined, system: undefined });
    usePrompts.setState({ prompts: [] });
    useSkills.setState({ skills: [] });
    saveChips("c1", { files: [], refs: [], skills: [] });
    // What a test left typed is the chat's draft, and would be the next test's starting text.
    saveDraft("c1", "");
  });
  const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
  const type = (value: string) => fireEvent.change(box(), { target: { value, selectionStart: value.length } });
  // Typing pings the host (at most once a second): the api here answers it.
  const pinged = (api: object = {}) =>
    ({ activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), request: () => Promise.resolve({ fields: [] }), ...api }) as unknown as Partial<ChatApi>;

  it("lists Model and Settings under «Commands» as «/» starts a word, and narrows them as letters follow", async () => {
    setup(pinged());
    type("/");
    const list = await screen.findByRole("listbox", { name: "Commands" });
    expect(Array.from(list.querySelectorAll("[role=option]")).map((o) => o.textContent)).toEqual(["Model/model", "Settings/settings"]);
    type("hi /se");
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Settings/settings"]);
    type("a/b");
    expect(screen.queryByRole("listbox", { name: "Commands" })).toBeNull();
  });

  it("Settings takes «/settings» out of the box and opens Settings; nothing is sent", async () => {
    const send = vi.fn(() => Promise.resolve({}));
    setup(pinged({ send }));
    const opened = vi.fn();
    const off = onCommand("settings", opened);
    type("Hello /set");
    fireEvent.keyDown(box(), { key: "Enter" });
    expect(opened).toHaveBeenCalled();
    expect(box().value).toBe("Hello ");
    expect(screen.queryByRole("listbox", { name: "Commands" })).toBeNull();
    expect(send).not.toHaveBeenCalled();
    off();
  });

  it("Model, picked with ↓ and Tab, opens the model menu", async () => {
    setup(pinged());
    type("/");
    fireEvent.keyDown(box(), { key: "ArrowDown" });
    fireEvent.keyDown(box(), { key: "ArrowUp" });
    fireEvent.keyDown(box(), { key: "Tab" });
    expect(await screen.findByRole("menuitem", { name: /^medium/ })).toBeTruthy();
    // The open menu hides the rest of the page from the accessibility tree, as a click on its button does.
    expect((screen.getByRole("textbox", { name: "Message", hidden: true }) as HTMLTextAreaElement).value).toBe("");
  });

  // A chat with a question and its answer, on a host that forks (1.14.0).
  const msg = (id: string, role: "user" | "assistant", parent: string | null, extra: object = {}) =>
    ({ id, conversation_id: "c1", parent_id: parent, role, status: "done", created_at: 1, updated_at: 1, parts: [{ type: "text", text: "Hello there" }], attachments: [], ...extra }) as never;
  const withMessages = (answer: object = {}) =>
    act(() =>
      useStore.setState({
        system: { protocol: "1.36.1", host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], voice: { dictation: false, speech: false } } as SystemInfo,
        conv: { conversation: { ...chat, current_message_id: "a1" }, messages: { q1: msg("q1", "user", null), a1: msg("a1", "assistant", "q1", { usage: { prompt_tokens: 1200, completion_tokens: 30 }, ...answer }) } } as never,
      }),
    );

  it("on a chat with messages lists Fork and Status first, in today's order and words", async () => {
    setup(pinged());
    withMessages();
    type("/");
    const list = await screen.findByRole("listbox", { name: "Commands" });
    expect(Array.from(list.querySelectorAll("[role=option]")).map((o) => o.textContent)).toEqual(["ForkCurrent branch", "StatusCheck what is running in this chat.", "Model/model", "Settings/settings"]);
  });

  it("/fork forks the branch the person sees from its last message; while an answer runs it is greyed and does nothing", async () => {
    const fork = vi.fn(() => Promise.resolve({ ...chat, id: "c2" }));
    setup(pinged({ fork }));
    withMessages();
    type("/fo");
    fireEvent.keyDown(box(), { key: "Enter" });
    expect(fork).toHaveBeenCalledWith("c1", { message_id: "a1", id: expect.any(String) });
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("Chat forked"));
    expect(box().value).toBe("");
    cleanup();
    fork.mockClear();
    useStore.setState({ toast: undefined });
    setup(pinged({ fork }));
    withMessages({ status: "running" });
    type("/fork");
    expect(screen.getByRole("option", { name: /Fork/ }).getAttribute("aria-disabled")).toBe("true");
    fireEvent.keyDown(box(), { key: "Enter" });
    fireEvent.click(screen.getByRole("option", { name: /Fork/ }));
    expect(fork).not.toHaveBeenCalled();
  });

  it("/status opens today's panel above the box: context usage, the chat's id (a click copies it), Close", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    setup(pinged());
    withMessages();
    type("/st");
    fireEvent.keyDown(box(), { key: "Enter" });
    const panel = await screen.findByRole("region", { name: "Status" });
    // The answer's counted 1,230 tokens, nothing after it: today's «1.2k tokens».
    expect(panel.textContent).toContain("Context usage1.2k tokens");
    expect(panel.textContent).not.toContain("Queued messages");
    fireEvent.click(screen.getByRole("button", { name: "c1" }));
    expect(writeText).toHaveBeenCalledWith("c1");
    expect(await screen.findByRole("button", { name: "Copied" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("region", { name: "Status" })).toBeNull();
  });

  it("/status copies the chat's id where the clipboard refuses the page (seen in the app's own browser), as every other Copy does", async () => {
    Object.defineProperty(navigator, "clipboard", { value: { writeText: () => Promise.reject(new DOMException("Write permission denied.", "NotAllowedError")) }, configurable: true });
    const execCommand = vi.fn(() => true);
    Object.defineProperty(document, "execCommand", { value: execCommand, configurable: true });
    setup(pinged());
    withMessages();
    type("/st");
    fireEvent.keyDown(box(), { key: "Enter" });
    fireEvent.click(await screen.findByRole("button", { name: "c1" }));
    expect(await screen.findByRole("button", { name: "Copied" })).toBeTruthy();
    expect(execCommand).toHaveBeenCalledWith("copy");
  });

  it("lists the person's Prompts under «Prompts»: picked, the prompt's tags are filled, its text replaces «/word», its {{variables}} open Input Variables", async () => {
    const prompts = [
      { command: "letter", name: "Write a letter", content: "Dear {{who}}, from {{USER_NAME}} on {{CURRENT_WEEKDAY}}. {{tone | select:options=[\"warm\",\"dry\"]}}" },
      { command: "summary", name: "Summarise", content: "Summarise this." },
    ];
    const request = vi.fn((_m: string, path: string) => Promise.resolve(path === "/prompts" ? { prompts } : { fields: [] }));
    setup(pinged({ request }));
    act(() => useStore.setState({ settings: { person: { name: "Ada" } } as never }));
    type("Hi /let");
    await waitFor(() => expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["letterWrite a letter"]));
    expect(request).toHaveBeenCalledWith("GET", "/prompts");
    fireEvent.keyDown(box(), { key: "Enter" });
    const form = await screen.findByRole("dialog", { name: "Input Variables" });
    // The open form hides the rest of the page from the accessibility tree.
    const hiddenBox = () => screen.getByRole("textbox", { name: "Message", hidden: true }) as HTMLTextAreaElement;
    expect(hiddenBox().value).toMatch(/^Hi Dear \{\{who\}\}, from Ada on [A-Z][a-z]+day\. \{\{tone/);
    fireEvent.change(screen.getByLabelText("who"), { target: { value: "Bob" } });
    fireEvent.change(screen.getByLabelText("tone"), { target: { value: "dry" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(hiddenBox().value).toMatch(/^Hi Dear Bob, from Ada on [A-Z][a-z]+day\. dry$/);
    expect(form).toBeTruthy();
  });

  it("a host without Prompts (an older one, or Open WebUI not answering) lists the commands alone", async () => {
    const request = vi.fn((_m: string, path: string) => (path === "/prompts" ? Promise.reject(new Error("open_webui_unavailable")) : Promise.resolve({ fields: [] })));
    setup(pinged({ request }));
    type("/");
    await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/prompts"));
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Model/model", "Settings/settings"]);
  });

  describe("Skills (host 1.37.0: GET /skills?q=, `skills: [id]` on a send)", () => {
    const skills = [{ id: "code-review", name: "Code review", description: "Reviews a diff", active: true }];
    const onHost = (protocol: string, api: object) => {
      const request = vi.fn((_m: string, path: string) =>
        Promise.resolve(path.startsWith("/skills") ? { skills } : path === "/prompts" ? { prompts: [] } : { fields: [] }),
      );
      setup(pinged({ request, ...api }));
      act(() => useStore.setState({ system: { protocol, host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], voice: { dictation: false, speech: false } } as SystemInfo }));
      return request;
    };

    it("«$» lists the skills the host finds for the letters; picked, the skill is a chip and the send names it", async () => {
      const send = vi.fn(() => Promise.resolve({ user: { id: "u1" }, assistant: { id: "a1" } }));
      const request = onHost("1.37.0", { send });
      type("Look at this $co");
      const list = await screen.findByRole("listbox", { name: "Skills" });
      await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/skills?q=co"));
      await waitFor(() => expect(list.textContent).toContain("Code reviewcode-review"));
      fireEvent.keyDown(box(), { key: "Enter" });
      expect(box().value).toBe("Look at this ");
      expect(screen.getByRole("button", { name: "Remove Code review" })).toBeTruthy();
      // The draft keeps the chip (written 500 ms after the change), as today's tab draft keeps the mention.
      await waitFor(() => expect(chipsOf("c1").skills).toEqual([{ id: "code-review", name: "Code review" }]));
      fireEvent.keyDown(box(), { key: "Enter" });
      await waitFor(() => expect(send).toHaveBeenCalledWith("c1", expect.objectContaining({ text: "Look at this ", skills: ["code-review"] })));
      await waitFor(() => expect(screen.queryByRole("button", { name: "Remove Code review" })).toBeNull());
    });

    it("a menu closed before the 200 ms asks no skills (no lookup outlives the menu)", async () => {
      const request = onHost("1.37.0", {});
      type("$co");
      // The «$» deleted at once: the menu goes before its lookup is due.
      type("co");
      await new Promise((r) => setTimeout(r, 300));
      expect(screen.queryByRole("listbox")).toBeNull();
      expect(request).not.toHaveBeenCalledWith("GET", expect.stringMatching(/^\/skills/));
    });

    it("«/» lists them after the commands; a host before 1.37.0 has none, and «$» there is plain text", async () => {
      onHost("1.37.0", {});
      type("/");
      await waitFor(() => expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Model/model", "Settings/settings", "Code reviewcode-review"]));
      cleanup();
      saveDraft("c1", "");
      const request = onHost("1.36.1", {});
      type("$co");
      expect(screen.queryByRole("listbox")).toBeNull();
      type("/");
      await screen.findByRole("listbox", { name: "Commands" });
      expect(request).not.toHaveBeenCalledWith("GET", expect.stringMatching(/^\/skills/));
    });
  });

  it("a new chat or one without messages offers neither Fork nor Status, as today", async () => {
    setup(pinged());
    type("/");
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Model/model", "Settings/settings"]);
  });

  it("Escape closes the list and keeps the text; a «/word» that matches nothing is sent as text", async () => {
    const send = vi.fn(() => Promise.resolve({ conversation: chat, message: { id: "m1" } }));
    setup(pinged({ send, patchConversation: vi.fn(() => Promise.resolve(chat)) }));
    type("/mo");
    fireEvent.keyDown(box(), { key: "Escape" });
    expect(screen.queryByRole("listbox", { name: "Commands" })).toBeNull();
    expect(box().value).toBe("/mo");
    type("/usr/bin is a folder");
    type("/usr");
    expect(screen.queryByRole("listbox", { name: "Commands" })).toBeNull();
    fireEvent.keyDown(box(), { key: "Enter" });
    await waitFor(() => expect(send).toHaveBeenCalled());
  });
});

describe("today's temporary chat in the composer (host 1.39.0, protocol §4.7)", () => {
  const sys = (protocol: string) => ({ protocol, host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], voice: { dictation: false, speech: false } }) as SystemInfo;
  afterEach(() => {
    cleanup();
    useTemporary.setState({ on: false, pending: {}, live: {} });
    useStore.setState({ conv: null, system: undefined });
    saveDraft(null, "");
    saveChips(null, { files: [], refs: [] });
  });
  const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
  const type = (value: string) => fireEvent.change(box(), { target: { value, selectionStart: value.length } });
  const show = (api: object, protocol: string, conversation: Conversation | null = null) => {
    useStore.setState({
      api: { activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), request: () => Promise.resolve({ fields: [] }), ...api } as unknown as ChatApi,
      system: sys(protocol),
      models: { models: [model("light", true)], default: "light" },
      app: emptyApp(),
    });
    render(
      <Tooltip.Provider>
        <Composer conversation={conversation} />
      </Tooltip.Provider>,
    );
  };
  const frame = () => box().closest("[data-temporary], .rounded-2xl") as HTMLElement;

  it("a new chat lists Temporary first with its state; picking it turns the switch on and dashes the box, again off", async () => {
    show({}, "1.39.0");
    type("/");
    const list = await screen.findByRole("listbox", { name: "Commands" });
    expect(Array.from(list.querySelectorAll("[role=option]")).map((o) => o.textContent)).toEqual(["TemporaryOff", "Model/model", "Settings/settings"]);
    expect(frame().dataset.temporary).toBeUndefined();
    fireEvent.keyDown(box(), { key: "Enter" });
    expect(useTemporary.getState().on).toBe(true);
    expect(box().value).toBe("");
    expect(frame().className).toContain("border-dashed");
    type("/tem");
    expect(screen.getByRole("option", { name: /Temporary/ }).textContent).toBe("TemporaryOn");
    fireEvent.keyDown(box(), { key: "Enter" });
    expect(useTemporary.getState().on).toBe(false);
  });

  it("an older host (1.36.1) offers no Temporary", async () => {
    show({}, "1.36.1");
    type("/");
    const list = await screen.findByRole("listbox", { name: "Commands" });
    expect(list.textContent).not.toContain("Temporary");
  });

  it("does not revive an inactive project's temporary file after closing temporary mode", async () => {
    const createConversation = vi.fn(() => Promise.resolve({ id: "temporary:late", title: "", temporary: true }));
    const deleteConversation = vi.fn(() => Promise.resolve());
    let finish!: () => void;
    const upload = vi.fn(() => new Promise((resolve) => {
      finish = () => resolve({ id: "gone", name: "gone.txt", size: 1 });
    }));
    newChatIn("project-a");
    setTemporary(true);
    show({ createConversation, deleteConversation, upload }, "1.39.0");
    act(() => window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: [new File(["A"], "gone.txt")] })));
    await waitFor(() => expect(upload).toHaveBeenCalledOnce());
    act(() => newChatIn("project-b"));
    act(() => setTemporary(false));
    await act(async () => finish());
    act(() => newChatIn("project-a"));
    expect(screen.queryByText("gone.txt")).toBeNull();
    expect(chipsOf(draftKey(null, "project-a")).files).toEqual([]);
    cleanup();
    useDraftChoice.setState({ project: null });
    localStorage.clear();
  });

  it("files dropped on a new temporary chat make the chat once, and each names it", async () => {
    const createConversation = vi.fn(() => Promise.resolve({ id: "temporary:t1", title: "", temporary: true }));
    const upload = vi.fn((_f: Blob, name: string, _cid?: string) => Promise.resolve({ id: `a-${name}`, name, size: 1 }));
    useTemporary.setState({ on: true });
    show({ createConversation, upload }, "1.39.0");
    act(() => {
      window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: [new File(["x"], "one.txt"), new File(["y"], "two.txt")] }));
    });
    await waitFor(() => expect(upload).toHaveBeenCalledTimes(2));
    expect(createConversation).toHaveBeenCalledTimes(1);
    expect(upload.mock.calls.map((c) => c[2])).toEqual(["temporary:t1", "temporary:t1"]);
    // Turned off, those files are not the next chat's: they leave the box, and the chat made for them ends.
    const deleteConversation = vi.fn(() => Promise.resolve());
    useStore.setState({ api: { ...useStore.getState().api!, deleteConversation } as unknown as ChatApi });
    await screen.findByText("one.txt");
    act(() => setTemporary(false));
    expect(deleteConversation).toHaveBeenCalledWith("temporary:t1");
    expect(screen.queryByText("one.txt")).toBeNull();
  });

  it("asked to (Save Chat), writes what is typed at once, without waiting the 500 ms", async () => {
    const temp = { ...chat, id: "temporary:t1", temporary: true } as unknown as Conversation;
    show({}, "1.41.0", temp);
    type("almost sent");
    act(() => {
      window.dispatchEvent(new Event(FLUSH_DRAFT_EVENT_NAME));
    });
    expect(draftOf("temporary:t1")).toBe("almost sent");
    saveDraft("temporary:t1", "");
  });

  it("a temporary chat is never forked: its «/» has Status, not Fork, and its box is dashed", async () => {
    const temp = { ...chat, id: "temporary:t1", temporary: true, current_message_id: "a1" } as unknown as Conversation;
    const msg = (id: string, role: "user" | "assistant", parent: string | null) =>
      ({ id, conversation_id: temp.id, parent_id: parent, role, status: "done", created_at: 1, updated_at: 1, parts: [{ type: "text", text: "Hi" }], attachments: [] }) as never;
    useStore.setState({ conv: { conversation: temp, messages: { q1: msg("q1", "user", null), a1: msg("a1", "assistant", "q1") } } as never });
    show({}, "1.39.0", temp);
    type("/");
    const list = await screen.findByRole("listbox", { name: "Commands" });
    expect(list.textContent).not.toContain("Fork");
    expect(list.textContent).toContain("Status");
    expect(frame().className).toContain("border-dashed");
  });
});

// The coordinator on 2026-12-06 (6c, 4.14; Giuseppe: «importantissimo»): the level is its own button beside the model,
// one click away, as 0.5's «High ⌄»; the model menu no longer holds it.
describe("the reasoning level's own button beside the model (as 0.5)", () => {
  afterEach(cleanup);
  const lv = (...ids: string[]) => ids.map((id) => ({ id, name: id[0]!.toUpperCase() + id.slice(1) }));
  const heavy = { ...model("qwen3.6:35b-coding", true), slot: "heavy", name: "Inkling 2 Mini", label: "Arc Heavy", quant: "Q8_0", reasoning: lv("low", "medium", "high", "max") } as ModelChoice;
  const vl = { ...model("qwen3-vl:8b", true), name: "Qwen3-VL", reasoning: [] } as ModelChoice;
  const table = { models: { "qwen3.6:35b-coding": { job_default: "medium", levels: [{ id: "low", en: "Low", it: "Basso" }, { id: "medium", en: "Medium", it: "Medio" }, { id: "high", en: "High", it: "Alto" }, { id: "max", en: "Max", it: "Massimo" }] } } };

  function show(m: ModelChoice, reasoning: string | null, levels: unknown = table) {
    const patchConversation = vi.fn(() => Promise.resolve(chat));
    const request = vi.fn(() => Promise.resolve(levels));
    useStore.setState({
      api: { patchConversation, host: () => ({ request }) } as unknown as ChatApi,
      toast: undefined,
      models: { models: [m], default: m.id },
      app: { ...emptyApp(), conversations: { c1: { ...chat, model: m.id, reasoning } } },
    });
    render(
      <Tooltip.Provider>
        <Shown />
      </Tooltip.Provider>,
    );
    return { patchConversation, request };
  }
  const levelButton = () => screen.getByRole("button", { name: /^Reasoning: / });
  const openLevels = async () => {
    const trigger = levelButton();
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    await screen.findByRole("menu");
  };

  it("offers Automatic (Recommended, with what chat and jobs do) then the model's own levels with the line on top, «Much slower» on the top level, the check on the choice; a pick travels in the PATCH", async () => {
    const { patchConversation, request } = show(heavy, "high");
    expect(levelButton().textContent).toBe("High");
    await openLevels();
    expect(await screen.findByText("More reasoning: more thorough answers, but slower")).toBeTruthy();
    await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/reasoning"));
    const rows = () => screen.getAllByRole("menuitemradio");
    expect(rows().map((r) => r.getAttribute("aria-label"))).toEqual(["Automatic", "Low", "Medium", "High", "Max"]);
    // Coordinator 2026-12-05: in chat nothing chosen adapts per message; only jobs use the engine's level.
    await waitFor(() => expect(screen.getByRole("menuitemradio", { name: "Automatic" }).textContent).toContain("In chat it adapts to each message; jobs use Medium"));
    expect(screen.getByRole("menuitemradio", { name: "Automatic" }).textContent).toContain("Recommended");
    expect(screen.getByRole("menuitemradio", { name: "Medium" }).textContent).not.toContain("Recommended");
    expect(screen.getByRole("menuitemradio", { name: "Max" }).textContent).toContain("Much slower");
    expect(screen.getByRole("menuitemradio", { name: "Low" }).textContent).not.toContain("slower");
    expect(screen.getByRole("menuitemradio", { name: "High" }).getAttribute("aria-checked")).toBe("true");
    expect(document.body.textContent).not.toMatch(/usage|cost/i);
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Low" }));
    expect(patchConversation).toHaveBeenCalledWith("c1", { reasoning: "low" });
  });

  it("with nothing chosen the check sits on Automatic, and Automatic sends no level", async () => {
    const { patchConversation } = show(heavy, "low");
    await openLevels();
    fireEvent.click(await screen.findByRole("menuitemradio", { name: "Automatic" }));
    expect(patchConversation).toHaveBeenCalledWith("c1", { reasoning: null });
    cleanup();
    show(heavy, null);
    expect(levelButton().textContent).toBe("Automatic");
    await openLevels();
    await waitFor(() => expect(screen.getByRole("menuitemradio", { name: "Automatic" }).getAttribute("aria-checked")).toBe("true"));
    expect(screen.getByRole("menuitemradio", { name: "Medium" }).getAttribute("aria-checked")).toBe("false");
  });

  it("says the level the chat holds where the engine sets one (0.5.0: Inkling 2 Mini and Qwen3.8 at Medium, Qwen4 at High)", async () => {
    const levels = table.models["qwen3.6:35b-coding"].levels;
    show(heavy, null, { models: { "qwen3.6:35b-coding": { chat_default: "medium", job_default: "medium", levels } } });
    await openLevels();
    await waitFor(() => expect(screen.getByRole("menuitemradio", { name: "Automatic" }).textContent).toContain("Uses Medium in chat and in jobs"));
    cleanup();
    show(heavy, null, { models: { "qwen3.6:35b-coding": { chat_default: "high", job_default: "auto", levels } } });
    await openLevels();
    await waitFor(() => expect(screen.getByRole("menuitemradio", { name: "Automatic" }).textContent).toContain("Uses High in chat"));
    expect(screen.getByRole("menuitemradio", { name: "Automatic" }).textContent).not.toContain("adapts");
  });

  // The coordinator on rc.4 (6c, 050-4.14-level-menu.jpg): 0.5 says under each level what it does («reasons briefly»,
  // «reasons longest») and marks the level the model's chat holds «its default».
  it("says under each level what it does, and «Its default» under the level the model's chat holds", async () => {
    const levels = table.models["qwen3.6:35b-coding"].levels;
    show(heavy, null, { models: { "qwen3.6:35b-coding": { chat_default: "high", job_default: "auto", levels } } });
    await openLevels();
    await waitFor(() => expect(screen.getByRole("menuitemradio", { name: "High" }).textContent).toBe("HighIts default"));
    expect(screen.getByRole("menuitemradio", { name: "Low" }).textContent).toBe("LowReasons briefly");
    expect(screen.getByRole("menuitemradio", { name: "Medium" }).textContent).toBe("MediumReasons at moderate length");
    expect(screen.getByRole("menuitemradio", { name: "Max" }).textContent).toBe("MaxReasons longest · Much slower");
    // The check stays on what is chosen: nothing, so Automatic.
    expect(screen.getByRole("menuitemradio", { name: "Automatic" }).getAttribute("aria-checked")).toBe("true");
  });

  it("a model with no levels has no level button, and the model menu holds no Reasoning row", async () => {
    show(vl, null);
    expect(screen.queryByRole("button", { name: /^Reasoning: / })).toBeNull();
    cleanup();
    show(heavy, "high");
    const trigger = screen.getByRole("button", { name: /^Model: / });
    expect(trigger.textContent).not.toContain("High");
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    await screen.findByRole("menu");
    expect(screen.queryByRole("menuitem", { name: /^Reasoning/ })).toBeNull();
  });
});

describe("the composer's «#» (today's MessageInput.svelte 1516, Commands/Knowledge.svelte; host 1.48.0, which applies it in the turn)", () => {
  afterEach(() => {
    cleanup();
    useStore.setState({ conv: null, settings: undefined, system: undefined });
    useKnowledge.setState({ items: [] });
    saveChips("c1", { files: [], refs: [], skills: [] });
    saveDraft("c1", "");
  });
  const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
  const type = (value: string) => fireEvent.change(box(), { target: { value, selectionStart: value.length } });
  const items = [
    { kind: "collection", id: "kb1", name: "Warehouses", description: "Warehouse codes" },
    { kind: "file", id: "f1", name: "codes.txt", description: "Warehouses" },
  ];
  const onHost = (protocol: string, api: object = {}) => {
    const request = vi.fn((_m: string, path: string) => Promise.resolve(path.startsWith("/knowledge") ? { items } : { fields: [] }));
    setup({ activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), request, ...api } as unknown as Partial<ChatApi>);
    act(() => useStore.setState({ system: { protocol, host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], voice: { dictation: false, speech: false } } as SystemInfo }));
    return request;
  };

  it("lists the knowledge bases and their files the host finds for the letters; picked, one is a chip the send names as the import does", async () => {
    const send = vi.fn(() => Promise.resolve({ user: { id: "u1" }, assistant: { id: "a1" } }));
    const request = onHost("1.48.0", { send });
    type("What codes does #ware");
    const list = await screen.findByRole("listbox", { name: "Knowledge" });
    await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/knowledge?q=ware"));
    await waitFor(() => expect(list.textContent).toBe("CollectionsWarehousesFilescodes.txt"));
    expect(screen.getByRole("option", { name: "codes.txt" }).getAttribute("title")).toBe("Warehouses > File");
    fireEvent.keyDown(box(), { key: "Enter" });
    expect(box().value).toBe("What codes does ");
    expect(screen.getByRole("button", { name: "Remove Warehouses" })).toBeTruthy();
    await waitFor(() => expect(chipsOf("c1").refs).toEqual([{ kind: "collection", id: "kb1", name: "Warehouses", title: "Warehouses" }]));
    type("What codes does #co");
    fireEvent.keyDown(box(), { key: "ArrowDown" });
    fireEvent.keyDown(box(), { key: "Enter" });
    fireEvent.keyDown(box(), { key: "Enter" });
    await waitFor(() =>
      expect(send).toHaveBeenCalledWith(
        "c1",
        expect.objectContaining({ references: [{ kind: "collection", id: "kb1", name: "Warehouses" }, { kind: "file", id: "f1", name: "codes.txt" }] }),
      ),
    );
  });

  it("a typed web address is offered as a web page and attached as «+› Attach a web page» does; a bad one says so", async () => {
    const attachUrl = vi.fn(() => Promise.resolve({ id: "att1", name: "Example Domain", size: 156, media_type: "text/plain" }));
    onHost("1.48.0", { attachUrl });
    type("Read #https://example.com/");
    const row = await screen.findByRole("option", { name: "https://example.com/" });
    expect(row.getAttribute("title")).toBe("Web");
    fireEvent.click(row);
    await waitFor(() => expect(attachUrl).toHaveBeenCalledWith("https://example.com/", "c1"));
    expect(box().value).toBe("Read ");
    await screen.findByRole("button", { name: "Remove Example Domain" });
    type("#https://www.youtube.com/watch?v=x");
    expect((await screen.findByRole("option", { name: "https://www.youtube.com/watch?v=x" })).getAttribute("title")).toBe("YouTube");
    type("#http://");
    fireEvent.keyDown(box(), { key: "Enter" });
    expect(useStore.getState().toast?.text).toBe("Oops! Looks like the URL is invalid. Please double-check and try again.");
    expect(attachUrl).toHaveBeenCalledTimes(1);
  });

  it("from 1.49.0 the chat folders whose name has the letters come first, under «Folders», and are sent by the host's id; 1.48.0 lists none", async () => {
    const send = vi.fn(() => Promise.resolve({ user: { id: "u1" }, assistant: { id: "a1" } }));
    onHost("1.49.0", { send });
    act(() => useStore.setState((s) => ({ app: { ...s.app, folders: { d1: { id: "d1", name: "Warehouse notes", created_at: 1, updated_at: 1, expanded: false }, d2: { id: "d2", name: "Trips", created_at: 1, updated_at: 1, expanded: false } } } })));
    type("#ware");
    const list = await screen.findByRole("listbox", { name: "Knowledge" });
    await waitFor(() => expect(list.textContent).toBe("FoldersWarehouse notesCollectionsWarehousesFilescodes.txt"));
    expect(screen.getByRole("option", { name: "Warehouse notes" }).getAttribute("title")).toBe("Folder");
    fireEvent.keyDown(box(), { key: "Enter" });
    expect(screen.getByRole("button", { name: "Remove Warehouse notes" })).toBeTruthy();
    type("codes?");
    fireEvent.keyDown(box(), { key: "Enter" });
    await waitFor(() => expect(send).toHaveBeenCalledWith("c1", expect.objectContaining({ references: [{ kind: "folder", id: "d1", name: "Warehouse notes" }] })));
    cleanup();
    saveChips("c1", { files: [], refs: [], skills: [] });
    saveDraft("c1", "");
    onHost("1.48.0");
    act(() => useStore.setState((s) => ({ app: { ...s.app, folders: { d1: { id: "d1", name: "Warehouse notes", created_at: 1, updated_at: 1, expanded: false } } } })));
    type("#ware");
    const older = await screen.findByRole("listbox", { name: "Knowledge" });
    await waitFor(() => expect(older.textContent).toBe("CollectionsWarehousesFilescodes.txt"));
  });

  it("a host before 1.48.0, whose turn does not use knowledge, has no «#»: it stays text and nothing is asked", async () => {
    const request = onHost("1.47.1");
    type("#ware");
    await new Promise((r) => setTimeout(r, 250));
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(request).not.toHaveBeenCalledWith("GET", expect.stringMatching(/^\/knowledge/));
  });
});

describe("the composer names the reasoning level and the project as 0.5 does (6c, rc.1 4.14 and 4.15)", () => {
  afterEach(cleanup);
  const lv = (...ids: string[]) => ids.map((id) => ({ id, name: id }));
  const qwen4 = { ...model("qwen4:35b", true), name: "Qwen4 35B", reasoning: lv("off", "low", "high", "xhigh") } as ModelChoice;
  function show(reasoning: string | null, table: unknown = {}) {
    useStore.setState({
      api: { host: () => ({ request: () => Promise.resolve(table) }) } as unknown as ChatApi,
      toast: undefined,
      settings: undefined,
      models: { models: [qwen4], default: "qwen4:35b" },
      app: { ...emptyApp(), conversations: { c1: { ...chat, model: "qwen4:35b", reasoning } } },
    });
    render(
      <Tooltip.Provider>
        <Shown />
      </Tooltip.Provider>,
    );
    return () => screen.getByRole("button", { name: /^Reasoning: / });
  }

  it("shows the level chosen for the chat beside the model", () => {
    expect(show("xhigh")().textContent).toBe("Extra high");
  });

  it("with nothing chosen shows the level the model's chat holds, else Automatic", async () => {
    const table = { models: { "qwen4:35b": { chat_default: "high", levels: [{ id: "high", en: "High", it: "Alto" }] } } };
    const level = show(null, table);
    await waitFor(() => expect(level().textContent).toBe("High"));
    expect(level().getAttribute("aria-label")).toBe("Reasoning: High");
    cleanup();
    expect(show(null)().textContent).toBe("Automatic");
  });

  // The coordinator on rc.3: with Auto the button's text («Auto · Arc Heavy · Qwen4 35B Q8») took the row and the
  // level could not be seen. The button shows the model's own name; its accessible name keeps the whole line.
  it("with Auto shows the model's own name and the level; the slot's words stay in its accessible name", () => {
    const slotted = { ...qwen4, label: "Arc Heavy", quant: "Q8_0" } as ModelChoice;
    useStore.setState({
      api: { host: () => ({ request: () => Promise.resolve({}) }) } as unknown as ChatApi,
      toast: undefined,
      settings: undefined,
      models: { models: [slotted], default: "qwen4:35b" },
      app: { ...emptyApp(), conversations: { c1: { ...chat, model: null, reasoning: null } } },
    });
    render(
      <Tooltip.Provider>
        <Shown />
      </Tooltip.Provider>,
    );
    const trigger = screen.getByRole("button", { name: "Model: Auto · Arc Heavy · Qwen4 35B Q8" });
    expect(trigger.textContent).toBe("Auto · Qwen4 35B Q8");
    expect(screen.getByRole("button", { name: "Reasoning: Automatic" }).textContent).toBe("Automatic");
    expect(trigger.getAttribute("title")).toBe("Auto · Arc Heavy · Qwen4 35B Q8");
  });

  it("labels the project chip «Auto · Project» until a project is chosen", () => {
    show(null);
    expect(screen.getByLabelText("Project: Auto").textContent).toContain("Auto · Project");
  });
});

describe("native Attach Files", () => {
  afterEach(() => {
    cleanup();
    saveChips("c1", { files: [], refs: [] });
  });

  it("requests the composer's picker without passing paths from the shell", () => {
    const shell = readFileSync(join(import.meta.dirname, "../../../shell/app/src/main.rs"), "utf8");
    const action = shell.split("Action::AttachFiles =>")[1]?.split("Action::")[0];
    expect(action).toContain('"earendel:pick-files"');
    expect(action).not.toContain("pick_files");
  });

  it("offers a real click when WebKit ignores the menu click, then uploads each selected file once", async () => {
    const upload = vi.fn((f: File) => Promise.resolve({ id: f.name, name: f.name, size: f.size }));
    setup({ upload } as unknown as Partial<ChatApi>);
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    const click = vi.spyOn(input, "click").mockImplementation(() => {});
    act(() => void window.dispatchEvent(new CustomEvent("earendel:pick-files")));
    expect(click).toHaveBeenCalledOnce();
    expect(upload).not.toHaveBeenCalled();
    fireEvent.click(await screen.findByRole("menuitem", { name: "Upload files from this Mac" }));
    expect(click).toHaveBeenCalledTimes(2);
    const files = [new File(["A"], "first.txt"), new File(["B"], "second.txt")];
    fireEvent.change(input, { target: { files } });
    await waitFor(() => expect(upload).toHaveBeenCalledTimes(2));
    expect(upload.mock.calls).toEqual(files.map((file) => [file, file.name, "c1"]));
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("closes the fallback on picker cancellation and never treats path strings as files", async () => {
    const upload = vi.fn();
    setup({ upload });
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    vi.spyOn(input, "click").mockImplementation(() => { throw new DOMException("Blocked", "NotAllowedError"); });
    act(() => void window.dispatchEvent(new CustomEvent("earendel:pick-files")));
    await screen.findByRole("menuitem", { name: "Upload files from this Mac" });
    fireEvent(input, new Event("cancel"));
    expect(screen.queryByRole("menu")).toBeNull();
    await act(async () => {
      window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: { paths: ["/private/example"] } }));
      window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: ["/private/example"] }));
    });
    expect(upload).not.toHaveBeenCalled();
  });
});

describe("a picture's chip in the composer (6c, rc.1 4.2)", () => {
  afterEach(cleanup);

  it("shows the picture once it is uploaded; another file keeps the clip", async () => {
    const upload = vi.fn((f: File) => Promise.resolve({ id: f.name === "shapes.png" ? "a1" : "a2", name: f.name, media_type: f.type, size: f.size }));
    setup({ upload, contentUrl: (id: string) => `/content/${id}` } as unknown as Partial<ChatApi>);
    const files = [new File(["x"], "shapes.png", { type: "image/png" }), new File(["y"], "notes.txt", { type: "text/plain" })];
    act(() => void window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: files })));
    await waitFor(() => expect(upload).toHaveBeenCalledTimes(2));
    const shapes = await screen.findByTitle("shapes.png");
    await waitFor(() => expect(shapes.querySelector("img")?.getAttribute("src")).toBe("/content/a1"));
    expect((await screen.findByTitle("notes.txt")).querySelector("img")).toBeNull();
  });
});

describe("Esc while Arc answers (B7)", () => {
  afterEach(cleanup);
  // Another test's chips or draft for c1 would show here.
  beforeEach(() => {
    saveChips("c1", { files: [], refs: [], skills: [] });
    saveDraft("c1", "");
  });
  const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
  const type = (value: string) => fireEvent.change(box(), { target: { value, selectionStart: value.length } });
  const answering = (stop: () => Promise<unknown>) => {
    setup({ stop, activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), request: () => Promise.resolve({ fields: [] }) } as unknown as Partial<ChatApi>);
    act(() => useStore.setState((s) => ({ app: { ...s.app, running: { c1: ["a1"] } } })));
  };

  it("stops the answer with a draft in the box too, as Open WebUI's Esc did, and keeps the draft", () => {
    // Open WebUI 0.11.4 (0.5's chat) MessageInput.svelte: Escape in the message box calls stopResponse(), text or not.
    const stop = vi.fn(() => Promise.resolve());
    answering(stop);
    type("and then");
    fireEvent.keyDown(box(), { key: "Escape" });
    expect(stop).toHaveBeenCalledOnce();
    expect(box().value).toBe("and then");
  });

  it("stops a running project job with a draft in the box, and keeps the draft", () => {
    // A job alone (its answer has started it, nothing streams): the stop the box's Esc sends is the
    // conversation's, which ends the job (host test chat_stop_job.rs).
    const stop = vi.fn(() => Promise.resolve());
    setup({ stop, activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }), request: () => Promise.resolve({ fields: [] }) } as unknown as Partial<ChatApi>);
    const job = { id: "j1", conversation_id: "c1", message_id: "a1", request: "Make a long list of parts.", project: "parts", status: "running", started_at: 1, steps: [], changes: [] };
    act(() => useStore.setState((s) => ({ app: { ...s.app, running: {}, jobs: { j1: job } } }) as never));
    type("and then add a README");
    fireEvent.keyDown(box(), { key: "Escape" });
    expect(stop).toHaveBeenCalledOnce();
    expect(stop).toHaveBeenCalledWith("c1", expect.anything());
    expect(box().value).toBe("and then add a README");
  });

  it("first closes an open «/» list, without stopping", async () => {
    const stop = vi.fn(() => Promise.resolve());
    answering(stop);
    type("/");
    await screen.findByRole("listbox", { name: "Commands" });
    fireEvent.keyDown(box(), { key: "Escape" });
    expect(screen.queryByRole("listbox", { name: "Commands" })).toBeNull();
    expect(stop).not.toHaveBeenCalled();
  });
});
