//! Git in the person's project folders: repositories, branches and worktree lanes, as Hermes'
//! desktop does them. Ported from Hermes Agent (MIT, Copyright (c) 2025 Nous Research),
//! `apps/desktop/electron/git-worktree-ops.ts` and `git-review-ops.ts` (`repoStatus`, `reviewCommit`).
//!
//! What differs from Hermes, on purpose (docs/design/git-worktrees.md, Giuseppe 2026-12-10):
//! - the first commit of a repository Earendel makes holds the project's files, so a lane starts
//!   from the work already done (Hermes: an empty commit);
//! - a lane can be merged back, offline, only when nothing would conflict and neither side has
//!   uncommitted changes ([`Git::merge`]; Hermes has no merge);
//! - a folder the person added that is a repository is worked on in place ([`Git::adopt`]): the
//!   project folder is a worktree of their repository on a branch Earendel makes (`earendel/…`).
//!   In their repository Earendel never rewrites history, never checks out, commits on or deletes a
//!   branch it did not make, and never touches their own checkout except to merge into it at their
//!   act, when it is clean;
//! - nothing here touches the network: an `origin/x` base is used as the last fetch left it;
//! - a folder is a repository only when its own top level is the folder itself
//!   (`GIT_CEILING_DIRECTORIES` is its parent), so a repository above the projects is never used;
//! - `.earendel/`, `.earendel-tmp/` and `.worktrees/` go in the repository's `info/exclude`;
//! - git is a real binary ([`GIT_BINARIES`]), never the `/usr/bin` shim that offers the developer
//!   tools' installer, and every run goes through `earendel_child::command`.

