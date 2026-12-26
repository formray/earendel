import { ChevronRight } from "lucide-react";
import { useId } from "react";
import { msg, translate, useLang, useT, type Lang } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { shortQuant } from "@/ui/modelLabel";
import { cx, Tip } from "@/kit";
import { cardState, type Level } from "./downloads";
import { levelName, type LibraryModel, type Role } from "./library";
import type { Machine } from "./machine";
import { ModelLogo } from "./ModelLogo";
import type { LibraryActions } from "./useModelLibrary";

const PURPOSE = { light: msg("Everyday tasks"), medium: msg("Jobs and long chats"), heavy: msg("Demanding tasks") };
const HINT = { light: msg("Quick replies"), medium: msg("Text and documents"), heavy: msg("Complex projects") };

const MARKS = {
  light: { depth: 0, tones: ["#96ebdf", "#39b6ae", "#108589", "#0c636e"] },
  medium: { depth: 1, tones: ["#bde9ff", "#71bdf0", "#387ccb", "#205795"] },
  heavy: { depth: 2, tones: ["#d2caff", "#a198fe", "#6855ce", "#463d9b"] },
} as const;
const LAYER = "M3 19 21 9Q24 7.4 27 9L45 19Q48 21 45 23L27 33Q24 34.6 21 33L3 23Q0 21 3 19Z";

function LevelMark({ role }: { role: Role }) {
  const gradient = useId();
  const { depth, tones } = MARKS[role];
  return (
    <svg viewBox="0 0 48 48" className="row-span-2 size-10 shrink-0 @min-[426px]:size-[38px] @min-[571px]:size-[46px]" aria-hidden>
      <defs>
        <linearGradient id={gradient} x2=".85" y2="1">
          <stop stopColor={tones[0]} />
          <stop offset="1" stopColor={tones[1]} />
        </linearGradient>
      </defs>
      {Array.from({ length: depth + 1 }, (_, index) => {
        const i = depth - index;
        return (
          <g key={i} transform={`translate(0 ${2 - 3.6 * depth + 7 * i})`}>
            <path d={LAYER} transform="translate(0 2)" fill={tones[3]} />
            <path d={LAYER} fill={i ? tones[i + 1] : `url(#${gradient})`} stroke={tones[2]} strokeWidth=".7" />
            {!i && <path d="M7 22Q14 15 23 20T41 20Q33 28 24 23T7 22" fill="white" opacity=".8" />}
          </g>
        );
      })}
    </svg>
  );
}

function rowStatus(level: Level, lang: Lang) {
  switch (level.state) {
    case "failed":
      return translate(lang, "Download failed");
    case "skipped":
      return translate(lang, "too large for this Mac’s memory: not downloaded");
    case "queued":
      return translate(lang, "queued");
    case "paused":
      return level.percent === undefined ? translate(lang, "paused") : translate(lang, "paused at {p}%", { p: level.percent });
    default:
      return cardState(level, lang);
  }
}

