import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, Message } from "@/contract";
import { fromSnapshot } from "@/state/conversation";
import { followHostStatus, useHostStatus, type HostStatus } from "@/state/hostStatus";
import { useStore } from "@/state/store";
import { setViewMode } from "@/state/viewMode";
import { StatusBar } from "./StatusBar";

// The project item is 6c's, with its own test (workspace/status/ProjectStatus.test.tsx).
vi.mock("@/workspace/status/ProjectStatus", () => ({ ProjectStatus: () => null }));

const ready: HostStatus = {
  ollama: { reachable: true },
  resident: [{ role: "Heavy", model: "inkling-2-mini" }],
  tone: "ready",
  line: "Arc ready · Heavy",
  activity: "",
  busy: [],
};

function withHost(answer: () => Promise<HostStatus>) {
  const request = vi.fn(answer);
  useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi });
  return request;
}

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, current_message_id: "a1", seq: 1 };
const answer = (status: Message["status"]): Message => ({
  id: "a1", conversation_id: "c1", parent_id: null, role: "assistant", status, created_at: Date.now() - 65_000, updated_at: 1,
  parts: [{ type: "text", text: "Hel" }], attachments: [],
});

describe("status bar (N4.1)", () => {
  beforeEach(() => {
    location.hash = "#/c/c1";
    useHostStatus.setState({ status: undefined });
    useStore.setState({ conv: null });
    setViewMode("simple");
  });
  afterEach(cleanup);

  it("shows the host's line with the engine's tone, and the models in memory behind it", async () => {
    withHost(() => Promise.resolve(ready));
    render(<StatusBar />);
    const button = await screen.findByRole("button", { name: "Engine status" });
    await waitFor(() => expect(button.textContent).toBe("Arc ready · Heavy"));
    expect(button.querySelector(".bg-ok")).toBeTruthy();
    fireEvent.click(button);
    const details = await screen.findByRole("dialog");
    expect(details.textContent).toContain("Model engine: reachable");
    expect(details.textContent).toContain("Heavy (inkling-2-mini)");
  });

  it("says the status is not available when the host does not answer", async () => {
    withHost(() => Promise.reject(new Error("down")));
    render(<StatusBar />);
    await waitFor(() => expect(screen.getByRole("button", { name: "Engine status" }).textContent).toBe("Arc's status is not available"));
  });

  it("keeps the engine control without repeating the chat's current action or timer", async () => {
    withHost(() => Promise.resolve(ready));
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [answer("running")], jobs: [], approvals: [], seq: 1 }) });
    render(<StatusBar activityInChat />);
    act(() => setViewMode("advanced"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Engine status" }).textContent).toBe("Engine status"));
    expect(screen.getByRole("contentinfo").textContent).not.toContain("Running for");
  });

  it("while the shown chat's answer runs, says what Arc does; the Advanced view adds how long", async () => {
    withHost(() => Promise.resolve(ready));
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [answer("running")], jobs: [], approvals: [], seq: 1 }) });
    render(<StatusBar />);
    const bar = screen.getByRole("contentinfo");
    await waitFor(() => expect(screen.getByRole("button", { name: "Engine status" }).textContent).toBe("Writing"));
    expect(bar.textContent).not.toContain("Running for");
    act(() => setViewMode("advanced"));
    expect(bar.textContent).toMatch(/Running for 1 min 0[5-9] s/);
  });
});

