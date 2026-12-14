# Git in Earendel: repositories, branches and worktree lanes (0.6.0-rc.19)

Source studied: Hermes Agent, MIT, Nous Research (`~/.hermes/hermes-agent` at bf0203a794). Code ported
from it keeps its notice. All paths below were read on 2026-12-10.

## 1. What Hermes does, as a person sees it

- **A repository is made only when the first worktree is made**, never at project creation. «New
  worktree» on a folder that is not a repo runs `git init` and one **empty** seed commit
  (`--allow-empty -m "Initial commit"`, identity `Hermes <hermes@localhost>` inline). It never adds the
  person's files and never inits a folder that already sits in a repo
  (`apps/desktop/electron/git-worktree-ops.ts:185-224`).
- **A worktree lane** is a linked worktree at `<main checkout>/.worktrees/<slug>` (slug a-z0-9-, ≤ 40,
  `-2`… on collision) on its own branch: `git worktree add -b <branch> <dir> [<base>]` (`:318-378`). The
  dialog sends the typed name as the branch, so Desktop branches have no prefix; with no name the branch
  is `hermes/<slug>`. A taken name checks that branch out instead.
- **A chat gets its lane by its working folder.** The «New worktree» dialog (sidebar «+», the composer's
  branch row, ⌘⇧B) names the branch, picks the base, creates the lane and opens a **new chat whose folder
  is the lane** (`worktree-dialog.tsx:165-185`, `workspace-session-target.ts`: «a worktree lane carries
  its own path»). Chats can also work on the main checkout; «+» on a main lane first `git switch`es it.
  «Convert a branch» opens an existing branch: its worktree if checked out, a `git switch` for the
  default branch, a new worktree otherwise.
- **Base-branch picker**: local heads and remote-tracking refs, newest commit first
  (`for-each-ref --sort=-committerdate refs/heads refs/remotes`); ★ on `origin/HEAD`, else
  `init.defaultBranch`, `main`, `master`; the current branch pinned on top; choosing runs nothing, it
  is the `base` of `worktree add` (`base-branch-picker.tsx`, `git-worktree-ops.ts:514-565`).
- **End of a lane — there is no merge.** Work leaves a lane through the review pane: commit (`add -A`
  when nothing is staged, `commit -m`), push, PR with `gh` (`git-review-ops.ts:527-615,757`). «Remove
  worktree» runs `git worktree remove`; when git refuses (dirty, untracked) a second question offers
  *Force remove* (discards those changes) or *just hide the lane* (stays on disk). **The branch is never
  deleted** (`en_projects.ts:73-79`). The CLI's `-w` mode alone asks Keep / Archive / Discard and sweeps
  idle trees; the Desktop does neither.
- **Git state shown**: the composer's coding row (branch, +/− vs HEAD with untracked lines counted,
  ahead/behind, a kebab with *branch off from <current>/<default>*, *switch to <default>*, other
  worktrees, New worktree, Convert a branch), from `git status --untracked-files=normal` +
  `diff HEAD` (`git-review-ops.ts:780-874`), refreshed on events (turn settles, a tool writes, focus),
  never polled. The sidebar shows repo → lane (home lane first, by live branch) → chats.
- **Network**: a base `origin/x` is fetched before branching; push only on the person's act.
- **The model** is told «don't commit, push or rewrite history unless asked» plus a workspace block
  (branch, ahead/behind, last commits; in a lane «isolated on branch X») (`agent/coding_context.py`).
  Nothing auto-commits; per-turn checkpoints live outside the repo (`tools/checkpoint_manager.py`).

## 2. What Earendel has today (ai/rc7, 9b9eaa49f)

- No git anywhere in the host: no `git init`, no branch, no worktree. The only git run is
  `sandbox/src/terminal.rs:349` (`git_identity`, from real binaries, never the `/usr/bin` shim).
- A job-made project is `Projects/chat/<slug>-<id>/` (`chat_v1/runner.rs:891`); a chat names its
  folder with `Conversation.project` (`chat/<name>`, any existing folder inside Projects is accepted:
  `named_folder`, runner.rs:655).
