import { ThemeOrb } from "./ThemeOrb";
import { ArrowUpToLine, Clock3 } from "lucide-react";
import { useCall } from "@/voice/session";
import type { Message } from "@/contract";
import { useT } from "@/i18n/i18n";
import { delegatedTools, delegation, delegationCall, receipt } from "@/state/delegation";
import { RevealProgress, useProposalOpener } from "@/state/idleComposer";
import { LastAgentEvent, stepSummary, nextStep } from "./Delegation";
import { useApproval } from "./ApprovalCard";
import { liveActivity } from "@/state/blocks";
import { useStore } from "@/state/store";
import { duration, Spinner, useNow } from "./common";

const NONE = {};

/** Only a running turn owns the clock. Queued turns keep a static inline note. */
function current(s: ReturnType<typeof useStore.getState>, id: string | null) {
  if (!id || s.conv?.conversation.id !== id) return null;
  let latest: Message | null = null;
  for (const m of Object.values(s.conv.messages)) {
    if (m.role !== "assistant" || m.status !== "running") continue;
    if (!latest || m.created_at > latest.created_at) latest = m;
  }
  return latest;
}

export function usePinnedActivity(m: Message) {
  const pinned = useStore((s) => m.status === "running" && current(s, m.conversation_id)?.id === m.id);
  const inCall = useCall((s) => !!s.call && s.conversationId === m.conversation_id);
  return pinned && !inCall;
}

export function LivePill({ conversationId }: { conversationId: string | null }) {
  const live = useStore((s) => current(s, conversationId));
  const visible = useProposalOpener(s => s.visibleMessage);
  return live && live.id !== visible ? <Activity m={live} pinned /> : null;
}

export function useDelegationRequest(m: Message) {
  const ask = useApproval(m.parts.findLast(p => p.type === "approval")?.approval_id);
  return ask?.status === "pending" && ask.kind === "cloud_consent" &&
    (ask.reason === "delegate_edit" || ask.reason === "delegate_connector") ? ask : null;
}

export function Activity({ m, pinned = false }: { m: Message; pinned?: boolean }) {
  const t = useT();
  const request = useDelegationRequest(m);
  const now = useNow(!request);
  const jobs = useStore((s) => s.conv?.jobs);
  const approvals = useStore((s) => s.conv?.approvals ?? NONE);
  const started = useStore((s) => s.conv?.started?.[m.id]);
  const preparing = useStore((s) => s.conv?.preparingFile === m.id);
  const live = liveActivity(m, jobs ?? NONE, approvals, started, preparing);
  const call = delegationCall(m);
  const link = call && receipt(call);
  const feed = useProposalOpener(s => link && s.target?.id === m.conversation_id && s.feed?.conversation === m.conversation_id && s.feed.project === s.target.project ? s.feed : null);
  const flow = link && feed ? delegation(feed, link.id) : null;
  const tools = delegatedTools(m, flow);
  const connector = tools.calls.findLast(c => c.status === "running");
  const waiting = !!request || live.label === "Waiting for your answer";
  const reveal = request ? t("Show request") : t("Show progress");
  const label = waiting ? t("Waiting for your answer")
    : connector ? [connector.agent, connector.title, connector.tool].join(" · ")
    : flow?.active ? stepSummary(t, flow.active, !!flow.revision, tools.model)
    : flow?.pending ? nextStep(t, flow)
    : link && call?.status === "running" ? t("Waiting for delegation status") : t(live.label);
  const at = useStore((s) => live.preparingJob ? s.conv?.progressAt?.[live.preparingJob] : undefined);
  const changed = live.preparingJob ? jobs?.[live.preparingJob]?.changes.length : 0;
  if (flow && !flow.active && !flow.pending && !waiting) return null;
  return (
    <div role="status" data-testid={pinned ? "live-pill" : undefined}
      className={pinned
        ? "mb-1.5 inline-flex max-w-full items-center gap-1.5 rounded-2xl border border-line bg-raised px-2.5 py-0.5 text-[12px] text-muted shadow-sm"
        : "my-1.5 flex items-center gap-2 text-[13px] text-muted"}>
      {link || waiting ? <Clock3 size={14} className="shrink-0" aria-hidden />
        : <ThemeOrb place="activity"><Spinner className="text-accent" /></ThemeOrb>}
      <span className="min-w-0 wrap-anywhere">
        {label}
        {!!changed && <span> · {changed === 1 ? t("1 file changed") : t("{n} files changed", { n: changed })}</span>}
        {live.round != null && <span className="text-faint"> · {live.limit ? t("round {n} of {m}", { n: live.round, m: live.limit }) : t("round {n}", { n: live.round })}</span>}
        {!request && <span className="tabular-nums text-faint" aria-live="off"> · {duration(now - (connector?.started ?? flow?.active?.started_at ?? call?.started_at ?? live.since))}</span>}
        {!waiting && !connector && flow?.active?.activity && <LastAgentEvent row={flow.active} now={now} />}
        {at != null && <span className="block tabular-nums">{t("Last update {time} ago", { time: duration(now - at) })}</span>}
      </span>
      {pinned && (request || flow || connector) && <button type="button"
        className="focus-ring inline-flex size-7 shrink-0 items-center justify-center rounded-full hover:bg-panel hover:text-ink"
        aria-label={reveal} title={reveal}
        onClick={() => window.dispatchEvent(new RevealProgress(m.id))}>
        <ArrowUpToLine size={15} aria-hidden />
      </button>}
    </div>
  );
}
