import { displayModel } from "@/modelSlots";
import { useEffect } from "react";
import { Popover } from "radix-ui";
import { useLang, useT } from "@/i18n/i18n";
import { cx } from "@/kit";
import { liveActivity } from "@/state/blocks";
import { followHostStatus, useHostStatus, type HostStatus } from "@/state/hostStatus";
import { useRoute } from "@/state/route";
import { useStore } from "@/state/store";
import { useViewMode } from "@/state/viewMode";
import { CloudChip } from "@/settings/CloudChip";
import { DownloadChip } from "@/settings/DownloadChip";
import { downloadTitle, parseDownloads, withoutDownloadLine } from "@/settings/downloads";
import { duration, useNow } from "@/ui/common";
import { ProjectStatus } from "@/workspace/status/ProjectStatus";

const NONE = {};

/**
 * The bar along the window's foot (N4): on the left the engine's state and, behind it, the models in
 * memory (N4.1); on the right what the host is doing and, in the Advanced view, how long the shown
 * chat's answer has run when its own progress is out of view. In chat the input owns that timer.
 */
export function StatusBar({ activityInChat = false }: { activityInChat?: boolean }) {
  const t = useT();
  const lang = useLang();
  useEffect(followHostStatus, []);
  const status = useHostStatus((s) => s.status);
  const live = useShownAnswer();
  const advanced = useViewMode() === "advanced";
  const showTimer = !!live && advanced && !activityInChat;
  const now = useNow(showTimer);

  const tone = live ? "loading" : status ? status.tone ?? "" : "";
  const idleLine = status === null ? t("Arc's status is not available") : status?.line ?? "";
  const line = live ? t(activityInChat ? "Engine status" : live.label) : idleLine;
  const downloads = parseDownloads(status, lang);
  const activity = withoutDownloadLine(status?.activity, downloads);
  const right = [activity, showTimer ? t("Running for {time}", { time: duration(now - live.since) }) : ""].filter(Boolean).join("  ·  ");

  return (
    <footer aria-label={t("Status bar")} className="flex h-6 shrink-0 items-center gap-4 border-t border-line bg-bg px-2 text-[12px] text-muted">
      <Popover.Root>
        <Popover.Trigger asChild>
          <button type="button" aria-label={t("Engine status")} className="flex h-5 min-w-0 items-center gap-[7px] rounded px-1.5 hover:bg-panel">
            <Dot tone={tone} />
            <span className={cx("truncate", tone === "down" && "text-bad")}>{line}</span>
          </button>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content side="top" align="start" sideOffset={6} className="z-50 max-w-80 animate-pop-in rounded-menu outline-none border border-line bg-raised px-3 py-2.5 text-[12.5px] whitespace-pre-line shadow-pop">
            {statusDetails(status, t, downloads)}
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
      <ProjectStatus />
      <div data-slot="status-trailing" className="ml-auto flex min-w-0 items-center gap-2">
        <CloudChip />
        <DownloadChip />
        {right && <span className="truncate">{right}</span>}
      </div>
    </footer>
  );
}

/** Green when ready, the accent pulsing while something loads or runs, red when down, hollow when idle. */
function Dot({ tone }: { tone: string }) {
  const fill = tone === "ready" ? "bg-ok" : tone === "loading" ? "bg-accent arc-pulse" : tone === "down" ? "bg-bad" : "";
  return <span aria-hidden className={cx("size-2 shrink-0 rounded-full", fill || "border border-faint")} />;
}

/** The popover's lines: the engine, the models in memory by role, what is happening. */
export function statusDetails(status: HostStatus | null | undefined, t: ReturnType<typeof useT>, downloads: ReturnType<typeof parseDownloads>): string {
  if (!status) return t("The Earendel host does not answer this status request.");
  const lines = [status.ollama?.reachable ? t("Model engine: reachable") : t("Model engine: not reachable")];
  const resident = status.resident ?? [];
  if (!resident.length) lines.push(t("In memory: no model"));
  else {
    lines.push(t("In memory:"));
    for (const r of resident) {
      const row = downloads?.models.find((m) => m.name === r.model);
      const name = row ? downloadTitle(row) : displayModel(r.model ?? "");
      const role = displayModel(r.role ?? "");
      lines.push(role && name && name !== role && name !== `Arc ${role}` ? `  ${role} (${name})` : `  ${name || role}`);
    }
  }
  if (status.activity) lines.push(status.activity);
  return lines.join("\n");
}

/** What the shown chat's running answer is doing, timed from its start; null when none runs. */
function useShownAnswer() {
  const route = useRoute();
  const conv = useStore((s) => (s.conv && s.conv.conversation.id === route ? s.conv : null));
  const jobs = useStore((s) => s.conv?.jobs ?? NONE);
  const approvals = useStore((s) => s.conv?.approvals ?? NONE);
  if (!conv) return null;
  const m = Object.values(conv.messages).find((x) => x.role === "assistant" && (x.status === "running" || x.status === "queued"));
  return m ? liveActivity(m, jobs, approvals, conv.started[m.id], conv.preparingFile === m.id) : null;
}
