//! `/git/…` (contract §4.9, 1.61.0): repositories, branches and worktree lanes of the person's
//! projects, as Hermes' desktop shows them (MIT, Nous Research). A request names a project by its id
//! (`project`, what `Conversation.project` holds) or, for a read, a conversation (`conversation`: the
//! folder its next job works in). The host's [`crate::ProjectGit`] runs git; this only resolves the
//! folder and refuses a change while a job works in it (`423 project_busy`).

use crate::api::{from_store, Reply};
use crate::model::{AddWorktree, GitCommit, MergeWorktree, RemoveWorktree, SwitchBranch};
use crate::service::{error_body, ChatService, GitRefused, ProjectGit};
use crate::store;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The routes after `/git`.
pub fn serves(method: &str, tail: &[&str]) -> bool {
    matches!(
        (method, tail),
        ("GET", ["status" | "worktrees" | "branches" | "base-branches"]) | ("POST", ["worktree"] | ["worktree", "remove"] | ["merge"] | ["switch"] | ["commit"])
    )
}

/// The paths [`serves`] answers, for the 405 of another method.
pub fn known(tail: &[&str]) -> bool {
    matches!(tail, ["status" | "worktrees" | "branches" | "base-branches" | "worktree" | "merge" | "switch" | "commit"] | ["worktree", "remove"])
}

fn refused(r: GitRefused) -> Reply {
    let mut body = error_body(&r.code, &r.message);
    if !r.paths.is_empty() {
        body["error"]["paths"] = serde_json::json!(r.paths);
    }
    Reply::json(r.status, &body)
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(r) => return r,
        }
    };
}

fn parse<T: serde::de::DeserializeOwned + Default>(body: &[u8]) -> Result<T, Reply> {
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(T::default());
    }
    serde_json::from_slice(body).map_err(|e| Reply::error(400, "invalid", &format!("the body is not valid: {e}")))
}

impl ChatService {
    fn git(&self) -> Result<Arc<dyn ProjectGit>, Reply> {
        self.0.config.project_git.clone().ok_or_else(|| Reply::error(503, "git_unavailable", "git is not available in this host"))
    }

    /// The folder of the project `id`, as the runner finds the folder of a job that names it.
    fn git_folder(&self, id: &str) -> Result<PathBuf, Reply> {
        let resolve = self.0.config.project_folder.as_ref().ok_or_else(|| Reply::error(503, "git_unavailable", "projects are not available in this host"))?;
        match resolve(id) {
            Some((_, dir)) if dir.is_dir() => Ok(dir),
            _ => Err(Reply::error(404, "no_project", "no such project folder")),
        }
    }

    /// The folder a read names: `project`, else the conversation's (`project_of`).
    fn git_read_folder(&self, project: Option<&str>, conversation: Option<&str>) -> Result<PathBuf, Reply> {
        match (project.filter(|p| !p.is_empty()), conversation.filter(|c| !c.is_empty())) {
            (Some(id), _) => self.git_folder(id),
            (None, Some(conversation)) => self.project_dir(conversation)?.ok_or_else(|| Reply::error(404, "no_project", "this conversation has no project folder yet")),
            (None, None) => Err(Reply::error(400, "invalid", "name a project or a conversation")),
        }
    }

    /// `423 project_busy` while a job of any chat works in `dir` or in a folder inside it (a lane).
    fn git_idle(&self, dir: &Path) -> Result<(), Reply> {
        let running = self.store().read(|c| store::jobs_where(c, None, true)).map_err(from_store)?;
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let busy = running.iter().any(|job| {
            let at = Path::new(&job.project_dir);
            let at = at.canonicalize().unwrap_or_else(|_| at.to_path_buf());
            at.starts_with(&dir)
        });
        if busy {
            return Err(Reply::error(423, "project_busy", "a job is working in this project; try again when it ends"));
        }
        Ok(())
    }

