import { useEffect, useRef, useState } from "react";
import type { Job } from "@/contract";
import { shell } from "@/frame/shell";
import { deliveredPageId, openDeliveredPage } from "@/state/answerLinks";
import { api, useStore } from "@/state/store";
import { chatJobs } from "../jobs";
import { openSection, closeTab, useWorkspace } from "../store";
import { useBrowser, visit } from "./history";

/** The page a job of the shown chat delivered after `since`: the newest one with a page, as its artifact id. */
export function deliveredPage(jobs: readonly Job[], since: number): { job: string; artifact: string } | null {
  for (const j of jobs) {
    const artifact = j.status === "delivered" && (j.finished_at ?? 0) >= since ? deliveredPageId(j.delivery?.open_url) : null;
    if (artifact) return { job: j.id, artifact };
  }
  return null;
}

/**
 * Opens the Browser on a delivered web page when a job of the shown chat ends with one (once per job):
 * the host serves it on a private port first (6a's `openDeliveredPage`, the same rule as the job card's «Open»).
 */
export function useDeliveredPage() {
  const conv = useStore((s) => s.conv);
  const [since] = useState(() => Date.now());
  const opened = useRef(new Set<string>());
  const page = deliveredPage(chatJobs(conv), since);
  const job = page?.job;
  const artifact = page?.artifact;
  useEffect(() => {
    if (!job || !artifact || opened.current.has(job)) return;
    opened.current.add(job);
    void openDeliveredPage(artifact);
  }, [job, artifact]);
}

/**
 * Another chat shown (a new one, or another in the list): the Browser no longer shows the page of the chat that
 * was open, which belongs to its project (rc.7/rc.8 walk: ⌘N kept the last game expanded over the new chat).
 */
export function useLeaveChatPage() {
  const id = useStore((s) => s.conv?.conversation.id ?? null);
  const last = useRef(id);
  useEffect(() => {
    const was = last.current;
    last.current = id;
    // A page asked for in this chat (Artifacts' live preview); one asked for a chat not shown in the end is dropped.
    const asked = id && pending?.chat === id ? pending : null;
    if (id && pending && !asked) pending = null;
    if (was !== null && was !== id) {
      const w = useWorkspace.getState();
      if (w.expanded) useWorkspace.setState({ expanded: false });
      if (w.tabs.open.includes("browser")) {
        closeTab("browser");
        // The host's live page is the one asked for (it replaced the last chat's): a stop would end it. That holds
        // at the loading step too (`conv` none while the chat asked for loads, B12), when it is still waiting.
        if (!asked && !pending) void stopLivePage();
      }
    }
    // After the Browser of the chat before has closed.
    if (asked) {
      pending = null;
      asked.open();
    }
  }, [id]);
}

let pending: { chat: string; open: () => void } | null = null;

/**
 * Runs `open` once `chat` is the chat shown: at once when it already is, else when it has loaded, after the
 * Browser of the chat before closed (B9: Artifacts' live preview of another chat's page opened beside the chat
 * that happened to be open). A later request replaces one still waiting.
 */
export function whenChatShown(chat: string, open: () => void) {
  if (useStore.getState().conv?.conversation.id === chat) {
    pending = null;
    return open();
  }
  pending = { chat, open };
}

/** The Browser closed: the host stops the page it served (EarendelWindow `browser.onClose`); nothing to stop is fine. */
export const stopLivePage = () => api().host().request<void>("POST", "/artifacts/live/stop").catch(() => undefined);

/** Shows `url` in the Browser panel: the shell's own browser view when it has one, else the panel's frame. */
export function showPage(url: string) {
  const native = shell()?.browser;
  if (native) void native.open(url);
  else useBrowser.setState((h) => visit(h, url));
  openSection("browser");
}

/** Plays an HTML document in the Browser section: the shell's own view, or the host's raw file (`url`) in the frame. */
export function showHtml(text: string, name: string, url: string) {
  const native = shell()?.browser;
  if (!native) return showPage(new URL(url, location.href).href);
  void native.openHtml(text, name);
  openSection("browser");
}