- **An added folder is copied** (`developer_projects.rs:633`) into `Projects/<owner>/progetto-<hex>/`,
  and `.git` is **left out** (`:27, 309-317`): an added repo has no history in Earendel today.
- «Review or undo» is the per-project **journal** (`job/src/journal.rs`: `.earendel/journal`, an APFS
  clone at job start), not `runner.rs` `snapshot` (that only feeds the live card). `.git` is skipped by
  the clone (`sandbox/src/paths.rs:129` `GENERATED_HIDDEN`). Chat undo accepts only folders directly in
  `Projects/chat/` (`chat_v1/journal.rs:140`).
- The model may run git in the Mac's terminal; clone/fetch/pull/push/ls-remote count as network
  (`job/src/tool_loop/tool_policy.rs:413`).

## 3. Decided (Giuseppe, 2026-12-10, via the coordinator) and built

The four **[G]** questions were answered; Hermes stays the default everywhere else.

1. **Job-made project**: no repository until the person makes a lane; «New worktree» inits it.
   **The first commit holds the project's files as they are** (Hermes': an empty commit), so every lane
   starts from the work already done. What jobs generate is left out of it (`build/`, `node_modules/`,
   `__pycache__/`, `.venv/`, `venv/`, `target/`, `.DS_Store`, plus `.earendel/`, `.earendel-tmp/`,
   `.worktrees/`), through `.git/info/exclude`, never a `.gitignore` in the project.
2. **Added folder with git: in place** (option b, as Hermes and Claude). When the chosen folder is the
   top level of a repository with a commit, the project folder (`Projects/<owner>/progetto-<hex>`) is a
   worktree of it on a new branch `earendel/<name>` off its HEAD (`git worktree add -b`), not a copy.
   In the person's repository Earendel never rewrites history; makes, opens, switches to and commits
   on `earendel/…` branches only (theirs are bases: `409 not_earendel_branch`); never switches their
   own checkout; deletes nothing without their act; leaves a dirty working tree alone (the reply says
   how many uncommitted changes stayed behind). Their checkout is listed without a project id, so no
   chat works there. A repository without a commit is refused (`no_commits`), never seeded; a subfolder
   of a repository, and any folder without git, is copied as before.
3. **Review or undo**: stays on the journal, lane-aware: a lane is its own folder with its own journal,
   the main checkout's journal skips `.worktrees/`, undo never touches a lane's `.git`.
4. **Arc's job in a lane**: the chat's `Conversation.project` is the lane's id
   (`chat/<name>/.worktrees/<slug>`). The job prompt is unchanged; Arc does not commit.
5. **Offline**: no fetch, pull or push; an `origin/x` base is used as it is.
6. **End of a lane**: Hermes' set (Commit, Remove worktree with the branch kept, Force remove, Hide lane)
   plus **«Merge into main» / «Unisci nel principale»**, Earendel's own: the lane's branch into the
   branch of its project folder (an in-place project: into the branch checked out in the person's own
   folder), with `git merge --no-edit` (a fast-forward when git can). Nothing is touched when either
   side has uncommitted changes (`uncommitted`, `target_dirty`) or the merge would conflict: a
   `git merge-tree --write-tree` probe first, and the conflicting files are shown (`merge_conflict`,
   `error.paths`). It never forces. The lane and its branch stay. Push and PR: out, unless asked.

Built: `host/crates/host/src/git.rs` (with `git/tests.rs`), the chat's `/git/…` routes (contract 1.61.0,
chat-protocol §4.9), `chat_v1/project_git.rs`, lane-aware undo (`chat_v1/journal.rs`,
`developer_sessions.rs`, `sandbox/src/paths.rs`), in-place import (`developer_sessions.rs`
`adopt_repository`), and `chat-ui/src/workspace/git/` (store, coding row, worktree, base picker, commit,
remove and merge dialogs, EN and IT). Not yet: mounting the coding row in the composer and the lanes in
the sidebar, which wait for the sidebar-projects branch.
