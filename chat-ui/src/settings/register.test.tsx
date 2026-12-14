import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import { registeredPage } from "@/pages/route";
import "./register";

const back = vi.hoisted(() => vi.fn());
vi.mock("@/pages/route", async (real) => ({ ...(await real<typeof import("@/pages/route")>()), backToChat: back }));
vi.mock("./ConnectorsPage", () => ({ ConnectorsPage: ({ focus }: { focus?: string }) => <p>connectors · {focus}</p> }));
vi.mock("./CapabilitiesPage", () => ({ CapabilitiesPage: () => <p>capabilities</p> }));

// The sidebar's Capabilities and Connectors pages are Settings' own, registered with 6d's pages (`#/capabilities`,
// `#/connectors/<focus>`), under the same top bar as the others: Back (and Esc) to the chat, then the title.

const show = (name: string, arg?: string) => {
  const View = registeredPage(name)!;
  render(<View arg={arg} />, { wrapper: Tooltip.Provider });
};

describe("Settings' pages in the app's page area", () => {
  afterEach(() => {
    cleanup();
    back.mockClear();
  });

  it("registers Connectors under the top bar, the connector to show passed from the address", () => {
    show("connectors", "github");
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Connectors");
    expect(screen.getByText("connectors · github")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Back to the chat (Esc)" }));
    expect(back).toHaveBeenCalledTimes(1);
  });

  it("registers Capabilities under the top bar; Esc goes back to the chat", () => {
    show("capabilities");
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Capabilities");
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
    expect(back).toHaveBeenCalledTimes(1);
  });
});
