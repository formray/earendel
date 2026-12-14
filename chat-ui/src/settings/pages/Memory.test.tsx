import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Memory } from "./Memory";

// Settings › Memory and backup › Memory shows what Arc knows about the person: 6d's MemoryPanel, the same
// component as the Memory page.
vi.mock("@/pages/memory/MemoryPage", () => ({ MemoryPanel: () => <p>memory panel</p> }));

describe("Settings › Memory", () => {
  it("shows the memory itself, not a way to another page", () => {
    render(<Memory sub={0} title="Memory and backup" summary="" />);
    expect(screen.getByText("memory panel")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Open" })).toBeNull();
  });
});

// Settings › Memory and backup › Backup and Restore through the shell (session 7, 6a0c6d358): the shell asks
// in its own sheets, as the Swift app did; the row says the latest copy when it opens, «Copying…» or
// «Restoring…» while the shell works, then what it says (SettingsWindow.swift `showLatestBackup`).
describe("Settings › Backup", () => {
  afterEach(() => {
    cleanup();
    delete (window as { earendelShell?: unknown }).earendelShell;
  });
  const withShell = (s: object) => ((window as { earendelShell?: unknown }).earendelShell = s);
  const show = async () => act(async () => void render(<Memory sub={1} title="Memory and backup" summary="" />));

  it("says the latest copy, or that there is none yet", async () => {
    withShell({ latestBackup: vi.fn(async () => "earendel-20261129-120000.earendel-backup"), backup: vi.fn() });
    await show();
    expect(screen.getByText("Latest copy: earendel-20261129-120000.earendel-backup")).toBeTruthy();
    cleanup();
    withShell({ latestBackup: vi.fn(async () => null), backup: vi.fn() });
    await show();
    expect(screen.getByText("No copy yet.")).toBeTruthy();
  });

  it("keeps the button off while the copy is made, says the shell's outcome and reads the latest copy again", async () => {
    let done: (r: { ok: boolean; title: string; detail: string; path: string | null } | null) => void = () => {};
    const latestBackup = vi.fn(async () => null);
    withShell({ latestBackup, backup: vi.fn(() => new Promise((r) => (done = r))) });
    await show();
    const button = screen.getByRole("button", { name: "Make a backup now…" }) as HTMLButtonElement;
    await act(async () => fireEvent.click(button));
    expect(button.disabled).toBe(true);
    expect(screen.getByText("Copying…")).toBeTruthy();
    await act(async () => done({ ok: true, title: "Backup finished: earendel-1.earendel-backup", detail: "Models are not copied.", path: "/b/earendel-1.earendel-backup" }));
    expect(button.disabled).toBe(false);
    expect(screen.getByText("Backup finished: earendel-1.earendel-backup Models are not copied.")).toBeTruthy();
    expect(latestBackup).toHaveBeenCalledTimes(2);
  });

  it("goes back to the latest copy when the person says no, and says when the app could not ask", async () => {
    withShell({ latestBackup: vi.fn(async () => null), backup: vi.fn(async () => null) });
    await show();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Make a backup now…" })));
    expect(screen.getByText("No copy yet.")).toBeTruthy();
    cleanup();
    withShell({ latestBackup: vi.fn(async () => null), backup: vi.fn(async () => Promise.reject(new Error("busy"))) });
    await show();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Make a backup now…" })));
    expect(screen.getByText("Earendel’s app could not ask for your confirmation now. Try again in a moment.")).toBeTruthy();
  });

  it("leaves the restore's questions to the shell and says «Restoring…» while it works", async () => {
    let done: (r: "cancelled" | "failed" | "restored") => void = () => {};
    const restoreBackup = vi.fn(() => new Promise<"cancelled" | "failed" | "restored">((r) => (done = r)));
    withShell({ latestBackup: vi.fn(async () => null), restoreBackup });
    await show();
    const button = screen.getByRole("button", { name: "Restore…" }) as HTMLButtonElement;
    await act(async () => fireEvent.click(button));
    expect(restoreBackup).toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button.disabled).toBe(true);
    expect(screen.getByText("Restoring…")).toBeTruthy();
    await act(async () => done("failed"));
    expect(button.disabled).toBe(false);
    expect(screen.getByText("The copy was not restored.")).toBeTruthy();
    await act(async () => fireEvent.click(button));
    await act(async () => done("cancelled"));
    expect(screen.queryByText(/Restoring|not restored/)).toBeNull();
  });
});