use earendel_chat::model::{GitBaseBranch, GitBaseBranches, GitBranch, GitBranches, GitDone, GitFile, GitStatus, GitWorktree, GitWorktrees, WorktreeOpened};
use earendel_chat::GitRefused;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Real git binaries, in the order tried (as `sandbox::terminal`'s).
pub const GIT_BINARIES: &[&str] = &[
    "/Library/Developer/CommandLineTools/usr/bin/git",
    "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    "/opt/homebrew/bin/git",
    "/usr/local/bin/git",
];

/// Where lanes live in the main checkout.
pub const LANES: &str = ".worktrees";
/// What a repository Earendel works in never tracks.
const EXCLUDED: &[&str] = &[".earendel/", ".earendel-tmp/", ".worktrees/"];
/// What the first commit of a repository Earendel makes leaves out besides (what jobs generate).
const GENERATED: &[&str] = &["build/", "node_modules/", "__pycache__/", ".venv/", "venv/", "target/", ".DS_Store"];
/// The prefix of every branch Earendel makes in a person's own repository.
pub const PREFIX: &str = "earendel/";
const TRUNK_BRANCHES: &[&str] = &["main", "master"];
const TIMEOUT: Duration = Duration::from_secs(30);
const FILES_SHOWN: usize = 200;
/// Untracked files whose lines are counted into `added` (Hermes: 500).
const UNTRACKED_COUNTED: usize = 500;
const UNTRACKED_BYTES: u64 = 2 * 1024 * 1024;

/// The git binary: `EARENDEL_GIT_BINARY` when set (tests), else the first real one.
pub fn binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("EARENDEL_GIT_BINARY") {
        let path = PathBuf::from(path);
        return is_executable(&path).then_some(path);
    }
    GIT_BINARIES.iter().map(PathBuf::from).find(|p| is_executable(p))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn missing() -> GitRefused {
    GitRefused::new(503, "git_missing", "git is not installed on this Mac (the Command Line Tools have it)")
}

fn refused(stderr: &str) -> GitRefused {
    let words = stderr.trim();
    GitRefused::new(409, "git_refused", if words.is_empty() { "git refused".to_string() } else { words.to_string() })
}

/// One run's outcome.
pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Git in one folder of the projects.
pub struct Git {
    bin: PathBuf,
    /// The projects folder (ids are paths under it).
    projects: PathBuf,
}

impl Git {
    pub fn new(projects: &Path) -> Result<Git, GitRefused> {
        Git::with_binary(projects, binary())
    }

    /// With `bin` as git (None: this Mac has no git).
    pub fn with_binary(projects: &Path, bin: Option<PathBuf>) -> Result<Git, GitRefused> {
        let bin = bin.filter(|b| is_executable(b)).ok_or_else(missing)?;
        Ok(Git { bin, projects: projects.canonicalize().unwrap_or_else(|_| projects.to_path_buf()) })
    }

    /// Runs git in `dir`, never prompting, never seeing a repository above `dir`'s parent.
    pub fn run(&self, dir: &Path, args: &[&str]) -> Result<Out, GitRefused> {
        let ceiling = dir.parent().unwrap_or(dir);
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        let mut child = earendel_child::command(&self.bin)
            .args(args)
            .current_dir(dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", home)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_CEILING_DIRECTORIES", ceiling)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| GitRefused::new(500, "git_failed", format!("git did not start: {e}")))?;
        let mut stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        let out = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout.read_to_end(&mut buf);
            buf
        });
        let err = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf);
            buf
        });
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(GitRefused::new(504, "git_timeout", "git took more than 30 s"));
                }
            }
        };
        let stdout = String::from_utf8_lossy(&out.join().unwrap_or_default()).into_owned();
        let stderr = String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned();
        Ok(Out { code: status.code().unwrap_or(-1), stdout, stderr })
    }

    /// Runs git and wants exit 0: its output, else git's words as a refusal.
    fn ok(&self, dir: &Path, args: &[&str]) -> Result<String, GitRefused> {
        let out = self.run(dir, args)?;
        if out.code != 0 {
            return Err(refused(&out.stderr));
        }
        Ok(out.stdout)
    }

    /// The first line of a run that succeeded, "" otherwise.
    fn line(&self, dir: &Path, args: &[&str]) -> String {
        match self.run(dir, args) {
            Ok(out) if out.code == 0 => out.stdout.trim().to_string(),
            _ => String::new(),
        }
    }

    fn succeeds(&self, dir: &Path, args: &[&str]) -> bool {
        self.run(dir, args).is_ok_and(|o| o.code == 0)
    }

    /// The project id of `dir`: its path under the projects folder.
    pub fn project_id(&self, dir: &Path) -> String {
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        dir.strip_prefix(&self.projects).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| dir.to_string_lossy().into_owned())
    }

    /// `dir` is the top level of its own repository (a lane included).
    pub fn is_repo(&self, dir: &Path) -> bool {
        let top = self.line(dir, &["rev-parse", "--show-toplevel"]);
        !top.is_empty() && same(Path::new(&top), dir)
    }

    /// Hermes' `ensureGitRepo`, with Giuseppe's first commit: a project folder that is not a
    /// repository becomes one, and its first commit holds the project's files as they are (what jobs
    /// generate left out), so a lane starts from the work already done. A repository of Earendel's
    /// own with no commit yet gets that commit too; a person's own repository with none is refused
    /// (Earendel never commits on their branch).
    pub fn ensure_repo(&self, dir: &Path) -> Result<(), GitRefused> {
        let mut needs_root = false;
        if !self.is_repo(dir) {
            self.ok(dir, &["init"])?;
            needs_root = true;
        } else if !self.succeeds(dir, &["rev-parse", "--verify", "HEAD"]) {
            if self.persons(dir) {
                return Err(GitRefused::new(409, "no_commits", "this repository has no commit yet: make a first commit to branch from"));
            }
            needs_root = true;
        }
        if !needs_root {
            self.exclude(dir)?;
        }
        if needs_root {
            // One block: what Earendel keeps and what jobs generate.
            self.exclude_lines(dir, &[EXCLUDED, GENERATED].concat())?;
            self.ok(dir, &["add", "-A"])?;
            self.ok(dir, &["-c", "user.email=earendel@localhost", "-c", "user.name=Earendel", "commit", "--allow-empty", "-m", "Initial commit"])?;
        }
        Ok(())
    }

    /// The repository of `dir` is the person's own: its main checkout is outside the projects.
    pub fn persons(&self, dir: &Path) -> bool {
        let main = self.main_root(dir).unwrap_or_else(|_| dir.to_path_buf());
        !self.inside(&main)
    }

    /// `path` is inside the projects folder.
    fn inside(&self, path: &Path) -> bool {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf()).starts_with(&self.projects)
    }

    /// Adds [`EXCLUDED`] to the repository's `info/exclude` (shared by every worktree).
    fn exclude(&self, dir: &Path) -> Result<(), GitRefused> {
        self.exclude_lines(dir, EXCLUDED)
    }

    fn exclude_lines(&self, dir: &Path, lines: &[&str]) -> Result<(), GitRefused> {
        let common = self.ok(dir, &["rev-parse", "--git-common-dir"])?;
        let common = dir.join(common.trim());
        let path = common.join("info").join("exclude");
        let now = std::fs::read_to_string(&path).unwrap_or_default();
        let missing: Vec<&str> = lines.iter().copied().filter(|e| !now.lines().any(|l| l.trim() == *e)).collect();
        if missing.is_empty() {
            return Ok(());
        }
        let mut text = now;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("# Earendel\n");
        for e in missing {
            text.push_str(e);
            text.push('\n');
        }
        std::fs::create_dir_all(common.join("info")).and_then(|_| std::fs::write(&path, text)).map_err(|e| GitRefused::new(500, "git_failed", format!("info/exclude: {e}")))
    }

    /// The worktrees of `dir`'s repository, the main checkout first.
    pub fn worktrees(&self, dir: &Path) -> Result<GitWorktrees, GitRefused> {
        if !self.is_repo(dir) {
            return Ok(GitWorktrees::default());
        }
        let out = self.ok(dir, &["worktree", "list", "--porcelain"])?;
        // A checkout outside the projects (the person's own) has no project id: no chat works there.
        Ok(GitWorktrees {
            worktrees: parse_worktrees(&out)
                .into_iter()
                .map(|w| GitWorktree { project: if self.inside(Path::new(&w.path)) { self.project_id(Path::new(&w.path)) } else { String::new() }, ..w })
                .collect(),
        })
    }

    /// The project folder a lane belongs to: `<home>/.worktrees/<slug>` → `<home>`; any other
    /// folder is its own home. Lanes nest under it, and a lane merges into it.
    pub fn home(&self, dir: &Path) -> PathBuf {
        match dir.parent() {
            Some(lanes) if lanes.file_name().is_some_and(|n| n == LANES) => lanes.parent().unwrap_or(dir).to_path_buf(),
            _ => dir.to_path_buf(),
        }
    }

    /// `dir` is a lane (`<home>/.worktrees/<slug>`).
    pub fn is_lane(&self, dir: &Path) -> bool {
        !same(&self.home(dir), dir)
    }

    /// A pair assignment names its own chat, message and registered Git branch.
    /// A stale queue must never fall back to the home checkout or a sibling lane.
    pub(crate) fn paired_lane(&self, dir: &Path, chat: &str, message: &str) -> bool {
        let Some((role, id)) = message.strip_prefix("pair_").and_then(|s| s.split_once('_')) else { return false };
        if !matches!(role, "a" | "b") || id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || chat != format!("agent_{role}_{id}") || !self.is_lane(dir) || !self.inside(dir) {
            return false;
        }
        let branch = format!("earendel/agent-{role}-{}", &id[..12]);
        self.worktrees(dir).is_ok_and(|list| list.worktrees.iter().any(|w| {
            !w.is_main && !w.detached && w.branch.as_deref() == Some(&branch)
                && !w.project.is_empty() && same(Path::new(&w.path), dir)
        }))
    }

    /// The main checkout of `dir`'s repository.
    pub fn main_root(&self, dir: &Path) -> Result<PathBuf, GitRefused> {
        let list = self.worktrees(dir)?;
        Ok(list.worktrees.into_iter().find(|w| w.is_main).map(|w| PathBuf::from(w.path)).unwrap_or_else(|| dir.to_path_buf()))
    }

    /// Hermes' `defaultBranch`: `origin/HEAD`, else `init.defaultBranch`, else `main`/`master`.
    pub fn default_branch(&self, dir: &Path) -> String {
        let remote = self.line(dir, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]);
        if let Some(name) = remote.strip_prefix("origin/").filter(|n| !n.is_empty()) {
            return name.to_string();
        }
        let configured = self.line(dir, &["config", "--get", "init.defaultBranch"]);
        if !configured.is_empty() {
            return configured;
        }
        for branch in TRUNK_BRANCHES {
            if self.succeeds(dir, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")]) {
                return branch.to_string();
            }
        }
        String::new()
    }

    /// A new lane (`git worktree add -b`), or an existing branch opened (Hermes' `addWorktree`).
    pub fn add_worktree(&self, dir: &Path, branch: Option<&str>, base: Option<&str>, existing: Option<&str>) -> Result<WorktreeOpened, GitRefused> {
        let root = self.home(dir);
        self.ensure_repo(&root)?;
        let persons = self.persons(&root);
        if let Some(existing) = existing {
            return self.open_branch(&root, existing, persons);
        }
        let name = branch.unwrap_or("");
        let slug = slugify(name);
        let branch = match sanitize_branch(name) {
            b if b.is_empty() => format!("{PREFIX}{slug}"),
            // In a person's repository every branch Earendel makes says so.
            b if persons && !b.starts_with(PREFIX) => format!("{PREFIX}{b}"),
            b => b,
        };
        if !self.succeeds(&root, &["check-ref-format", "--branch", &branch]) {
            return Err(GitRefused::new(400, "invalid_branch", format!("«{branch}» is not a branch name git accepts")));
        }
        let lane = unique_dir(&root.join(LANES).join(&slug));
        let lane_text = lane.to_string_lossy().into_owned();
        let mut args = vec!["worktree", "add", "-b", branch.as_str(), lane_text.as_str()];
        if let Some(base) = base.filter(|b| !b.is_empty()) {
            // Branching off a remote-tracking ref: a standalone local branch, as Hermes does
            // (`--no-track`); no fetch, the ref is as the last fetch left it.
            if self.succeeds(&root, &["show-ref", "--verify", "--quiet", &format!("refs/remotes/{base}")]) {
                args.push("--no-track");
            }
            args.push(base);
        }
        let out = self.run(&root, &args)?;
        if out.code != 0 {
            // The branch exists: check it out into the lane instead (Hermes).
            if out.stderr.to_lowercase().contains("already exists") {
                if persons && !self.made_by_earendel(&root, &branch) {
                    return Err(GitRefused::new(409, "branch_exists", format!("«{branch}» already exists in your repository: pick another name")));
                }
                self.ok(&root, &["worktree", "add", &lane_text, &branch])?;
            } else {
                return Err(refused(&out.stderr));
            }
        }
        Ok(WorktreeOpened { project: self.project_id(&lane), path: lane_text, branch })
    }

    /// Hermes' `addExistingBranchWorktree`: a branch checked out somewhere opens there; the default
    /// branch is switched to in the main checkout; any other gets a lane. A remote-tracking ref gets
    /// a local branch of its short name that tracks it.
    fn open_branch(&self, root: &Path, name: &str, persons: bool) -> Result<WorktreeOpened, GitRefused> {
        let requested = sanitize_branch(name);
        if requested.is_empty() {
            return Err(GitRefused::new(400, "invalid", "the branch name is required"));
        }
        // In a person's repository only Earendel's own branches are opened; any other is a base.
        if persons && !self.made_by_earendel(root, &requested) {
            return Err(GitRefused::new(409, "not_earendel_branch", format!("«{requested}» is a branch of your own: Earendel works on its own branches; branch off it instead")));
        }
        let remote = if requested.contains('/') && self.succeeds(root, &["show-ref", "--verify", "--quiet", &format!("refs/remotes/{requested}")]) {
            requested.split('/').next().unwrap_or("").to_string()
        } else {
            String::new()
        };
        let branch = if remote.is_empty() { requested.clone() } else { requested[remote.len() + 1..].to_string() };
        if let Some(w) = self.worktrees(root)?.worktrees.into_iter().find(|w| w.branch.as_deref() == Some(branch.as_str())) {
            if w.project.is_empty() {
                return Err(GitRefused::new(409, "outside_projects", format!("«{branch}» is checked out in your own folder: Earendel leaves it there")));
            }
            return Ok(WorktreeOpened { project: w.project, path: w.path, branch });
        }
        if remote.is_empty() && branch == self.default_branch(root) && same(root, &self.main_root(root)?) {
            self.ok(root, &["switch", &branch])?;
            return Ok(WorktreeOpened { project: self.project_id(root), path: root.to_string_lossy().into_owned(), branch });
        }
        let lane = unique_dir(&root.join(LANES).join(slugify(&branch)));
        let lane_text = lane.to_string_lossy().into_owned();
        if remote.is_empty() {
            self.ok(root, &["worktree", "add", &lane_text, &branch])?;
        } else if !self.succeeds(root, &["worktree", "add", "--track", "-b", &branch, &lane_text, &requested]) {
            self.ok(root, &["worktree", "add", "-b", &branch, &lane_text, &requested])?;
        }
        Ok(WorktreeOpened { project: self.project_id(&lane), path: lane_text, branch })
    }

    /// `git worktree remove` of the lane `dir` (its branch stays). The main checkout is refused; a
    /// dirty lane without `force` is `409 worktree_dirty`.
    pub fn remove_worktree(&self, dir: &Path, force: bool) -> Result<GitDone, GitRefused> {
        if !self.is_repo(dir) {
            return Err(GitRefused::new(409, "not_a_repository", "this folder is not a git repository"));
        }
        if !self.is_lane(dir) {
            return Err(GitRefused::new(409, "main_worktree", "this is the project itself, not one of its worktrees: it cannot be removed"));
        }
        let root = self.home(dir);
        let branch = self.line(dir, &["branch", "--show-current"]);
        let lane = dir.to_string_lossy().into_owned();
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(&lane);
        let out = self.run(&root, &args)?;
        if out.code != 0 {
            let words = out.stderr.to_lowercase();
            if !force && ["force", "modified", "untracked", "dirty", "locked", "contains"].iter().any(|w| words.contains(w)) {
                return Err(GitRefused::new(409, "worktree_dirty", out.stderr.trim().to_string()));
            }
            return Err(refused(&out.stderr));
        }
        Ok(GitDone { branch: (!branch.is_empty()).then_some(branch), commit: None })
    }

    /// Hermes' `listBranches`: local heads (newest first), then remote-tracking refs with no local
    /// branch; each with the worktree it is checked out in.
    pub fn branches(&self, dir: &Path) -> Result<GitBranches, GitRefused> {
        if !self.is_repo(dir) {
            return Ok(GitBranches::default());
        }
        let local = self.ok(dir, &["for-each-ref", "--format=%(refname:short)", "--sort=-committerdate", "refs/heads"])?;
        let remote = self.ok(dir, &["for-each-ref", "--format=%(refname:short)", "--sort=-committerdate", "refs/remotes"])?;
        let trees = self.worktrees(dir)?.worktrees;
        let trunk = self.default_branch(dir);
        let locals: Vec<&str> = local.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let mut out: Vec<GitBranch> = locals
            .iter()
            .map(|name| {
                let tree = trees.iter().find(|t| t.branch.as_deref() == Some(*name));
                GitBranch { name: name.to_string(), checked_out: tree.is_some(), is_default: !trunk.is_empty() && *name == trunk, is_remote: false, worktree_project: tree.map(|t| t.project.clone()) }
            })
            .collect();
        for name in remote.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let short = name.split_once('/').map(|(_, s)| s).unwrap_or(name);
            // `origin/HEAD` is an alias, and a tracked branch is reached by its local head (Hermes).
            if name.ends_with("/HEAD") || name == "origin" || locals.contains(&short) {
                continue;
            }
            out.push(GitBranch { name: name.to_string(), checked_out: false, is_default: false, is_remote: true, worktree_project: None });
        }
        Ok(GitBranches { branches: out })
    }

    /// Hermes' `listBaseBranches`: local and remote-tracking refs, newest first, the default flagged.
    pub fn base_branches(&self, dir: &Path) -> Result<GitBaseBranches, GitRefused> {
        if !self.is_repo(dir) {
            return Ok(GitBaseBranches::default());
        }
        let out = self.ok(dir, &["for-each-ref", "--format=%(refname:short)", "--sort=-committerdate", "refs/heads", "refs/remotes"])?;
        let remote_default = self.line(dir, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]);
        let local_default = self.default_branch(dir);
        let remotes: Vec<String> = self.line(dir, &["remote"]).lines().map(|r| format!("{}/", r.trim())).collect();
        let branches = out
            .lines()
            .map(str::trim)
            .filter(|n| !n.is_empty() && !n.ends_with("/HEAD") && n != &"origin")
            .map(|name| GitBaseBranch {
                name: name.to_string(),
                is_remote: remotes.iter().any(|r| name.starts_with(r.as_str())),
                is_default: if remote_default.is_empty() { !local_default.is_empty() && name == local_default } else { name == remote_default },
            })
            .collect();
        Ok(GitBaseBranches { branches })
    }

    /// `git switch <branch>` in `dir`; git refuses when uncommitted changes are in the way.
    pub fn switch_branch(&self, dir: &Path, branch: &str) -> Result<GitDone, GitRefused> {
        if !self.is_repo(dir) {
            return Ok(GitDone::default());
        }
        let target = sanitize_branch(branch);
        if target.is_empty() {
            return Err(GitRefused::new(400, "invalid", "the branch name is required"));
        }
        if self.persons(dir) && !self.made_by_earendel(dir, &target) {
            return Err(GitRefused::new(409, "not_earendel_branch", format!("«{target}» is a branch of your own: Earendel works on its own branches")));
        }
        self.ok(dir, &["switch", &target])?;
        Ok(GitDone { branch: Some(target), commit: None })
    }

    /// Hermes' `reviewCommit` without the push: everything when nothing is staged, then commit, with
    /// the person's own identity (their global git config) or Earendel's when they have none.
    pub fn commit(&self, dir: &Path, message: &str) -> Result<GitDone, GitRefused> {
        if !self.is_repo(dir) {
            return Err(GitRefused::new(409, "not_a_repository", "this folder is not a git repository"));
        }
        self.exclude(dir)?;
        let current = self.line(dir, &["branch", "--show-current"]);
        if self.persons(dir) && !current.starts_with(PREFIX) {
            return Err(GitRefused::new(409, "not_earendel_branch", "Earendel never commits on a branch of your own"));
        }
        let staged = !self.succeeds(dir, &["diff", "--cached", "--quiet"]);
        if !staged {
            // Every change to a tracked file, and every new file but what jobs generate: a person's own
            // repository has no such excludes of Earendel's (its info/exclude is their checkout's too).
            self.ok(dir, &["add", "-u"])?;
            let mut args = vec!["add".to_string(), "-A".into(), "--".into(), ".".into()];
            args.extend(GENERATED.iter().map(|g| match g.strip_suffix('/') {
                Some(folder) => format!(":(exclude,glob)**/{folder}/**"),
                None => format!(":(exclude,glob)**/{g}"),
            }));
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            self.ok(dir, &args)?;
        }
        let mut args: Vec<String> = Vec::new();
        if self.line(dir, &["config", "user.email"]).is_empty() {
            args.extend(["-c".into(), "user.email=earendel@localhost".into(), "-c".into(), "user.name=Earendel".into()]);
        }
        args.extend(["commit".into(), "-m".into(), message.to_string()]);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.ok(dir, &args)?;
        let sha = self.line(dir, &["rev-parse", "--short", "HEAD"]);
        let branch = self.line(dir, &["branch", "--show-current"]);
        Ok(GitDone { branch: (!branch.is_empty()).then_some(branch), commit: (!sha.is_empty()).then_some(sha) })
    }

    /// A branch Earendel made: in a person's repository, one under [`PREFIX`].
    fn made_by_earendel(&self, _dir: &Path, branch: &str) -> bool {
        branch.starts_with(PREFIX)
    }

    /// Merges the branch of `dir` into the branch of the folder it came from: a lane into its
    /// project folder; a project worked in place in a person's repository into the branch checked
    /// out in their own folder. Offline; refused, touching nothing, when either side has uncommitted
    /// changes or the merge would conflict (`merge_conflict`, the files in `paths`).
    pub fn merge(&self, dir: &Path) -> Result<GitDone, GitRefused> {
        if !self.is_repo(dir) {
            return Err(GitRefused::new(409, "not_a_repository", "this folder is not a git repository"));
        }
        let target = if self.is_lane(dir) {
            self.home(dir)
        } else {
            let main = self.main_root(dir)?;
            if same(&main, dir) {
                return Err(GitRefused::new(409, "nothing_to_merge_into", "this is the project's main checkout: there is nothing to merge it into"));
            }
            main
        };
        let source = self.line(dir, &["branch", "--show-current"]);
        let into = self.line(&target, &["branch", "--show-current"]);
        if source.is_empty() || into.is_empty() {
            return Err(GitRefused::new(409, "detached", "both sides need a branch checked out to merge"));
        }
        // On the side merged from, a new file not yet committed is work too (it would stay behind).
        let new_files = self.run(dir, &["status", "--porcelain", "--untracked-files=all"]).map(|o| o.stdout.lines().any(|l| l.strip_prefix("?? ").is_some_and(|p| !generated(p)))).unwrap_or(true);
        if self.dirty(dir) || new_files {
            return Err(GitRefused::new(409, "uncommitted", format!("«{source}» has changes that are not committed: commit them first")));
        }
        if self.succeeds(&target, &["merge-base", "--is-ancestor", &source, &into]) {
            return Err(GitRefused::new(409, "nothing_to_merge", format!("«{into}» already has every commit of «{source}»: there is nothing to merge")));
        }
        if self.dirty(&target) {
            return Err(GitRefused::new(409, "target_dirty", format!("«{into}» has uncommitted changes: Earendel leaves them alone, so it does not merge now")));
        }
        // Would it conflict? Asked of git without touching either checkout.
        let probe = self.run(&target, &["merge-tree", "--write-tree", "--name-only", "--no-messages", &into, &source])?;
        if probe.code == 1 {
            let paths: Vec<String> = probe.stdout.lines().skip(1).map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
            let mut e = GitRefused::new(409, "merge_conflict", format!("«{source}» and «{into}» change the same lines: nothing was merged"));
            e.paths = paths;
            return Err(e);
        }
        if probe.code != 0 {
            return Err(refused(&probe.stderr));
        }
        let mut args: Vec<String> = Vec::new();
        if self.line(&target, &["config", "user.email"]).is_empty() {
            args.extend(["-c".into(), "user.email=earendel@localhost".into(), "-c".into(), "user.name=Earendel".into()]);
        }
        args.extend(["merge".into(), "--no-edit".into(), source.clone()]);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.ok(&target, &args)?;
        let sha = self.line(&target, &["rev-parse", "--short", "HEAD"]);
        Ok(GitDone { branch: Some(into), commit: (!sha.is_empty()).then_some(sha) })
    }

    /// Tracked files changed (staged or not) in `dir`; untracked files do not count (git keeps them
    /// safe in a merge and refuses when one would be overwritten).
    fn dirty(&self, dir: &Path) -> bool {
        self.run(dir, &["status", "--porcelain", "--untracked-files=no"]).map(|o| o.code != 0 || !o.stdout.trim().is_empty()).unwrap_or(true)
    }

    /// A folder the person added that is a repository (its own top level, with a commit): the
    /// project folder `destination` becomes a worktree of it on a new branch `earendel/<name>` off
    /// its HEAD. Their checkout, branches and uncommitted changes stay as they are. None when
    /// `selected` is not such a repository (the folder is then copied, as before).
    pub fn adopt(&self, selected: &Path, destination: &Path, name: &str) -> Result<Option<Adopted>, GitRefused> {
        if !self.is_repo(selected) || !self.succeeds(selected, &["rev-parse", "--verify", "HEAD"]) {
            return Ok(None);
        }
        let mut branch = format!("{PREFIX}{}", slugify(name));
        let mut n = 1;
        while self.succeeds(selected, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")]) {
            n += 1;
            branch = format!("{PREFIX}{}-{n}", slugify(name));
        }
        let head = self.line(selected, &["rev-parse", "--short", "HEAD"]);
        let uncommitted = self.run(selected, &["status", "--porcelain"]).map(|o| o.stdout.lines().count() as u32).unwrap_or(0);
        let destination_text = destination.to_string_lossy().into_owned();
        self.ok(selected, &["worktree", "add", "-b", &branch, &destination_text, "HEAD"])?;
        self.exclude(destination)?;
        Ok(Some(Adopted { branch, head, uncommitted }))
    }

    /// Takes back an [`Git::adopt`] whose project could not be opened: the worktree and the branch it
    /// made a moment ago (with no commit of anyone's), so nothing of the failed import stays in the
    /// person's repository.
    pub fn unadopt(&self, selected: &Path, destination: &Path, adopted: &Adopted) {
        let destination_text = destination.to_string_lossy().into_owned();
        let _ = self.run(selected, &["worktree", "remove", "--force", &destination_text]);
        let at = self.line(selected, &["rev-parse", "--short", &format!("refs/heads/{}", adopted.branch)]);
        if !adopted.branch.is_empty() && adopted.branch.starts_with(PREFIX) && at == adopted.head {
            let _ = self.run(selected, &["branch", "-D", &adopted.branch]);
        }
    }

    /// Hermes' `repoStatus`: branch, ahead/behind, change counts and files, +/- against HEAD with
    /// untracked files' lines counted as added.
    pub fn status(&self, dir: &Path) -> Result<GitStatus, GitRefused> {
        let project = self.project_id(dir);
        if !self.is_repo(dir) {
            return Ok(GitStatus { project: project.clone(), main_project: project, ..Default::default() });
        }
        let out = self.ok(dir, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal"])?;
        let mut st = parse_status(&out);
        // What jobs generate is not the person's work: not counted, not listed.
        let hidden = st.files.iter().filter(|f| f.untracked && generated(&f.path)).count() as u32;
        st.files.retain(|f| !(f.untracked && generated(&f.path)));
        st.untracked = st.untracked.saturating_sub(hidden);
        st.changed = st.changed.saturating_sub(hidden);
        let home = self.home(dir);
        st.main_project = self.project_id(&home);
        st.lane = !same(&home, dir);
        st.project = project;
        let trunk = self.default_branch(dir);
        st.default_branch = (!trunk.is_empty()).then_some(trunk);
        if let Ok(numstat) = self.ok(dir, &["diff", "--numstat", "HEAD"]) {
            for line in numstat.lines() {
                let mut parts = line.split('\t');
                st.added += parts.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
                st.removed += parts.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
            }
        }
        for file in st.files.iter().filter(|f| f.untracked && !f.path.ends_with('/')).take(UNTRACKED_COUNTED) {
            st.added += lines_of(&dir.join(&file.path));
        }
        st.files.truncate(FILES_SHOWN);
        Ok(st)
    }
}

