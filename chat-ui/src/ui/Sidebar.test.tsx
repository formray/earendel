import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, Settings } from "@/contract";
import { emptyApp } from "@/state/app";
import { DEFAULT_VIEW, setListView } from "@/state/listView";
import { hostPrefsInTest } from "@/settings/hostPrefsInTest";
import { pref, save } from "@/settings/prefs";
import { saveSettings, useStore } from "@/state/store";
import { resetFolded, Sidebar } from "./Sidebar";

const chat: Conversation = { id: "c1", title: "Greeter", created_at: Date.now(), updated_at: Date.now(), pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1 };

function setup(running: boolean) {
  const api = { stop: vi.fn(() => Promise.resolve({})) };
  useStore.setState({
    api: api as unknown as ChatApi,
    app: { ...emptyApp(), conversations: { c1: chat }, running: running ? { c1: ["a1"] } : {} },
  });
  render(
    <Tooltip.Provider>
      <Sidebar onSearch={() => {}} onSettings={() => {}} onHide={() => {}} />
    </Tooltip.Provider>,
  );
  return api;
}

const openMenu = async () => {
  const trigger = screen.getByRole("button", { name: "Chat actions" });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  await screen.findByRole("menu");
};

describe("sidebar", () => {
  beforeEach(() => {
    localStorage.clear();
    save({});
  });
  afterEach(cleanup);

  it("stops a working chat from its row after a confirmation (N2.12)", async () => {
    const api = setup(true);
    await openMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "Stop Arc…" }));
    expect(api.stop).not.toHaveBeenCalled();
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog.textContent).toContain("Stop Arc in “Greeter”?");
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(api.stop).toHaveBeenCalledWith("c1"));
  });

  it("the top bar carries no brand: the empty chat shows it; the three buttons stay", () => {
    setup(false);
    const nav = screen.getByRole("navigation", { name: "Chats" });
    expect(nav.querySelector("img")).toBeNull();
    expect(nav.textContent).not.toContain("Earendel");
    expect(screen.getByRole("button", { name: "Search chats (⌘K)" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Hide the sidebar" })).toBeTruthy();
  });

  it("offers no Stop when nothing runs", async () => {
    setup(false);
    await openMenu();
    expect(screen.queryByRole("menuitem", { name: "Stop Arc…" })).toBeNull();
  });

  it("the list's width moves with the arrows, stays within 200–420 and is kept (N2.9)", () => {
    setup(false);
    const edge = screen.getByRole("separator", { name: "Width of the chat list" });
    const nav = screen.getByRole("navigation", { name: "Chats" });
    expect(nav.style.width).toBe("260px");
    fireEvent.keyDown(edge, { key: "ArrowRight" });
    expect(nav.style.width).toBe("276px");
    expect(pref("EarendelSidebarWidth")).toBe(276);
    for (let i = 0; i < 20; i++) fireEvent.keyDown(edge, { key: "ArrowRight" });
    expect(nav.style.width).toBe("420px");
    fireEvent.doubleClick(edge);
    expect(nav.style.width).toBe("260px");
  });
});

describe("the keys beside New chat and Settings (N2.11)", () => {
  afterEach(() => {
    cleanup();
    delete (window as { earendelShell?: unknown }).earendelShell;
  });
  // The row's name and its keys only: not the projects' «New chat with no project».
  const row = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name}(?! )`) }).textContent;

  it("in a plain browser shows the page's own keys", () => {
    setup(false);
    expect(row("New chat")).toBe("New chat⇧⌘O");
    expect(row("Settings")).toBe("Settings⌘,");
  });

  it("in the app shows the person's shortcuts, and none for one turned off", async () => {
    (window as { earendelShell?: unknown }).earendelShell = {};
    await hostPrefsInTest({ EarendelShortcuts: { newSession: "command+shift+45", settings: "" } });
    setup(false);
    expect(row("New chat")).toBe("New chat⇧⌘N");
    expect(row("Settings")).toBe("Settings");
  });
});

describe("the Appearance command (N1.17)", () => {
  it("saves the host's appearance, and puts it back when the host refuses", async () => {
    const settings = { appearance: "system" } as Settings;
    const patchSettings = vi.fn((p: Partial<Settings>) => Promise.resolve({ ...settings, ...p }));
    useStore.setState({ api: { patchSettings } as unknown as ChatApi, settings });
    await saveSettings({ appearance: "dark" });
    expect(useStore.getState().settings?.appearance).toBe("dark");
    patchSettings.mockImplementationOnce(() => Promise.reject(new Error("no")));
    await saveSettings({ appearance: "light" });
    expect(useStore.getState().settings?.appearance).toBe("dark");
  });
});

describe("the chat rows, as today's sidebar", () => {
  beforeEach(() => {
    localStorage.clear();
    save({});
  });
  afterEach(cleanup);

  it("show each chat's age", () => {
    useStore.setState({ app: { ...emptyApp(), conversations: { c1: { ...chat, updated_at: Date.now() - 3 * 3_600_000 - 300_000 } } } });
    render(
      <Tooltip.Provider>
        <Sidebar onSearch={() => {}} onSettings={() => {}} onHide={() => {}} />
      </Tooltip.Provider>,
    );
    expect(screen.getByRole("link", { name: /Greeter/ }).textContent).toContain("3 h");
  });

  it("keep the Pinned section with its hint while nothing is pinned", () => {
    setup(false);
    expect(screen.getByText("Hold ⇧ and click a chat to pin it, or use the right-click menu.")).toBeTruthy();
  });

  it("grouped by project, an empty Pinned keeps its hint: only a state filter hides pinned chats", () => {
    setListView({ ...DEFAULT_VIEW, grouping: "project" });
    setup(false);
    expect(screen.getByText("Hold ⇧ and click a chat to pin it, or use the right-click menu.")).toBeTruthy();
    expect(screen.queryByText("No pinned chat matches the list's filter.")).toBeNull();
  });

  it("grouped by project, a chat sits under the project its job made, as the host stored it, after a reload too (B1); a job never files a chat the person moved", async () => {
    // A reload keeps only the running jobs in the store: the finished ones come from the host's job list.
    setListView({ ...DEFAULT_VIEW, grouping: "project" });
    const jobs = vi.fn(() =>
      Promise.resolve({
        jobs: [
          { id: "j1", conversation_id: "c1", message_id: "m", project: "hello-app", project_dir: "/p/chat/hello-app-ab12cd", status: "done", started_at: 1, steps: [], changes: [] },
          { id: "j2", conversation_id: "c2", message_id: "m", project: "hello-app", project_dir: "/p/chat/hello-app-ab12cd", status: "done", started_at: 2, steps: [], changes: [] },
        ],
      }),
    );
    // c1: the host stored the project its job made (option A, 2026-12-10); c2: moved to «Chat» after its job.
    const made: Conversation = { ...chat, project: "chat/hello-app-ab12cd" };
    const other: Conversation = { ...chat, id: "c2", title: "Weather", project: null };
    useStore.setState({ api: { jobs } as unknown as ChatApi, app: { ...emptyApp(), conversations: { c1: made, c2: other } } });
    render(
      <Tooltip.Provider>
        <Sidebar onSearch={() => {}} onSettings={() => {}} onHide={() => {}} />
      </Tooltip.Provider>,
    );
    // The project's readable name, never its folder's slug; its chats beneath its row; the others in the Chats section.
    expect(await screen.findByText("Hello app")).toBeTruthy();
    expect(screen.queryByText("hello-app-ab12cd")).toBeNull();
    const group = (name: string) => screen.getByText(name).closest("[data-project-row]")!.parentElement!;
    expect(group("Hello app").textContent).toContain("Greeter");
    const chats = document.querySelector("[data-section=chats]")!;
    expect(chats.textContent).toContain("Weather");
    expect(chats.textContent).not.toContain("Greeter");
  });

  it("pin with ⇧-click, as today, and with ⌥-click", async () => {
    const patchConversation = vi.fn(() => Promise.resolve(chat));
    useStore.setState({ api: { patchConversation } as unknown as ChatApi, app: { ...emptyApp(), conversations: { c1: chat } } });
    render(
      <Tooltip.Provider>
        <Sidebar onSearch={() => {}} onSettings={() => {}} onHide={() => {}} />
      </Tooltip.Provider>,
    );
    fireEvent.click(screen.getByRole("link", { name: /Greeter/ }), { shiftKey: true });
    expect(patchConversation).toHaveBeenLastCalledWith("c1", { pinned: true });
    expect(useStore.getState().app.conversations.c1?.pinned).toBe(true);
    fireEvent.click(screen.getByRole("link", { name: /Greeter/ }), { altKey: true });
    expect(patchConversation).toHaveBeenLastCalledWith("c1", { pinned: false });
  });

  it("open a project's menu on a right click, not WebKit's Look Up", async () => {
    useStore.setState({ api: {} as unknown as ChatApi, app: { ...emptyApp(), conversations: { c1: { ...chat, project: "progetto-0123456789ab" } } } });
    render(
      <Tooltip.Provider>
        <Sidebar onSearch={() => {}} onSettings={() => {}} onHide={() => {}} />
      </Tooltip.Provider>,
    );
    const row = screen.getByText("Progetto 0123456789ab").closest("[data-project-row]")!;
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    row.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    const menu = await screen.findByRole("menu");
    for (const item of ["New chat", "Move up", "Move down", "Sort A to Z", "Group", "Collapse all", "Expand all", "Rename…", "Show in Finder", "Archive all (1)", "Delete all chats (1)"])
      expect(menu.textContent).toContain(item);
  });

  it("open the chat's menu on a right click", async () => {
    setup(false);
    fireEvent.contextMenu(screen.getByRole("link", { name: /Greeter/ }));
    const menu = await screen.findByRole("menu");
    expect(menu.textContent).toContain("Rename");
    expect(menu.textContent).toContain("Pin");
  });
});

describe("the chat list's rows keep a gap (Giuseppe, 2026-12-05)", () => {
  afterEach(cleanup);

  it("puts every row in a spaced list, so the active outline and a hovered fill never touch", () => {
    const second = { ...chat, id: "c2", title: "Second" };
    useStore.setState({ api: {} as unknown as ChatApi, app: { ...emptyApp(), conversations: { c1: chat, c2: second } } });
    render(
      <Tooltip.Provider>
        <Sidebar onSearch={() => {}} onSettings={() => {}} onHide={() => {}} />
      </Tooltip.Provider>,
    );
    for (const title of ["Greeter", "Second"]) {
      const row = screen.getByText(title).closest(".group\\/row")!;
      const list = row.parentElement!;
      expect(list.hasAttribute("data-chat-rows")).toBe(true);
      expect(list.className).toContain("gap-[3px]");
    }
  });
});

// Giuseppe, 2026-12-05 (via S7): «vorrei anche nella sei i divisori di pinned e today così». 0.5's sidebar
// (WorkspaceViews.swift SectionHeaderView): a ring, the label in small capitals, a rule to the edge; a click folds the
// section, which then shows a right chevron and how many it holds; folded lasts while the app runs.
describe("the chat list's section headers, as 0.5's", () => {
  beforeEach(() => {
    localStorage.clear();
    save({});
    resetFolded();
  });
  afterEach(cleanup);

  const header = (name: RegExp) => screen.getByRole("button", { name });

  it("each section is a header with a rule; a click folds it, showing the count, and unfolds it again", () => {
    setListView({ grouping: "date" });
    setup(false);
    const today = header(/^Today/);
    expect(today.getAttribute("aria-expanded")).toBe("true");
    expect(today.querySelector("[data-section-rule]")).toBeTruthy();
    expect(screen.getByRole("link", { name: /Greeter/ })).toBeTruthy();
    fireEvent.click(today);
    expect(header(/^Today/).getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByRole("link", { name: /Greeter/ })).toBeNull();
    expect(header(/^Today/).textContent).toBe("Today1");
    fireEvent.click(header(/^Today/));
    expect(screen.getByRole("link", { name: /Greeter/ })).toBeTruthy();
  });

  it("an empty Pinned shows no count, and folded hides its hint", () => {
    setup(false);
    const pinned = header(/^Pinned/);
    expect(pinned.textContent).toBe("Pinned");
    fireEvent.click(pinned);
    expect(header(/^Pinned/).textContent).toBe("Pinned");
    expect(screen.queryByText("Hold ⇧ and click a chat to pin it, or use the right-click menu.")).toBeNull();
  });

  it("a folded section stays folded when the list is drawn again (while the app runs)", () => {
    setListView({ grouping: "date" });
    setup(false);
    fireEvent.click(header(/^Today/));
    cleanup();
    setup(false);
    expect(header(/^Today/).getAttribute("aria-expanded")).toBe("false");
  });

  it("no Folders section any more: the header names projects, «+» is a new chat and a folder icon adds a project", () => {
    setup(false);
    expect(screen.queryByRole("button", { name: /^Folders/ })).toBeNull();
    expect(screen.getByText("Projects")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Arrange the list" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Add project (existing folder)" })).toBeTruthy();
    location.hash = "#/c/c1";
    fireEvent.click(screen.getByRole("button", { name: "Start a new chat" }));
    expect(location.hash === "" || location.hash === "#/").toBe(true);
  });
});
