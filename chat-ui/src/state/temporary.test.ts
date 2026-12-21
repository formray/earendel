import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation } from "@/contract";
import { matchingCommands } from "./commands";
import { clearDraftChoice, useDraftChoice } from "./choice";
import { chipsOf, draftKey, draftOf, saveChips, saveDraft } from "./drafts";
import { newChatIn } from "./projects";
import { currentRoute, navigate } from "./route";
import { ApiError } from "@/api/client";
import { openConversation, useStore } from "./store";
import { submit } from "./submit";
import { getTabs, reconcile, setTabs } from "./tabs";
import { endAllOnLeave, endUnshown, ensureTemporaryId, isTemporary, movePendingDraft, pruneGoneTemporaries, saveTemporary, setTemporary, temporaryGone, temporarySaved, useTemporary } from "./temporary";

const made = (id = "temporary:t1") => ({ id, title: "", created_at: 1, updated_at: 1, pinned: false, archived: false, seq: 0, temporary: true }) as unknown as Conversation;

function host() {
  const createConversation = vi.fn((_c: unknown) => Promise.resolve(made()));
  const deleteConversation = vi.fn((_id: string) => Promise.resolve());
  const patchConversation = vi.fn((_id: string, _p: unknown) => Promise.resolve({}));
  const send = vi.fn((_id: string, _m: unknown) => Promise.resolve({ message_id: "m1" }));
  useStore.setState({
    api: { createConversation, deleteConversation, patchConversation, send, base: "http://host/chat/v1", endpoint: { base: "http://host/chat/v1", token: "tok" } } as unknown as ChatApi,
    models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
  } as never);
  return { createConversation, deleteConversation, patchConversation, send };
}

