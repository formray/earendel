import { cleanup, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useStore } from "@/state/store";
import { FilesPanel } from "./FilesPanel";

const tree = vi.hoisted(() => ({ current: { status: "none" } as Record<string, unknown> }));
vi.mock("./useProjectTree", () => ({ useProjectTree: () => ({ tree: tree.current, refresh: () => {} }) }));
vi.mock("./useDocument", () => ({
  useDocument: () => ({ doc: { status: "none" }, edit: () => {}, save: () => {}, resolve: () => {}, discard: () => {} }),
}));

function show() {
  return render(
    <Tooltip.Provider>
      <FilesPanel />
    </Tooltip.Provider>,
  );
}

beforeEach(() => {
  useStore.setState({ conv: { conversation: { id: "c1", title: "t", project: null }, jobs: {} } as never });
});
afterEach(cleanup);

describe("Files for a chat with no project (6c, rc.1 5.14)", () => {
  it("shows one empty state: no preview column, no filter field", () => {
    tree.current = { status: "none" };
    show();
    expect(screen.getByText("This chat has no project folder yet. When Arc creates files, you see them here.")).toBeTruthy();
    expect(screen.queryByRole("textbox", { name: "Filter the project files" })).toBeNull();
    expect(screen.queryByRole("separator", { name: "Divider between preview and files" })).toBeNull();
  });

  it("with a project keeps the filter and the split", () => {
    tree.current = { status: "ready", dir: "/p", name: "p", levels: { "": [] }, truncated: false, busy: false };
    show();
    expect(screen.getByRole("textbox", { name: "Filter the project files" })).toBeTruthy();
    expect(screen.getByText("The project folder is empty.")).toBeTruthy();
  });
});
