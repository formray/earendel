import { translate, type Lang } from "@/i18n/i18n";
import { arr, bool, num, obj, str } from "./host";
import { levelName, ROLES, type Badge, type Role } from "./library";
import { validRepo } from "./popularity";
import { pref, setPref } from "./prefs";
import { downloadPercent, decimal, macosGB, size } from "./units";

// «Find more models» and «Your models» (ModelSearch.swift): the engine searches Hugging Face for GGUF files
// (`GET /earendel/models/search?q=`, `/models/files?repo=`), downloads one with its SHA-256
// (`POST /models/download`), lists what it downloaded (`GET /models/found`) and measures each file for this Mac
// (`POST /models/inspect`, one at a time: each starts a llama-server). Files added from the Mac are kept here.

export const FOUND_PATH = "/models/found";
export const searchPath = (words: string) => `/models/search?q=${encodeURIComponent(words.trim())}`;
export const filesPath = (repo: string) => `/models/files?repo=${encodeURIComponent(repo)}`;

/** Files added from the Mac (their paths), among the person's choices (`EarendelAddedModels`). */
export const readAdded = (): string[] => pref("EarendelAddedModels");
export const writeAdded = (paths: string[]) => void setPref("EarendelAddedModels", paths);
export const addPath = (paths: string[], path: string) => (path.toLowerCase().endsWith(".gguf") && !paths.includes(path) ? [...paths, path] : paths);

/** Search downloads have independent owner/repository/file keys. Catalog progress is separate. */
export function foundTransfers(answer: unknown) {
  const transfers = obj(answer).transfers;
  if (!Array.isArray(transfers)) return undefined;
  return transfers.flatMap((entry) => {
    const row = obj(entry);
    const key = str(row.key);
    const state = str(row.state);
    if (!key || !state || !["downloading", "verifying", "failed", "cancelled", "installed"].includes(state)) return [];
    return [{ key, state, active: state === "downloading" || state === "verifying", percent: downloadPercent(num(row.done) ?? 0, num(row.total) ?? 0), error: str(row.error) }];
  });
}

export type Measure = { gb: number; architecture: string; ctx: number; fits: Record<Role, boolean> };
export type Mine = { path: string; repo?: string; file: string; added: boolean; mmprojPath?: string; size?: number; measure?: Measure; error?: string };

const fileName = (path: string) => path.split("/").pop() ?? path;

/** The engine's downloads, then the files added from the Mac that it does not list. */
export function parseMine(found: unknown, added: string[]): Mine[] {
  const rows = arr(obj(found).found).flatMap((r): Mine[] => {
    const o = obj(r);
    const path = str(o.path);
    return path ? [{ path, repo: str(o.repo), file: str(o.file) ?? fileName(path), added: false, mmprojPath: str(o.mmproj_path), size: num(o.size_bytes) }] : [];
  });
  return [...rows, ...added.filter((p) => !rows.some((r) => r.path === p)).map((path) => ({ path, file: fileName(path), added: true }))];
}

export function parseMeasure(v: unknown): Measure | undefined {
  const o = obj(v);
  const [gb, architecture] = [num(o.gb), str(o.architecture)];
  if (gb === undefined || architecture === undefined) return undefined;
  const fits = obj(o.fits);
  return { gb, architecture, ctx: num(o.ctx) ?? 0, fits: { light: fits.light === true, medium: fits.medium === true, heavy: fits.heavy === true } };
}

/** The body of `POST /models/inspect`. */
export const inspectBody = (m: Mine) => ({ gguf: m.path, ...(m.mmprojPath ? { mmproj: m.mmprojPath } : {}) });

/** The levels a file fits: «Use for» only there. */
export const fitsRoles = (m?: Measure) => (m ? ROLES.filter((r) => m.fits[r]) : []);

/** «Fits on your Mac · 9.5 GB loaded · Context up to 128K · llama». */
export function measureBadges(m: Measure, lang: Lang): Badge[] {
  const anywhere = fitsRoles(m).length > 0;
  return [
    { text: translate(lang, anywhere ? "Fits on your Mac" : "Too large for this Mac"), tone: anywhere ? "ok" : "warn" },
    { text: translate(lang, "{gb} GB loaded", { gb: decimal(macosGB(m.gb), 1, lang) }), tone: "plain" },
    { text: translate(lang, "Context up to {n}K", { n: Math.floor(m.ctx / 1024) }), tone: "plain" },
    { text: m.architecture, tone: "plain" },
  ];
}

/** The row's words while it has no measure: reading it, or why it cannot be read. */
export const mineDetail = (m: Mine, lang: Lang) => (m.measure ? "" : (m.error ?? translate(lang, "Reading it…")));