describe("a temporary chat (host 1.39.0, protocol §4.7)", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => {
    useTemporary.setState({ on: false, pending: {}, live: {} });
    clearDraftChoice();
    navigate(null);
    vi.unstubAllGlobals();
  });

  it("its address carries the id as typed or encoded", () => {
    location.hash = "#/c/temporary:abc_1";
    expect(currentRoute()).toBe("temporary:abc_1");
    location.hash = "#/c/temporary%3Aabc_1";
    expect(currentRoute()).toBe("temporary:abc_1");
    location.hash = "#/c/plain-id";
    expect(currentRoute()).toBe("plain-id");
    expect(isTemporary(made())).toBe(true);
  });

  it("/temporary is offered on a new chat only, before Fork and Status, as today's list", () => {
    expect(matchingCommands("", { temporary: true, fork: false, status: false })).toEqual(["temporary", "model", "settings"]);
    expect(matchingCommands("t", { temporary: true, fork: false, status: false })).toEqual(["temporary"]);
    expect(matchingCommands("t", { fork: false, status: false })).toEqual([]);
  });

  it("files attached at the same time make one chat, with the new chat's model and project", async () => {
    const h = host();
    useDraftChoice.setState({ model: "light", reasoning: null, project: "/p" });
    const ids = await Promise.all([ensureTemporaryId(), ensureTemporaryId(), ensureTemporaryId()]);
    expect(ids).toEqual(["temporary:t1", "temporary:t1", "temporary:t1"]);
    expect(h.createConversation).toHaveBeenCalledTimes(1);
    expect(h.createConversation).toHaveBeenCalledWith(expect.objectContaining({ temporary: true, model: "light", project: "/p" }));
    expect(useTemporary.getState().pending[draftKey(null, "/p")!]).toEqual({ id: "temporary:t1", project: "/p" });
  });

  it("keeps a temporary upload with its project, even across a switch while creating the chat", async () => {
    const h = host();
    h.createConversation.mockResolvedValueOnce(made("temporary:a")).mockResolvedValueOnce(made("temporary:b"));
    setTemporary(true);
    newChatIn("project-a");
    const a = ensureTemporaryId();
    newChatIn("project-b");
    const b = ensureTemporaryId();
    expect(await Promise.all([a, b])).toEqual(["temporary:a", "temporary:b"]);
    const keyA = draftKey(null, "project-a");
    const keyB = draftKey(null, "project-b");
    const file = { id: "a", name: "a.txt", size: 2 };
    saveChips(keyA, { files: [file], refs: [], web: false });
    saveChips(keyB, { files: [{ ...file, id: "b" }], refs: [] });
    saveChips(null, { files: [{ ...file, id: "saved" }], refs: [] });
    endUnshown([null]);
    expect(h.deleteConversation).not.toHaveBeenCalled();
    newChatIn("project-a");
    expect(await ensureTemporaryId()).toBe("temporary:a");
    setTemporary(false);
    expect(h.deleteConversation.mock.calls.flat().sort()).toEqual(["temporary:a", "temporary:b"]);
    expect(chipsOf(keyA)).toEqual({ files: [], refs: [], web: false });
    expect(chipsOf(keyB).files).toEqual([]);
    expect(chipsOf(null).files[0]?.id).toBe("saved");
  });

  it("the send of a new chat with the switch on goes to the temporary chat, with the project chosen since", async () => {
    const h = host();
    useTemporary.setState({ on: true });
    useDraftChoice.setState({ model: "light", reasoning: null, project: null });
    await ensureTemporaryId();
    expect(movePendingDraft(null, "/q")).toBe(true);
    useDraftChoice.setState({ project: "/q" });
    const r = await submit(null, { text: "Hello" });
    expect(r.conversationId).toBe("temporary:t1");
    expect(h.createConversation).toHaveBeenCalledTimes(1);
    expect(h.patchConversation).toHaveBeenCalledWith("temporary:t1", { project: "/q" });
    expect(h.send).toHaveBeenCalledWith("temporary:t1", expect.objectContaining({ text: "Hello" }));
    expect(currentRoute()).toBe("temporary:t1");
    // Sent: it is the chat on screen now, no longer the new chat's; the switch stays on for the next new chat.
    expect(useTemporary.getState().pending).toEqual({});
    expect(useTemporary.getState().on).toBe(true);
  });

  it("with the switch off the new chat is a saved one", async () => {
    const h = host();
    await submit(null, { text: "Hello" });
    expect(h.createConversation).toHaveBeenCalledWith(expect.not.objectContaining({ temporary: true }));
  });

  it("turning the switch off ends the chat made for files not yet sent", async () => {
    const h = host();
    useTemporary.setState({ on: true });
    await ensureTemporaryId();
    setTemporary(false);
    expect(h.deleteConversation).toHaveBeenCalledWith("temporary:t1");
    expect(useTemporary.getState()).toMatchObject({ on: false, pending: {}, live: {} });
  });

  it("files uploaded for the new chat's temporary chat leave the new chat's draft when that chat ends (switch off, page gone)", async () => {
    host();
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(null, { status: 204 }))));
    const files = [{ id: "f1", name: "x.txt", size: 1 }];
    useTemporary.setState({ on: true });
    await ensureTemporaryId();
    saveChips(null, { files, refs: [] });
    saveDraft(null, "typed");
    setTemporary(false);
    expect(chipsOf(null).files).toEqual([]);
    expect(draftOf(null)).toBe("typed");
    useTemporary.setState({ on: true, pending: { "": { id: "temporary:t2", project: null } } });
    saveChips(null, { files, refs: [] });
    endAllOnLeave();
    expect(chipsOf(null).files).toEqual([]);
  });

  it("a chat no tab shows ends, with its unsent text and files; one shown, and the new chat's, stay", () => {
    const h = host();
    useTemporary.setState({ live: { "temporary:a": "A", "temporary:b": "B", "temporary:c": "" }, pending: { "": { id: "temporary:c", project: null } } });
    saveDraft("temporary:a", "unsent");
    saveChips("temporary:a", { files: [{ id: "f1", name: "x.txt", size: 1 }], refs: [] });
    endUnshown(["temporary:b", null]);
    expect(h.deleteConversation.mock.calls).toEqual([["temporary:a"]]);
    expect(Object.keys(useTemporary.getState().live)).toEqual(["temporary:b", "temporary:c"]);
    expect(draftOf("temporary:a")).toBe("");
    expect(chipsOf("temporary:a").files).toEqual([]);
  });

  it("temporary chats keep their tabs, though no list has them: this page's and another window's (the tabs are the host's)", () => {
    const tabs = { ids: ["temporary:a", "gone", "temporary:other-window", null], active: 3 };
    expect(reconcile(tabs, {}, null, { "temporary:a": "A" }).ids).toEqual(["temporary:a", "temporary:other-window", null]);
  });

  it("after a start, a tab whose temporary chat the host no longer has leaves; one it still has stays", async () => {
    host();
    const snapshot = vi.fn((id: string) => (id === "temporary:alive" ? Promise.resolve({}) : Promise.reject(new ApiError(404, "not_found", "gone"))));
    useStore.setState({ api: { ...useStore.getState().api!, snapshot } as unknown as ChatApi });
    setTabs({ ids: ["c1", "temporary:gone", "temporary:alive", "temporary:mine"], active: 0 });
    useTemporary.setState({ live: { "temporary:mine": "" } });
    await pruneGoneTemporaries();
    expect(getTabs().ids).toEqual(["c1", "temporary:alive", "temporary:mine"]);
    expect(snapshot).toHaveBeenCalledTimes(2);
  });

  it("when the page goes every one of them ends, with a request that outlives the page and carries the token", () => {
    host();
    const fetch = vi.fn(() => Promise.resolve(new Response(null, { status: 204 })));
    vi.stubGlobal("fetch", fetch);
    useTemporary.setState({ live: { "temporary:a": "" }, pending: { "": { id: "temporary:b", project: null } } });
    endAllOnLeave();
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(fetch).toHaveBeenCalledWith("http://host/chat/v1/conversations/temporary%3Aa", expect.objectContaining({ method: "DELETE", keepalive: true, headers: { Authorization: "Bearer tok" } }));
  });

  it("one the host no longer has (a restart, a reload) leaves its tab for a new chat", () => {
    setTabs({ ids: ["c1", "temporary:a"], active: 1 });
    navigate("temporary:a");
    useTemporary.setState({ live: { "temporary:a": "" } });
    temporaryGone("temporary:a");
    expect(getTabs().ids).toEqual(["c1"]);
    expect(useTemporary.getState().live).toEqual({});
    expect(currentRoute()).toBeNull();
  });
  it("Save Chat (1.41.0) makes it a saved chat: the tab, the list and the unsent text follow, no DELETE, the switch goes off", async () => {
    const h = host();
    const saved = { ...made("c9"), temporary: undefined, title: "Hello" };
    const request = vi.fn((_m: string, _p: string, _b?: unknown) => Promise.resolve(saved));
    useStore.setState({ api: { ...useStore.getState().api!, request } as unknown as ChatApi, toast: undefined });
    setTabs({ ids: ["c1", "temporary:t1"], active: 1 });
    navigate("temporary:t1");
    useTemporary.setState({ on: true, live: { "temporary:t1": "Hello" } });
    saveDraft("temporary:t1", "unsent words");
    saveChips("temporary:t1", { files: [{ id: "f1", name: "x.txt", size: 1 }], refs: [{ conversation_id: "c1", title: "Greeter" }] });
    await saveTemporary("temporary:t1");
    expect(request).toHaveBeenCalledWith("POST", "/conversations/temporary:t1/save", { id: expect.any(String) });
    expect(getTabs().ids).toEqual(["c1", "c9"]);
    expect(useStore.getState().app.conversations.c9?.title).toBe("Hello");
    expect(useTemporary.getState()).toMatchObject({ on: false, live: {} });
    expect(useStore.getState().toast?.text).toBe("Conversation saved successfully");
    // Before the saved chat's composer reads it; its unsent files were the temporary chat's and stay behind.
    expect(draftOf("c9")).toBe("unsent words");
    expect(chipsOf("c9")).toEqual({ files: [], refs: [{ conversation_id: "c1", title: "Greeter" }] });
    window.dispatchEvent(new HashChangeEvent("hashchange"));
    await vi.waitFor(() => expect(draftOf("temporary:t1")).toBe(""));
    expect(currentRoute()).toBe("c9");
    endUnshown(getTabs().ids);
    expect(h.deleteConversation).not.toHaveBeenCalled();
  });

  it("saved from another page: its stream's last event (conversation.saved, 1.41.0) opens the saved chat here, with its tab and unsent text, and never asks the temporary id again", async () => {
    const h = host();
    const saved = { ...made("c9"), temporary: undefined, title: "Hello" };
    const sse = (text: string) => new Response(new ReadableStream({ start: (c) => (c.enqueue(new TextEncoder().encode(text)), c.close()) }), { status: 200, headers: { "Content-Type": "text/event-stream" } });
    const streams: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (url: string) => {
        streams.push(decodeURIComponent(url));
        if (url.includes("temporary")) return sse(`id: 1\nevent: conversation.saved\ndata: ${JSON.stringify({ seq: 1, type: "conversation.saved", at: 2, conversation_id: "temporary:t1", data: { id: "temporary:t1", conversation: saved } })}\n\n`);
        return new Response(new ReadableStream({ start: () => undefined }), { status: 200, headers: { "Content-Type": "text/event-stream" } });
      }),
    );
    const snapshot = vi.fn((id: string) => Promise.resolve({ conversation: id === "c9" ? saved : made(), messages: [], jobs: [], approvals: [], seq: 0 }));
    const approvals = vi.fn(() => Promise.resolve({ approvals: [] }));
    useStore.setState({ api: { ...useStore.getState().api!, snapshot, approvals } as unknown as ChatApi, toast: undefined });
    setTabs({ ids: ["c1", "temporary:t1"], active: 1 });
    navigate("temporary:t1");
    useTemporary.setState({ live: { "temporary:t1": "Hello" } });
    saveDraft("temporary:t1", "unsent words");
    await openConversation("temporary:t1");
    await vi.waitFor(() => expect(currentRoute()).toBe("c9"));
    expect(getTabs().ids).toEqual(["c1", "c9"]);
    expect(useStore.getState().app.conversations.c9?.title).toBe("Hello");
    expect(useTemporary.getState().live).toEqual({});
    expect(draftOf("c9")).toBe("unsent words");
    // No toast here (the page that saved it says so), no DELETE, and the temporary id is not read again.
    expect(useStore.getState().toast).toBeUndefined();
    endUnshown(getTabs().ids);
    expect(h.deleteConversation).not.toHaveBeenCalled();
    await new Promise((r) => setTimeout(r, 50));
    expect(streams.filter((u) => u.includes("temporary")).length).toBe(1);
    await openConversation(null);
  });

  it("Save Chat here whose own stream event comes first: moved once, its references kept, still said", async () => {
    host();
    const saved = { ...made("c9"), temporary: undefined, title: "Hello" };
    let answer: (c: unknown) => void = () => undefined;
    const request = vi.fn(() => new Promise((r) => (answer = r)));
    useStore.setState({ api: { ...useStore.getState().api!, request } as unknown as ChatApi, toast: undefined });
    setTabs({ ids: ["temporary:t1"], active: 0 });
    navigate("temporary:t1");
    useTemporary.setState({ live: { "temporary:t1": "" } });
    saveChips("temporary:t1", { files: [], refs: [{ conversation_id: "c1", title: "Greeter" }] });
    const saving = saveTemporary("temporary:t1");
    temporarySaved("temporary:t1", saved as Conversation);
    answer(saved);
    await saving;
    expect(getTabs().ids).toEqual(["c9"]);
    expect(currentRoute()).toBe("c9");
    expect(chipsOf("c9").refs).toEqual([{ conversation_id: "c1", title: "Greeter" }]);
    expect(useStore.getState().toast?.text).toBe("Conversation saved successfully");
  });

  it("a Save Chat the host refuses (it is still answering) says why, and the chat stays temporary", async () => {
    const request = vi.fn(() => Promise.reject(new ApiError(409, "busy", "The chat is still answering.")));
    host();
    useStore.setState({ api: { ...useStore.getState().api!, request } as unknown as ChatApi, toast: undefined });
    useTemporary.setState({ live: { "temporary:t1": "" } });
    await saveTemporary("temporary:t1");
    expect(useStore.getState().toast?.text).toMatch(/^Failed to save conversation: /);
    expect(useTemporary.getState().live).toEqual({ "temporary:t1": "" });
  });
});