/// What [`Git::adopt`] made: the branch, the commit it started from, and how many of the person's
/// uncommitted changes stayed in their own folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Adopted {
    pub branch: String,
    pub head: String,
    pub uncommitted: u32,
}

/// A path inside a folder jobs generate (`build/`, `node_modules/`…) or a `.DS_Store`.
fn generated(path: &str) -> bool {
    let path = path.trim().trim_matches('"');
    path.split('/').filter(|c| !c.is_empty()).any(|c| GENERATED.iter().any(|g| g.strip_suffix('/').map_or(*g == c, |folder| folder == c)))
}

/// Two paths name the same folder.
fn same(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Lines of a text file (0 for a binary or large one), as Hermes counts an untracked file.
fn lines_of(path: &Path) -> u32 {
    let Ok(meta) = std::fs::metadata(path) else { return 0 };
    if !meta.is_file() || meta.len() > UNTRACKED_BYTES {
        return 0;
    }
    let Ok(bytes) = std::fs::read(path) else { return 0 };
    if bytes.contains(&0) {
        return 0;
    }
    let newlines = bytes.iter().filter(|b| **b == b'\n').count() as u32;
    newlines + u32::from(!bytes.is_empty() && !bytes.ends_with(b"\n"))
}

/// `git worktree list --porcelain` (Hermes' `parseWorktrees`): the first entry is the main checkout.
pub fn parse_worktrees(out: &str) -> Vec<GitWorktree> {
    let mut trees = Vec::new();
    for block in out.split("\n\n") {
        let mut path = None;
        let mut branch = None;
        let mut detached = false;
        let mut bare = false;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(p.to_string());
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
            } else if line == "detached" {
                detached = true;
            } else if line == "bare" {
                bare = true;
            }
        }
        if let Some(path) = path.filter(|_| !bare) {
            let is_main = trees.is_empty();
            trees.push(GitWorktree { project: String::new(), path, branch, detached, is_main });
        }
    }
    trees
}

