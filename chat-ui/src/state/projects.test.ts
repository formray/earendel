import { beforeEach, describe, expect, it } from "vitest";
import type { Conversation, Job } from "@/contract";
import { pref, save } from "@/settings/prefs";
import { useDraftChoice } from "./choice";
import {
  chatProject, foldAll, jobProjects, LOOSE, moveProject, newChatHere, newChatIn, noteJobs, orderProjects, placeProject, projectIdOfDir,
  projectLabel, readableName, refreshProjects, renameProject, sortProjects, toggleProject, unfoldAll, useHostProjects,
} from "./projects";
import { useStore } from "./store";

const job = (id: string, chat: string, started: number, dir: string) =>
  ({ id, conversation_id: chat, message_id: "m", project: "x", project_dir: dir, status: "delivered", started_at: started, steps: [], changes: [] }) as unknown as Job;

describe("a chat's project, as the host's runner picks its folder", () => {
  it("names a job's folder by the id the chat sends: chat/<name> for a chat's folder, the bare id for the person's own", () => {
    expect(projectIdOfDir("/p/Projects/chat/snake-ab12cd")).toBe("chat/snake-ab12cd");
    expect(projectIdOfDir("/p/Projects/owner/progetto-0123456789ab/")).toBe("progetto-0123456789ab");
    expect(projectIdOfDir("")).toBeNull();
  });

  it("each chat's newest job decides, with its folder", () => {
    expect(jobProjects([job("j1", "c1", 1, "/p/owner/greeter"), job("j2", "c1", 5, "/p/chat/api-123456"), job("j3", "c2", 3, "/p/chat/snake-ab12cd")])).toEqual({
      c1: { id: "chat/api-123456", dir: "/p/chat/api-123456" },
      c2: { id: "chat/snake-ab12cd", dir: "/p/chat/snake-ab12cd" },
    });
  });

  it("a chat's project is the one it names, a stored fact: never its job's folder (option A, 2026-12-10)", () => {
    expect(chatProject({ project: "progetto-0123456789ab" })).toBe("progetto-0123456789ab");
    expect(chatProject({ project: "chat/api-123456" })).toBe("chat/api-123456");
    expect(chatProject({ project: null })).toBeNull();
    expect(chatProject({ project: "  " })).toBeNull();
  });
});

describe("a project's name", () => {
  it("makes a chat folder's name readable, never the upper-case slug", () => {
    expect(readableName("chat/write-a-python-program-ab12cd")).toBe("Write a python program");
    expect(readableName("progetto-0123456789ab")).toBe("Progetto 0123456789ab");
  });

  it("the person's name first, then the host's, then the folder's made readable", () => {
    expect(projectLabel("chat/snake-ab12cd", { "chat/snake-ab12cd": "Il serpente" }, { "chat/snake-ab12cd": "Snake game" })).toBe("Il serpente");
    expect(projectLabel("chat/snake-ab12cd", {}, { "chat/snake-ab12cd": "Snake game" })).toBe("Snake game");
    expect(projectLabel("chat/snake-ab12cd", { "chat/snake-ab12cd": " " }, {})).toBe("Snake");
  });
});

describe("the host's project list", () => {
  it("keeps the host's names, but not a chat folder's bare name, and every project it lists, Arc's chat folders too (rc.18)", async () => {
    const request = async () => ({ projects: [
      { project_id: "chat/snake-game-ab12cd", name: "snake-game-ab12cd" },
      { project_id: "chat/notes-123456", name: "Scrivi un'app per le note" },
      { project_id: "progetto-0123456789ab", name: "Sito di Anna" },
    ] });
    useStore.setState({ api: { host: () => ({ request }) } as never });
    await refreshProjects();
    expect(useHostProjects.getState().names).toEqual({ "chat/notes-123456": "Scrivi un'app per le note", "progetto-0123456789ab": "Sito di Anna" });
    expect(useHostProjects.getState().owned).toEqual(["chat/snake-game-ab12cd", "chat/notes-123456", "progetto-0123456789ab"]);
  });
});

