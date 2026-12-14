import { renderHook } from "@testing-library/react";
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Job } from "@/contract";
import { hostPrefsInTest } from "@/settings/hostPrefsInTest";
import { usePrefs } from "@/settings/prefs";
import { emptyApp, type AppData } from "./app";
import { runningWork, useKeepAwake } from "./keepAwake";
import { useStore } from "./store";

const job = (id: string, status: string) => ({ id, conversation_id: "c1", message_id: "m", status }) as unknown as Job;
const app = (running: AppData["running"], jobs: Job[] = []): AppData => ({ ...emptyApp(), running, jobs: Object.fromEntries(jobs.map((j) => [j.id, j])) });

describe("how much Arc is running (N3.7)", () => {
  it("counts answers under way and jobs running or stopping", () => {
    expect(runningWork(app({ c1: ["a", "b"], c2: ["c"] }, [job("j1", "running"), job("j2", "stopping"), job("j3", "delivered")]), "open")).toBe(5);
    expect(runningWork(app({}), "open")).toBe(0);
  });

  it("cannot tell while the app's stream is not live", () => {
    expect(runningWork(app({ c1: ["a"] }), "retrying")).toBeNull();
    expect(runningWork(app({ c1: ["a"] }), "failed")).toBeNull();
  });
});

describe("keeping the Mac awake while Arc works", () => {
  const keepAwake = vi.fn(() => Promise.resolve());
  beforeEach(async () => {
    await hostPrefsInTest();
    vi.useFakeTimers();
    keepAwake.mockClear();
    localStorage.clear();
    (window as { earendelShell?: unknown }).earendelShell = { keepAwake };
    useStore.setState({ app: emptyApp(), appStream: "open" });
  });
  afterEach(() => {
    delete (window as { earendelShell?: unknown }).earendelShell;
    vi.useRealTimers();
  });

  it("asks the shell when Arc starts and lets the Mac sleep when it ends", () => {
    const hook = renderHook(() => useKeepAwake());
    act(() => useStore.setState({ app: app({ c1: ["a"] }) }));
    act(() => useStore.setState({ app: app({ c1: ["a"] }, [job("j1", "running")]) }));
    act(() => useStore.setState({ app: app({}) }));
    expect(keepAwake.mock.calls).toEqual([[true], [false]]);
    hook.unmount();
  });

  it("lets the Mac sleep after three reads without the stream, and when the page goes", () => {
    const hook = renderHook(() => useKeepAwake());
    act(() => useStore.setState({ app: app({ c1: ["a"] }) }));
    act(() => useStore.setState({ appStream: "retrying" }));
    act(() => void vi.advanceTimersByTime(5000));
    expect(keepAwake.mock.calls).toEqual([[true]]);
    act(() => void vi.advanceTimersByTime(5000));
    expect(keepAwake.mock.calls).toEqual([[true], [false]]);
    act(() => useStore.setState({ appStream: "open" }));
    expect(keepAwake.mock.calls).toEqual([[true], [false], [true]]);
    hook.unmount();
    expect(keepAwake.mock.calls.at(-1)).toEqual([false]);
  });

  it("does nothing until the host's choices are known", () => {
    usePrefs.setState({ host: "waiting" });
    const hook = renderHook(() => useKeepAwake());
    act(() => useStore.setState({ app: app({ c1: ["a"] }) }));
    expect(keepAwake).not.toHaveBeenCalledWith(true);
    hook.unmount();
  });

  it("keeps the Mac awake when the host's choices arrive while Arc already works (a reload mid-job)", () => {
    usePrefs.setState({ host: "waiting" });
    const hook = renderHook(() => useKeepAwake());
    act(() => useStore.setState({ app: app({ c1: ["a"] }) }));
    act(() => usePrefs.setState({ host: "ready" }));
    expect(keepAwake.mock.calls).toEqual([[true]]);
    hook.unmount();
  });

  it("does nothing when the person turned it off", async () => {
    await hostPrefsInTest({ keepMacAwakeWhileArcWorks: false });
    const hook = renderHook(() => useKeepAwake());
    act(() => useStore.setState({ app: app({ c1: ["a"] }) }));
    expect(keepAwake).not.toHaveBeenCalledWith(true);
    hook.unmount();
  });
});