/// `git status --porcelain=v2 --branch -z`: the branch header and every entry.
pub fn parse_status(out: &str) -> GitStatus {
    let mut st = GitStatus { repo: true, ..Default::default() };
    let mut fields = out.split('\0').filter(|f| !f.is_empty());
    while let Some(field) = fields.next() {
        if let Some(head) = field.strip_prefix("# branch.head ") {
            if head == "(detached)" {
                st.detached = true;
            } else {
                st.branch = Some(head.to_string());
            }
        } else if let Some(ab) = field.strip_prefix("# branch.ab ") {
            let mut parts = ab.split(' ');
            st.ahead = parts.next().and_then(|a| a.trim_start_matches('+').parse().ok()).unwrap_or(0);
            st.behind = parts.next().and_then(|b| b.trim_start_matches('-').parse().ok()).unwrap_or(0);
        } else if field.starts_with('#') {
            continue;
        } else if let Some(path) = field.strip_prefix("? ") {
            st.untracked += 1;
            st.files.push(GitFile { path: path.to_string(), staged: false, unstaged: false, untracked: true, conflicted: false });
        } else if field.starts_with("1 ") || field.starts_with("2 ") || field.starts_with("u ") {
            let kind = field.as_bytes()[0];
            let xy: Vec<char> = field[2..4].chars().collect();
            // `1`: 8 fields then the path; `2`: 9 then the path (the original follows as its own field);
            // `u`: 10 then the path.
            let skip = match kind {
                b'1' => 8,
                b'2' => 9,
                _ => 10,
            };
            let path = field.splitn(skip + 1, ' ').nth(skip).unwrap_or("").to_string();
            if kind == b'2' {
                let _ = fields.next();
            }
            let conflicted = kind == b'u';
            let staged = !conflicted && xy.first().is_some_and(|c| *c != '.');
            let unstaged = !conflicted && xy.get(1).is_some_and(|c| *c != '.');
            st.staged += u32::from(staged);
            st.unstaged += u32::from(unstaged);
            st.conflicted += u32::from(conflicted);
            st.files.push(GitFile { path, staged, unstaged, untracked: false, conflicted });
        }
    }
    st.changed = st.files.len() as u32;
    st
}

