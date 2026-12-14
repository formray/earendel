import { describe, expect, it } from "vitest";
import { useWorkspace } from "../store";
import { parents, revealFile, useFileSelection } from "./selection";

describe("file selection", () => {
  it("names the folders that hold a path", () => {
    expect(parents("a/b/c.py")).toEqual(["a", "a/b"]);
    expect(parents("c.py")).toEqual([]);
  });

  it("revealing a file opens Files, its folders and selects it", () => {
    useFileSelection.setState({ path: null, open: ["a"] });
    revealFile("a/b/c.py");
    expect(useFileSelection.getState()).toEqual({ path: "a/b/c.py", open: ["a", "a/b"] });
    expect(useWorkspace.getState().tabs.selected).toBe("files");
    expect(useWorkspace.getState().open).toBe(true);
  });
});
