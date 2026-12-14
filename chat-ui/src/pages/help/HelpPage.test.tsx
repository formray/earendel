import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen } from "@testing-library/react";
import { FrameContext } from "@/frame/Frame";
import { onCommand } from "@/frame/shell";
import { currentRoute } from "@/state/route";
import { PageView } from "../PageView";
import { openPage } from "../route";
import { renderPage } from "../testing";
import { HELP_SECTIONS } from "./HelpPage";

afterEach(cleanup);

describe("Help page", () => {
  it("shows every section of the native help and the shortcuts, in English first", () => {
    renderPage(<PageView name="help" />);
    expect(screen.getByRole("heading", { level: 1, name: "Earendel Help" })).toBeTruthy();
    for (const s of HELP_SECTIONS) expect(screen.getByRole("heading", { name: s.title })).toBeTruthy();
    expect(screen.getByRole("list", { name: "Keyboard shortcuts" }).textContent).toContain("⌘K");
  });

  it("says, as today's help, how Settings is searched and where shortcuts change, and opens Settings › Shortcuts", () => {
    renderPage(<PageView name="help" />);
    const text = screen.getByRole("heading", { name: "Settings" }).closest("section")!.textContent;
    for (const hint of ["The shortcuts in this help are the defaults.", "Search a setting with ⌘F.", "Settings › Shortcuts"]) expect(text).toContain(hint);
    const opened = vi.fn();
    const off = onCommand("settings", opened);
    fireEvent.click(screen.getByRole("button", { name: "Change shortcuts in Settings" }));
    off();
    expect(opened).toHaveBeenCalledWith("shortcuts");
  });

  it("speaks Italian when the app does", () => {
    renderPage(<PageView name="help" />, "it");
    expect(screen.getByRole("heading", { level: 1, name: "Aiuto di Earendel" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Cosa fa Earendel" })).toBeTruthy();
  });

  it("offers to show the sidebar only when it is hidden", () => {
    const show = vi.fn();
    const inFrame = (sidebar: boolean) => (
      <FrameContext value={{ sidebar, onShowSidebar: show, onToggleSidebar: () => {} }}>
        <PageView name="help" />
      </FrameContext>
    );
    renderPage(inFrame(false));
    fireEvent.click(screen.getByRole("button", { name: "Show the sidebar" }));
    expect(show).toHaveBeenCalledOnce();
    cleanup();
    renderPage(inFrame(true));
    expect(screen.queryByRole("button", { name: "Show the sidebar" })).toBeNull();
  });

  it("goes back to the chat with Esc or the back button, but not while typing", () => {
    location.hash = "#/c/abc";
    openPage("help");
    renderPage(<PageView name="help" />);
    const field = document.body.appendChild(document.createElement("input"));
    fireEvent.keyDown(field, { key: "Escape" });
    expect(currentRoute()).toBeNull();
    field.remove();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(currentRoute()).toBe("abc");
    openPage("help");
    fireEvent.click(screen.getByRole("button", { name: "Back to the chat (Esc)" }));
    expect(currentRoute()).toBe("abc");
    location.hash = "";
  });
});
