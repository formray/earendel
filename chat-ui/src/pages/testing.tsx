import type { ReactNode } from "react";
import { fireEvent, render, screen } from "@testing-library/react";
import { vi } from "vitest";
import { Tooltip } from "radix-ui";
import { ChatApi } from "@/api/client";
import type { Settings } from "@/contract";
import type { Lang } from "@/i18n/i18n";
import { useStore } from "@/state/store";

const settings = (language: Lang): Settings => ({ language, appearance: "system", tool_calls: "default", voice: { enabled: false, interruption: false }, web_search_default: false, params: {}, variables: {}, person: { name: "", call_name: "", about: "" }, onboarding_seen: true });

/** Renders a page as the app does, in the given language. */
export function renderPage(ui: ReactNode, lang: Lang = "en") {
  useStore.setState({ settings: settings(lang) });
  return render(<Tooltip.Provider>{ui}</Tooltip.Provider>);
}

type Handler = (method: string, path: string, body: unknown) => [number, unknown] | undefined;

/**
 * A host for page tests: `fetch` answered by `handler` (paths relative to the chat API, query kept);
 * a string answers as plain text, an unhandled request 404. Returns the calls made, as `METHOD path`.
 */
export function fakeHost(handler: Handler) {
  const calls: string[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: RequestInit) => {
      // Chat API paths relative to its base; the host's own routes (`/earendel/…`) as they are.
      const path = url.startsWith(BASE) ? url.slice(BASE.length) : url;
      const method = init?.method ?? "GET";
      calls.push(`${method} ${path}`);
      const body = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
      const [status, json] = handler(method, path, body) ?? [404, {}];
      if (typeof json === "string") return new Response(json, { status, headers: { "Content-Type": "text/plain" } });
      return new Response(JSON.stringify(json), { status, headers: { "Content-Type": "application/json" } });
    }),
  );
  useStore.setState({ api: new ChatApi({ base: BASE, token: "test" }) });
  return calls;
}

const BASE = "/earendel/chat/v1";

/**
 * Picks `option` in the kit's Select labelled `label`, as a person would: open it, click the option.
 * jsdom has no pointer capture or scrolling, which Radix Select calls; they do nothing here.
 */
export function choose(label: string, option: string, within: HTMLElement = document.body) {
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
  const trigger = screen.getAllByRole("combobox", { name: label }).find((e) => within.contains(e));
  if (!trigger) throw new Error(`no select named ${label}`);
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false, pointerType: "mouse" });
  fireEvent.click(screen.getByRole("option", { name: option }));
}

