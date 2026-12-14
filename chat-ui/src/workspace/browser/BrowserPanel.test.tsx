import { act, cleanup, render } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SLID } from "@/kit";
import { BrowserPanel } from "./BrowserPanel";

// The rectangle the page gives the native view's slot: where the side panel is at that moment.
let slot = { left: 1281, top: 84, width: 351, height: 710 };
const setBounds = vi.fn(async () => {});

beforeEach(() => {
  setBounds.mockClear();
  (window as { earendelShell?: unknown }).earendelShell = { browser: { setBounds, open: vi.fn(), close: vi.fn() } };
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    () => ({ ...slot, x: slot.left, y: slot.top, right: slot.left + slot.width, bottom: slot.top + slot.height }) as DOMRect,
  );
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  delete (window as { earendelShell?: unknown }).earendelShell;
  slot = { left: 1281, top: 84, width: 351, height: 710 };
});

describe("the Browser's native view", () => {
  it("follows the side panel to where its slide ends", () => {
    // Opened by «Open the delivered page»: the panel mounts at the window's right edge and slides in keeping
    // its size, so nothing resizes (rc.4: the view stayed outside the window and the Browser looked empty).
    render(
      <Tooltip.Provider>
        <BrowserPanel />
      </Tooltip.Provider>,
    );
    expect(setBounds).toHaveBeenLastCalledWith({ x: 1281, y: 84, width: 351, height: 710 });
    slot = { ...slot, left: 929 };
    act(() => void window.dispatchEvent(new Event(SLID)));
    expect(setBounds).toHaveBeenLastCalledWith({ x: 929, y: 84, width: 351, height: 710 });
  });

  it("steps aside while a window or a menu is open over the app, and comes back after", async () => {
    // rc.11: the native view covered Settings and hid the Browser's own «…» menu.
    render(
      <Tooltip.Provider>
        <BrowserPanel />
      </Tooltip.Provider>,
    );
    expect(setBounds).toHaveBeenLastCalledWith({ x: 1281, y: 84, width: 351, height: 710 });
    const layer = document.createElement("div");
    layer.setAttribute("role", "dialog");
    layer.setAttribute("data-state", "open");
    await act(async () => void document.body.appendChild(layer));
    expect(setBounds).toHaveBeenLastCalledWith(null);
    await act(async () => void layer.setAttribute("data-state", "closed"));
    expect(setBounds).toHaveBeenLastCalledWith({ x: 1281, y: 84, width: 351, height: 710 });
    layer.remove();
  });
});

describe("the Browser opened with ⌥⌘2 (B12)", () => {
  const show = () =>
    render(
      <Tooltip.Provider>
        <BrowserPanel />
      </Tooltip.Provider>,
    );
  const address = () => document.querySelector<HTMLInputElement>('input[aria-label="Address or search"]')!;

  it("with no page, says what to do and takes the address, as 0.5's empty Browser did", async () => {
    const { askAddress } = await import("./BrowserPanel");
    askAddress(); // the person's ⌥⌘2 or View › Browser: the panel mounts after it
    const view = show();
    expect(view.getByText(/Type an address or a search/)).toBeTruthy();
    expect(document.activeElement).toBe(address());
  });

  it("shows the address of the page the native view still holds after the panel came back", async () => {
    const view = show();
    act(() => void window.dispatchEvent(new CustomEvent("earendel:browser", { detail: { url: "https://example.org/", title: "Example", canGoBack: true, canGoForward: false, loading: false } })));
    expect(address().value).toBe("https://example.org/");
    view.unmount();
    show();
    expect(address().value).toBe("https://example.org/");
    expect(document.activeElement).not.toBe(address());
    act(() => void window.dispatchEvent(new CustomEvent("earendel:browser-closed", { detail: { url: "https://example.org/" } })));
    expect(address().value).toBe("");
  });
});
