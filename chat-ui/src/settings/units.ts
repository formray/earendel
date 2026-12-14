import { translate, type Lang } from "@/i18n/i18n";

// Numbers as today's app writes them (L10n.number, L10n.size): a decimal point in English, a comma in Italian.

export const decimal = (value: number, digits: number, lang: Lang) => {
  const text = value.toFixed(digits);
  return lang === "it" ? text.replace(".", ",") : text;
};

/** «38,8 GB». */
export const gb = (value: number, lang: Lang) => `${decimal(value, 1, lang)} GB`;

/** Memory as macOS says it: the engine's GB (10^9 bytes) in GB of 2^30 bytes, so a 64 GB Mac reads «64,0 GB», not
 * 68,7 (bug060 A4). Every memory figure goes through it; disk and file sizes stay as Finder counts them. */
export const memory = (decimalGB: number, lang: Lang) => gb(macosGB(decimalGB), lang);
/** The engine's GB (10^9 bytes) in macOS's (2^30 bytes). */
export const macosGB = (decimalGB: number) => (decimalGB * 1e9) / 2 ** 30;

/** A file size in decimal units, as Finder counts: «5,4 GB», «420 MB». */
export function size(bytes: number, lang: Lang): string {
  if (bytes >= 1e9) return `${decimal(bytes / 1e9, 1, lang)} GB`;
  if (bytes >= 1e6) return `${decimal(bytes / 1e6, 0, lang)} MB`;
  if (bytes >= 1e3) return `${decimal(bytes / 1e3, 0, lang)} KB`;
  return translate(lang, bytes === 1 ? "1 byte" : "{n} bytes", { n: bytes });
}

/** From bytes only, rounded down: 100 only when every byte is there; none when the counters disagree. */
export function downloadPercent(done: number, total: number): number | undefined {
  if (total <= 0 || done < 0 || done > total) return undefined;
  return done === total ? 100 : Math.min(99, Math.floor((done / total) * 100));
}
