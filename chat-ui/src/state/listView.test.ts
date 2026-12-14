import { beforeEach, describe, expect, it } from "vitest";
import type { Conversation } from "@/contract";
import { pref, save } from "@/settings/prefs";
import { arrange, DEFAULT_VIEW, getListView, isCustom, setListView, type ChatState, type ListView, type ProjectsView } from "./listView";

const DAY = 86400000;
const c = (id: string, at: number, extra: Partial<Conversation> = {}): Conversation => ({
  id, title: id, created_at: at, updated_at: at, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1, ...extra,
});
const states: Record<string, ChatState> = { busy: "working", ask: "attention", seen: "quiet", news: "unread" };
const stateOf = (x: Conversation) => states[x.id] ?? "quiet";
const band = (at: number) => (at > 10 * DAY ? "Recent" : "Older");
const ids = (l: Conversation[]) => l.map((x) => x.id);
const run = (chats: Conversation[], view: Partial<ListView>, projects: ProjectsView = {}) =>
  arrange(chats, { ...DEFAULT_VIEW, ...view }, stateOf, band, undefined, projects);

describe("the chat list's arrangement (N2.1–N2.4)", () => {
  const chats = [
    c("busy", 20 * DAY, { project: "greeter" }),
    c("ask", 19 * DAY, { project: "api" }),
    c("seen", 5 * DAY, { project: "greeter" }),
    c("news", 4 * DAY),
    c("pin", 3 * DAY, { pinned: true }),
    c("old", 1 * DAY, { archived: true, project: "greeter" }),
  ];

  it("by day: pinned first, then bands newest first; archived chats stay out", () => {
    const a = run(chats, { grouping: "date" });
    expect(ids(a.pinned)).toEqual(["pin"]);
    expect(a.groups.map((g) => (g.kind === "day" ? band(g.at) : "")).join()).toBe("Recent,Older");
    expect(a.groups.map((g) => ids(g.items))).toEqual([["busy", "ask"], ["seen", "news"]]);
    expect(a.archived).toEqual([]);
  });

  it("by project by default: «Chat» first (Hermes' Home), then projects by their latest activity", () => {
    const a = run(chats, {});
    expect(a.groups.map((g) => (g.kind === "project" ? g.project : "?"))).toEqual([null, "greeter", "api"]);
    expect(a.groups.map((g) => ids(g.items))).toEqual([["news"], ["busy", "seen"], ["ask"]]);
  });

  it("orders by creation, newest first, within each section (Hermes' Ordering › Created)", () => {
    const a = run([c("old-busy", 9, { created_at: 1 }), c("new-quiet", 2, { created_at: 8 }), c("mid", 5, { created_at: 4 })], { order: "created", grouping: "date" });
    expect(a.groups.flatMap((g) => ids(g.items))).toEqual(["new-quiet", "mid", "old-busy"]);
  });

  it("by status (Hermes' Group › Status): needs you, working, unread, finished, each only with chats; pinned apart", () => {
    const r = run([c("seen", 3 * DAY), c("busy", 2 * DAY), c("ask", 1 * DAY), c("news", 4 * DAY), c("other", 5 * DAY), c("pin", 6 * DAY, { pinned: true })], { grouping: "status" });
    expect(ids(r.pinned)).toEqual(["pin"]);
    expect(r.groups.map((g) => (g.kind === "state" ? [g.state, ids(g.items)] : g.kind))).toEqual([
      ["attention", ["ask"]],
      ["working", ["busy"]],
      ["unread", ["news"]],
      ["quiet", ["other", "seen"]],
    ]);
    setListView({ grouping: "status" });
    expect(getListView().grouping).toBe("status");
  });

  it("orders by title within each section, numbers as numbers", () => {
    const a = run([c("chat 10", 5), c("chat 9", 4), c("Alpha", 3)], { order: "title", grouping: "date" });
    expect(ids(a.groups[0]!.items)).toEqual(["Alpha", "chat 9", "chat 10"]);
  });

  it("the state filter keeps only the chats in that state, in every section", () => {
    expect(ids(run(chats, { state: "attention" }).groups.flatMap((g) => g.items))).toEqual(["ask"]);
    const working = run(chats, { state: "working" });
    expect(working.pinned).toEqual([]);
    expect(ids(working.groups.flatMap((g) => g.items))).toEqual(["busy"]);
  });

  it("shows the archived chats as a last section when asked, filtered the same way", () => {
    expect(ids(run(chats, { archived: true }).archived)).toEqual(["old"]);
    expect(run(chats, { archived: true, state: "unread" }).archived).toEqual([]);
  });

  it("lists a chat filed in an old folder like any other: under its project, else in «Chat»", () => {
    const a = run([c("filed", 5, { folder_id: "f1", project: "api" }), c("filed-loose", 4, { folder_id: "f1" })], {});
    expect(a.groups.map((g) => (g.kind === "project" ? [g.project, ids(g.items)] : null))).toEqual([[null, ["filed-loose"]], ["api", ["filed"]]]);
  });

  it("follows the person's project order, and shows their projects with no chat unless a filter narrows the list", () => {
    const order = (shown: string[]) => ["api", "empty", "greeter"].filter((p) => shown.includes(p));
    const a = run(chats, {}, { known: ["empty"], order });
    expect(a.groups.map((g) => (g.kind === "project" ? g.project : "?"))).toEqual([null, "api", "empty", "greeter"]);
    expect(a.groups[2]!.items).toEqual([]);
    expect(run(chats, { state: "working" }, { known: ["empty"], order }).groups.map((g) => (g.kind === "project" ? g.project : "?"))).toEqual(["greeter"]);
  });

  it("keeps «Chat» when it is empty, unless a filter narrows the list", () => {
    const inProjects = chats.filter((x) => x.project);
    const first = run(inProjects, {}).groups[0]!;
    expect(first.kind === "project" && first.project).toBe(null);
    expect(first.items).toEqual([]);
    expect(run(inProjects, { state: "working" }).groups.every((g) => g.kind === "project" && g.project !== null)).toBe(true);
  });
});

