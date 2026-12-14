import { useEffect, useEffectEvent, useRef, useState } from "react";
import { Popover } from "radix-ui";
import { ArrowDownCircle, PauseCircle, Pause, Play, RotateCcw } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { cx, IconButton, menuContent } from "@/kit";
import { refreshHostStatus, useHostStatus } from "@/state/hostStatus";
import { canPause, canResume, chipText, chipVisible, current, downloadLine, newlyUsable, parseDownloads, readyNotice, type Downloads } from "./downloads";
import { hostSend } from "./host";
import { knownPref } from "./prefs";
import { shellCall } from "./shell";

// The chat window's download chip (WorkspaceViews.swift `renderDownloads`, EarendelWindow.swift): while a
// model or toolchain is on its way, what downloads now, a pause or resume button, the full list on click,
// and one notification when a model becomes usable. The status bar mounts it and follows the host's status;
// the chip reads that same status and never reads on its own.

export function DownloadChip() {
  const t = useT();
  const lang = useLang();
  const status = useHostStatus((s) => s.status);
  const [pausable, setPausable] = useState(true);
  const last = useRef<Downloads | null>(null);
  const d = parseDownloads(status, lang);

  const announce = useEffectEvent((raw: unknown) => {
    const now = parseDownloads(raw, lang);
    const notify = shellCall("notify");
    if (now && notify && knownPref("EarendelNotify.background")) for (const m of newlyUsable(now, last.current)) void notify(readyNotice(m, lang));
    last.current = now;
  });
  useEffect(() => announce(status), [status]);

  if (!d || !chipVisible(d)) return null;
  const text = chipText(d, lang);
  const failed = current(d)?.state === "failed";
  const Icon = failed ? RotateCcw : d.paused ? PauseCircle : ArrowDownCircle;
  const pause = async (on: boolean) => {
    const r = await hostSend("POST", on ? "/downloads/pause" : "/downloads/resume");
    // 404: no engine of ours, so there is nothing to pause; the button goes away.
    if (!r.ok && r.status === 404) setPausable(false);
    await refreshHostStatus();
  };
  const resume = canResume(d);
  return (
    <span className="inline-flex items-center gap-0.5">
      <Popover.Root>
        <Popover.Trigger
          aria-label={`${t("Model downloads: ")}${text}`}
          className={cx("focus-ring inline-flex h-6 max-w-[360px] items-center gap-1.5 rounded-full px-2 text-[12px]", failed ? "text-warn" : d.paused ? "text-muted" : "text-accent", "hover:bg-panel")}
        >
          <Icon size={13} aria-hidden />
          <span className="truncate tabular-nums">{text}</span>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content side="top" align="start" sideOffset={6} className={cx(menuContent, "w-[340px] p-3.5 text-[12.5px]")}>
            <p className="font-semibold">{t("Download")}</p>
            <ul className="mt-2 space-y-0.5 tabular-nums">
              {d.models.map((m) => (
                <li key={m.name}>{downloadLine(m, lang)}</li>
              ))}
            </ul>
            <p className="mt-2 text-muted">{t("They download in the background. Meanwhile Arc Light answers; each model comes into use as soon as it is ready.")}</p>
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
      {pausable && (canPause(d) || resume) && (
        <IconButton label={t(resume ? "Resume the downloads" : "Pause the downloads")} onClick={() => void pause(!resume)}>
          {resume ? <Play size={12} /> : <Pause size={12} />}
        </IconButton>
      )}
    </span>
  );
}
