import { arr, num, obj, str } from "./host";

export type PopularRepo = { repo: string; downloads: number; parameters: number; kind?: "text-generation" | "image-text-to-text"; architecture?: string };
export type Ranking = { updated: number; repos: PopularRepo[] };

const CACHE = "earendel.huggingface.gguf.v1";

// Each id becomes a link under huggingface.co. Apply the same checks to host responses and local storage.
export function validRepo(id: string): boolean {
  const parts = id.split("/");
  return parts.length === 2 && parts.every((s) => /^\w[\w.-]{0,95}$/.test(s) && !/[.-]$|--|\.\./.test(s)) && !id.endsWith(".git");
}

/** Repository downloads over the last 30 days. A failed refresh must leave the last usable ranking intact. */
export function parseRanking(v: unknown, updated: number): Ranking | null {
  if (!Number.isSafeInteger(updated) || updated <= 0 || !Number.isFinite(new Date(updated).getTime())) return null;
  const byId = new Map<string, PopularRepo>();
  for (const value of arr(obj(v).repos)) {
    const r = obj(value);
    const repo = str(r.repo);
    const downloads = num(r.downloads);
    const parameters = num(r.parameters);
    if (!repo || !validRepo(repo)) continue;
    if (downloads === undefined || !Number.isSafeInteger(downloads) || downloads < 0) continue;
    if (!parameters || !Number.isSafeInteger(parameters) || parameters < 0) continue;
    const key = repo.toLowerCase();
    const previous = byId.get(key);
    if (previous && downloads <= previous.downloads) continue;
    const entry: PopularRepo = { repo, downloads, parameters };
    if (r.kind === "text-generation" || r.kind === "image-text-to-text") entry.kind = r.kind;
    const arch = str(r.architecture);
    if (arch && /^[a-z0-9][a-z0-9_-]{0,63}$/i.test(arch) && !/^clip$|-assistant$/i.test(arch)) entry.architecture = arch;
    byId.set(key, entry);
  }
  const repos = [...byId.values()].sort((a, b) => b.downloads - a.downloads);
  return repos.length ? { updated, repos } : null;
}

function sizeBand(parameters: number): 0 | 1 | 2 {
  return parameters < 8e9 ? 0 : parameters < 30e9 ? 1 : 2;
}

/** A multi-file repo's GGUF count can describe a draft model. An explicit size in the
 * model name can disqualify an inconsistent count, never replace it. Ignore publisher
 * names and active parameter labels like A3B. Apply this to cached rankings too. */
export function rankedGroups(r: Ranking): PopularRepo[][] {
  const groups: [PopularRepo[], PopularRepo[], PopularRepo[]] = [[], [], []];
  for (const model of r.repos) {
    const band = sizeBand(model.parameters);
    const name = model.repo.slice(model.repo.indexOf("/") + 1);
    const sizes = name.matchAll(/(?:^|[-_])(\d+(?:\.\d+)?)b(?=$|[-_.])/gi);
    if (Array.from(sizes).some((m) => sizeBand(Number(m[1]) * 1e9) !== band)) continue;
    if (groups[band].length < 5) groups[band].push(model);
  }
  return groups;
}

export function readRanking(): Ranking | null {
  try {
    const cached = obj(JSON.parse(localStorage.getItem(CACHE) ?? "null"));
    return parseRanking(cached, num(cached.updated) ?? 0);
  } catch {
    return null;
  }
}

export function saveRanking(r: Ranking): void {
  try {
    localStorage.setItem(CACHE, JSON.stringify(r));
  } catch {
    // The current view can still show the ranking if storage is unavailable or full.
  }
}
