import { useId, useRef, useState } from "react";
import { ChevronRight, RefreshCw } from "lucide-react";
import { msg, useT } from "@/i18n/i18n";
import { Button, cx, Spinner } from "@/kit";
import { isWarning, KINDS, outcome, parsePreview, type Preview } from "@/settings/caseDiagnostics";
import { hostSend } from "@/settings/host";
import { elapsed } from "../agents/model";

type Trace = Preview["case"];

// Keep unknown outcomes visible in the filter, without calling an interruption a failure.
function problemTint(code: string | null) {
  if (code === "stopped" || code === "stopping" || code === "truncated" || outcome(code) === msg("Not recorded")) return "text-warn";
  return isWarning(code) || code === "empty" ? "text-bad" : "";
}

/** The local preview belongs to the whole request. No polling or model call. */
export function ActionLog({ messageId }: { messageId: string }) {
  const t = useT();
  const panel = useId();
  const [state, setState] = useState<"closed" | "loading" | "failed" | Trace>("closed");
  const [problems, setProblems] = useState(false);
  const generation = useRef(0);
  const open = state !== "closed";
  const load = async () => {
    const current = ++generation.current;
    setState("loading");
    const result = await hostSend("POST", "/diagnostics/preview", { id: messageId, symptom: "" });
    if (generation.current !== current) return;
    const preview = result.ok ? parsePreview(result.value) : null;
    setState(preview?.case ?? "failed");
  };
  const toggle = () => {
    if (!open) return void load();
    generation.current++;
    setState("closed");
    setProblems(false);
  };
  return (
    <li className="min-w-0 pt-0.5 text-[12px]">
      <div className="flex flex-wrap items-center justify-between gap-x-1">
        <button type="button" className="focus-ring flex h-6 items-center gap-1 font-medium text-muted hover:text-ink"
          aria-expanded={open} aria-controls={open ? panel : undefined} onClick={toggle}>
          <ChevronRight size={13} aria-hidden className={cx("transition-transform", open && "rotate-90")} />
          {t("Action log")}
        </button>
        {open && <Button variant="quiet" size="xs" onClick={load} disabled={state === "loading"}>
          <RefreshCw size={12} aria-hidden />{t("Refresh")}
        </Button>}
      </div>
      {open && (
        <div id={panel} className="mt-1 space-y-2 rounded-lg border border-line bg-panel p-2.5 wrap-anywhere">
          <p className="leading-snug text-muted">{t("Local history for this request. It may include several jobs. Times start at the request.")}</p>
          {state === "loading" ? (
            <p role="status" className="flex items-center gap-2 text-muted"><Spinner />{t("Loading…")}</p>
          ) : state === "failed" ? (
            <p role="alert" className="text-bad">{t("Could not read the local action log.")}</p>
          ) : (
            <Timeline trace={state} problems={problems} onFilter={setProblems} />
          )}
        </div>
      )}
    </li>
  );
}

function Timeline({ trace, problems, onFilter }: { trace: Trace; problems: boolean; onFilter: (checked: boolean) => void }) {
  const t = useT();
  const events = problems ? trace.events.filter((e) => problemTint(e.outcome)) : trace.events;
  const time = (ms: number | null) => ms === null ? t("Not recorded") : ms < 1000 ? ms + " ms" : elapsed(ms);
  return (
    <>
      <div className="space-y-0.5">
        <div className="flex flex-wrap gap-x-3 font-medium tabular-nums">
          <span className={problemTint(trace.status)}>{t("Request")} · {t(outcome(trace.status))}</span>
          <span title={trace.duration_ms === null ? undefined : trace.duration_ms + " ms"}>{t("Duration")} · {time(trace.duration_ms)}</span>
        </div>
        {trace.model && <p>{t("Chat model receipt")} · {trace.model}</p>}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-1">
        <span role="status" className="text-muted tabular-nums">{t("Events shown · {shown}/{total}", { shown: events.length, total: trace.events.length })}</span>
        {trace.events.length > 0 && <label className="flex cursor-pointer items-center gap-1.5">
          <input type="checkbox" className="accent-accent" checked={problems} onChange={(e) => onFilter(e.target.checked)} />
          {t("Problems only")}
        </label>}
      </div>
      {!events.length ? (
        <p className="text-muted">{trace.events.length ? t("No problems recorded.") : t("No events recorded.")}</p>
      ) : (
        <ol className="max-h-72 overflow-y-auto overscroll-contain">
          {events.map((event, i) => (
            <li key={i} className="space-y-0.5 border-t border-line py-1.5 last:pb-0">
              <div className="flex flex-wrap items-baseline justify-between gap-x-2">
                <span className="font-medium">{t(KINDS[event.kind])}</span>
                <span className={cx("font-medium", problemTint(event.outcome) || "text-muted")}>{t(outcome(event.outcome, event.kind))}</span>
              </div>
              {event.name && (event.kind === "job"
                ? <p>{t("Model in job log · {name}", { name: event.name })}</p>
                : <p className="font-mono text-[11.5px]">{event.kind === "check" && event.name === "helper_check" ? t("Helper check") : event.name}</p>)}
              <div className="flex flex-wrap gap-x-3 text-[11.5px] text-muted tabular-nums">
                <span title={event.at_ms === null ? undefined : event.at_ms + " ms"}>{t("Elapsed")} · {time(event.at_ms)}</span>
                {event.duration_ms !== null && <span title={event.duration_ms + " ms"}>{t("Duration")} · {time(event.duration_ms)}</span>}
              </div>
            </li>
          ))}
        </ol>
      )}
    </>
  );
}
