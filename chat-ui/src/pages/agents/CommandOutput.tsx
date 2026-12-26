import { useEffect, useId, useRef, useState } from "react";
import { ChevronRight } from "lucide-react";
import { useT } from "@/i18n/i18n";
import type { AgentsApi, ProcessOutput } from "./api";

type Props = { host: AgentsApi; id: string; role: string; interval: number };

/** Mounted in the process's keyed row. Closing discards the snapshot, including any late reply. */
export function CommandOutput({ host, id, role, interval }: Props) {
  const t = useT();
  const region = useId();
  const [open, setOpen] = useState(false);
  const [snapshot, setSnapshot] = useState<ProcessOutput | "gone" | "failed" | null>(null);
  const text = useRef<HTMLPreElement>(null);
  const follow = useRef(true);

  useEffect(() => {
    if (!open) return;
    const controller = new AbortController();
    const { signal } = controller;
    let timer: number | undefined;
    async function read() {
      try {
        const next = await host.output(id, signal);
        if (signal.aborted) return;
        setSnapshot(next ?? "gone");
        if (next?.running) timer = window.setTimeout(read, interval);
      } catch {
        if (!signal.aborted) setSnapshot("failed");
      }
    }
    void read();
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [open, host, id, interval]);

  const data = typeof snapshot === "object" ? snapshot : null;
  useEffect(() => {
    if (text.current && follow.current) text.current.scrollTop = text.current.scrollHeight;
  }, [data?.output]);

  return (
    <div className="-mt-2 mb-3 pr-4 pl-11 text-[12px]">
      <button type="button" className="flex items-center gap-1 rounded py-1 text-accent hover:underline"
        aria-expanded={open} aria-controls={region}
        aria-label={open ? t("Close output for {process}", { process: role }) : t("Show output for {process}", { process: role })}
        onClick={() => { follow.current = true; setSnapshot(null); setOpen(!open); }}>
        <ChevronRight size={13} aria-hidden className={open ? "rotate-90" : ""} />
        {open ? t("Close output") : t("Show output")}
      </button>
      <div id={region} hidden={!open}>
        {open && (!data ? (
          <p role="status" className="py-1 text-muted">
            {snapshot === "gone" ? t("This process is no longer available.") : snapshot === "failed" ? t("Output unavailable.") : t("Loading…")}
          </p>
        ) : (
          <div className="mt-1 rounded-control border border-line bg-panel">
            <div className="flex flex-wrap gap-x-3 gap-y-1 px-3 py-2 text-muted">
              <span role="status">{data.running ? t("Running") : data.exit_code === null ? t("Process ended") : t("Exit code {code}", { code: data.exit_code })}</span>
              {data.ports.length > 0 && <span>{t("Listening ports: {ports}", { ports: data.ports.join(", ") })}</span>}
              {data.truncated && <span>{t("Showing the latest output only")}</span>}
              {data.redacted && <span>{t("Sensitive data hidden")}</span>}
            </div>
            {data.output ? (
              <pre ref={text} tabIndex={0} aria-label={t("Output of {process}", { process: role })}
                className="max-h-60 overflow-auto border-t border-line px-3 py-2 font-mono leading-relaxed whitespace-pre-wrap [overflow-wrap:anywhere]"
                onScroll={({ currentTarget: el }) => { follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8; }}>
                {data.output}
              </pre>
            ) : <p className="px-3 pb-2 text-muted">{t("No output.")}</p>}
          </div>
        ))}
      </div>
    </div>
  );
}
