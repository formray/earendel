// Ported from Hermes Agent (MIT, Nous Research), apps/desktop/src/app/chat/sidebar/projects/base-branch-picker.tsx.
import { useEffect, useMemo, useState } from "react";
import { Popover } from "radix-ui";
import { Check, ChevronDown, Cloud, GitBranch } from "lucide-react";
import type { GitBaseBranch } from "@/contract";
import { useT } from "@/i18n/i18n";
import { cx, inputClass } from "@/kit";
import { git } from "./api";
import { useGit } from "./store";

/**
 * The base of a new worktree: a filterable list of the repository's local and remote-tracking
 * branches, newest first. The list is read once per project; an answer that lands after the picker
 * moved to another project is ignored. An empty value is filled with the default branch (★); a value
 * the caller chose («Branch off from <current>») stands. The folder's current branch is pinned on top.
 */
export function BaseBranchPicker({ project, value, onValueChange, disabled }: { project: string; value: string; onValueChange: (value: string) => void; disabled?: boolean }) {
  const t = useT();
  const [loaded, setLoaded] = useState<{ project: string; list: GitBaseBranch[] } | null>(null);
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const current = useGit((s) => {
    const st = s.status[project] ?? Object.values(s.status).find((x) => x.project === project);
    return st && !st.detached ? (st.branch ?? null) : null;
  });

  // An empty list is an answer, a failed read too: neither reads again while the picker is open.
  useEffect(() => {
    let active = true;
    if (project)
      git
        .baseBranches({ project })
        .then((r) => active && setLoaded({ project, list: r.branches }))
        .catch(() => active && setLoaded({ project, list: [] }));
    return () => {
      active = false;
    };
  }, [project]);

  const branches = loaded?.project === project ? loaded.list : null;
  const loading = branches === null;
  const fallback = branches && (branches.find((b) => b.is_default) ?? branches[0])?.name;

  // Only an empty value is filled, from the settled list of this project.
  useEffect(() => {
    if (!value && fallback) onValueChange(fallback);
  }, [fallback, onValueChange, value]);

  const sorted = useMemo(() => {
    const list = branches ?? [];
    const i = current ? list.findIndex((b) => b.name === current) : -1;
    return i <= 0 ? list : [list[i]!, ...list.slice(0, i), ...list.slice(i + 1)];
  }, [branches, current]);
  const shown = sorted.filter((b) => b.name.toLowerCase().includes(filter.trim().toLowerCase()));

  const pick = (name: string) => {
    onValueChange(name);
    setOpen(false);
    setFilter("");
  };

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <button type="button" disabled={disabled || loading} className="group mt-3 flex min-w-0 items-center gap-1.5 rounded-control text-[13px] text-muted hover:text-ink disabled:opacity-60">
          <GitBranch size={13} className="shrink-0 text-faint" aria-hidden />
          <span className="shrink-0">{t("branch off")}</span>
          <span className="min-w-0 truncate text-accent underline-offset-4 group-hover:underline">{loading ? "…" : value}</span>
          <ChevronDown size={12} className="shrink-0 text-faint" aria-hidden />
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content align="start" sideOffset={4} className="z-50 w-72 animate-pop-in rounded-menu border border-line bg-raised p-1 text-[13px] shadow-pop outline-none">
          <input
            autoFocus
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing && shown[0]) {
                e.preventDefault();
                pick(shown[0].name);
              }
            }}
            placeholder={t("Search branches…")}
            aria-label={t("Search branches…")}
            autoCorrect="off"
            autoCapitalize="off"
            spellCheck={false}
            className={cx(inputClass, "py-1.5")}
          />
          <div role="listbox" aria-label={t("Base branch")} className="mt-1 max-h-64 overflow-y-auto">
            {shown.length === 0 && <p className="px-2 py-1.5 text-faint">{t("No branches found")}</p>}
            {shown.map((b) => (
              <button
                key={b.name}
                type="button"
                role="option"
                aria-selected={value === b.name}
                onClick={() => pick(b.name)}
                className="flex w-full min-w-0 items-center gap-2 rounded-control px-2 py-1.5 text-left hover:bg-panel"
              >
                {b.is_remote ? <Cloud size={13} className="shrink-0 text-faint" aria-hidden /> : <GitBranch size={13} className="shrink-0 text-faint" aria-hidden />}
                <span className="min-w-0 truncate">{b.name}</span>
                {b.is_default && (
                  <span className="shrink-0 text-[11px] text-faint" title={t("Default branch")}>
                    ★
                  </span>
                )}
                {value === b.name && <Check size={13} className="ml-auto shrink-0 text-accent" aria-hidden />}
              </button>
            ))}
          </div>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