// Technical details stay available on focus and hover. Progress, problems and recovery actions stay in the row.
export function LevelCards({ levels, models, selected, machine, active, onActive, actions }: {
  levels: Level[];
  models: LibraryModel[];
  selected: Record<string, string>;
  machine: Machine | null;
  active?: string;
  onActive: (role?: string) => void;
  actions: Pick<LibraryActions, "reset" | "configure">;
}) {
  const t = useT();
  const lang = useLang();
  const choices = useStore((s) => s.models);
  return (
    <div className="@container rounded-[14px] border border-line/55 bg-raised">
      {levels.map((level, index) => {
        const role = level.role;
        const name = levelName(role);
        const on = active === name;
        const assigned = level.model || models.find((m) => m.id === selected[name])?.name;
        const model = assigned || t("Unassigned");
        const choice = choices?.models.find((m) => !m.cloud && m.slot === role);
        const changed = machine?.changed[role];
        const warning = ["failed", "disconnected", "skipped"].includes(level.state ?? "");
        const status = rowStatus(level, lang);
        const showStatus = level.state !== "loaded" && level.state !== "downloaded";
        const facts = [
          choice && choice.id === choices?.default && t("default"),
          choice?.vision && t("sees pictures"),
          choice?.quant && !level.facts.includes(choice.quant) && shortQuant(choice.quant),
          status,
          level.location === "external" && t("external disk"),
        ].filter(Boolean).join(" · ");
        const hint = t(HINT[role]);
        const help = [level.facts, facts, level.path || changed].filter(Boolean).join("\n");
        return (
          <div key={role} className="relative first:rounded-t-[13px] last:rounded-b-[13px]">
            {index > 0 && <span aria-hidden className="pointer-events-none absolute top-0 right-4 left-[61px] h-px bg-line/55 @min-[571px]:left-[79px]" />}
            <Tip text={<span className="whitespace-pre-line [overflow-wrap:anywhere]">{help}</span>}>
              <button
                type="button"
                aria-pressed={active === undefined ? undefined : on}
                aria-label={`Arc ${name}, ${model}, ${t(PURPOSE[role])}`}
                aria-description={`${hint}. ${help}`}
                onClick={() => onActive(on ? undefined : name)}
                className={cx(
                  "group focus-ring grid min-h-[83px] w-full grid-cols-[auto_minmax(0,1fr)_auto] content-center items-center gap-x-[11px] gap-y-[3px] rounded-[inherit] px-[10px] py-[11px] text-left text-ink transition-colors [overflow-wrap:anywhere]",
                  "@min-[426px]:flex @min-[426px]:gap-2.5 @min-[426px]:px-3 @min-[571px]:gap-[14px] @min-[571px]:px-[19px] @min-[748px]:min-h-[93px]",
                  on ? "bg-accent-soft/40" : "hover:bg-panel",
                )}
              >
                <LevelMark role={role} />
                <span className="flex min-w-0 flex-1 flex-col items-start gap-[3px]">
                  <span className="text-[15px] leading-tight font-semibold tracking-[-.015em] @min-[426px]:text-[14px] @min-[571px]:text-[15px]">{name}</span>
                  <span className="hidden text-[12.5px] leading-[1.38] text-muted @min-[426px]:block @min-[571px]:text-[13px]">{hint}</span>
                </span>
                <span className="contents @min-[426px]:flex @min-[426px]:max-w-[43%] @min-[426px]:items-center @min-[426px]:gap-1 @min-[426px]:text-right @min-[571px]:max-w-1/2 @min-[571px]:gap-2">
                  <span className="col-start-2 row-start-2 flex min-w-0 flex-col gap-[3px] text-[13px] leading-snug text-muted @min-[426px]:text-[12.5px] @min-[426px]:text-ink @min-[571px]:text-[14px]">
                    <span className="flex items-center gap-2 group-hover:text-accent @min-[426px]:justify-end">
                      {assigned && <ModelLogo model={{ name: assigned }} />}
                      <span className="min-w-0">{model}</span>
                    </span>
                    {showStatus && <span className={cx("text-[12px] tabular-nums", warning ? "text-warn" : "text-muted")}>{status}</span>}
                  </span>
                  <ChevronRight className="col-start-3 row-span-2 row-start-1 shrink-0 text-muted" size={17} strokeWidth={1.7} aria-hidden />
                </span>
              </button>
            </Tip>
            {(changed || level.canDownload) && (
              <div className="pr-3 pb-3 pl-[57px] @min-[571px]:pl-[75px]">
                {changed
                  ? <LinkButton onClick={() => void actions.reset(role)}>{t("Back to Arc’s model")}</LinkButton>
                  : <LinkButton onClick={() => void actions.configure(role)}>{t("Download and set up")}</LinkButton>}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}

export function LinkButton({ children, onClick }: { children: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className="focus-ring rounded px-1 text-[12.5px] text-accent hover:underline">
      {children}
    </button>
  );
}
