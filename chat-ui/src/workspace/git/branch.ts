// Ported from Hermes Agent (MIT, Nous Research), apps/desktop/src/lib/sanitize.ts (`gitRef`) and
// apps/desktop/electron/git-worktree-ops.ts (`sanitizeBranch`).
import { ApiError } from "@/api/client";

/**
 * A git-ref-safe branch name while it is typed: spaces become "-", characters git forbids go, runs of
 * "-", "/" and "." collapse, leading separators go. A trailing "/" or "." stays so `feat/` and `v1.`
 * remain typeable; `sanitizeBranch` trims them when the name is sent.
 */
export const gitRef = (raw: string): string =>
  raw
    .replace(/\s+/g, "-")
    .replace(/[^\w./-]/g, "")
    .replace(/-{2,}/g, "-")
    .replace(/\/{2,}/g, "/")
    .replace(/\.{2,}/g, ".")
    .replace(/^[-./]+/, "");

/** The name as sent: `gitRef` with the separators trimmed at both ends; "" when nothing usable remains. */
export const sanitizeBranch = (name: string): string =>
  String(name || "")
    .replace(/\s+/g, "-")
    .replace(/[^\w./-]/g, "")
    .replace(/-{2,}/g, "-")
    .replace(/\/{2,}/g, "/")
    .replace(/\.{2,}/g, ".")
    .replace(/^[-./]+|[-./]+$/g, "");

/** The files a refused merge would conflict on (`error.paths`). */
export const conflictPaths = (e: unknown): string[] => {
  const paths = e instanceof ApiError ? (e.body as { error?: { paths?: unknown } } | undefined)?.error?.paths : undefined;
  return Array.isArray(paths) ? paths.filter((p): p is string => typeof p === "string") : [];
};

/** The host's refusal code of a git change, if it was one. */
export const gitCode = (e: unknown) => (e instanceof ApiError ? e.code : undefined);

/**
 * A git refusal in the person's words (`t` translates). `git_refused` carries git's own words, shown
 * as they are; anything else falls back to `fallback`.
 */
export function gitErrorText(e: unknown, t: (text: string) => string, fallback: string): string {
  switch (gitCode(e)) {
    case "project_busy":
      return t("Arc is working in this folder: wait for it to finish, then try again.");
    case "git_missing":
      return t("Git is not installed on this Mac.");
    case "main_worktree":
      return t("The main checkout cannot be removed.");
    case "worktree_dirty":
      return t("This worktree has uncommitted changes.");
    case "uncommitted":
      return t("Commit the changes here first, then merge.");
    case "target_dirty":
      return t("The folder to merge into has uncommitted changes: Earendel leaves them alone, so it does not merge now.");
    case "merge_conflict":
      return t("These files were changed on both sides, so nothing was merged:");
    case "nothing_to_merge":
      return t("Nothing to merge: the main branch already has all of this worktree's commits.");
    case "nothing_to_merge_into":
      return t("This is the project itself: there is nothing to merge it into.");
    case "detached":
      return t("Both sides need a branch checked out to merge.");
    case "not_earendel_branch":
      return t("That is one of your own branches: Earendel works only on branches it made. Branch off it instead.");
    case "outside_projects":
      return t("That branch is checked out in your own folder: Earendel leaves it there.");
    case "branch_exists":
      return t("A branch with that name already exists in your repository: pick another name.");
    case "no_commits":
      return t("This repository has no commit yet: make a first commit to branch from.");
    case "git_refused":
      return (e as ApiError).message || fallback;
    default:
      return fallback;
  }
}
