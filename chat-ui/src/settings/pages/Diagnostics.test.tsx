import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Diagnostics } from "./Diagnostics";

// Settings › Diagnostics › Runtime › Export: the shell asks where, then `earendel-host diagnostics export`
// writes the last 24 hours (S7 c2616fbf2); the page says what Swift's sheet says (EarendelWindow.swift).

const withShell = (exportDiagnostics: () => Promise<{ ok: boolean; path?: string } | null>) =>
  ((window as { earendelShell?: unknown }).earendelShell = { exportDiagnostics });
const exportNow = async () => act(async () => fireEvent.click(screen.getByRole("button", { name: "Export…" })));

describe("Settings › Diagnostics › Export", () => {
  afterEach(() => {
    cleanup();
    delete (window as { earendelShell?: unknown }).earendelShell;
  });

  it("says the archive was saved and can be inspected before sharing", async () => {
    withShell(vi.fn(async () => ({ ok: true, path: "/Users/me/Earendel-runtime.zip" })));
    render(<Diagnostics sub={1} title="Diagnostics" summary="" />);
    await exportNow();
    expect(screen.getByText("Diagnostics exported. Local archive saved. You can inspect it before sharing.")).toBeTruthy();
  });

  it("says what to check when it fails, and nothing when the person cancels", async () => {
    withShell(vi.fn(async () => ({ ok: false })));
    render(<Diagnostics sub={1} title="Diagnostics" summary="" />);
    await exportNow();
    expect(screen.getByText("Export failed. Check the folder's space and permissions, then try again. The previous file was not replaced.")).toBeTruthy();
    cleanup();
    withShell(vi.fn(async () => null));
    render(<Diagnostics sub={1} title="Diagnostics" summary="" />);
    await exportNow();
    expect(screen.queryByText(/exported|failed/)).toBeNull();
  });
});
