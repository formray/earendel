import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { ChatEvent, ImportStatus } from "@/contract";
import { applyAppEvent, emptyApp } from "@/state/app";
import { useStore } from "@/state/store";
import { ImportNotice } from "./ImportNotice";

const status = (over: Partial<ImportStatus> = {}): ImportStatus => ({
  source: "open-webui",
  state: "running",
  chats_in_source: 9,
  chats_done: 0,
  chats_imported: 0,
  chats_skipped: 0,
  messages_imported: 0,
  files_imported: 0,
  files_missing: 0,
  failed: [],
  error: null,
  started_at: 1000,
  finished_at: null,
  ...over,
});

function show(s: ImportStatus | null, language: "en" | "it" = "en") {
  useStore.setState({ app: { ...emptyApp(), import: s }, settings: { language } as never });
  return render(
    <Tooltip.Provider>
      <ImportNotice />
    </Tooltip.Provider>,
  );
}

beforeEach(() => localStorage.clear());
afterEach(cleanup);

describe("the first-start import, as the sidebar shows it", () => {
  it("shows nothing when no import ran", () => {
    const { container } = show(null);
    expect(container.textContent).toBe("");
  });

  it("shows how far it is while it runs, with a bar", () => {
    show(status({ chats_done: 4 }));
    expect(screen.getByText("Bringing over your chats from Earendel 0.5")).toBeTruthy();
    expect(screen.getByText("4 of 9")).toBeTruthy();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("44");
    expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
  });

  it("says how many of the source's chats are here when done, and the files it did not find", () => {
    show(status({ state: "done", chats_done: 9, chats_imported: 6, chats_skipped: 3, files_missing: 2, finished_at: 2000 }));
    expect(screen.getByText("Your chats from Earendel 0.5 are here: 9 of 9.")).toBeTruthy();
    expect(screen.getByText("2 files were not found; their messages say so.")).toBeTruthy();
  });

  it("names each chat that failed and why, and that a start tries again", () => {
    show(status({
      state: "failed",
      chats_done: 9,
      chats_imported: 8,
      failed: [{ chat_id: "x", title: "Trip plans", reason: "a message has no parent" }],
      finished_at: 2000,
    }));
    expect(screen.getByRole("alert")).toBeTruthy();
    expect(screen.getByText("8 of 9 chats from Earendel 0.5 are here. Still to bring over:")).toBeTruthy();
    expect(screen.getByText("Trip plans")).toBeTruthy();
    expect(screen.getByText("a message has no parent")).toBeTruthy();
    expect(screen.getByText("Earendel tries again at the next start.")).toBeTruthy();
  });

  it("says why the source could not be read", () => {
    show(status({ state: "failed", error: "the database was being written (busy)", finished_at: 2000 }));
    expect(screen.getByText("Your chats from Earendel 0.5 could not be read: the database was being written (busy)")).toBeTruthy();
    expect(screen.getByText("Earendel tries again at the next start.")).toBeTruthy();
  });

  it("is said in Italian", () => {
    show(status({ chats_done: 1 }), "it");
    expect(screen.getByText("Porto qui le tue chat di Earendel 0.5")).toBeTruthy();
    expect(screen.getByText("1 di 9")).toBeTruthy();
  });

  it("stays closed once closed, for that run only", () => {
    const done = status({ state: "done", chats_done: 9, chats_imported: 9, finished_at: 2000 });
    show(done);
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByText(/are here/)).toBeNull();
    cleanup();
    show(done);
    expect(screen.queryByText(/are here/)).toBeNull();
    cleanup();
    show(status({ state: "failed", error: "busy", started_at: 5000, finished_at: 6000 }));
    expect(screen.getByText(/could not be read/)).toBeTruthy();
  });

  it("shows nothing for a done import of an empty source", () => {
    const { container } = show(status({ state: "done", chats_in_source: 0, finished_at: 2000 }));
    expect(container.textContent).toBe("");
  });
});

describe("import.updated on the app stream", () => {
  it("keeps the latest status", () => {
    const e = (seq: number, data: ImportStatus) => ({ seq, type: "import.updated", at: 1, data }) as ChatEvent;
    let d = emptyApp();
    expect(d.import).toBeNull();
    for (const ev of [e(1, status()), e(2, status({ chats_done: 3 }))]) {
      const r = applyAppEvent(d, ev);
      if ("reload" in r) throw new Error(r.reload);
      d = r.data;
    }
    expect(d.import?.chats_done).toBe(3);
  });
});
