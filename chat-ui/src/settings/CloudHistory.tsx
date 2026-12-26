import { useEffect, useId, useState } from "react";
import { ChevronRight, History } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { cx } from "@/kit";
import { dollars, type CloudState } from "./cloud";
import { bool, hostSend, num, obj, str } from "./host";
import { ProviderLogo } from "./ProviderLogo";

const PAGE = 6;

/** Keep only receipt metadata. Never render a raw response or error. */
function receipts(value: unknown) {
  const { records } = obj(value);
  if (!Array.isArray(records)) return null;
  return records.flatMap((record) => {
    const row = obj(record);
    const time = num(row.t);
    const provider = str(row.provider);
    const model = str(row.model);
    const input = num(row.input_tokens);
    const output = num(row.output_tokens);
    const cost = num(row.cost_usd);
    if (!time || time < 1 || time > 8.64e12 || !provider || !model || cost === undefined || cost < 0 ||
        input === undefined || input < 0 || output === undefined || output < 0) return [];
    return [{
      date: new Date(time * 1000), provider, model, input, output, cost,
      source: str(row.cost_source), outcome: str(row.outcome), approximate: bool(row.usage_estimated),
    }];
  });
}

function Receipts({ state }: { state: CloudState }) {
  const lang = useLang();
  const t = useT();
  const [rows, setRows] = useState<ReturnType<typeof receipts>>();
  const [count, setCount] = useState(PAGE);
  useEffect(() => {
    let live = true;
    void hostSend("GET", "/cloud/history").then((result) => {
      if (live) setRows(result.ok ? receipts(result.value) : null);
    });
    return () => { live = false; };
  }, [state]);

  if (!rows?.length) return (
    <p role="status" className="px-3 py-2 text-muted">
      {rows === undefined ? t("Loading…") : rows === null ? t("Request history is unavailable.") : t("No requests recorded yet.")}
    </p>
  );
  const day = new Intl.DateTimeFormat(lang, { month: "short", day: "numeric" });
  const hour = new Intl.DateTimeFormat(lang, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  const number = new Intl.NumberFormat(lang);
  return (
    <>
      <ol aria-label={t("Request history")} className="divide-y divide-line/55">
        {rows.slice(0, count).map((row, i) => {
          const { provider, model, source, outcome, date } = row;
          const name = state.models.find((m) => m.name === `cloud/${provider}/${model}`)?.label ??
            state.providers.find((p) => p.id === provider)?.models.find((m) => m.id === model)?.label ?? model;
          const failed = outcome === "failed_before_answer";
          const plan = source === "plan" || provider === "chatgpt";
          const status = outcome === "interrupted" ? t("Interrupted") : outcome === "refused_by_provider" ? t("Declined by provider") : null;
          const origin = failed ? t("No response") : plan ? t("ChatGPT plan") :
            source === "provider" ? t("From provider") : source === "calculated" ? t("From tokens") :
            source === "estimated" ? t("Estimate") : t("Source unverified");
          return (
            <li key={i} className="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2 tabular-nums">
              <time dateTime={date.toISOString()} title={date.toLocaleString(lang)} className="w-12">
                {hour.format(date)}
                <span className="block text-muted">{day.format(date)}</span>
              </time>
              <div className="flex min-w-0 flex-[1_1_160px] items-center gap-2">
                <ProviderLogo id={provider} size={20} />
                <div className="min-w-0 [overflow-wrap:anywhere]">
                  <span className="font-medium">{name}</span>
                  {status && <span className="ml-1.5 text-warn">{status}</span>}
                  <div className="text-muted">
                    {row.approximate && "≈ "}{t("{input} tokens in · {output} out", { input: number.format(row.input), output: number.format(row.output) })}
                  </div>
                </div>
              </div>
              <div className="ml-auto text-right">
                <span className="font-medium">{failed || plan || source === "none" ? "—" : dollars(row.cost, lang, true)}</span>
                <span className={cx("block", failed ? "text-warn" : "text-muted")}>{origin}</span>
              </div>
            </li>
          );
        })}
      </ol>
      {count < rows.length && (
        <button type="button" className="focus-ring w-full rounded-lg py-2 font-medium hover:bg-panel" onClick={() => setCount((n) => n + PAGE)}>
          {t("Show earlier requests")}
        </button>
      )}
    </>
  );
}

export function CloudHistory({ state }: { state: CloudState }) {
  const t = useT();
  const id = useId();
  const [open, setOpen] = useState(false);
  return (
    <div>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)}
        className="focus-ring flex min-h-10 w-full items-center gap-2 rounded-lg pl-1 pr-2.5 text-[13px] font-medium hover:bg-panel"
      >
        <History size={16} aria-hidden className="pointer-events-none text-muted" />
        {t("Request history")}
        <ChevronRight size={16} aria-hidden className={cx("pointer-events-none ml-auto text-muted transition-transform", open && "rotate-90")} />
      </button>
      {open && <div id={id} className="rounded-lg bg-panel/50 text-[12.5px]"><Receipts state={state} /></div>}
    </div>
  );
}