describe("status bar: the downloads chip (N4.3)", () => {
  beforeEach(() => {
    location.hash = "#/c/c1";
    useHostStatus.setState({ status: undefined });
    useStore.setState({ conv: null });
    setViewMode("simple");
  });
  afterEach(cleanup);

  const downloading = (activity: string, state = "downloading"): HostStatus => ({
    ...ready,
    activity,
    downloads: { downloads_on: true, active: "h", models: [{ name: "h", label: "Arc Heavy", role: "heavy", state, usable: state === "loaded", done_bytes: 45, total_bytes: 100 }] },
  });

  // The app's one Tooltip.Provider is in App.tsx; the chip's pause button needs it.
  const bar = () => render(<StatusBar />, { wrapper: Tooltip.Provider });

  it("comes first on the right, and the host's download line is not repeated beside it", async () => {
    withHost(() => Promise.resolve(downloading("Downloading Arc Heavy · 45% · about 6 min")));
    bar();
    const chip = await screen.findByRole("button", { name: /^Model downloads: / });
    const trailing = screen.getByRole("contentinfo").querySelector('[data-slot="status-trailing"]')!;
    expect(trailing.firstElementChild!.contains(chip)).toBe(true);
    expect(trailing.textContent).not.toContain("Downloading");
  });

  it("follows the cloud chip, in today's order: cloud, downloads, pause, then the activity", async () => {
    useStore.setState({ conv: fromSnapshot({ conversation, messages: [], jobs: [], approvals: [], seq: 1 }) });
    const cloud = { enabled: true, active: 0, daily_budget_usd: 2, models: [{ name: "cloud/x/y", label: "Y" }], providers: {} };
    withHost(() => Promise.resolve({ ...downloading("Loading Arc Medium"), cloud }));
    bar();
    await screen.findByRole("button", { name: /^Model downloads: / });
    const trailing = screen.getByRole("contentinfo").querySelector('[data-slot="status-trailing"]')!;
    expect([...trailing.querySelectorAll("button")].map((b) => b.getAttribute("aria-label")!.split(/[.:]/)[0])).toEqual(["On the Mac", "Model downloads", "Pause the downloads"]);
    expect(trailing.lastElementChild!.textContent).toBe("Loading Arc Medium");
  });

  it("keeps the cloud notice the host puts before its download line", async () => {
    withHost(() => Promise.resolve(downloading("Data leaving the Mac for the cloud · Downloading Arc Heavy · 45%")));
    bar();
    await screen.findByRole("button", { name: /^Model downloads: / });
    const trailing = screen.getByRole("contentinfo").querySelector('[data-slot="status-trailing"]')!;
    expect(trailing.lastElementChild!.textContent).toBe("Data leaving the Mac for the cloud");
  });

  it("keeps the host's other activity, and its download line once the chip is gone", async () => {
    withHost(() => Promise.resolve(downloading("Loading Arc Medium")));
    const { unmount } = bar();
    await screen.findByRole("button", { name: /^Model downloads: / });
    expect(screen.getByRole("contentinfo").textContent).toContain("Loading Arc Medium");
    unmount();
    useHostStatus.setState({ status: undefined });
    withHost(() => Promise.resolve(downloading("Scarico Arc Heavy · 45%", "loaded")));
    bar();
    await waitFor(() => expect(screen.getByRole("contentinfo").textContent).toContain("Scarico Arc Heavy · 45%"));
    expect(screen.queryByRole("button", { name: /^Model downloads/ })).toBeNull();
  });
});

describe("host status reading", () => {
  afterEach(() => vi.useRealTimers());

  it("reads once every 3 s for every reader, and stops when the last one leaves", async () => {
    vi.useFakeTimers();
    const request = withHost(() => Promise.resolve(ready));
    const stopA = followHostStatus();
    const stopB = followHostStatus();
    expect(request).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(3000);
    expect(request).toHaveBeenCalledTimes(2);
    stopA();
    await vi.advanceTimersByTimeAsync(3000);
    expect(request).toHaveBeenCalledTimes(3);
    stopB();
    await vi.advanceTimersByTimeAsync(9000);
    expect(request).toHaveBeenCalledTimes(3);
  });

  it("reads again as soon as the settings change: a language switch is not left to the next reading (rc.17 walk)", async () => {
    vi.useFakeTimers();
    const request = withHost(() => Promise.resolve(ready));
    const settings = { language: "en" } as never;
    useStore.setState({ settings });
    const stop = followHostStatus();
    await vi.advanceTimersByTimeAsync(0);
    expect(request).toHaveBeenCalledTimes(1);
    // Shown at once (saveSettings), then the host's reply, which comes after it wrote its language file.
    useStore.setState({ settings: { language: "it" } as never });
    await vi.advanceTimersByTimeAsync(0);
    useStore.setState({ settings: { language: "it" } as never });
    await vi.advanceTimersByTimeAsync(0);
    expect(request).toHaveBeenCalledTimes(3);
    stop();
    useStore.setState({ settings: { language: "en" } as never });
    await vi.advanceTimersByTimeAsync(0);
    expect(request).toHaveBeenCalledTimes(3);
  });
});

it("uses this status snapshot's titles even while loading and hides unresolved caller names", async () => {
  const heavy = "qwen3.6:35b-coding";
  const medium = "qwen3.8:27b";
  withHost(() => Promise.resolve({
    ...ready, tone: "loading",
    resident: [{ role: "Heavy", model: heavy }, { role: "Medium", model: medium }, { role: "Light", model: "qwen3.5:9b" }],
    downloads: { models: [{ name: medium, title: "Inkling 2 Mini" }, { name: heavy, title: "Qwen4 35B-A3B" }] },
  }));
  render(<StatusBar />, { wrapper: Tooltip.Provider });
  await waitFor(() => expect(useHostStatus.getState().status?.tone).toBe("loading"));
  fireEvent.click(screen.getByRole("button", { name: "Engine status" }));
  const text = (await screen.findByRole("dialog")).textContent;
  expect(text).toContain("Heavy (Qwen4 35B-A3B)");
  expect(text).toContain("Medium (Inkling 2 Mini)");
  expect(text).toContain("Light");
  expect(text).not.toContain("qwen3");
  cleanup();
});
