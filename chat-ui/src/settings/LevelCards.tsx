import { Cpu, Eye, Layers, Star, Zap } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { shortQuant } from "@/ui/modelLabel";
import { cx, Tip } from "@/kit";
import { cardFacts, cardState, type Level } from "./downloads";
import { levelName, type LibraryModel, type Role } from "./library";
import type { Machine } from "./machine";
import type { LibraryActions } from "./useModelLibrary";

// The three levels at the top of the library (LocalModelLibrary.swift `LibraryRoles`): the model each uses,
// what it is for and its state; pressing one shows only its models. Under it, «Back to Arc’s model» when the
// level was given another file, or «Download and set up» when its download stopped.

const ICON = { light: Zap, medium: Layers, heavy: Cpu };
const PURPOSE = { light: "Quick routing", medium: "Jobs and long chats", heavy: "Demanding tasks" };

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
    <div className="@container grid grid-cols-3 gap-2.5">
      {levels.map((level) => {
        const role = level.role as Role;
        const name = levelName(role);
        const Icon = ICON[role];
        const on = active === name;
        const model = level.model || models.find((m) => m.id === selected[name])?.name || t("Unassigned");
        const choice = choices?.models.find((m) => !m.cloud && m.slot === role);
        const facts = [shortQuant(choice?.quant), cardFacts({ ...level, location: undefined }, lang)].filter(Boolean).join(" · ");
        const help = [choice && choice.id === choices?.default && t("default"), level.facts, level.path].filter(Boolean).join("\n");
        const card = (
          <button
            type="button"
            aria-pressed={on}
            aria-label={`Arc ${name}, ${model}, ${t(PURPOSE[role])}`}
            onClick={() => onActive(on ? undefined : name)}
            className={cx("focus-ring flex w-full min-w-0 flex-1 flex-col gap-1.5 rounded-xl border p-3 @min-[590px]:p-3.5 text-left transition-colors", on ? "border-accent bg-accent-soft/40" : "border-edge bg-raised hover:border-accent hover:bg-panel")}
          >
            <span className="flex w-full items-center gap-1.5 text-[13px] font-semibold">
              <Icon size={14} className="text-accent" aria-hidden />
              {name}
              <span className="ml-auto inline-flex items-center gap-1.5 text-[11.5px] font-normal text-muted">
                {choice?.vision && <Eye size={14} aria-label={t("sees pictures")} />}
                {choice && choice.id === choices?.default && <Star size={12} fill="currentColor" aria-label={t("default")} className="text-accent" />}
              </span>
            </span>
            <span className="mt-0.5 text-[15px] @min-[590px]:text-[16px] leading-tight font-semibold [overflow-wrap:anywhere]">{model}</span>
            <span className="text-[12.5px] text-muted">{t(PURPOSE[role])}</span>
            <span className="mt-auto flex w-full flex-col gap-1 border-t border-line pt-2 text-[12px] text-muted">
              {facts && <span className="tabular-nums">{facts}</span>}
              {level.location === "external" && <span>{t("external disk")}</span>}
              <span className={cx("inline-flex items-center gap-1.5", level.state === "loaded" && "font-medium text-ok")}>
                <span className={cx("size-1.5 shrink-0 rounded-full", level.state === "loaded" ? "bg-ok" : "bg-faint")} />
                {cardState(level, lang)}
              </span>
            </span>
          </button>
        );
        return (
          <div key={role} className="flex min-w-0 flex-col items-start gap-1.5">
            {help ? <Tip text={<span className="whitespace-pre-line">{help}</span>}>{card}</Tip> : card}
            {machine?.changed[role] ? (
              <LinkButton onClick={() => void actions.reset(role)}>{t("Back to Arc’s model")}</LinkButton>
            ) : (
              level.canDownload && <LinkButton onClick={() => void actions.configure(role)}>{t("Download and set up")}</LinkButton>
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
