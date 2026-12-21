import { useState } from "react";
import { ChevronDown, ChevronRight, Cpu, HardDrive, MemoryStick, Monitor, TriangleAlert } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { machineFacts, machineWarning, type Machine } from "./machine";
import { memory } from "./units";

// «This Mac» over the library (LocalModelLibrary.swift): its memory, what the models use, what is free, the
// free disk and the engine inside the app; the disclosure says how the budget is counted; swap in orange.

const ICON = { memory: Monitor, models: MemoryStick, free: MemoryStick, disk: HardDrive };

export function ThisMac({ machine }: { machine: Machine | null }) {
  const t = useT();
  const lang = useLang();
  const [open, setOpen] = useState(false);
  const warning = machine ? machineWarning(machine, lang) : undefined;
  return (
    <div className="space-y-2.5 rounded-xl border border-line bg-panel/50 px-4 py-3 text-[12.5px] text-muted">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="focus-ring inline-flex items-center gap-1 rounded font-medium text-ink">
          {open ? <ChevronDown size={12} aria-hidden /> : <ChevronRight size={12} aria-hidden />}
          {t("This Mac")}
        </button>
        <span className="inline-flex items-center gap-1.5">
          <Cpu size={13} aria-hidden />
          {machine?.runtime ?? t("Local engine")}
        </span>
      </div>
      <div className="grid grid-cols-2 gap-x-3 gap-y-1.5 tabular-nums">
        {machine ? (
          machineFacts(machine, lang).map((f) => {
            const Icon = ICON[f.icon];
            return (
              <span key={f.icon} className="inline-flex items-center gap-1.5">
                <Icon size={13} className="shrink-0" aria-hidden />
                <span className="text-balance">{f.text.replace(/ (?=GB$)/, "\u00a0")}</span>
              </span>
            );
          })
        ) : null}
      </div>
      {open && (
        <div className="space-y-1 pl-4">
          {machine?.budgetGB !== undefined && <p>{t("Up to {gb} for Arc’s models together: the rest stays with macOS and your apps.", { gb: memory(machine.budgetGB, lang) })}</p>}
          {machine && <p>{t("“Free now” comes from the same macOS counters the engine uses to decide what to load, minus what the loaded models take back at the next request.")}</p>}
          <p>{t("llama.cpp runs inside the app: models downloaded here work only on this Mac, without an account and without internet.")}</p>
        </div>
      )}
      {warning && (
        <p role="alert" className="flex items-center gap-1.5 text-warn">
          <TriangleAlert size={13} aria-hidden />
          {warning}
        </p>
      )}
    </div>
  );
}
