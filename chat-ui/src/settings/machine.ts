import { translate, type Lang } from "@/i18n/i18n";
import { catalogText } from "./catalogText";
import { arr, bool, num, obj, str } from "./host";
import { gb, memory } from "./units";

// «This Mac» (SettingsSections.swift `MachineInfo`): the engine's `GET /earendel/machine` in words: the
// Mac's memory, what all models together may take, what is free now and what the loaded models take.

export const MACHINE_PATH = "/machine";

export type Machine = {
  chip?: string;
  memoryGB?: number;
  budgetGB?: number;
  availableGB?: number;
  usedGB: number;
  loaded: { label: string; gb: number }[];
  /** «llama.cpp b11960»: the engine inside the app. */
  runtime?: string;
  /** Levels given another file with «Use as» (level → its path). */
  changed: Record<string, string>;
  diskFreeGB?: number;
  hfDiskFreeGB?: number;
  /** The models folder, whose free space `diskFreeGB` is, is on an external disk. */
  diskExternal?: boolean;
  swapUsedGB?: number;
  swapTotalGB?: number;
  swapAlmostFull: boolean;
};

export function parseMachine(v: unknown): Machine | null {
  const o = obj(v);
  if (o.roles === undefined && o.memory_gb === undefined) return null;
  const changed: Record<string, string> = {};
  for (const r of arr(o.roles)) {
    const [role, file] = [str(obj(r).role), str(obj(r).file)];
    if (role && file && !(role in changed)) changed[role] = file;
  }
  return {
    chip: str(o.chip),
    memoryGB: num(o.memory_gb),
    budgetGB: num(o.budget_gb),
    availableGB: num(o.available_gb),
    usedGB: num(o.used_gb) ?? 0,
    loaded: arr(o.loaded).flatMap((r) => {
      const label = str(obj(r).label);
      return label ? [{ label, gb: num(obj(r).gb) ?? 0 }] : [];
    }),
    runtime: str(o.runtime),
    changed,
    diskFreeGB: num(o.disk_free_gb),
    ...(num(o.hf_disk_free_gb) !== undefined ? { hfDiskFreeGB: num(o.hf_disk_free_gb) } : {}),
    diskExternal: str(o.models_disk) === "external",
    swapUsedGB: num(o.swap_used_gb),
    swapTotalGB: num(o.swap_total_gb),
    swapAlmostFull: bool(o.swap_almost_full) ?? false,
  };
}

/** Free beside the loaded models: never, with them, more than the Mac. */
export function freeGB(m: Machine): number | undefined {
  if (m.availableGB === undefined) return undefined;
  if (m.memoryGB === undefined) return m.availableGB;
  return Math.min(m.availableGB, Math.max(m.memoryGB - m.usedGB, 0));
}

export type Fact = { icon: "memory" | "models" | "free" | "disk"; text: string };

/** «This Mac» on one line: «64.0 GB of memory · In use by models 36.4 GB · Free now 5.8 GB · Free disk 166.2 GB». */
export function machineFacts(m: Machine, lang: Lang): Fact[] {
  const out: Fact[] = [];
  if (m.memoryGB !== undefined) out.push({ icon: "memory", text: translate(lang, "{gb} of memory", { gb: memory(m.memoryGB, lang) }) });
  out.push({ icon: "models", text: m.loaded.length ? translate(lang, "In use by models {gb}", { gb: memory(m.usedGB, lang) }) : translate(lang, "No local model in RAM") });
  const free = freeGB(m);
  if (free !== undefined) out.push({ icon: "free", text: translate(lang, "Free now {gb}", { gb: memory(free, lang) }) });
  // The free space of the disk the models are on: say so when that is an external disk, not the Mac's.
  if (m.diskFreeGB !== undefined) out.push({ icon: "disk", text: translate(lang, m.diskExternal ? "Free on the external disk {gb}" : "Free disk {gb}", { gb: gb(m.diskFreeGB, lang) }) });
  return out;
}

/** Said in orange when swap is almost full. */
export function machineWarning(m: Machine, lang: Lang): string | undefined {
  if (!m.swapAlmostFull) return undefined;
  if (m.swapUsedGB === undefined) return translate(lang, "Swap almost full: the Mac slows down; close some apps or a model.");
  const used = memory(m.swapUsedGB, lang);
  return m.swapTotalGB === undefined
    ? translate(lang, "Swap almost full: macOS uses {used}. The Mac slows down; close some apps or a model.", { used })
    : translate(lang, "Swap almost full: macOS uses {used} of {total}. The Mac slows down; close some apps or a model.", { used, total: memory(m.swapTotalGB, lang).replace(" GB", "") });
}

/** The levels' own names in the engine's words («Arc Light», and «Immagini» in the page's language). */
export const engineLabel = (label: string, lang: Lang) => catalogText(label, lang);
