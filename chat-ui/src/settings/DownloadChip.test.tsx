import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useHostStatus } from "@/state/hostStatus";
import { DownloadChip } from "./DownloadChip";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { setPref, usePrefs } from "./prefs";

// The chat window's download chip, against the engine answers of today's DownloadsCheck.swift.

const host = vi.hoisted(() => ({ sent: [] as string[], refreshed: 0, answer: { ok: true } as { ok: boolean; status?: number } }));
// The chip reads the status the bar already follows; it never reads on its own.
vi.mock("@/state/hostStatus", async (real) => ({
  ...(await real<typeof import("@/state/hostStatus")>()),
  refreshHostStatus: async () => void (host.refreshed += 1),
}));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: () => {
    throw new Error("the chip must not read the status on its own");
  },
  hostSend: async (_method: string, path: string) => {
    host.sent.push(path);
    return host.answer.ok ? { ok: true, value: {} } : { ok: false, reason: "not found", missing: true, answer: {}, status: host.answer.status ?? 400 };
  },
}));

const models = [
  { name: "qwen3.5:9b", label: "Arc Light", role: "light", state: "loaded", usable: true, done_bytes: 6550000000, total_bytes: 6550000000 },
  { name: "qwen3.6:35b-coding", label: "Arc Heavy", role: "heavy", state: "downloading", usable: false, done_bytes: 10180000000, total_bytes: 22620000000, speed_bps: 41000000, eta_s: 303 },
  { name: "qwen3-vl:8b", label: "Immagini", role: "vision", state: "queued", usable: false, done_bytes: 0 },
];
const at = (patch: Record<string, unknown> = {}, heavy: Record<string, unknown> = {}) => ({
  downloads: { downloads_on: true, active: "qwen3.6:35b-coding", models: models.map((m) => (m.role === "heavy" ? { ...m, ...heavy } : m)), ...patch },
});
const show = () => render(<DownloadChip />, { wrapper: Tooltip.Provider });

afterEach(cleanup);
const setStatus = (status: unknown) => act(() => useHostStatus.setState({ status: status as never }));

beforeEach(async () => {
  await hostPrefsInTest();
  useHostStatus.setState({ status: at() as never });
  host.refreshed = 0;
  host.sent = [];
  host.answer = { ok: true };
  setPref("EarendelNotify.background", true);
  delete (window as { earendelShell?: unknown }).earendelShell;
});

describe("The chat window's download chip", () => {
  it("says what downloads now, and lists every model on click", async () => {
    show();
    const chip = screen.getByRole("button", { name: /^Model downloads: / });
    expect(chip.textContent).toBe("Arc Heavy · 45% · 41.0 MB/s · about 5 min · 1 more");
    await act(async () => fireEvent.click(chip));
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Arc Light · in memory, ready", "Arc Heavy · 45% · 41.0 MB/s · about 5 min", "Images · queued"]);
  });

  it("is hidden when nothing is on its way, or the engine said nothing", () => {
    useHostStatus.setState({ status: { line: "Arc ready" } });
    show();
    expect(screen.queryByRole("button", { name: /^Model downloads/ })).toBeNull();
    setStatus(at({ models: [models[0]] }));
    expect(screen.queryByRole("button", { name: /^Model downloads/ })).toBeNull();
  });

  it("pauses and resumes, and drops the button when there is nothing of ours to pause", async () => {
    show();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Pause the downloads" })));
    expect(host.refreshed).toBe(1);
    setStatus(at({ paused: true }, { state: "paused", speed_bps: 0, eta_s: null }));
    expect(screen.getByRole("button", { name: /^Model downloads/ }).textContent).toBe("Arc Heavy · paused at 45% · 1 more");
    host.answer = { ok: false, status: 404 };
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Resume the downloads" })));
    expect(host.sent).toEqual(["/downloads/pause", "/downloads/resume"]);
    expect(host.refreshed).toBe(2);
    expect(screen.queryByRole("button", { name: "Resume the downloads" })).toBeNull();
  });

  it("notifies once when a model becomes usable, only if the person wants it", async () => {
    const notify = vi.fn(async () => {});
    (window as { earendelShell?: unknown }).earendelShell = { notify };
    const { rerender } = show();
    setStatus(at({ active: "qwen3-vl:8b" }, { state: "loaded", usable: true, done_bytes: 22620000000 }));
    rerender(<DownloadChip />);
    expect(notify.mock.calls).toEqual([[{ title: "Arc Heavy is ready", body: "From now on Arc Heavy answers in the chats and projects that ask for it." }]]);
    setPref("EarendelNotify.background", false);
    setStatus(at({}, { usable: false }));
    setStatus(at({}, { usable: true }));
    expect(notify).toHaveBeenCalledOnce();
  });

  it("notifies nothing while the person's choice is not known (the host has not answered)", () => {
    const notify = vi.fn(async () => {});
    (window as { earendelShell?: unknown }).earendelShell = { notify };
    usePrefs.setState({ host: "waiting" });
    const { rerender } = show();
    setStatus(at({ active: "qwen3-vl:8b" }, { state: "loaded", usable: true, done_bytes: 22620000000 }));
    rerender(<DownloadChip />);
    expect(notify).not.toHaveBeenCalled();
  });
});
