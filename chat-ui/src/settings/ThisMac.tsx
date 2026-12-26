import { useState } from "react";
import { ChevronDown, ChevronRight, Cpu, HardDrive, MemoryStick, Monitor, RotateCw, TriangleAlert } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, IconButton } from "@/kit";
import { engineLabel, machineFacts, machineWarning, type Machine } from "./machine";
import type { Level } from "./downloads";
import { shellCall } from "./shell";
import { freedText } from "./verification";
import { memory } from "./units";

// «This Mac» over the library (LocalModelLibrary.swift): its memory, what the models use, what is free, the
// free disk and the engine inside the app; the disclosure says how the budget is counted; swap in orange.

const ICON = { memory: Monitor, models: MemoryStick, free: MemoryStick, disk: HardDrive };

export function ThisMac({ machine, levels, reload }: { machine: Machine | null; levels: Level[]; reload: () => void }) {
  const t = useT();
  const lang = useLang();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const warning = machine ? machineWarning(machine, lang) : undefined;
  const unload = shellCall("freeMemory");
  const loaded = machine?.loaded.map(({ label }) => {
    const name = engineLabel(label, lang);
    return levels.find(level => level.title === name)?.model || name;
  });
  async function free() {
    if (busy || !unload) return;
    setBusy(true);
    setNote("");
    const result = await unload().catch(() => undefined);
    setBusy(false);
    setNote(result?.status === 200 ? freedText(result.answer, lang, "library").text : t("Memory not freed: the engine did not answer."));
    reload();
  }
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
          <IconButton label={t("Refresh memory usage")} disabled={busy} onClick={() => { setNote(""); reload(); }}>
            <RotateCw aria-hidden size={14} />
          </IconButton>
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
      {loaded && (loaded.length ? (
        <div className="flex flex-wrap items-center gap-2 border-t border-line pt-2.5">
          <div className="min-w-0 flex-1 basis-60">
            <p className="font-medium text-ink [overflow-wrap:anywhere]">{t("In RAM · {models}", { models: loaded.join(", ") })}</p>
            <p>{t("A model can be ready in RAM even when a different one is selected in chat.")}</p>
          </div>
          {unload && <>
            <Button size="sm" disabled={busy} onClick={() => void free()}>{busy ? t("Freeing RAM…") : t("Free up RAM")}</Button>
            <p className="w-full">{t("Only idle models leave RAM. They stay on disk. Arc waits for your next request before loading a model again.")}</p>
          </>}
        </div>
      ) : <p>{t("The local model selected in chat loads when needed. Downloaded models stay on disk.")}</p>)}
      {note && <p role="status" className="font-medium text-ink">{note}</p>}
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