describe("the person's arrangement is kept in their settings", () => {
  beforeEach(() => {
    localStorage.clear();
    save({});
  });

  it("a new project comes first by activity; placed ones keep their order", () => {
    const at: Record<string, number> = { a: 1, b: 2, c: 3, d: 9 };
    expect(orderProjects(["a", "b", "c"], [], (id) => at[id]!)).toEqual(["c", "b", "a"]);
    expect(orderProjects(["a", "b", "c", "d"], ["a", "c", "b", "gone"], (id) => at[id]!)).toEqual(["d", "a", "c", "b"]);
  });

  it("Hermes' order: the active project, added folders before job-made ones, with chats before empty, newest, name", () => {
    const at: Record<string, number> = { "chat/a": 9, "chat/b": 0, p1: 3, p2: 0, p3: 7 };
    expect(orderProjects(Object.keys(at), [], (id) => at[id]!)).toEqual(["p3", "p1", "p2", "chat/a", "chat/b"]);
    expect(orderProjects(Object.keys(at), [], (id) => at[id]!, "chat/b")).toEqual(["chat/b", "p3", "p1", "p2", "chat/a"]);
    // A saved order wins; a project it does not hold goes above it with chats, below it when empty.
    expect(orderProjects(Object.keys(at), ["p1", "chat/a"], (id) => at[id]!)).toEqual(["p3", "p1", "chat/a", "p2", "chat/b"]);
  });

  it("a drag puts the project just before or after the one it lands on, and saves the order", () => {
    expect(placeProject(["a", "b", "c"], "c", "a", false)).toBe(true);
    expect(pref("EarendelProjectOrder")).toEqual(["c", "a", "b"]);
    expect(placeProject(["c", "a", "b"], "c", "b", true)).toBe(true);
    expect(pref("EarendelProjectOrder")).toEqual(["a", "b", "c"]);
    expect(placeProject(["a", "b"], "a", "a", true)).toBe(false);
  });

  it("move up, move down and sort A to Z save the whole order shown", () => {
    expect(moveProject(["a", "b", "c"], "c", -1)).toBe(true);
    expect(pref("EarendelProjectOrder")).toEqual(["a", "c", "b"]);
    expect(moveProject(["a", "c", "b"], "a", -1)).toBe(false);
    expect(moveProject(["a", "c", "b"], "a", 1)).toBe(true);
    expect(pref("EarendelProjectOrder")).toEqual(["c", "a", "b"]);
    const names: Record<string, string> = { a: "web 10", b: "Alpha", c: "web 9" };
    sortProjects(["c", "a", "b"], (id) => names[id]!);
    expect(pref("EarendelProjectOrder")).toEqual(["b", "c", "a"]);
  });

  it("rename keeps the name shown only; an empty name gives the host's back", () => {
    renameProject("chat/snake-ab12cd", "  Snake  ");
    expect(pref("EarendelProjectNames")).toEqual({ "chat/snake-ab12cd": "Snake" });
    renameProject("chat/snake-ab12cd", "");
    expect(pref("EarendelProjectNames")).toEqual({});
    renameProject("x", "n".repeat(100));
    expect(pref("EarendelProjectNames").x).toHaveLength(64);
  });

  it("folds one section, all of them, and none", () => {
    toggleProject("a");
    toggleProject(LOOSE);
    expect(pref("EarendelProjectsFolded")).toEqual(["a", LOOSE]);
    toggleProject("a");
    expect(pref("EarendelProjectsFolded")).toEqual([LOOSE]);
    foldAll(["a", "b", LOOSE]);
    expect(pref("EarendelProjectsFolded")).toEqual(["a", "b", LOOSE]);
    unfoldAll();
    expect(pref("EarendelProjectsFolded")).toEqual([]);
  });
});

describe("a new chat from a project", () => {
  const chat = (id: string, project: string | null) => ({ id, title: id, created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1, project }) as Conversation;

  beforeEach(() => {
    useDraftChoice.setState({ model: null, reasoning: null, project: null });
    useHostProjects.setState({ jobs: {} });
    useStore.setState((s) => ({ app: { ...s.app, conversations: { named: chat("named", "progetto-0123456789ab"), worked: chat("worked", null), loose: chat("loose", null) } } }));
  });

  it("from the project's menu: the new chat's draft is in that project", () => {
    location.hash = "#/c/loose";
    newChatIn("chat/snake-ab12cd");
    expect(useDraftChoice.getState().project).toBe("chat/snake-ab12cd");
    expect(location.hash).toBe("#/");
  });

  it("from the new-chat button while a project's chat is open: the project that chat names, never its job's folder", () => {
    location.hash = "#/c/named";
    newChatHere();
    expect(useDraftChoice.getState().project).toBe("progetto-0123456789ab");
    // The chat its job made a project for names it (the host stores it, option A, 2026-12-10).
    useStore.setState((s) => ({ app: { ...s.app, conversations: { ...s.app.conversations, worked: chat("worked", "chat/snake-ab12cd") } } }));
    location.hash = "#/c/worked";
    newChatHere();
    expect(useDraftChoice.getState().project).toBe("chat/snake-ab12cd");
    // A chat the person moved to «Chat» after its job names none: none.
    noteJobs([job("j", "loose", 1, "/p/chat/snake-ab12cd")]);
    location.hash = "#/c/loose";
    newChatHere();
    expect(useDraftChoice.getState().project).toBeNull();
  });
});
