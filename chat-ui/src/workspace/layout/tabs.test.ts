import { describe, expect, it } from "vitest";
import { closeSection, panelTabs, showSection } from "./tabs";

describe("panel tabs", () => {
  it("opens a section after the others and shows it; an open one keeps its place", () => {
    let t = showSection(panelTabs(), "files");
    t = showSection(t, "changes");
    expect(t).toEqual({ open: ["files", "changes"], selected: "changes" });
    expect(showSection(t, "files")).toEqual({ open: ["files", "changes"], selected: "files" });
  });

  it("closing the shown tab shows its right neighbour, else its left, else none", () => {
    const t = panelTabs(["files", "changes", "terminal"], "changes");
    expect(closeSection(t, "changes")).toEqual({ open: ["files", "terminal"], selected: "terminal" });
    expect(closeSection(panelTabs(["files", "terminal"], "terminal"), "terminal").selected).toBe("files");
    expect(closeSection(panelTabs(["files"], "files"), "files")).toEqual({ open: [], selected: null });
    expect(closeSection(t, "files").selected).toBe("changes");
  });

  it("drops unknown and duplicate sections, and a shown one that is not open", () => {
    expect(panelTabs(["files", "nope", "files", 3], "nope")).toEqual({ open: ["files"], selected: "files" });
    expect(panelTabs(["files", "terminal"], "terminal")).toEqual({ open: ["files", "terminal"], selected: "terminal" });
    expect(panelTabs([], "")).toEqual({ open: [], selected: null });
  });
});
