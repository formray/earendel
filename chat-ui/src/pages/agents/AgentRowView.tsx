import { CircleCheck, CircleDashed, CircleStop, CircleX, Clock, Square } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { navigate } from "@/state/route";
import { Button, cx, Tip } from "@/kit";
import type { AgentRow } from "./api";
import { metaLine } from "./model";

/** A shape for each state, so colour is never the only signal. */
const MARKS: Record<string, typeof Clock> = { queued: Clock, working: CircleDashed, done: CircleCheck, failed: CircleX, stopped: CircleStop };

/** One of Arc's agents as the host words it (AgentsPanel.swift `AgentRowView`): a job's own row, or a helper's. */
export function AgentRowView({ row, child, stopping, onStop }: { row: AgentRow; child: boolean; stopping: boolean; onStop: () => void }) {
  const t = useT();
  const Mark = MARKS[row.status] ?? CircleDashed;
  const role = row.role_text || "Arc";
  const label = child && row.goal ? t("Stop {role}: {goal}", { role, goal: row.goal }) : t("Stop {role}", { role });
  return (
    <div className="flex items-start gap-3 px-4 py-3" aria-label={[role, row.status_text, row.goal, row.summary].filter(Boolean).join(", ")} role="group">
      <Mark size={16} aria-hidden className={cx("mt-0.5 shrink-0", row.status === "working" || row.status === "queued" ? "text-accent" : "text-muted", row.status === "working" && "arc-spin")} />
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-semibold">{[role, row.status_text].filter(Boolean).join(" · ")}</p>
        {row.goal && <p className="mt-0.5 line-clamp-2 text-[13px]">{row.goal}</p>}
        <p className="mt-0.5 truncate text-[12px] text-muted">{metaLine(row)}</p>
        {row.summary && <p className="mt-0.5 line-clamp-2 text-[12px] text-muted">{row.summary}</p>}
        {!child && row.chat_id && (
          <button type="button" onClick={() => navigate(row.chat_id!)} className="mt-1 text-[12px] text-accent hover:underline">
            {t("Open the chat")}
          </button>
        )}
      </div>
      {row.stoppable && (
        <Tip text={child ? t("Stops only this helper: Arc goes on with its work") : t("Stops all of Arc’s work")}>
          <Button aria-label={label} onClick={onStop} disabled={stopping} className="shrink-0">
            <Square size={12} />
            {t("Stop")}
          </Button>
        </Tip>
      )}
    </div>
  );
}
