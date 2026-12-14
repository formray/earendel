import { beforeEach, describe, expect, it } from "vitest";
import { chatId, hideLane, isLane, laneHome, laneSlug, sectionOf, showLane, sidebarId, useHiddenLanes } from "./lanes";
import { projectIdOfDir, projectLabel } from "./projects";

const OWNER = "25bf8e1a2393f1108d37029b";

describe("worktree lane ids (the host's git ids against the sidebar's)", () => {
  it("files a lane under its project, an added project's owner folder left out", () => {
    expect(isLane("chat/site/.worktrees/try")).toBe(true);
    expect(isLane("chat/site")).toBe(false);
    expect(isLane(null)).toBe(false);
    expect(laneHome("chat/site/.worktrees/try")).toBe("chat/site");
    expect(laneHome(`${OWNER}/progetto-5a35/.worktrees/try`)).toBe("progetto-5a35");
    expect(laneHome("chat/site")).toBeNull();
    expect(sectionOf(`${OWNER}/progetto-5a35/.worktrees/try`)).toBe("progetto-5a35");
    expect(sectionOf("chat/site")).toBe("chat/site");
    expect(sidebarId(`${OWNER}/progetto-5a35`)).toBe("progetto-5a35");
    // Not an owner folder (24 lowercase hex): left as it is.
    expect(sidebarId("chat/progetto-5a35")).toBe("chat/progetto-5a35");
  });

  it("keeps a lane in the host's form for a chat (the runner resolves a name with a / from Projects)", () => {
    expect(chatId(`${OWNER}/progetto-5a35/.worktrees/try`)).toBe(`${OWNER}/progetto-5a35/.worktrees/try`);
    expect(chatId(`${OWNER}/progetto-5a35`)).toBe("progetto-5a35");
    expect(chatId("chat/site")).toBe("chat/site");
    expect(laneSlug("chat/site/.worktrees/try-red")).toBe("try-red");
  });

  it("names a job's lane folder as git does, not by its last name", () => {
    expect(projectIdOfDir("/Users/x/Earendel/Projects/chat/site-ab12cd/.worktrees/try")).toBe("chat/site-ab12cd/.worktrees/try");
    expect(projectIdOfDir(`/Users/x/Earendel/Projects/${OWNER}/progetto-5a35/.worktrees/try`)).toBe(`${OWNER}/progetto-5a35/.worktrees/try`);
    expect(projectIdOfDir("/Users/x/Earendel/Projects/chat/site-ab12cd")).toBe("chat/site-ab12cd");
    expect(projectIdOfDir(`/Users/x/Earendel/Projects/${OWNER}/progetto-5a35`)).toBe("progetto-5a35");
  });

  it("labels a lane with its project's name and its folder", () => {
    expect(projectLabel("chat/site-ab12cd/.worktrees/try", {}, {})).toBe("Site › try");
    expect(projectLabel(`${OWNER}/progetto-5a35/.worktrees/try`, { "progetto-5a35": "Notes" }, {})).toBe("Notes › try");
  });
});

describe("hidden lanes", () => {
  beforeEach(() => {
    localStorage.clear();
    useHiddenLanes.setState({ ids: [] });
  });
  it("are kept in the window's storage and shown again", () => {
    hideLane("chat/site/.worktrees/try");
    hideLane("chat/site/.worktrees/try");
    expect(useHiddenLanes.getState().ids).toEqual(["chat/site/.worktrees/try"]);
    expect(JSON.parse(localStorage.getItem("earendel.lanes-hidden")!)).toEqual(["chat/site/.worktrees/try"]);
    showLane("chat/site/.worktrees/try");
    expect(useHiddenLanes.getState().ids).toEqual([]);
  });
});
