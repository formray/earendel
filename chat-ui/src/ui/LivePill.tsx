import { ThemeOrb } from "./ThemeOrb";
import { useCall } from "@/voice/session";
import type { Message } from "@/contract";
import { useT } from "@/i18n/i18n";
import { liveActivity } from "@/state/blocks";
import { useStore } from "@/state/store";
import { duration, Spinner, useNow } from "./common";

const NONE = {};

/** One status above the input survives scrolling and transcript virtualization. Other
 * pending turns keep their own inline status. Voice replaces the input with its call panel. */
function current(s: ReturnType<typeof useStore.getState>, id: string | null) {
  if (!id || s.conv?.conversation.id !== id) return null;
  let latest: Message | null = null;
  for (const m of Object.values(s.conv.messages)) {
    if (m.status !== "running" && m.status !== "queued") continue;
    if (!latest || m.created_at > latest.created_at) latest = m;
  }
  return latest;
}

export function usePinnedActivity(m: Message) {
  const pinned = useStore((s) => (m.status === "running" || m.status === "queued") && current(s, m.conversation_id)?.id === m.id);
  const inCall = useCall((s) => !!s.call && s.conversationId === m.conversation_id);
  return pinned && !inCall;
}

export function LivePill({ conversationId }: { conversationId: string | null }) {
  const live = useStore((s) => current(s, conversationId));
  return live ? <Activity m={live} pinned /> : null;
}

export function Activity({ m, pinned = false }: { m: Message; pinned?: boolean }) {
  const t = useT();
  const now = useNow(true);
  const jobs = useStore((s) => s.conv?.jobs ?? NONE);
  const approvals = useStore((s) => s.conv?.approvals ?? NONE);
  const started = useStore((s) => s.conv?.started?.[m.id]);
  const preparing = useStore((s) => s.conv?.preparingFile === m.id);
  const live = liveActivity(m, jobs, approvals, started, preparing);
  return (
    <div role="status" data-testid={pinned ? "live-pill" : undefined}
      className={pinned
        ? "mb-1.5 ml-1 inline-flex items-center gap-1.5 rounded-full border border-line bg-raised px-2.5 py-0.5 text-[12px] text-muted shadow-sm"
        : "my-1.5 flex items-center gap-2 text-[13px] text-muted"}>
      <ThemeOrb place="activity"><Spinner className="text-accent" /></ThemeOrb>
      <span>
        {t(live.label)}
        {live.round != null && <span className="text-faint"> · {live.limit ? t("round {n} of {m}", { n: live.round, m: live.limit }) : t("round {n}", { n: live.round })}</span>}
        <span className="tabular-nums text-faint"> · {duration(Math.max(0, now - live.since))}</span>
      </span>
    </div>
  );
}
