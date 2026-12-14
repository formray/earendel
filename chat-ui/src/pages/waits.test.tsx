import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, screen } from "@testing-library/react";
import { ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { PageView } from "./PageView";
import type { PageName } from "./route";
import { renderPage } from "./testing";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

// docs/0.6.0/ui-foundation.md «Motion»: a wait shows its spinner only past --motion-wait, so a quick host never blinks.
describe("a page waiting for the host", () => {
  const pages: [PageName, string][] = [
    ["activity", "Loading…"],
    ["agents", "Loading…"],
    ["artifacts", "Loading…"],
    ["memory", "Loading…"],
    ["routines", "Loading the routines…"],
  ];

  it.each(pages)("%s shows its loading line late", async (name, text) => {
    vi.stubGlobal("fetch", vi.fn(() => new Promise(() => {})));
    useStore.setState({ api: new ChatApi({ base: "/earendel/chat/v1", token: "test" }) });
    renderPage(<PageView name={name} />);
    const line = (await screen.findByText(text)).closest("p");
    expect(line?.classList.contains("appear-late")).toBe(true);
  });
});
