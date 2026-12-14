//! The chat's `/git/…` routes (contract §4.9) on the host's [`crate::git`]: the project ids are paths
//! under the projects folder, as the runner names a job's folder.

use crate::git::Git;
use earendel_chat::model::{AddWorktree, GitBaseBranches, GitBranches, GitDone, GitStatus, GitWorktrees, WorktreeOpened};
use earendel_chat::{GitRefused, ProjectGit};
use std::path::{Path, PathBuf};

/// Git in the folders of `projects`.
pub struct HostGit {
    pub projects: PathBuf,
}

impl HostGit {
    fn git(&self) -> Result<Git, GitRefused> {
        Git::new(&self.projects)
    }
}

impl ProjectGit for HostGit {
    fn status(&self, dir: &Path) -> Result<GitStatus, GitRefused> {
        match self.git() {
            Ok(git) => git.status(dir),
            // No git on this Mac: the row is hidden and says why.
            Err(e) if e.code == "git_missing" => Ok(GitStatus { git_missing: true, ..Default::default() }),
            Err(e) => Err(e),
        }
    }
    fn worktrees(&self, dir: &Path) -> Result<GitWorktrees, GitRefused> {
        self.git()?.worktrees(dir)
    }
    fn branches(&self, dir: &Path) -> Result<GitBranches, GitRefused> {
        self.git()?.branches(dir)
    }
    fn base_branches(&self, dir: &Path) -> Result<GitBaseBranches, GitRefused> {
        self.git()?.base_branches(dir)
    }
    fn add_worktree(&self, dir: &Path, cmd: &AddWorktree) -> Result<WorktreeOpened, GitRefused> {
        self.git()?.add_worktree(dir, cmd.branch.as_deref(), cmd.base.as_deref(), cmd.existing_branch.as_deref())
    }
    fn remove_worktree(&self, dir: &Path, force: bool) -> Result<GitDone, GitRefused> {
        self.git()?.remove_worktree(dir, force)
    }
    fn switch_branch(&self, dir: &Path, branch: &str) -> Result<GitDone, GitRefused> {
        self.git()?.switch_branch(dir, branch)
    }
    fn commit(&self, dir: &Path, message: &str) -> Result<GitDone, GitRefused> {
        self.git()?.commit(dir, message)
    }
    fn merge(&self, dir: &Path) -> Result<GitDone, GitRefused> {
        self.git()?.merge(dir)
    }
}
