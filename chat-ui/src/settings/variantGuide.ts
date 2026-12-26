import type { Machine } from "./machine";
import type { RepoFiles } from "./modelSearch";

type Model = RepoFiles["files"][number];
type Projector = RepoFiles["projectors"][number];
type Option = { model: Model; quant: string; bits: number };
export type Profile = Option & { kind: "compact" | "balanced" | "quality" };

// Parse a delimited quantization, never a parameter count. Preserve checkpoint,
// language and embedded-head suffixes. Unknown formats remain selectable by hand.
const marker = /(?:^|[-_. ])(?:(?:UD|AD)[-_.])?((?:I?Q[1-8](?:_K)?(?:_(?:[01]|X{0,2}[SL]|M|NL))?|B?F16|F32|FP16|FP32))(?=$|[-. ])/i;
function describe(file: string) {
  const name = file.split("/").pop()!.replace(/(?:-\d{5}-of-\d{5})?\.gguf$/i, "");
  const found = marker.exec(name);
  if (!found) return;
  const quant = found[1]!.toUpperCase();
  const bits = Number(quant.match(/\d+/)![0]);
  const stem = name.replace(marker, "").replace(/^[-_. ]+|[-_. ]+$/g, "");
  if (marker.test(stem)) return;
  return { stem, quant, bits };
}

export function editions(files: Model[]) {
  const groups = new Map<string, { name: string; options: Option[] }>();
  for (const model of files) {
    const meta = describe(model.file);
    if (!meta) continue;
    const { stem: name, quant, bits } = meta;
    const key = name.toLowerCase();
    const group = groups.get(key) ?? { name, options: [] };
    group.options.push({ model, quant, bits });
    groups.set(key, group);
  }
  return [...groups.values()].sort((a, b) => a.name.localeCompare(b.name, "en"));
}

// Use actual size to keep choices ordered. Prefer conventional K_M at the
// middle point and Q8 over floating-point weights for the high fidelity option.
// Nominal bit width is a compression hint, never a measurement of task quality.
export function profiles(options: Option[]): Profile[] {
  const rank = (q: string) => q.endsWith("_K_M") ? 0 : q.includes("_K") ? 1 : q.startsWith("IQ") ? 3 : 2;
  const sorted = [...options].sort((a, b) =>
    rank(a.quant) - rank(b.quant) || a.model.size - b.model.size || a.model.file.localeCompare(b.model.file, "en"));
  const at = (...widths: number[]) => widths.map(bits => sorted.find(o => o.bits === bits)).find(Boolean);
  let middle = at(4, 5);
  const low = at(3);
  const high = at(8, 7, 6, 5, 16, 32);
  if (!low && middle && high && middle.bits < high.bits) {
    const between = at(5, 6);
    if (between && middle.bits < between.bits && between.bits < high.bits &&
        middle.model.size < between.model.size && between.model.size < high.model.size) middle = between;
  }
  const compact = low ?? (middle && middle.bits > 4 ? at(4) : undefined) ?? (!middle ? at(2, 1) : undefined);
  const result: Profile[] = [];
  if (compact && (!middle || compact.model.size < middle.model.size)) result.push({ ...compact, kind: "compact" });
  if (middle) result.push({ ...middle, kind: "balanced" });
  if (high && high.model.size > (result.at(-1)?.model.size ?? 0)) result.push({ ...high, kind: "quality" });
  return result;
}

// The host publishes decimal GB. Reserve 20% of its model budget as a
// conservative selection margin. Only post-download inspection measures context.
// Free memory fluctuates; it can trigger a notice but never change a selection.
export function resourceNote(machine: Machine | null, bytes: number) {
  if (!machine) return;
  const { diskFreeGB, budgetGB, availableGB } = machine;
  if (diskFreeGB !== undefined && bytes > diskFreeGB * 1e9) return "disk";
  if (budgetGB !== undefined && bytes > budgetGB * 1e9) return "budget";
  if (budgetGB !== undefined && bytes > budgetGB * 0.8e9) return "tight";
  if (availableGB !== undefined && bytes > availableGB * 1e9) return "pressure";
}

export function suggested(rows: Profile[], machine: Machine | null, extra: number) {
  if (!machine?.budgetGB || machine.budgetGB <= 0) return;
  const eligible = rows.filter(r => {
    const bytes = r.model.size + extra;
    return r.bits >= 3 && r.bits <= 8 && bytes <= machine.budgetGB! * 0.8e9 &&
      (machine.diskFreeGB === undefined || bytes <= machine.diskFreeGB * 1e9);
  });
  return eligible.find(r => r.kind === "balanced") ?? eligible[0];
}

// Only a matching name, or a generic projector for a single edition. The user
// can inspect and override the exact pairing. Never infer compatibility by size.
export function imageChoice(projectors: Projector[], edition: string, multiple: boolean) {
  const normal = (s: string) => s.toLowerCase().replace(/[-_. ]+/g, "");
  const candidates = projectors.flatMap(p => {
    const meta = describe(p.file);
    if (!meta) return [];
    const key = normal(meta.stem.replace(/(?:^|[-_. ])mmproj(?=$|[-_. ])/i, ""));
    const exact = !!key && key === normal(edition);
    if (!exact && (multiple || (key !== "" && key !== "model"))) return [];
    const preference = ["F16", "FP16", "BF16", "Q8_0", "Q8", "F32", "FP32"].indexOf(meta.quant);
    return preference === -1 ? [] : [{ p, score: preference + (exact ? 0 : 10) }];
  }).sort((a, b) => a.score - b.score);
  return candidates[0]?.score === candidates[1]?.score ? undefined : candidates[0]?.p;
}
