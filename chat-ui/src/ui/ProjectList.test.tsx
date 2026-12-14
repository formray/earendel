import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation } from "@/contract";
import { emptyApp } from "@/state/app";
import { useDraftChoice } from "@/state/choice";
import { pref, save, setPref } from "@/settings/prefs";
import { leaveProject, useEntered, useHostProjects } from "@/state/projects";
import { DEFAULT_VIEW, setListView } from "@/state/listView";
import { useStore } from "@/state/store";
import { resetFolded, Sidebar } from "./Sidebar";

const now = Date.now();
const chat = (id: string, title: string, at: number, extra: Partial<Conversation> = {}): Conversation => ({
  id, title, created_at: at, updated_at: at, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1, ...extra,
});

/** Two projects (one the person chose, one a job made; both stored on their chats), a chat with no project, a project with no chat. */
function setup(api: Partial<ChatApi> = {}) {
  const jobs = vi.fn(() =>
    Promise.resolve({ jobs: [{ id: "j1", conversation_id: "snake1", message_id: "m", project: "snake", project_dir: "/p/Projects/chat/snake-game-ab12cd", status: "delivered", started_at: 1, steps: [], changes: [] }] }),
  );
  const request = vi.fn(() => Promise.resolve({ projects: [{ project_id: "progetto-0123456789ab", name: "Sito di Anna" }, { project_id: "progetto-ffffffffffff", name: "Vuoto" }] }));
  const patchConversation = vi.fn((id: string, p: object) => Promise.resolve({ ...useStore.getState().app.conversations[id]!, ...p }));
  const deleteConversation = vi.fn(() => Promise.resolve({}));
  const full = { jobs, host: () => ({ request }), patchConversation, deleteConversation, ...api };
  useStore.setState({
    api: full as unknown as ChatApi,
    app: {
      ...emptyApp(),
      conversations: {
        // Its job made the project: the host stored it on the chat (option A, 2026-12-10).
        snake1: chat("snake1", "Snake", now - 1000, { project: "chat/snake-game-ab12cd" }),
        site1: chat("site1", "Header", now - 2000, { project: "progetto-0123456789ab" }),
        site2: chat("site2", "Footer", now - 3000, { project: "progetto-0123456789ab" }),
        loose: chat("loose", "Weather", now - 500),
      },
    },
  });
  render(
    <Tooltip.Provider>
      <Sidebar onSearch={() => {}} onSettings={() => {}} onHide={() => {}} />
    </Tooltip.Provider>,
  );
  return full;
}

const projectRow = (name: string) => screen.getByText(name).closest("[data-project-row]") as HTMLElement;
const section = (name: string) => projectRow(name).parentElement!;
const chatsSection = () => document.querySelector("[data-section=chats]") as HTMLElement;
const order = () => [...document.querySelectorAll("[data-project-row]")].map((r) => r.getAttribute("data-project-row"));
async function menuOf(name: string) {
  fireEvent.contextMenu(projectRow(name));
  return screen.findByRole("menu");
}
const pick = async (name: string, item: string | RegExp) => fireEvent.click(within(await menuOf(name)).getByRole("menuitem", { name: item }));

