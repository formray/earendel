import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import type { Conversation, SystemInfo } from "@/contract";
import { emptyApp } from "@/state/app";
import { applyDraftVariables, formOf, useChatVariableFields, useDraftVariables, useVariableFields, type VariableField } from "@/state/chatVariables";
import { useStore } from "@/state/store";

const sent: string[] = [];
vi.mock("@/state/submit", () => ({ submit: (_c: unknown, out: { text: string }) => (sent.push(out.text), Promise.resolve({ conversationId: "c1" })) }));
const { Composer } = await import("./Composer");

const system = (protocol: string) => ({ protocol, host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], voice: { dictation: false, speech: false } }) as SystemInfo;
const chat = (variables: Record<string, unknown> = {}) => ({ id: "c1", title: "Letters", created_at: 1, updated_at: 1, pinned: false, archived: false, seq: 1, model: "light", variables }) as unknown as Conversation;
const word: VariableField = { key: "word", type: "select", required: false, label: "Word", options: ["SHORT", "LONG"] };
const signature: VariableField = { key: "signature", type: "text", required: false };

let showNew = false;
function Shown() {
  const c = useStore((s) => s.app.conversations.c1 ?? null);
  return <Composer conversation={showNew ? null : c} />;
}

/** The composer's own reads (its git row's status) left out: only the variable-fields requests. */
const fieldCalls = (request: { mock: { calls: unknown[][] } }) => request.mock.calls.filter(([, path]) => /\/variable-fields(\?|$)/.test(String(path)));

function show(fields: VariableField[] | Error, conv = chat(), protocol = "1.34.0", refuse = false) {
  const request = vi.fn((_m: string, path: string) =>
    !/\/variable-fields(\?|$)/.test(path) ? Promise.resolve({}) : fields instanceof Error ? Promise.reject(fields) : Promise.resolve({ fields }),
  );
  const patchConversation = vi.fn(() => (refuse ? Promise.reject(new Error("disk full")) : Promise.resolve({})));
  useVariableFields.setState({ key: "", fields: [] });
  useStore.setState({
    api: { request, patchConversation, activity: () => Promise.resolve(), host: () => ({ request: () => Promise.resolve() }) } as unknown as ChatApi,
    toast: undefined,
    system: system(protocol),
    models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
    app: { ...emptyApp(), conversations: { c1: conv } },
    conv: { conversation: conv, messages: {} },
  } as never);
  render(
    <Tooltip.Provider>
      <Shown />
    </Tooltip.Provider>,
  );
  return { request, patchConversation };
}
const type = (text: string) => fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: text } });
const send = () => fireEvent.keyDown(screen.getByRole("textbox", { name: "Message" }), { key: "Enter" });

describe("today's form rules (Chat.svelte, getChatVariablesForm)", () => {
  it("starts each field from the chat's value, else its default, else empty", () => {
    const f = formOf([{ ...word, default: "SHORT" }, signature], { signature: "Ada" });
    expect(f.start).toEqual({ word: "SHORT", signature: "Ada" });
    expect(f.waits).toBe(false);
  });

  it("waits when no field has a value or a default, or a required one has neither", () => {
    expect(formOf([word, signature], {}).waits).toBe(true);
    expect(formOf([word, signature], { word: "LONG" }).waits).toBe(false);
    expect(formOf([word, { ...signature, required: true }], { word: "LONG" }).waits).toBe(true);
    expect(formOf([], {}).waits).toBe(false);
  });
});

