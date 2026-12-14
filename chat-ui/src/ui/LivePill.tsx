import { useShallow } from "zustand/react/shallow";
import type { Message } from "@/contract";
import { useT } from "@/i18n/i18n";
import { liveActivity } from "@/state/blocks";
import { useStore } from "@/state/store";
import { duration, Spinner, useNow } from "./common";

const NONE = {};

/**
 * Above the composer, what Arc does now and for how long, as 0.5 shows it («Thinking… · 3 s»; 6c, rc.1 3.15): seen
 * even when the answer's own live line is scrolled away. The answer's line is the one read aloud; this repeats it.
 */
export function LivePill({ conversationId }: { conversationId: string | null }) {
  const live = useStore(
    useShallow((s) => {
      if (!conversationId || s.conv?.conversation.id !== conversationId) return null;
      return Object.values(s.conv.messages).filter((m) => m.status === "running" || m.status === "queued").sort((a, b) => b.created_at - a.created_at)[0] ?? null;
    }),
  );
  return live ? <Pill m={live} /> : null;
}

function Pill({ m }: { m: Message }) {
  const t = useT();
  const now = useNow(true);
  const jobs = useStore((s) => s.conv?.jobs ?? NONE);
  const approvals = useStore((s) => s.conv?.approvals ?? NONE);
  const started = useStore((s) => s.conv?.started?.[m.id]);
  const live = liveActivity(m, jobs, approvals, started);
  return (
    <div aria-hidden data-testid="live-pill" className="mb-1.5 ml-1 inline-flex items-center gap-1.5 rounded-full border border-line bg-raised px-2.5 py-0.5 text-[12px] text-muted shadow-sm">
      <Spinner className="text-accent" />
      <span>
        {t(live.label)} <span className="tabular-nums text-faint">· {duration(Math.max(0, now - live.since))}</span>
      </span>
    </div>
  );
}