    /// Answers `method` on `/git/{tail…}`; `project` and `conversation` are the query's.
    pub(crate) async fn git_route(&self, method: &str, tail: &[&str], body: &[u8], project: Option<&str>, conversation: Option<&str>) -> Reply {
        let git = tri!(self.git());
        let svc = self.clone();
        let tail: Vec<String> = tail.iter().map(|s| s.to_string()).collect();
        let method = method.to_string();
        let body = body.to_vec();
        let project = project.map(str::to_string);
        let conversation = conversation.map(str::to_string);
        // git reads the disk: never on the server's threads.
        let answered = tokio::task::spawn_blocking(move || {
            let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
            svc.git_blocking(&*git, &method, &tail, &body, project.as_deref(), conversation.as_deref())
        })
        .await;
        answered.unwrap_or_else(|e| Reply::error(500, "internal", &e.to_string()))
    }

    fn git_blocking(&self, git: &dyn ProjectGit, method: &str, tail: &[&str], body: &[u8], project: Option<&str>, conversation: Option<&str>) -> Reply {
        match (method, tail) {
            ("GET", [read]) => {
                let dir = tri!(self.git_read_folder(project, conversation));
                match *read {
                    "status" => git.status(&dir).map(|v| Reply::json(200, &v)),
                    "worktrees" => git.worktrees(&dir).map(|v| Reply::json(200, &v)),
                    "branches" => git.branches(&dir).map(|v| Reply::json(200, &v)),
                    _ => git.base_branches(&dir).map(|v| Reply::json(200, &v)),
                }
                .unwrap_or_else(refused)
            }
            ("POST", ["worktree"]) => {
                let cmd: AddWorktree = tri!(parse(body));
                let dir = tri!(self.git_folder(&cmd.project));
                if cmd.existing_branch.is_none() && cmd.branch.as_deref().is_none_or(|b| b.trim().is_empty()) {
                    return Reply::error(400, "invalid", "name the branch, or the existing branch to open");
                }
                // Opening the default branch switches the main checkout: refused while a job works there.
                if cmd.existing_branch.is_some() {
                    tri!(self.git_idle(&dir));
                }
                git.add_worktree(&dir, &cmd).map(|v| Reply::json(200, &v)).unwrap_or_else(refused)
            }
            ("POST", ["worktree", "remove"]) => {
                let cmd: RemoveWorktree = tri!(parse(body));
                let dir = tri!(self.git_folder(&cmd.project));
                tri!(self.git_idle(&dir));
                git.remove_worktree(&dir, cmd.force).map(|v| Reply::json(200, &v)).unwrap_or_else(refused)
            }
            ("POST", ["merge"]) => {
                let cmd: MergeWorktree = tri!(parse(body));
                let dir = tri!(self.git_folder(&cmd.project));
                // The lane and the folder it merges into: no job may work in either. A lane's own
                // project folder holds it, so checking that folder covers both.
                let target = match (dir.parent(), dir.parent().and_then(|p| p.file_name())) {
                    (Some(lanes), Some(name)) if name == ".worktrees" => lanes.parent().unwrap_or(&dir).to_path_buf(),
                    _ => dir.clone(),
                };
                tri!(self.git_idle(&target));
                git.merge(&dir).map(|v| Reply::json(200, &v)).unwrap_or_else(refused)
            }
            ("POST", ["switch"]) => {
                let cmd: SwitchBranch = tri!(parse(body));
                let dir = tri!(self.git_folder(&cmd.project));
                tri!(self.git_idle(&dir));
                git.switch_branch(&dir, &cmd.branch).map(|v| Reply::json(200, &v)).unwrap_or_else(refused)
            }
            ("POST", ["commit"]) => {
                let cmd: GitCommit = tri!(parse(body));
                if cmd.message.trim().is_empty() {
                    return Reply::error(400, "invalid", "the commit needs a message");
                }
                let dir = tri!(self.git_folder(&cmd.project));
                tri!(self.git_idle(&dir));
                git.commit(&dir, &cmd.message).map(|v| Reply::json(200, &v)).unwrap_or_else(refused)
            }
            _ => Reply::error(404, "not_found", "no such route"),
        }
    }
}
