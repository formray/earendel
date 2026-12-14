import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, SystemInfo } from "@/contract";
import { emptyApp } from "@/state/app";
import { useStore } from "@/state/store";
import { ChatControls, controlsOf } from "./ChatControls";

const system = (protocol: string) => ({ protocol, host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], voice: { dictation: false, speech: false } }) as SystemInfo;
const chat = (over: Record<string, unknown> = {}) => ({ id: "c1", title: "Units", created_at: 1, updated_at: 1, pinned: false, archived: false, seq: 1, system_prompt: "", params: { seed: 7 }, ...over }) as unknown as Conversation;

function show(protocol = "1.31.0", conv = chat(), refuse = false) {
  const patchConversation = vi.fn((_id: string, _p: Record<string, unknown>) => (refuse ? Promise.reject(new Error("bad params")) : Promise.resolve(conv)));
  const app = emptyApp();
  useStore.setState({ system: system(protocol), api: { patchConversation } as unknown as ChatApi, toast: undefined, app: { ...app, conversations: { c1: conv } }, conv: { conversation: conv, messages: {} } } as never);
  const View = () => <ChatControls conversation={useStore((s) => s.conv!.conversation)} />;
  render(
    <Tooltip.Provider>
      <View />
    </Tooltip.Provider>,
  );
  return patchConversation;
}
const held = () => controlsOf(useStore.getState().conv!.conversation);
const open = () => {
  fireEvent.click(screen.getByRole("button", { name: /^Controls/ }));
  return screen.getByRole("dialog", { name: "Controls" });
};

describe("a chat's own Controls (today's Top bar › Controls, host 1.31.0)", () => {
  afterEach(cleanup);

  it("is not offered by a host that does not keep a chat's own values", () => {
    show("1.30.0");
    expect(screen.queryByRole("button", { name: /^Controls/ })).toBeNull();
  });

  it("the button says how many values the chat sets", () => {
    show("1.31.0", chat({ system_prompt: "Answer in metric.", params: { seed: 7, temperature: 0.2, stop: [] } }));
    expect(screen.getByRole("button", { name: "Controls · 3 set for this chat" })).toBeTruthy();
  });

  it("the system prompt is saved for this chat when the field is left, and a blank one clears it", async () => {
    const patch = show();
    const panel = open();
    const field = within(panel).getByRole("textbox", { name: "This chat’s system prompt" });
    fireEvent.change(field, { target: { value: "Answer in metric units." } });
    fireEvent.blur(field);
    await waitFor(() => expect(patch).toHaveBeenCalledWith("c1", { system_prompt: "Answer in metric units." }));
    expect(held().system).toBe("Answer in metric units.");
    fireEvent.change(field, { target: { value: "   " } });
    fireEvent.blur(field);
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith("c1", { system_prompt: null }));
    expect(held().system).toBe("");
  });

  it("a parameter sends the chat's whole set, the values it already had kept; Default leaves the key out", async () => {
    const patch = show();
    const panel = open();
    const temperature = within(panel).getByRole("radiogroup", { name: "Temperature: default or custom" });
    fireEvent.click(within(temperature).getByRole("radio", { name: "Custom" }));
    await waitFor(() => expect(patch).toHaveBeenCalled());
    expect(patch.mock.calls.at(-1)![1]).toEqual({ params: { seed: 7, temperature: 0.8 } });
    const seed = within(panel).getByRole("radiogroup", { name: "Seed: default or custom" });
    fireEvent.click(within(seed).getByRole("radio", { name: "Default" }));
    await waitFor(() => expect(patch.mock.calls.at(-1)![1]).toEqual({ params: { temperature: 0.8 } }));
    expect(held().params).toEqual({ temperature: 0.8 });
  });

  it("Escape closes the panel and keeps what was typed in the field still being edited", async () => {
    const patch = show();
    const panel = open();
    const field = within(panel).getByRole("textbox", { name: "This chat’s system prompt" });
    field.focus();
    fireEvent.change(field, { target: { value: "Answer in metric units." } });
    fireEvent.keyDown(field, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(patch).toHaveBeenCalledWith("c1", { system_prompt: "Answer in metric units." });
  });

  it("Escape closes the panel wherever the keyboard is in it", async () => {
    show();
    open();
    const where = document.activeElement as HTMLElement;
    fireEvent.keyDown(where, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement?.getAttribute("aria-label")).toMatch(/^Controls/);
  });

  it("a change the host refuses is put back, and says why", async () => {
    show("1.31.0", chat(), true);
    const panel = open();
    const seed = within(panel).getByRole("radiogroup", { name: "Seed: default or custom" });
    fireEvent.click(within(seed).getByRole("radio", { name: "Default" }));
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("The chat’s controls were not changed: bad params"));
    expect(held().params).toEqual({ seed: 7 });
  });
});
