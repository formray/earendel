import { useState } from "react";
import { Brain, ChevronRight } from "lucide-react";
import { plural, useLang, useT, type Lang } from "@/i18n/i18n";
import { cx, duration } from "./common";

/** «Thought for 4 seconds», «1 second» (0.5 wrote «1 seconds»: 6c), under a second in words, past a minute «1 min 05 s». */
function thoughtFor(ms: number, lang: Lang, t: ReturnType<typeof useT>) {
  if (ms < 1000) return t("Thought for less than a second");
  const s = Math.round(ms / 1000);
  return s < 60 ? plural(lang, s, "Thought for 1 second", "Thought for {n} seconds") : t("Thought for {time}", { time: duration(ms) });
}

/** A reasoning block: an answer's, and a job's model turn's (B13), with that turn's first sentence as `summary`. */
export function Thinking({ text, ms, live, open: first, summary }: { text: string; ms: number | null; live: boolean; open: boolean; summary?: string }) {
  const t = useT();
  const lang = useLang();
  const [open, setOpen] = useState(first);
  return (
    <div className="my-1 text-[12.5px]">
      <button type="button" onClick={() => setOpen(!open)} className="flex max-w-full min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-left text-muted hover:bg-panel">
        <Brain size={13} className={cx("shrink-0 text-faint", live && "arc-pulse text-accent")} />
        <span className="shrink-0">{live ? t("Thinking") : ms != null ? thoughtFor(ms, lang, t) : t("Thought")}</span>
        {summary && <span className="min-w-0 truncate text-faint">{summary}</span>}
        <ChevronRight size={13} className={cx("shrink-0 transition-transform", open && "rotate-90")} />
      </button>
      {open && <div className="mt-1 ml-5 max-h-80 overflow-auto border-l-2 border-line pl-3 whitespace-pre-wrap text-muted">{text}</div>}
    </div>
  );
}
