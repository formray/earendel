import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { onCommand } from "@/frame/shell";
import { useStore } from "@/state/store";
import { FileCard } from "./FileCard";

const notes = { attachment_id: "a1", name: "notes.md", media_type: "text/markdown", size: 120 };

function show(file = notes) {
  useStore.setState({ api: { contentUrl: (id: string, download: boolean) => `/content/${id}${download ? "?download=1" : ""}` } as unknown as ChatApi });
  render(
    <Tooltip.Provider>
      <FileCard id={file.attachment_id} given={file} />
    </Tooltip.Provider>,
  );
}

describe("Save As on a chat attachment", () => {
  const native = window as { earendelShell?: unknown };
  afterEach(() => {
    cleanup();
    delete native.earendelShell;
    useStore.setState({ toast: undefined, settings: undefined });
  });

  it("keeps Download in a browser without offering a native panel", () => {
    show();
    expect(screen.getByRole("link", { name: "Download" }).getAttribute("href")).toBe("/content/a1?download=1");
    expect(screen.queryByRole("button", { name: "Save As…" })).toBeNull();
  });

  it("asks the shell for the selected project id only, on click, and leaves Download intact", async () => {
    const saveAttachment = vi.fn().mockResolvedValue("saved");
    native.earendelShell = { saveAttachment };
    show({ ...notes, name: "project.zip", media_type: "application/zip", attachment_id: "job-zip" });
    expect(saveAttachment).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Save As…" }));
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("Saved."));
    expect(saveAttachment.mock.calls).toEqual([["job-zip"]]);
    expect(screen.getByRole("link", { name: "Download" }).getAttribute("href")).toBe("/content/job-zip?download=1");
  });

  it("cancels silently on an image and offers the same action in its preview", async () => {
    const saveAttachment = vi.fn().mockResolvedValue(null);
    native.earendelShell = { saveAttachment };
    show({ ...notes, name: "image.png", media_type: "image/png" });
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Save As…" })));
    expect(useStore.getState().toast).toBeUndefined();
    fireEvent.click(screen.getByRole("button", { name: "Open image.png" }));
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Save As…" })));
    expect(saveAttachment.mock.calls).toEqual([["a1"], ["a1"]]);
    expect(useStore.getState().toast).toBeUndefined();
  });

  it("explains a collision in Italian and never reports a failed save as successful", async () => {
    const saveAttachment = vi.fn().mockResolvedValueOnce("exists").mockRejectedValueOnce("write failed");
    native.earendelShell = { saveAttachment };
    useStore.setState({ settings: { language: "it" } as never });
    show();
    const save = screen.getByRole("button", { name: "Salva con nome…" });
    await act(async () => fireEvent.click(save));
    expect(useStore.getState().toast?.text).toContain("Scegli un altro nome");
    await act(async () => fireEvent.click(save));
    expect(useStore.getState().toast?.text).toBe("Salvataggio non riuscito.");
  });
});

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