describe("a chat's variables in the composer (protocol 1.34.0)", () => {
  afterEach(() => {
    cleanup();
    sent.length = 0;
    showNew = false;
    useDraftVariables.setState({ values: {} });
  });

  it("is offered only where the chat's prompt defines fields, on a host that has them", async () => {
    const { request } = show([word]);
    await screen.findByRole("button", { name: "Chat variables" });
    expect(request).toHaveBeenCalledWith("GET", "/conversations/c1/variable-fields");
    cleanup();
    show([]);
    await waitFor(() => expect(screen.queryByRole("button", { name: "Chat variables" })).toBeNull());
    cleanup();
    const old = show([word], chat(), "1.33.0");
    await act(() => Promise.resolve());
    expect(screen.queryByRole("button", { name: "Chat variables" })).toBeNull();
    expect(fieldCalls(old.request)).toEqual([]);
  });

  it("reading the fields before they come gives React the same empty list each time (no uncached-snapshot warning)", () => {
    useStore.setState({ system: system("1.34.0"), api: { request: () => new Promise(() => undefined) } as unknown as ChatApi } as never);
    useVariableFields.setState({ key: "", fields: [] });
    // Two readers: the store holds the second chat's key, so the first reads fields that are not its own.
    const other = { ...chat(), id: "c2" } as Conversation;
    const { result, rerender } = renderHook(() => [useChatVariableFields(chat(), "light"), useChatVariableFields(other, "light")]);
    const first = result.current[0];
    rerender();
    expect(result.current[0]).toEqual([]);
    expect(result.current[0]).toBe(first);
  });

  it("a host without the route (404) leaves the form out, with no toast and no error", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    try {
      const { request } = show(new ApiError(404, "not_found", "no such route"));
      await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/conversations/c1/variable-fields"));
      await act(() => Promise.resolve());
      expect(screen.queryByRole("button", { name: "Chat variables" })).toBeNull();
      expect(useStore.getState().toast).toBeUndefined();
      expect(error).not.toHaveBeenCalled();
      // Send goes as on a chat without variables.
      type("Hello");
      send();
      await waitFor(() => expect(sent).toEqual(["Hello"]));
    } finally {
      error.mockRestore();
    }
  });

  it("with nothing filled in, Send opens the form first; Save keeps every value and the next Send goes", async () => {
    const { patchConversation } = show([word, signature]);
    await screen.findByRole("button", { name: "Chat variables" });
    type("Write the letter.");
    send();
    const form = await screen.findByRole("dialog", { name: "Chat variables" });
    expect(sent).toEqual([]);
    fireEvent.change(within(form).getByLabelText("Word"), { target: { value: "LONG" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(patchConversation).toHaveBeenCalledWith("c1", { variables: { word: "LONG", signature: "" } }));
    expect(screen.queryByRole("dialog")).toBeNull();
    send();
    await waitFor(() => expect(sent).toEqual(["Write the letter."]));
  });

  it("the button opens the form with the chat's values, saved over the others it keeps", async () => {
    // A multi-line field (today's textarea, any other type): Windows line ends are saved as \n, as today.
    const { patchConversation } = show([word, { ...signature, type: "textarea" }], chat({ word: "SHORT", other: 7 }));
    fireEvent.click(await screen.findByRole("button", { name: "Chat variables" }));
    const form = await screen.findByRole("dialog", { name: "Chat variables" });
    expect((within(form).getByLabelText("Word") as HTMLSelectElement).value).toBe("SHORT");
    fireEvent.change(within(form).getByLabelText("signature"), { target: { value: "Ada\r\nRossi" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(patchConversation).toHaveBeenCalledWith("c1", { variables: { word: "SHORT", other: 7, signature: "Ada\nRossi" } }));
  });

  it("a save the host refuses is put back, and says why", async () => {
    show([word], chat({ word: "SHORT" }), "1.34.0", true);
    fireEvent.click(await screen.findByRole("button", { name: "Chat variables" }));
    const form = await screen.findByRole("dialog", { name: "Chat variables" });
    fireEvent.change(within(form).getByLabelText("Word"), { target: { value: "LONG" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("Failed to save chat variables: disk full"));
    expect((useStore.getState().conv!.conversation as unknown as { variables: object }).variables).toEqual({ word: "SHORT" });
  });

  it("a new chat reads the fields of the model it will use; its values wait in a draft for the chat its first Send creates", async () => {
    showNew = true;
    const { request } = show([word]);
    await screen.findByRole("button", { name: "Chat variables" });
    // The model the new chat will use (here the default, «light»): its own prompt holds the fields (host 1aeb8d1f2).
    expect(request).toHaveBeenCalledWith("GET", "/variable-fields?model=light");
    type("Write the letter.");
    send();
    const form = await screen.findByRole("dialog", { name: "Chat variables" });
    expect(sent).toEqual([]);
    fireEvent.change(within(form).getByLabelText("Word"), { target: { value: "LONG" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(useDraftVariables.getState().values).toEqual({ word: "LONG" }));
    send();
    await waitFor(() => expect(sent).toEqual(["Write the letter."]));
  });

  it("asks again when the chat's model changes: today's form follows the selected model (Chat.svelte 640-689)", async () => {
    const { request } = show([word]);
    await screen.findByRole("button", { name: "Chat variables" });
    expect(fieldCalls(request)).toHaveLength(1);
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { c1: { ...s.app.conversations.c1!, model: "medium" } } } })));
    await waitFor(() => expect(fieldCalls(request)).toHaveLength(2));
    expect(fieldCalls(request).at(-1)).toEqual(["GET", "/conversations/c1/variable-fields"]);
  });

  it("the new chat gets the draft's values before its first turn, and the draft is emptied", async () => {
    const patchConversation = vi.fn(() => Promise.resolve({}));
    useStore.setState({ api: { patchConversation } as unknown as ChatApi });
    useDraftVariables.setState({ values: { word: "LONG" } });
    await applyDraftVariables("c9");
    expect(patchConversation).toHaveBeenCalledWith("c9", { variables: { word: "LONG" } });
    expect(useDraftVariables.getState().values).toEqual({});
    await applyDraftVariables("c10");
    expect(patchConversation).toHaveBeenCalledTimes(1);
  });
});