describe("the sidebar's projects (Giuseppe, 2026-12-10: as Claude desktop's)", () => {
  beforeEach(() => {
    localStorage.clear();
    save({});
    useHostProjects.setState({ names: {}, owned: [], dirs: {}, jobs: {} });
    useDraftChoice.setState({ model: null, reasoning: null, project: null });
    useEntered.setState({ id: null, active: null });
    resetFolded();
    location.hash = "#/";
  });
  afterEach(cleanup);

  it("the projects in Hermes' order (added folders before job-made ones), no counts; a project with no chat shows too", async () => {
    setup();
    await screen.findByText("Snake game");
    await screen.findByText("Sito di Anna");
    expect(order()).toEqual(["progetto-0123456789ab", "progetto-ffffffffffff", "chat/snake-game-ab12cd"]);
    expect(projectRow("Sito di Anna").textContent).toBe("Sito di Anna");
    // The chevron only where there are chats to show or hide.
    expect(within(projectRow("Sito di Anna")).getByRole("button", { name: "Hide the chats of “Sito di Anna”" })).toBeTruthy();
    expect(within(projectRow("Vuoto")).queryByRole("button", { name: /chats of/ })).toBeNull();
    expect(section("Sito di Anna").textContent).toContain("Header");
    expect(section("Snake game").textContent).toContain("Snake");
    // An empty project says what to do, and does it.
    fireEvent.click(within(section("Vuoto")).getByRole("button", { name: "New chat in this project" }));
    expect(useDraftChoice.getState().project).toBe("progetto-ffffffffffff");
    expect(chatsSection().textContent).toContain("Weather");
    expect(document.body.textContent).not.toMatch(/SNAKE|snake-game-ab12cd/);
  });

  it("move up, move down and sort A to Z reorder the projects and keep the order in the settings", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    await pick("Vuoto", "Move up");
    expect(order()).toEqual(["progetto-ffffffffffff", "progetto-0123456789ab", "chat/snake-game-ab12cd"]);
    expect(pref("EarendelProjectOrder")).toEqual(["progetto-ffffffffffff", "progetto-0123456789ab", "chat/snake-game-ab12cd"]);
    await pick("Vuoto", "Move down");
    expect(order()[1]).toBe("progetto-ffffffffffff");
    await pick("Vuoto", "Sort A to Z");
    expect(order()).toEqual(["progetto-0123456789ab", "chat/snake-game-ab12cd", "progetto-ffffffffffff"]);
    // The first cannot go up.
    const menu = await menuOf("Sito di Anna");
    expect(within(menu).getByRole("menuitem", { name: "Move up" }).getAttribute("aria-disabled")).toBe("true");
  });

  it("collapse all and expand all fold every section, and the folded state is kept in the settings", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    await pick("Sito di Anna", "Collapse all");
    expect(screen.queryByText("Header")).toBeNull();
    expect(screen.queryByText("Weather")).toBeNull();
    expect(pref("EarendelProjectsFolded")).toEqual(["@chat", "progetto-0123456789ab", "progetto-ffffffffffff", "chat/snake-game-ab12cd"]);
    // Drawn again (a restart reads the same settings): still folded.
    cleanup();
    setup();
    await screen.findByText("Sito di Anna");
    expect(screen.queryByText("Header")).toBeNull();
    await pick("Vuoto", "Expand all");
    expect(screen.getByText("Header")).toBeTruthy();
    expect(pref("EarendelProjectsFolded")).toEqual([]);
    // A click on a row folds only that one.
    fireEvent.click(within(projectRow("Sito di Anna")).getByRole("button", { name: "Hide the chats of “Sito di Anna”" }));
    expect(screen.queryByText("Header")).toBeNull();
    expect(screen.getByText("Weather")).toBeTruthy();
  });

  it("rename changes the name shown only, kept in the settings; the folder keeps its own", async () => {
    setup();
    await screen.findByText("Snake game");
    await pick("Snake game", "Rename…");
    const box = await screen.findByRole("textbox");
    fireEvent.change(box, { target: { value: "Il serpente" } });
    fireEvent.submit(box.closest("form")!);
    expect(await screen.findByText("Il serpente")).toBeTruthy();
    expect(pref("EarendelProjectNames")).toEqual({ "chat/snake-game-ab12cd": "Il serpente" });
    expect(order()[2]).toBe("chat/snake-game-ab12cd");
  });

  it("new chat from a project's menu starts the new chat in that project", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    location.hash = "#/c/loose";
    await pick("Sito di Anna", "New chat");
    expect(useDraftChoice.getState().project).toBe("progetto-0123456789ab");
    expect(location.hash).toBe("#/");
  });

  it("the New chat button while a project's chat is open starts in that project; from «Chat» in none", async () => {
    setup();
    await screen.findByText("Snake game");
    location.hash = "#/c/snake1";
    fireEvent.click(screen.getByRole("button", { name: /^New chat(?! )/ }));
    expect(useDraftChoice.getState().project).toBe("chat/snake-game-ab12cd");
    location.hash = "#/c/loose";
    fireEvent.click(screen.getByRole("button", { name: /^New chat(?! )/ }));
    expect(useDraftChoice.getState().project).toBeNull();
  });

  it("delete all chats asks first, naming how many, and deletes the chats only", async () => {
    const api = setup();
    await screen.findByText("Sito di Anna");
    await pick("Sito di Anna", "Delete all chats (2)");
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog.textContent).toContain("Delete 2 chats of “Sito di Anna”?");
    expect(dialog.textContent).toContain("The project's folder and its files on this Mac stay as they are.");
    expect(api.deleteConversation).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete 2 chats" }));
    await waitFor(() => expect(api.deleteConversation).toHaveBeenCalledTimes(2));
    expect(api.deleteConversation).toHaveBeenCalledWith("site1");
    expect(api.deleteConversation).toHaveBeenCalledWith("site2");
    expect(useStore.getState().app.conversations.loose).toBeTruthy();
  });

  it("archive all archives the project's chats, keeping an old folder's link, with Undo", async () => {
    const api = setup();
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, site2: { ...s.app.conversations.site2!, folder_id: "f1" } } } })));
    await screen.findByText("Sito di Anna");
    await pick("Sito di Anna", "Archive all (2)");
    expect(api.patchConversation).toHaveBeenCalledWith("site1", { archived: true });
    expect(api.patchConversation).toHaveBeenCalledWith("site2", { archived: true, folder_id: "f1" });
    expect(useStore.getState().app.conversations.site1?.archived).toBe(true);
    act(() => useStore.getState().toast!.action!.run());
    expect(api.patchConversation).toHaveBeenLastCalledWith("site2", { archived: false, folder_id: "f1" });
  });

  it("Show in Finder opens the project's folder", async () => {
    const revealInFinder = vi.fn(() => Promise.resolve());
    (window as { earendelShell?: unknown }).earendelShell = { revealInFinder };
    try {
      setup();
      await screen.findByText("Snake game");
      await waitFor(() => expect(useHostProjects.getState().dirs["chat/snake-game-ab12cd"]).toBeTruthy());
      await pick("Snake game", "Show in Finder");
      expect(revealInFinder).toHaveBeenCalledWith("/p/Projects/chat/snake-game-ab12cd");
    } finally {
      delete (window as { earendelShell?: unknown }).earendelShell;
    }
  });

  it("dragging a chat onto a project's row moves it there", async () => {
    const api = setup();
    await screen.findByText("Sito di Anna");
    const data = new Map<string, string>();
    const dataTransfer = { setData: (k: string, v: string) => data.set(k, v), getData: (k: string) => data.get(k) ?? "", get types() { return [...data.keys()]; }, effectAllowed: "", dropEffect: "" };
    fireEvent.dragStart(screen.getByText("Weather").closest(".group\\/row")!, { dataTransfer });
    fireEvent.dragOver(projectRow("Sito di Anna"), { dataTransfer });
    fireEvent.drop(projectRow("Sito di Anna"), { dataTransfer });
    expect(api.patchConversation).toHaveBeenCalledWith("loose", { project: "progetto-0123456789ab" });
    await waitFor(() => expect(section("Sito di Anna").textContent).toContain("Weather"));
  });

  it("dragging a project's row puts it before or after another, and keeps the order (Hermes' reorderable overview)", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    const data = new Map<string, string>();
    const dataTransfer = { setData: (k: string, v: string) => data.set(k, v), getData: (k: string) => data.get(k) ?? "", get types() { return [...data.keys()]; }, effectAllowed: "", dropEffect: "" };
    fireEvent.dragStart(projectRow("Snake game"), { dataTransfer });
    // In the test's layout every row has no height: the pointer counts as in the row's upper half, «before».
    fireEvent.dragOver(projectRow("Sito di Anna"), { dataTransfer, clientY: -1 });
    fireEvent.drop(projectRow("Sito di Anna"), { dataTransfer });
    expect(pref("EarendelProjectOrder")).toEqual(["chat/snake-game-ab12cd", "progetto-0123456789ab", "progetto-ffffffffffff"]);
    await waitFor(() => expect(order()).toEqual(["chat/snake-game-ab12cd", "progetto-0123456789ab", "progetto-ffffffffffff"]));
  });

  it("the name enters the project, as Hermes: the header names it, only its chats show, and «All projects» or «Show projects» goes back", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    fireEvent.click(screen.getByRole("button", { name: "Sito di Anna" }));
    expect(useEntered.getState()).toEqual({ id: "progetto-0123456789ab", active: "progetto-0123456789ab" });
    // On the new chat, entering points it at the project, as Hermes moves a fresh draft's folder.
    expect(useDraftChoice.getState().project).toBe("progetto-0123456789ab");
    await waitFor(() => expect(document.querySelector("[data-project-row]")).toBeNull());
    const nav = screen.getByRole("navigation");
    expect(nav.textContent).toContain("Header");
    expect(nav.textContent).toContain("Footer");
    expect(nav.textContent).not.toContain("Weather");
    expect(screen.getByTitle("Sito di Anna")).toBeTruthy();
    // No new-chat «+» and no list menu inside, as Hermes' header there.
    expect(screen.queryByRole("button", { name: "Start a new chat" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Arrange the list" })).toBeNull();
    // The top «New chat» starts in the entered project.
    fireEvent.click(screen.getByRole("button", { name: /^New chat/ }));
    expect(useDraftChoice.getState().project).toBe("progetto-0123456789ab");
    fireEvent.click(screen.getByRole("button", { name: "All projects" }));
    await screen.findByText("Weather");
    expect(useEntered.getState().id).toBe(null);
    // Entering is kept across a restart (this window's storage), as Hermes keeps its scope.
    fireEvent.click(screen.getByRole("button", { name: "Vuoto" }));
    expect(localStorage.getItem("earendel.project-entered")).toBe("progetto-ffffffffffff");
    fireEvent.click(await screen.findByRole("button", { name: "Show projects" }));
    await screen.findByText("Weather");
    act(leaveProject);
  });

  it("the project last entered among the added folders is the active one, first in the overview (Hermes' active project)", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    fireEvent.click(screen.getByRole("button", { name: "Vuoto" }));
    fireEvent.click(await screen.findByRole("button", { name: "All projects" }));
    await waitFor(() => expect(order()).toEqual(["progetto-ffffffffffff", "progetto-0123456789ab", "chat/snake-game-ab12cd"]));
    // A job-made project entered does not become the active one.
    fireEvent.click(screen.getByRole("button", { name: "Snake game" }));
    expect(useEntered.getState().active).toBe("progetto-ffffffffffff");
    act(leaveProject);
  });

  it("after a restart inside a project, the new chat on screen starts in it (Hermes' followEnteredProjectCwd)", async () => {
    useEntered.setState({ id: "progetto-0123456789ab", active: "progetto-0123456789ab" });
    setup();
    act(() => useStore.setState({ boot: "ready" }));
    await waitFor(() => expect(useDraftChoice.getState().project).toBe("progetto-0123456789ab"));
    expect(screen.getByRole("button", { name: "All projects" })).toBeTruthy();
    act(leaveProject);
  });

  it("a project entered that is gone once everything is read sends the list back to all projects (Hermes' stale scope)", async () => {
    useEntered.setState({ id: "chat/gone-123456", active: null });
    setup();
    act(() => useStore.setState({ boot: "ready" }));
    await screen.findByText("Weather");
    await waitFor(() => expect(useEntered.getState().id).toBe(null));
    // «New chat» then starts with no project, never in the vanished one.
    fireEvent.click(screen.getAllByRole("button", { name: /^New chat/ })[0]!);
    expect(useDraftChoice.getState().project).toBe(null);
  });

  it("inside a project, five chats show, then «Show n more» adds the rest, as Hermes' lanes", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    const more = Object.fromEntries(Array.from({ length: 5 }, (_, i) => [`x${i}`, chat(`x${i}`, `Extra ${i}`, now - 10_000 - i * 1000, { project: "progetto-0123456789ab" })]));
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, ...more } } })));
    fireEvent.click(screen.getByRole("button", { name: "Sito di Anna" }));
    const nav = screen.getByRole("navigation");
    await waitFor(() => expect(nav.textContent).toContain("Extra 2"));
    // Header and Footer are newest, then Extra 0–2: Extra 3 and 4 wait behind the button.
    expect(nav.textContent).not.toContain("Extra 3");
    fireEvent.click(screen.getByRole("button", { name: "Show 2 more in Sito di Anna" }));
    expect(nav.textContent).toContain("Extra 4");
    expect(screen.queryByRole("button", { name: /^Show \d+ more/ })).toBeNull();
    act(leaveProject);
  });

  it("the header's «Mark all as read» shows only while a chat is unread", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    expect(screen.queryByRole("button", { name: "Mark all as read" })).toBeNull();
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, loose: { ...s.app.conversations.loose!, last_read_at: 1 } } } })));
    const mark = await screen.findByRole("button", { name: "Mark all as read" });
    fireEvent.click(mark);
    await waitFor(() => expect(screen.queryByRole("button", { name: "Mark all as read" })).toBeNull());
  });

  it("a chat moves from its menu to another project; as Hermes, the list has every other project and never «Chat»", async () => {
    const api = setup();
    await screen.findByText("Snake game");
    const openSub = async (title: string) => {
      fireEvent.contextMenu(screen.getByText(title).closest(".group\\/row")!);
      const menu = await screen.findByRole("menu");
      const trigger = within(menu).getByRole("menuitem", { name: "Move to project" });
      fireEvent.keyDown(trigger, { key: "ArrowRight" });
      return (await screen.findAllByRole("menu")).at(-1)!;
    };
    let sub = await openSub("Header");
    expect(within(sub).getAllByRole("menuitem").map((i) => i.textContent)).toEqual(["Vuoto", "Snake game"]);
    sub = await openSub("Weather");
    expect(within(sub).queryByRole("menuitem", { name: /^Chat/ })).toBeNull();
    sub = await openSub("Snake");
    fireEvent.click(within(sub).getByRole("menuitem", { name: /Sito di Anna/ }));
    expect(api.patchConversation).toHaveBeenLastCalledWith("snake1", { project: "progetto-0123456789ab" });
  });

  it("Group › Updated gives the by-day list back (0.5's option); Project is the default", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    expect(pref("EarendelSessionGrouping")).toBe("project");
    const menu = await menuOf("Sito di Anna");
    fireEvent.keyDown(within(menu).getByRole("menuitem", { name: /^Group/ }), { key: "ArrowRight" });
    const sub = (await screen.findAllByRole("menu")).at(-1)!;
    act(() => fireEvent.click(within(sub).getByRole("menuitemradio", { name: "Updated" })));
    expect(pref("EarendelSessionGrouping")).toBe("date");
    await waitFor(() => expect(document.querySelector("[data-project-row]")).toBeNull());
    expect(screen.getByRole("button", { name: /^Today/ })).toBeTruthy();
  });

  it("a project lists its first three chats (Hermes), then «Show all n chats»; the open chat always shows; the list's menu can show them all", async () => {
    const many = Object.fromEntries(Array.from({ length: 7 }, (_, i) => [`m${i}`, chat(`m${i}`, `Note ${i}`, now - 10_000 - i * 1000, { project: "progetto-0123456789ab" })]));
    setup();
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, ...many } } })));
    await screen.findByText("Sito di Anna");
    expect(section("Sito di Anna").textContent).not.toContain("Note 6");
    act(() => {
      location.hash = "#/c/m6";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(section("Sito di Anna").textContent).toContain("Note 6"));
    expect(section("Sito di Anna").textContent).not.toContain("Note 5");
    fireEvent.click(within(section("Sito di Anna")).getByRole("button", { name: "Show all 9 chats" }));
    expect(section("Sito di Anna").textContent).toContain("Note 5");
    fireEvent.click(within(section("Sito di Anna")).getByRole("button", { name: "Show fewer" }));
    expect(section("Sito di Anna").textContent).not.toContain("Note 5");
    act(() => {
      setPref("EarendelProjectsShowAll", true);
    });
    expect(section("Sito di Anna").textContent).toContain("Note 5");
    expect(within(section("Sito di Anna")).queryByRole("button", { name: /Show all/ })).toBeNull();
  });

  it("marks the project of the chat on screen", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    act(() => {
      location.hash = "#/c/site1";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(projectRow("Sito di Anna").hasAttribute("data-here")).toBe(true));
    expect(projectRow("Snake game").hasAttribute("data-here")).toBe(false);
  });

  it("on the new chat, marks the project chosen for it; the Chats section stays even when empty, and Pinned is a row like a project", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    act(() => useDraftChoice.setState({ project: "progetto-0123456789ab" }));
    await waitFor(() => expect(projectRow("Sito di Anna").hasAttribute("data-here")).toBe(true));
    expect(projectRow("Snake game").hasAttribute("data-here")).toBe(false);
    act(() => useDraftChoice.setState({ project: undefined }));
    expect(screen.getByRole("button", { name: /^Pinned/ }).className).not.toContain("uppercase");
    // The Chats section has no project menu; it starts a chat with no project, and stays with no chat in it.
    fireEvent.contextMenu(chatsSection());
    expect(screen.queryByRole("menu")).toBeNull();
    expect(within(chatsSection()).queryByRole("button", { name: "Project actions" })).toBeNull();
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, loose: { ...s.app.conversations.loose!, project: "progetto-ffffffffffff" } } } })));
    await waitFor(() => expect(chatsSection().textContent).not.toContain("Weather"));
    expect(within(chatsSection()).getByRole("button", { name: "New chat with no project" })).toBeTruthy();
  });

  it("the list's one menu, Hermes-style: group, order, show all, status, archived, reset, collapse, expand, mark all as read", async () => {
    const api = setup();
    await screen.findByText("Sito di Anna");
    useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, loose: { ...s.app.conversations.loose!, last_read_at: now - 10_000 } } } }));
    const trigger = screen.getByRole("button", { name: "Arrange the list" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    const menu = await screen.findByRole("menu");
    // Hermes' short labels (Giuseppe, 2026-12-10); the value chosen stays at the right.
    for (const item of ["Add project…", "Group", "Project", "Order", "Last activity", "All chats", "Filters", "Status", "Archived", "Reset", "Collapse all", "Expand all", "Mark as read"])
      expect(menu.textContent).toContain(item);
    expect(menu.textContent).not.toContain("existing folder");
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Mark as read" }));
    expect(api.patchConversation).toHaveBeenCalledWith("loose", { last_read_at: expect.any(Number) });
  });

  it("Pinned, Projects and Archived keep 0.5's header: the ring, the small capitals, the rule, the chevron", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    act(() => {
      useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, old: chat("old", "Old notes", now - 50_000, { archived: true }) } } }));
      setListView({ archived: true });
    });
    const nav = screen.getByRole("navigation");
    for (const name of ["Pinned", "Projects", "Archived"]) {
      const head = within(nav).getByRole("button", { name: new RegExp(`^${name}(?! chats)`) });
      expect(head.querySelector("[data-section-ring]"), name).not.toBeNull();
      expect(head.querySelector("[data-section-rule]"), name).not.toBeNull();
      expect(head.getAttribute("aria-expanded"), name).toBe("true");
      // The section's own word is never cut («PROJE…», Giuseppe 2026-12-10): it does not shrink or truncate.
      const word = within(head).getByText(name);
      expect(word.className, name).toContain("shrink-0");
      expect(word.className, name).not.toContain("truncate");
    }
    // Its buttons sit over the rule and show on hover, focus or an open menu: they take no room from the word.
    const actions = within(nav).getByRole("button", { name: "Arrange the list" }).closest("[data-section-actions]");
    expect(actions?.className).toContain("absolute");
    expect(actions?.className).toContain("group-hover/head:opacity-100");
    expect(actions?.className).toContain("focus-within:opacity-100");
    // The Projects header folds the projects, as 0.5's sections fold, and then says how many projects it holds.
    fireEvent.click(within(nav).getByRole("button", { name: /^Projects/ }));
    expect(nav.textContent).not.toContain("Sito di Anna");
    expect(within(nav).getByRole("button", { name: /^Projects/ }).textContent).toBe("Projects3");
    fireEvent.click(within(nav).getByRole("button", { name: /^Projects/ }));
    expect(nav.textContent).toContain("Sito di Anna");
    act(() => setListView(DEFAULT_VIEW));
  });

  it("Group › Status bands the chats by the Status filter's states, each under 0.5's header", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    act(() => setListView({ grouping: "status" }));
    const nav = screen.getByRole("navigation");
    await waitFor(() => expect(within(nav).getByRole("button", { name: /^Finished/ })).toBeTruthy());
    expect(within(nav).getByRole("button", { name: /^Finished/ }).querySelector("[data-section-ring]")).not.toBeNull();
    expect(within(nav).getByRole("button", { name: /^Chats/ })).toBeTruthy();
    // No project rows in this grouping.
    expect(screen.queryByRole("button", { name: "Sito di Anna" })).toBeNull();
    // Folded, the Chats header says how many chats it holds, not how many bands.
    fireEvent.click(within(nav).getByRole("button", { name: /^Chats/ }));
    expect(within(nav).getByRole("button", { name: /^Chats/ }).textContent).toBe("Chats4");
    fireEvent.click(within(nav).getByRole("button", { name: /^Chats/ }));
    act(() => setListView(DEFAULT_VIEW));
  });

  it("a job-made project shows its short name, and its request in the tip of the row and of the header inside it", async () => {
    const request = vi.fn(() =>
      Promise.resolve({ projects: [{ project_id: "progetto-0123456789ab", name: "Sito di Anna" }, { project_id: "chat/snake-game-ab12cd", name: "Snake Game", request: "Make me a snake game with levels" }] }),
    );
    setup({ host: () => ({ request }) } as unknown as Partial<ChatApi>);
    const row = await screen.findByRole("button", { name: "Snake Game" });
    expect(row.getAttribute("title")).toBe("Open “Snake Game”\nMake me a snake game with levels");
    expect(screen.getByRole("button", { name: "Sito di Anna" }).getAttribute("title")).toBe("Open “Sito di Anna”");
    fireEvent.click(row);
    await waitFor(() => expect(screen.getByTitle("Make me a snake game with levels").textContent).toBe("Snake Game"));
    act(leaveProject);
  });

  it("projects and the chats with no project are two sections, each with 0.5's header (Giuseppe, 2026-12-10: «Chat» read like a project)", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    const nav = screen.getByRole("navigation");
    // No «Chat» row among the projects: the Projects section lists projects only.
    expect(order()).toEqual(["progetto-0123456789ab", "progetto-ffffffffffff", "chat/snake-game-ab12cd"]);
    const head = within(nav).getByRole("button", { name: /^Chats/ });
    expect(head.querySelector("[data-section-ring]")).not.toBeNull();
    expect(head.querySelector("[data-section-rule]")).not.toBeNull();
    expect(head.getAttribute("aria-expanded")).toBe("true");
    const chats = chatsSection();
    expect(chats.textContent).toContain("Weather");
    expect(chats.textContent).not.toContain("Header");
    // Below the projects; its first row starts a chat with no project.
    expect(within(nav).getByRole("button", { name: /^Projects/ }).compareDocumentPosition(head) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const first = within(chats).getAllByRole("button")[1]!;
    expect(first.textContent).toBe("New chat with no project");
    act(() => useDraftChoice.setState({ project: "progetto-0123456789ab" }));
    fireEvent.click(first);
    expect(useDraftChoice.getState().project).toBeNull();
  });

  it("each section folds on its own and, folded, counts its own", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    const nav = screen.getByRole("navigation");
    fireEvent.click(within(nav).getByRole("button", { name: /^Projects/ }));
    expect(nav.textContent).not.toContain("Sito di Anna");
    expect(nav.textContent).toContain("Weather");
    expect(within(nav).getByRole("button", { name: /^Projects/ }).textContent).toBe("Projects3");
    fireEvent.click(within(nav).getByRole("button", { name: /^Projects/ }));
    fireEvent.click(within(nav).getByRole("button", { name: /^Chats/ }));
    expect(nav.textContent).not.toContain("Weather");
    expect(nav.textContent).toContain("Sito di Anna");
    expect(within(nav).getByRole("button", { name: /^Chats/ }).textContent).toBe("Chats1");
    fireEvent.click(within(nav).getByRole("button", { name: /^Chats/ }));
    expect(nav.textContent).toContain("Weather");
  });

  it("the chats with no project list their first three, then «Show all n chats», as a project's", async () => {
    const many = Object.fromEntries(Array.from({ length: 4 }, (_, i) => [`l${i}`, chat(`l${i}`, `Loose ${i}`, now - 20_000 - i * 1000)]));
    setup();
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, ...many } } })));
    await screen.findByText("Sito di Anna");
    expect(chatsSection().textContent).toContain("Loose 1");
    expect(chatsSection().textContent).not.toContain("Loose 2");
    fireEvent.click(within(chatsSection()).getByRole("button", { name: "Show all 5 chats" }));
    expect(chatsSection().textContent).toContain("Loose 3");
  });

  it("dragging a project's chat onto the Chats section takes it out of its project, with Undo", async () => {
    const api = setup();
    await screen.findByText("Sito di Anna");
    const data = new Map<string, string>();
    const dataTransfer = { setData: (k: string, v: string) => data.set(k, v), getData: (k: string) => data.get(k) ?? "", get types() { return [...data.keys()]; }, effectAllowed: "", dropEffect: "" };
    fireEvent.dragStart(screen.getByText("Header").closest(".group\\/row")!, { dataTransfer });
    fireEvent.dragOver(chatsSection(), { dataTransfer });
    expect(chatsSection().hasAttribute("data-over")).toBe(true);
    fireEvent.drop(chatsSection(), { dataTransfer });
    expect(api.patchConversation).toHaveBeenCalledWith("site1", { project: null });
    expect(useStore.getState().toast?.text).toBe("“Header” moved to “Chats”.");
    await waitFor(() => expect(chatsSection().textContent).toContain("Header"));
    act(() => useStore.getState().toast!.action!.run());
    expect(api.patchConversation).toHaveBeenLastCalledWith("site1", { project: "progetto-0123456789ab" });
    // A chat with no project dropped there stays, and nothing is said.
    useStore.setState({ toast: null } as never);
    fireEvent.dragStart(screen.getByText("Weather").closest(".group\\/row")!, { dataTransfer });
    fireEvent.drop(chatsSection(), { dataTransfer });
    expect(useStore.getState().toast).toBeFalsy();
  });

  it("a chat whose job made its project goes to Chats when dragged there and stays: a chat's project is stored, never inferred from its job (Giuseppe, 2026-12-10, option A)", async () => {
    const api = setup();
    await screen.findByText("Snake game");
    const data = new Map<string, string>();
    const dataTransfer = { setData: (k: string, v: string) => data.set(k, v), getData: (k: string) => data.get(k) ?? "", get types() { return [...data.keys()]; }, effectAllowed: "", dropEffect: "" };
    fireEvent.dragStart(screen.getByText("Snake").closest(".group\\/row")!, { dataTransfer });
    fireEvent.drop(chatsSection(), { dataTransfer });
    expect(api.patchConversation).toHaveBeenCalledWith("snake1", { project: null });
    expect(useStore.getState().toast?.text).toBe("“Snake” moved to “Chats”.");
    // Its job still worked in the Snake folder: the chat stays where the person put it.
    await waitFor(() => expect(chatsSection().textContent).toContain("Snake"));
    act(() => useStore.getState().toast!.action!.run());
    expect(api.patchConversation).toHaveBeenLastCalledWith("snake1", { project: "chat/snake-game-ab12cd" });
    await waitFor(() => expect(chatsSection().textContent).not.toContain("Snake"));
    expect(section("Snake game").textContent).toContain("Snake");
  });

  it("a project Arc's job made stays in Projects when its only chat moves to Chats, as an added folder with no chat (rc.18)", async () => {
    // The host lists the folder the job made beside the added ones (`/projects/choices`).
    const request = vi.fn(() =>
      Promise.resolve({ projects: [{ project_id: "progetto-0123456789ab", name: "Sito di Anna" }, { project_id: "chat/snake-game-ab12cd", name: "Snake game" }] }),
    );
    setup({ host: () => ({ request }) } as unknown as Partial<ChatApi>);
    await screen.findByText("Snake game");
    await waitFor(() => expect(request).toHaveBeenCalled());
    const data = new Map<string, string>();
    const dataTransfer = { setData: (k: string, v: string) => data.set(k, v), getData: (k: string) => data.get(k) ?? "", get types() { return [...data.keys()]; }, effectAllowed: "", dropEffect: "" };
    fireEvent.dragStart(screen.getByText("Snake").closest(".group\\/row")!, { dataTransfer });
    fireEvent.drop(chatsSection(), { dataTransfer });
    await waitFor(() => expect(chatsSection().textContent).toContain("Snake"));
    expect(projectRow("Snake game")).toBeTruthy();
    expect(order()).toContain("chat/snake-game-ab12cd");
  });

  it("on the first run, with no project and no chat, each section says what goes in it (Giuseppe, 2026-12-10: clear to a first-time person)", async () => {
    const request = vi.fn(() => Promise.resolve({ projects: [] }));
    useStore.setState({ api: { jobs: vi.fn(() => Promise.resolve({ jobs: [] })), host: () => ({ request }) } as unknown as ChatApi, app: { ...emptyApp(), conversations: {} } });
    render(
      <Tooltip.Provider>
        <Sidebar onSearch={() => {}} onSettings={() => {}} onHide={() => {}} />
      </Tooltip.Provider>,
    );
    const nav = screen.getByRole("navigation");
    await waitFor(() => expect(nav.textContent).toContain("A project appears when Arc builds something for you, or when you add a folder."));
    expect(chatsSection().textContent).toContain("New chat with no project");
    expect(chatsSection().textContent).toContain("Chats with no project go here.");
    // The two sections speak for themselves: no third line below them.
    expect(nav.textContent).not.toContain("Your chats will appear here.");
    act(() => useStore.setState((s) => ({ app: { ...s.app, conversations: { loose: chat("loose", "Weather", now) } } })));
    await waitFor(() => expect(chatsSection().textContent).not.toContain("Chats with no project go here."));
  });

  it("every icon button of a project's row and a chat's row has a tip", async () => {
    setup();
    await screen.findByText("Sito di Anna");
    const tipOf = async (button: HTMLElement) => {
      act(() => button.focus());
      const tip = await screen.findByRole("tooltip");
      const text = tip.textContent;
      act(() => button.blur());
      await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
      return text;
    };
    expect(await tipOf(within(projectRow("Sito di Anna")).getByRole("button", { name: "Project actions" }))).toBe("Project actions");
    expect(await tipOf(within(projectRow("Sito di Anna")).getByRole("button", { name: "Hide the chats of “Sito di Anna”" }))).toBe("Hide the chats of “Sito di Anna”");
    expect(await tipOf(within(chatsSection()).getAllByRole("button", { name: "Chat actions" })[0]!)).toBe("Chat actions");
    // With its tip, the project's ⋯ still opens its menu.
    const more = within(projectRow("Sito di Anna")).getByRole("button", { name: "Project actions" });
    more.focus();
    fireEvent.keyDown(more, { key: "Enter" });
    expect(within(await screen.findByRole("menu")).getByRole("menuitem", { name: "Rename…" })).toBeTruthy();
  });

  it("a move says where the chat went, with Undo", async () => {
    const api = setup();
    await screen.findByText("Sito di Anna");
    const data = new Map<string, string>();
    const dataTransfer = { setData: (k: string, v: string) => data.set(k, v), getData: (k: string) => data.get(k) ?? "", get types() { return [...data.keys()]; }, effectAllowed: "", dropEffect: "" };
    fireEvent.dragStart(screen.getByText("Weather").closest(".group\\/row")!, { dataTransfer });
    fireEvent.drop(projectRow("Sito di Anna"), { dataTransfer });
    expect(useStore.getState().toast?.text).toBe("“Weather” moved to “Sito di Anna”.");
    act(() => useStore.getState().toast!.action!.run());
    expect(api.patchConversation).toHaveBeenLastCalledWith("loose", { project: null });
  });
});
