import { act, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { runCommand } from "@/frame/shell";
import { ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { usePrefs } from "./prefs";
import { SettingsWindow, targetOf } from "./SettingsWindow";

beforeEach(async () => {
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
});

const inApp = (ui: ReactNode) => render(<Tooltip.Provider>{ui}</Tooltip.Provider>);
const escape = () => act(() => fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape", code: "Escape" }));

describe("where a menu or a page opens Settings", () => {
  it("highlights a provider even when the host answers after the search result opens", async () => {
    const previous = useStore.getState().api;
    const scroll = Element.prototype.scrollIntoView;
    const scrollTo = Element.prototype.scrollTo;
    Element.prototype.scrollIntoView = vi.fn();
    Element.prototype.scrollTo = vi.fn();
    const api = new ChatApi({ base: "/earendel" });
    vi.spyOn(api, "host").mockReturnValue(api);
    const request = vi.spyOn(api, "request").mockResolvedValue({ providers: {} });
    useStore.setState({ api });
    try {
      inApp(<SettingsWindow target={{ section: "shortcuts" }} onClose={vi.fn()} />);
      const field = screen.getByRole("textbox", { name: "Search settings" });
      fireEvent.change(field, { target: { value: "OpenAI API key" } });
      fireEvent.keyDown(field, { key: "Enter" });
      const provider = await screen.findByRole("button", { name: "Open OpenAI" });
      expect(provider.closest("[data-found]")?.getAttribute("data-provider")).toBe("openai");
      expect(request).toHaveBeenCalledWith("GET", "/cloud");
      expect(Element.prototype.scrollIntoView).toHaveBeenCalledWith({ block: "center" });
      fireEvent.change(field, { target: { value: "Codex" } });
      fireEvent.keyDown(field, { key: "Enter" });
      expect(screen.getByText("Codex, Claude Code and Grok").closest("[data-found]")).toBeTruthy();
      expect(provider.closest("[data-found]")).toBeNull();
    } finally {
      useStore.setState({ api: previous });
      Element.prototype.scrollIntoView = scroll;
      Element.prototype.scrollTo = scrollTo;
    }
  });

  it("is a section by its name, a row by its id, or an older page name", () => {
    expect(targetOf("shortcuts")).toEqual({ section: "shortcuts" });
    expect(targetOf("models")).toEqual({ section: "models" });
    expect(targetOf("shortcutsReset")).toEqual({ item: "shortcutsReset" });
    expect(targetOf("providers")).toEqual({ section: "models", sub: 1 });
    expect(targetOf()).toEqual({});
  });
});

describe("Esc in the Settings window", () => {
  it("while recording a shortcut keeps the old one and the window", () => {
    const onClose = vi.fn();
    inApp(<SettingsWindow target={{ section: "shortcuts" }} onClose={onClose} />);
    const redo = screen.getByRole("button", { name: "Redo" });
    act(() => redo.focus());
    act(() => fireEvent.click(redo));
    expect(redo.textContent).toBe("Press the keys…");
    escape();
    expect(onClose).not.toHaveBeenCalled();
    expect(redo.textContent).toBe("⇧⌘Z");
  });

  it("clears a Hugging Face query before leaving the Models window", async () => {
    const onClose = vi.fn();
    const previous = useStore.getState().api;
    const api = new ChatApi({ base: "/earendel" });
    vi.spyOn(api, "host").mockReturnValue(api);
    vi.spyOn(api, "request").mockResolvedValue({});
    useStore.setState({ api });
    try {
      await act(async () => { inApp(<SettingsWindow target={{ section: "models", sub: 4 }} onClose={onClose} />); });
      const field = screen.getByRole("textbox", { name: "Search Hugging Face" }) as HTMLInputElement;
      field.focus();
      fireEvent.change(field, { target: { value: "Gemma" } });
      escape();
      expect(field.value).toBe("");
      expect(onClose).not.toHaveBeenCalled();
      escape();
      expect(onClose).toHaveBeenCalledOnce();
    } finally {
      useStore.setState({ api: previous });
    }
  });

  it("in the search field clears the search first, then closes", () => {
    const onClose = vi.fn();
    inApp(<SettingsWindow target={{ section: "general" }} onClose={onClose} />);
    const search = screen.getByRole("textbox", { name: "Search settings" });
    act(() => search.focus());
    act(() => fireEvent.change(search, { target: { value: "accent" } }));
    escape();
    expect((search as HTMLInputElement).value).toBe("");
    expect(onClose).not.toHaveBeenCalled();
    escape();
    expect(onClose).toHaveBeenCalledOnce();
  });
});

describe("⌘F in the Settings window", () => {
  it("answers the Edit menu's Find: the search field takes the keyboard, its text selected", () => {
    // rc.12: the shell's menu takes ⌘F before the page, so the window's own keydown never saw it; Find did nothing.
    inApp(<SettingsWindow target={{ section: "general" }} onClose={vi.fn()} />);
    const search = screen.getByRole("textbox", { name: "Search settings" }) as HTMLInputElement;
    act(() => fireEvent.change(search, { target: { value: "accent" } }));
    act(() => (document.activeElement as HTMLElement | null)?.blur());
    let taken = false;
    act(() => void (taken = runCommand("find")));
    expect(taken).toBe(true);
    expect(document.activeElement).toBe(search);
    expect([search.selectionStart, search.selectionEnd]).toEqual([0, 6]);
  });
});

describe("the presentation from Settings", () => {
  it("closes the window when the presentation opens over it (General › Redo)", () => {
    const onClose = vi.fn();
    inApp(<SettingsWindow target={{ section: "general" }} onClose={onClose} />);
    act(() => void runCommand("onboarding"));
    expect(onClose).toHaveBeenCalledOnce();
  });
});

describe("a page opened from Settings", () => {
  it("closes the window and still opens the page (Projects › Open…, as today's window came to the front)", async () => {
    const { onCommand } = await import("@/frame/shell");
    const opened = vi.fn();
    const off = onCommand("open-page", opened);
    const onClose = vi.fn();
    inApp(<SettingsWindow target={{ section: "projects" }} onClose={onClose} />);
    act(() => fireEvent.click(screen.getByRole("button", { name: "Open…" })));
    off();
    expect(onClose).toHaveBeenCalledOnce();
    expect(opened).toHaveBeenCalledWith("projects");
  });
});

describe("closing the Settings window", () => {
  it("gives the keyboard back to the chat's message box, with the caret after the draft", async () => {
    const { focusAtEnd, COMPOSER_FOCUS_EVENT } = await import("@/ui/composerFocus");
    const box = document.createElement("textarea");
    box.value = "a draft";
    document.body.appendChild(box);
    const take = () => focusAtEnd(box);
    window.addEventListener(COMPOSER_FOCUS_EVENT, take);
    const view = inApp(<SettingsWindow target={{ section: "general" }} onClose={() => view.unmount()} />);
    escape();
    await act(() => new Promise((r) => setTimeout(r, 10)));
    expect(document.activeElement).toBe(box);
    expect(box.selectionStart).toBe("a draft".length);
    window.removeEventListener(COMPOSER_FOCUS_EVENT, take);
    box.remove();
  });
});

describe("Settings opened again (B8)", () => {
  // jsdom has no scrolling; the window scrolls its page to the top on every change of page.
  beforeEach(() => void (Element.prototype.scrollTo = () => undefined));
  const current = () => screen.getAllByRole("button").find((b) => b.getAttribute("aria-current") === "page")?.textContent;

  it("comes back on the section and subsection last shown while the app runs, as 0.5's window did", () => {
    // 0.5 SettingsWindow.swift `select`: opened with no section it kept the window's last section and subsection.
    const first = inApp(<SettingsWindow target={{}} onClose={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "General" }));
    fireEvent.click(screen.getByRole("button", { name: "Arc’s avatar" }));
    expect(current()).toBe("Arc’s avatar");
    first.unmount();
    inApp(<SettingsWindow target={{}} onClose={vi.fn()} />);
    expect(current()).toBe("Arc’s avatar");
  });

  it("opens where a menu or a link says, whatever was shown last", () => {
    const first = inApp(<SettingsWindow target={{ section: "general", sub: 3 }} onClose={vi.fn()} />);
    first.unmount();
    const second = inApp(<SettingsWindow target={{ section: "general", sub: 1 }} onClose={vi.fn()} />);
    expect(current()).toBe("Arc’s work");
    second.unmount();
    inApp(<SettingsWindow target={{ section: "shortcuts" }} onClose={vi.fn()} />);
    expect(screen.getByRole("heading", { name: "Shortcuts" })).toBeTruthy();
  });
});
