import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { hostPrefsInTest } from "../hostPrefsInTest";
import { usePrefs } from "../prefs";
import { Shortcuts } from "./Shortcuts";

// Settings › Shortcuts with the shell: the host keeps the map (`EarendelShortcuts`, macOS key codes). In the app
// the shell writes it there from the menus' keys (session 7, 921e91349); the page never writes it itself then,
// and shows the host's map.

let host: Awaited<ReturnType<typeof hostPrefsInTest>>;
/** The shell as session 7 built it: it saves the menus' keys and writes the host's map (here: K for New session). */
const setShortcuts = vi.fn(async (_map: Record<string, string>) => void (host.saved = { ...host.saved, EarendelShortcuts: { newSession: "shift+command+40" } }));

beforeEach(async () => {
  localStorage.clear();
  usePrefs.getState().load();
  host = await hostPrefsInTest();
  setShortcuts.mockClear();
  (window as { earendelShell?: unknown }).earendelShell = { setShortcuts, recordingShortcut: async () => {} };
});
afterEach(() => {
  cleanup();
  delete (window as { earendelShell?: unknown }).earendelShell;
});

const record = async (title: string, code: string) => {
  render(<Shortcuts sub={0} title="Shortcuts" />, { wrapper: Tooltip.Provider });
  const button = screen.getByRole("button", { name: title });
  act(() => fireEvent.click(button));
  await act(async () => void fireEvent.keyDown(button, { code, key: code.slice(-1).toLowerCase(), metaKey: true, shiftKey: true }));
};

describe("Settings › Shortcuts and the shell's menus", () => {
  it("gives the shell the whole map and shows the host's, never writing the host itself", async () => {
    await record("New session", "KeyK");
    expect(setShortcuts.mock.calls[0]![0]).toMatchObject({ newSession: "Shift+Cmd+K", settings: "Cmd+,", reload: "Cmd+R" });
    expect(host.sent).toEqual([]);
    expect(usePrefs.getState().values.EarendelShortcuts).toEqual({ newSession: "shift+command+40" });
  });

  it("shows the map as the host has it when the page opens", async () => {
    host = await hostPrefsInTest({ EarendelShortcuts: { newSession: "shift+command+40" } });
    render(<Shortcuts sub={0} title="Shortcuts" />, { wrapper: Tooltip.Provider });
    expect(screen.getByRole("button", { name: "New session" }).textContent).toContain("K");
  });

  it("writes the host itself without the shell (a plain browser)", async () => {
    delete (window as { earendelShell?: unknown }).earendelShell;
    await record("New session", "KeyK");
    expect(host.sent).toEqual([{ EarendelShortcuts: { newSession: "shift+command+40" } }]);
  });

  it("keeps the shortcut as it was when the shell refuses, and says why", async () => {
    setShortcuts.mockRejectedValueOnce({ id: "newSession", reason: "system" });
    await record("New session", "KeyK");
    expect(usePrefs.getState().values.EarendelShortcuts ?? {}).toEqual({});
    screen.getByText("macOS uses this key combination itself. Choose another one.");
  });
});
