import { cleanup, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useWorkspace } from "./store";
import { WorkspacePanel } from "./WorkspacePanel";

vi.mock("./panels", () => ({ FilesPanel: () => <p>files with an edit</p>, TerminalPanel: () => null }));

const draw = (away?: boolean) =>
  render(
    <Tooltip.Provider>
      <WorkspacePanel away={away} />
    </Tooltip.Provider>,
  );

describe("side panel (ChatPanelHost.swift)", () => {
  afterEach(cleanup);

  it("is hidden while a page takes the conversation's place, and keeps Files and its edit", async () => {
    useWorkspace.setState({ open: true, tabs: { open: ["files"], selected: "files" } });
    const { rerender } = draw(true);
    expect(await screen.findByText("files with an edit")).toBeTruthy();
    expect(screen.queryByRole("complementary", { name: "Side panel" })).toBeNull();
    rerender(
      <Tooltip.Provider>
        <WorkspacePanel />
      </Tooltip.Provider>,
    );
    expect(screen.getByRole("complementary", { name: "Side panel" })).toBeTruthy();
  });
});
