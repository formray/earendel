import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { Recorder } from "@/settings/Recorder";
import { fromEvent } from "@/settings/shortcuts";
import { installFocusOnClick } from "./focusOnClick";

// jsdom, like WebKit, does not focus a button on a click: what the shell's web view does.
beforeAll(installFocusOnClick);
afterEach(cleanup);

/** A key as the browser sends it: to the focused element, or the page when nothing is. */
const press = (init: KeyboardEventInit) => act(() => void fireEvent.keyDown(document.activeElement ?? document.body, init));

describe("a clicked control takes the focus (WebKit gives it none: 6c, rc.1 10.1 and 10.16)", () => {
  it("lets a shortcut recorder take the keys pressed after the click", () => {
    const onPick = vi.fn();
    render(<Recorder combo={null} label="Next Tab" onPick={onPick} />);
    const button = screen.getByRole("button", { name: "Next Tab" });
    act(() => void fireEvent.click(button));
    expect(document.activeElement).toBe(button);
    press({ code: "KeyN", key: "n", ctrlKey: true, altKey: true });
    expect(onPick).toHaveBeenCalledWith(fromEvent({ code: "KeyN", ctrlKey: true, altKey: true, metaKey: false, shiftKey: false }));
  });

  it("keeps the focus a click handler moved on purpose", () => {
    function Opener() {
      const field = useRef<HTMLInputElement>(null);
      return (
        <>
          <button type="button" onClick={() => field.current?.focus()}>Rename</button>
          <input ref={field} aria-label="Name" />
        </>
      );
    }
    render(<Opener />);
    act(() => void fireEvent.click(screen.getByRole("button", { name: "Rename" })));
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Name" }));
  });

  it("takes the focus from a window around the control, never from a field a press already focused", () => {
    render(
      <>
        <div role="dialog" tabIndex={-1} data-testid="window">
          <button type="button">Section</button>
        </div>
        <input aria-label="Search" />
        <button type="button">Elsewhere</button>
      </>,
    );
    const win = screen.getByTestId("window");
    win.focus();
    act(() => void fireEvent.click(screen.getByRole("button", { name: "Section" })));
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Section" }));
    const search = screen.getByRole("textbox", { name: "Search" });
    search.focus();
    act(() => void fireEvent.click(screen.getByRole("button", { name: "Elsewhere" })));
    expect(document.activeElement).toBe(search);
  });

  it("leaves a disabled control alone", () => {
    render(<button type="button" disabled>Off</button>);
    act(() => void fireEvent.click(screen.getByRole("button", { name: "Off" })));
    expect(document.activeElement).toBe(document.body);
  });
});

describe("the focus ring (B4)", () => {
  const css = readFileSync(resolve(__dirname, "../index.css"), "utf8");

  it("is the theme's accent for every focused control, never the Mac's blue ring", () => {
    // rc.12 walk: a clicked sidebar row and the reasoning button showed the system's blue ring.
    expect(css).toMatch(/@layer base \{[^}]*:focus-visible \{ outline: 2px solid var\(--accent\); outline-offset: 2px; \}/);
  });

  it("is left off a control focused by a click, and comes back when the keyboard moves the focus", () => {
    expect(css).toMatch(/^\[data-click-focus\]:focus-visible \{ outline: none; \}$/m);
    render(
      <>
        <a href="#/c/1">Chat</a>
        <button type="button">Next</button>
      </>,
    );
    const row = screen.getByRole("link", { name: "Chat" });
    act(() => void fireEvent.click(row));
    expect(document.activeElement).toBe(row);
    expect(row.hasAttribute("data-click-focus")).toBe(true);
    act(() => screen.getByRole("button", { name: "Next" }).focus());
    expect(row.hasAttribute("data-click-focus")).toBe(false);
  });
});
