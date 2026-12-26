import type { Lang } from "@/i18n/i18n";
import { fits, levelName, recommended, quantization, ramGB, unplugged, type LibraryModel } from "./library";
import { fitsRoles, type Mine } from "./modelSearch";

export type OrderBy = "recommended" | "name" | "ram" | "disk" | "context" | "images";
export type Sort = { key: OrderBy; reverse?: boolean };

export type Spec = {
  id: string;
  name: string;
  quant?: string;
  ram?: number;
  estimated?: boolean;
  disk?: number;
  context?: number;
  images?: boolean;
  fit?: boolean;
  suggested?: boolean;
  unavailable?: boolean;
  rank?: number;
} & ({ model: LibraryModel; file?: never } | { file: Mine; model?: never });

export function catalogSpec(m: LibraryModel): Spec {
  const quant = quantization(m);
  const name = quant && m.name.endsWith(" " + quant) ? m.name.slice(0, -quant.length - 1) : m.name;
  const fit = fits(m);
  const unavailable = unplugged(m) || m.offer?.publisherState === "error";
  return {
    id: m.id, model: m, name, quant, fit, unavailable,
    ram: ramGB(m) || undefined, estimated: !m.choice?.gb,
    disk: m.choice?.diskBytes || m.offer?.size || undefined,
    context: m.choice?.window || m.offer?.context || undefined,
    images: m.offer?.installed && !m.offer.arcLevel ? !!m.offer.mmprojPath
      : m.offer?.vision ?? m.choice?.vision,
    suggested: fit === true && !unavailable && (recommended(m.offer) || m.choice?.isDefault),
    rank: m.choice?.rank,
  };
}

export function localSpec(f: Mine, role?: string): Spec {
  const base = f.file.split("/").pop()!.replace(/\.gguf$/i, "");
  const quant = /[._-](I?Q\d[\w]*|[BM]?F(?:16|32)|MXFP4)(?:-\d{5}-of-\d{5})?$/i.exec(base);
  const roles = fitsRoles(f.measure);
  return {
    id: f.path, file: f, name: (quant ? base.slice(0, quant.index) : base).replace(/[-_]+/g, " "),
    quant: quant?.[1]?.toUpperCase(), ram: f.measure?.gb || undefined, disk: f.size || undefined,
    context: f.measure?.ctx || undefined, images: !!f.mmprojPath, unavailable: !!f.error,
    fit: !f.measure ? undefined : role ? roles.some(r => levelName(r) === role) : roles.length > 0,
  };
}

function group(x: Spec) {
  if (x.unavailable || x.fit === false) return 3;
  if (x.fit === undefined) return 2;
  return x.suggested ? 0 : 1;
}

// A recommendation is a Mac plan, never the active selection or a benchmark.
// Missing values stay last in both directions. Don't round before sorting.
export function sortSpecs(specs: Spec[], { key, reverse }: Sort, lang: Lang) {
  const direction = reverse ? -1 : 1;
  const names = new Intl.Collator(lang, { numeric: true, sensitivity: "base" });
  return [...specs].sort((a, b) => {
    const tie = names.compare(a.name, b.name) || names.compare(a.quant ?? "", b.quant ?? "") || names.compare(a.id, b.id);
    if (key === "name") return direction * tie;
    if (key === "recommended") {
      return group(a) - group(b) || (b.rank ?? 0) - (a.rank ?? 0)
        || (a.ram ?? Infinity) - (b.ram ?? Infinity) || tie;
    }
    const l = a[key], r = b[key];
    if (l === undefined || r === undefined) return Number(l === undefined) - Number(r === undefined) || tie;
    return direction * (key === "images" || key === "context" ? -1 : 1) * (Number(l) - Number(r)) || tie;
  });
}
