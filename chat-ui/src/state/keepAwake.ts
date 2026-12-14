import { useEffect } from "react";
import { ArcKeepAwake } from "@/arc/activity";
import { shell } from "@/frame/shell";
import { knownPref, usePrefs } from "@/settings/prefs";
import { useStore } from "./store";
import type { AppData } from "./app";
import type { StreamStatus } from "@/api/stream";

/**
 * How much Arc is running for the whole app: answers under way plus jobs running or stopping. Null while the
 * app's stream is not live, because the page cannot tell then (ArcActivity lets the Mac sleep after three
 * such reads in a row).
 */
export function runningWork(app: AppData, stream: StreamStatus): number | null {
  if (stream !== "open") return null;
  const turns = Object.values(app.running).reduce((n, ids) => n + ids.length, 0);
  const jobs = Object.values(app.jobs).filter((j) => j.status === "running" || j.status === "stopping").length;
  return turns + jobs;
}

/** Reads every 5 s, as ArcActivity.swift, and at once when the count changes. */
const READ_MS = 5000;

/**
 * Keeps the Mac awake while Arc works (today's ArcActivity.swift, N3.7), when the person left «Keep the Mac awake»
 * on (6b's `keepMacAwakeWhileArcWorks`), through the shell's `keepAwake`. A plain browser has no shell: nothing.
 */
export function useKeepAwake() {
  useEffect(() => {
    const native = shell();
    if (!native) return;
    const keepAwake = (on: boolean) => void native.keepAwake(on).catch(() => undefined);
    const awake = new ArcKeepAwake({ keepAwake, wantsAwake: () => knownPref("keepMacAwakeWhileArcWorks") === true });
    const now = () => {
      const s = useStore.getState();
      return runningWork(s.app, s.appStream);
    };
    awake.observe(now());
    const off = useStore.subscribe((s, before) => {
      const count = runningWork(s.app, s.appStream);
      if (count !== runningWork(before.app, before.appStream)) awake.observe(count);
    });
    // After a reload mid-job Arc is seen working before the host's choices arrive: ask then.
    const offPrefs = usePrefs.subscribe((p, before) => {
      if (p.host === "ready" && before.host !== "ready" && awake.activity.busy && knownPref("keepMacAwakeWhileArcWorks")) keepAwake(true);
    });
    const tick = setInterval(() => awake.observe(now()), READ_MS);
    return () => {
      off();
      offPrefs();
      clearInterval(tick);
      if (awake.activity.busy) keepAwake(false);
    };
  }, []);
}
