// Ported from Hermes Agent (MIT, Nous Research), apps/desktop/src/app/chat/sidebar/projects/worktree-dialog.tsx.
import { useEffect, useState } from "react";
import { Cloud, GitBranch } from "lucide-react";
import type { GitBranch as Branch, WorktreeOpened } from "@/contract";
import { useT } from "@/i18n/i18n";
import { Button, Dialog, Input, Notice } from "@/kit";
import { git } from "./api";
import { BaseBranchPicker } from "./BaseBranchPicker";
import { PairDialog } from "./PairDialog";
import { gitErrorText, gitRef, sanitizeBranch } from "./branch";
import { closeWorktreeDialog, laneOpened, openBranch, startWork, useGit, type WorktreeIntent } from "./store";

/**
 * What choosing a branch in «Open an existing branch» does (Hermes' branchActionLabel): a branch
 * checked out somewhere opens that worktree, a remote one gets a local tracking worktree, the default
 * branch is switched to here, any other gets a worktree of its own.
 */
export function branchAction(b: Branch): "open" | "track remote" | "switch home" | "new worktree" {
  if (b.checked_out) return "open";
  if (b.is_remote) return "track remote";
  return b.is_default ? "switch home" : "new worktree";
}

/**
 * The «New worktree» dialog. It is mounted once and `useGit().dialog` drives it: every entry point
 * (the composer's branch row, the project menu, a shortcut) publishes its intent there, so two
 * composers on screen never stack two dialogs. A lane opened here goes to `onLaneOpened` listeners,
 * which open a new chat working in it.
 */
export function WorktreeDialog() {
  const intent = useGit((s) => s.dialog);
  if (!intent) return null;
  if (intent.pair) return <PairDialog key={intent.project} project={intent.project} />;
  return <WorktreeDialogBody key={`${intent.project}\n${intent.base ?? ""}\n${intent.convert ? 1 : 0}`} intent={intent} />;
}

function WorktreeDialogBody({ intent }: { intent: WorktreeIntent }) {
  const t = useT();
  const { project } = intent;
  const [name, setName] = useState("");
  const [base, setBase] = useState(intent.base ?? "");
  const [pending, setPending] = useState(false);
  const [convert, setConvert] = useState(!!intent.convert);
  const [branches, setBranches] = useState<Branch[] | null>(null);
  const [filter, setFilter] = useState("");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!convert) return;
    let active = true;
    git
      .branches({ project })
      .then((r) => active && setBranches(r.branches))
      .catch(() => active && setBranches([]));
    return () => {
      active = false;
    };
  }, [convert, project]);

  const close = () => {
    if (!pending) closeWorktreeDialog();
  };

  const started = (opened: WorktreeOpened) => {
    laneOpened(opened);
    closeWorktreeDialog();
  };

  const run = async (work: () => Promise<WorktreeOpened>) => {
    setPending(true);
    setError(null);
    try {
      started(await work());
    } catch (e) {
      setError(gitErrorText(e, t, t("Could not create the worktree.")));
    } finally {
      setPending(false);
    }
  };

  const branch = sanitizeBranch(name);
  const submit = () => {
    if (pending || !branch) return;
    void run(() => startWork(project, { branch, base: base || undefined }));
  };

  const choose = (b: Branch) => {
    if (!pending) void run(() => openBranch(project, b));
  };

  const actionWord = (b: Branch) => {
    const a = branchAction(b);
    return a === "open" ? t("open") : a === "track remote" ? t("track remote") : a === "switch home" ? t("switch home") : t("new worktree");
  };

  const shown = (branches ?? []).filter((b) => b.name.toLowerCase().includes(filter.trim().toLowerCase()));

  return (
    <Dialog
      title={convert ? t("Open an existing branch") : t("New worktree")}
      description={convert ? t("Open checked-out branches, or create a worktree for a free branch.") : t("Name the branch for this worktree.")}
      onClose={close}
      footer={
        convert ? (
          <Button variant="quiet" disabled={pending} onClick={() => (intent.convert ? close() : setConvert(false))}>
            {t("Cancel")}
          </Button>
        ) : (
          <>
            <Button variant="quiet" className="mr-auto" disabled={pending} onClick={() => setConvert(true)}>
              {t("Open an existing branch")}
            </Button>
            <Button variant="quiet" disabled={pending} onClick={close}>
              {t("Cancel")}
            </Button>
            <Button variant="primary" disabled={pending || !branch} onClick={submit}>
              {t("New worktree")}
            </Button>
          </>
        )
      }
    >
      {error && <Notice>{error}</Notice>}
      {convert ? (
        <>
          <Input
            autoFocus
            disabled={pending}
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder={t("Search branches…")}
            aria-label={t("Search branches…")}
          />
          <div role="listbox" aria-label={t("Branches")} className="mt-2 max-h-64 overflow-y-auto rounded-control border border-line p-1">
            {shown.length === 0 && <p className="px-2 py-1.5 text-[13px] text-faint">{branches === null ? t("Loading branches…") : t("No branches found")}</p>}
            {shown.map((b) => (
              <button
                key={b.name}
                type="button"
                role="option"
                aria-selected={false}
                disabled={pending}
                onClick={() => choose(b)}
                className="flex w-full min-w-0 items-center gap-2 rounded-control px-2 py-1.5 text-left text-[13px] hover:bg-panel disabled:opacity-60"
              >
                {b.is_remote ? <Cloud size={13} className="shrink-0 text-faint" aria-hidden /> : <GitBranch size={13} className="shrink-0 text-faint" aria-hidden />}
                <span className="min-w-0 truncate">{b.name}</span>
                <span className="ml-auto shrink-0 text-[11px] text-faint">{actionWord(b)}</span>
              </button>
            ))}
          </div>
        </>
      ) : (
        <>
          <Input
            autoFocus
            disabled={pending}
            value={name}
            onChange={(e) => setName(gitRef(e.target.value))}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                e.preventDefault();
                submit();
              }
            }}
            placeholder={t("e.g. my-feature")}
            aria-label={t("Branch name")}
            autoCapitalize="off"
          />
          <BaseBranchPicker project={project} value={base} onValueChange={setBase} disabled={pending} />
        </>
      )}
    </Dialog>
  );
}
