import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Recorder } from "./Recorder";
import { fromEvent } from "./shortcuts";

const recordingShortcut = vi.fn((_on: boolean) => Promise.resolve());

beforeEach(() => {
  recordingShortcut.mockClear();
  (window as { earendelShell?: unknown }).earendelShell = { recordingShortcut };
});
afterEach(() => {
  cleanup();
  delete (window as { earendelShell?: unknown }).earendelShell;
});

const button = () => screen.getByRole("button", { name: "Quick Entry shortcut" });
const start = (onPick = vi.fn()) => {
  const view = render(<Recorder combo={null} label="Quick Entry shortcut" onPick={onPick} />);
  act(() => fireEvent.click(button()));
  return { ...view, onPick };
};
const combo = (code: string) => fromEvent({ code, metaKey: true, ctrlKey: false, altKey: false, shiftKey: false });
const calls = () => recordingShortcut.mock.calls.map(([on]) => on);

describe("a shortcut recorder", () => {
  it("takes the menus' keys while it listens and gives them back with the key it took", () => {
    const { onPick } = start();
    expect(calls()).toEqual([true]);
    const taken = !fireEvent.keyDown(button(), { code: "Digit1", key: "1", metaKey: true });
    // The recorded key is stopped here, so the menu never gets it once the keys are back.
    expect(taken).toBe(true);
    expect(onPick).toHaveBeenCalledWith(combo("Digit1"));
    expect(calls()).toEqual([true, false]);
  });

  it("gives them back on Esc, on leaving the row and when the page closes", () => {
    start();
    act(() => void fireEvent.keyDown(button(), { key: "Escape", code: "Escape" }));
    expect(calls()).toEqual([true, false]);

    act(() => fireEvent.click(button()));
    act(() => void fireEvent.blur(button()));
    expect(calls()).toEqual([true, false, true, false]);

    act(() => fireEvent.click(button()));
    screen.getByText("Press the keys…");
    act(() => fireEvent.click(button()));
    expect(calls()).toEqual([true, false, true, false, true]);
  });

  it("takes the keyboard focus on a click, where the keys it records arrive", () => {
    // WebKit on macOS (the app's view) does not focus a clicked <button>: without this the keys went to the
    // page and the recorder took none (rc.1 10.16). A test with a fired keyDown on the button would not see it.
    start();
    expect(document.activeElement).toBe(button());
  });

  it("gives them back when the window closes while it listens", () => {
    const { unmount } = start();
    unmount();
    expect(calls()).toEqual([true, false]);
  });

  it("works without the shell", () => {
    delete (window as { earendelShell?: unknown }).earendelShell;
    const { onPick } = start();
    fireEvent.keyDown(button(), { code: "KeyK", key: "k", metaKey: true });
    expect(onPick).toHaveBeenCalledWith(combo("KeyK"));
  });
});
