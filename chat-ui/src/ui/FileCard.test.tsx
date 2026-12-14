import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { onCommand } from "@/frame/shell";
import { useStore } from "@/state/store";
import { FileCard } from "./FileCard";

const notes = { attachment_id: "a1", name: "notes.md", media_type: "text/markdown", size: 120 };

function show() {
  useStore.setState({ api: { contentUrl: (id: string) => `/content/${id}` } as unknown as ChatApi });
  render(
    <Tooltip.Provider>
      <FileCard id="a1" given={notes} />
    </Tooltip.Provider>,
  );
}

describe("a chat file's Open (N7.3)", () => {
  afterEach(cleanup);

  it("goes to the side panel when it shows the file", () => {
    const open = vi.fn(() => true);
    const off = onCommand("open-attachment", open);
    show();
    fireEvent.click(screen.getByRole("button", { name: "Open" }));
    expect(open).toHaveBeenCalledWith("a1");
    expect(screen.queryByRole("dialog")).toBeNull();
    off();
  });

  it("previews the file here when no panel takes it", () => {
    const off = onCommand("open-attachment", () => false);
    show();
    fireEvent.click(screen.getByRole("button", { name: "Open" }));
    expect(screen.getByRole("dialog")).toBeTruthy();
    off();
  });
});