/// Hermes' `sanitizeBranch`: whitespace to `-`, only word characters, `.`, `/` and `-`, no runs of
/// `-`, `/` or `.`, none at either end.
pub fn sanitize_branch(name: &str) -> String {
    let mut s: String = name.split_whitespace().collect::<Vec<_>>().join("-");
    s = s.chars().filter(|c| c.is_alphanumeric() || *c == '_' || *c == '.' || *c == '/' || *c == '-').collect();
    for (run, one) in [("--", "-"), ("//", "/"), ("..", ".")] {
        while s.contains(run) {
            s = s.replace(run, one);
        }
    }
    s.trim_matches(|c| c == '-' || c == '.' || c == '/').to_string()
}

/// Hermes' `slugify`: lowercase a-z0-9 and `-`, at most 40, `work` when empty.
pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let slug = slug.trim_end_matches('-').to_string();
    if slug.is_empty() {
        "work".into()
    } else {
        slug
    }
}

/// `base`, else `base-2`, `base-3`… that does not exist yet.
fn unique_dir(base: &Path) -> PathBuf {
    let mut dir = base.to_path_buf();
    let mut n = 1;
    while dir.exists() {
        n += 1;
        dir = PathBuf::from(format!("{}-{n}", base.display()));
    }
    dir
}

#[cfg(test)]
mod tests;