export type Repo = { repo: string; license: string; licenseOk: boolean };
/** At most twenty repositories, as the engine gives them. */
export function parseRepos(v: unknown): Repo[] {
  return arr(obj(v).repos)
    .flatMap((r): Repo[] => {
      const o = obj(r);
      const repo = str(o.repo);
      return repo && validRepo(repo) ? [{ repo, license: str(o.license) ?? "", licenseOk: bool(o.license_ok) ?? false }] : [];
    })
    .slice(0, 20);
}
export function repoBadges(r: Repo, lang: Lang): Badge[] {
  return [
    { text: translate(lang, "Not tested by Earendel"), tone: "plain" },
    { text: translate(lang, "License {name}", { name: r.license || translate(lang, "not given") }), tone: r.licenseOk ? "plain" : "warn" },
  ];
}

type Projector = { file: string; size_bytes?: number; sha256?: string };
export type RepoFiles = { repo: string; revision: string; base?: string; license?: string; files: { file: string; size: number; sha256: string }[]; projectors: Projector[] };

// The offer store supports one complete GGUF and one optional projector at the repository root.
// Apply these checks to old hosts too. A separate speculative head is not a chat model.
function variants(values: unknown, projector: boolean) {
  return arr(values).flatMap((f) => {
    const r = obj(f);
    const file = str(r.file);
    const size = num(r.size_bytes);
    const sha256 = str(r.sha256);
    if (!file || !/^[^/\\]+\.gguf$/.test(file) || file.includes("..") || /-\d+-of-\d+|^(?:mtp|draft)[-_.]|(?:^|[-_.])dflash2?[-_.]/i.test(file)) return [];
    if (/mmproj/i.test(file) !== projector || !size || size < 0 || !Number.isSafeInteger(size) || !sha256 || !/^[a-f0-9]{64}$/i.test(sha256)) return [];
    return [{ file, size_bytes: size, sha256 }];
  }).sort((a, b) => a.size_bytes - b.size_bytes);
}
export function parseFiles(repo: string, v: unknown): RepoFiles | null {
  const o = obj(v);
  const revision = str(o.revision);
  if (!validRepo(repo) || (o.repo !== undefined && o.repo !== repo) || !revision || !/^[a-f0-9]{40}$/i.test(revision)) return null;
  const files = variants(o.files, false).map(({ file, size_bytes: size, sha256 }) => ({ file, size, sha256 }));
  const base = str(o.base_model);
  const license = str(o.license);
  return { repo, revision, files, projectors: variants(o.projectors, true),
    base: base && validRepo(base) ? base : undefined, license: license && /^[a-z0-9_.-]{1,64}$/i.test(license) ? license : undefined };
}
/** The body of a found file's download: the pinned revision and its SHA-256, with the first projector. */
export function downloadBody(f: RepoFiles, file: string): Record<string, unknown> | undefined {
  const row = f.files.find((x) => x.file === file);
  if (!row) return undefined;
  return { repo: f.repo, revision: f.revision, file, size_bytes: row.size, sha256: row.sha256, ...(f.projectors.length ? { mmproj: f.projectors[0] } : {}) };
}
export const downloadTitle = (bytes: number, lang: Lang) => translate(lang, "Download · {size}", { size: size(bytes, lang) });

/** What the search line says after the engine's answer. */
export function searchSaid(r: { ok: true; repos: Repo[] } | { ok: false; error?: string }, lang: Lang): { text: string; problem: boolean } {
  if (!r.ok) return { text: translate(lang, "Hugging Face did not answer: {why}", { why: r.error ?? translate(lang, "try again") }), problem: true };
  return { text: translate(lang, r.repos.length ? "Not tested by Earendel: read the license before using them." : "No GGUF model with these words."), problem: false };
}

/** «Remove» asks first: an added file only leaves this list, a downloaded one frees its GB. */
export function removeQuestion(m: Mine, level: Role | undefined, lang: Lang): { title: string; text: string; action: string } {
  const using = level ? translate(lang, " Arc {level} is using it: first go back to Arc’s model.", { level: levelName(level) }) : "";
  if (m.added)
    return {
      title: translate(lang, "Remove {name} from the list?", { name: m.file }),
      text: translate(lang, "You only remove it from this list: the file stays on the Mac, where you put it.") + using,
      action: translate(lang, "Remove from the list"),
    };
  return {
    title: translate(lang, "Remove {name}?", { name: m.file }),
    text: translate(lang, "This frees {gb} on disk.", { gb: `${decimal((m.size ?? 0) / 1e9, 1, lang)} GB` }) + using,
    action: translate(lang, "Remove"),
  };
}

/** What the row says after `POST /models/remove`. */
export function removedText(name: string, r: { ok: true; value: unknown } | { ok: false; reason: string }, lang: Lang): { text: string; problem: boolean } {
  if (!r.ok) return { text: translate(lang, "Not removed: {why}", { why: r.reason }), problem: true };
  return { text: translate(lang, bool(obj(r.value).waiting) ? "{name} is removed as soon as the current job finishes." : "{name} removed from the Mac.", { name }), problem: false };
}

/** A refusal of «Use as» or «Use for»: none came at all (status 0) means the engine may have saved it, so read again. */
export function levelUseFailure(r: { reason: string; status: number }, lang: Lang): string {
  return r.status === 0 ? translate(lang, "The engine did not answer in time: reading the models in use again.") : translate(lang, "Not chosen: {why}", { why: r.reason });
}