describe("the list's view is kept", () => {
  beforeEach(() => {
    localStorage.clear();
    save({});
  });

  it("starts from the defaults, keeps a change in the settings, and knows when it is not the default", () => {
    expect(getListView()).toEqual(DEFAULT_VIEW);
    expect(isCustom(getListView())).toBe(false);
    expect(getListView().grouping).toBe("project");
    setListView({ grouping: "date", archived: true });
    expect(getListView()).toEqual({ ...DEFAULT_VIEW, grouping: "date", archived: true });
    expect(isCustom(getListView())).toBe(true);
    expect(pref("EarendelSessionGrouping")).toBe("date");
    expect(pref("EarendelSessionArchived")).toBe(true);
  });

  it("is the person's settings: 0.5's choice, migrated or imported, arranges the list", () => {
    save({ EarendelSessionGrouping: "date", EarendelSessionOrder: "title", EarendelSessionState: "quiet", EarendelSessionArchived: true });
    expect(getListView()).toEqual({ grouping: "date", order: "title", state: "quiet", archived: true });
  });

  it("carries a choice this page kept on its own before into the settings, once", () => {
    localStorage.setItem("earendel.list-view", JSON.stringify({ grouping: "project", order: "title", state: "all", archived: false }));
    expect(getListView()).toEqual({ ...DEFAULT_VIEW, grouping: "project", order: "title" });
    expect(pref("EarendelSessionGrouping")).toBe("project");
    expect(localStorage.getItem("earendel.list-view")).toBeNull();
    localStorage.setItem("earendel.list-view", "{broken");
    setListView({ grouping: "date" });
    expect(getListView().grouping).toBe("date");
  });
});
