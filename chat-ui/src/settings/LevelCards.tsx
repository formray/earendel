import { Cpu, Layers, Zap } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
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
  return (
    <div className="grid grid-cols-3 gap-2.5">
      {levels.map((level) => {
        const role = level.role as Role;
        const name = levelName(role);
        const Icon = ICON[role];
        const on = active === name;
        const model = level.model || models.find((m) => m.id === selected[name])?.name || t("Unassigned");
        const facts = [cardFacts(level, lang), level.state ? cardState(level, lang) : ""].filter(Boolean).join(" · ");
        const help = [level.facts, level.path].filter(Boolean).join("\n");
        const card = (
          <button
            type="button"
            aria-pressed={on}
            aria-label={`Arc ${name}, ${model}, ${t(PURPOSE[role])}`}
            onClick={() => onActive(on ? undefined : name)}
            className={cx("focus-ring flex h-full w-full flex-col gap-2 rounded-lg border p-3 text-left transition-colors", on ? "border-accent bg-accent-soft/40" : "border-edge bg-panel/40 hover:bg-panel")}
          >
            <span className="flex items-center gap-2 text-[13px] font-semibold">
              <Icon size={14} className={on ? "text-accent" : "text-muted"} aria-hidden />
              {name}
              <span className="ml-auto text-[12px] font-normal text-muted tabular-nums">{models.filter((m) => m.role === name).length}</span>
            </span>
            <span className="text-[16px] leading-tight font-semibold">{model}</span>
            <span className="text-[12.5px] text-muted">{t(PURPOSE[role])}</span>
            {facts && <span className="text-[12px] text-muted">{facts}</span>}
          </button>
        );
        return (
          <div key={role} className="flex flex-col items-start gap-1.5">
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
