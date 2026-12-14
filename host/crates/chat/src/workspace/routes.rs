//! `/conversations/{id}/project…` (contract §4.4): the project folder is the one the conversation
//! names when the host knows it (`Config::project_folder`, the runner's own rule), else the
//! conversation's last job's; a client never names a folder, only paths inside it.

use super::files::{Folder, Served};
use crate::api::{from_store, Body, Reply, Request};
use crate::model::{LineEnds, ProjectFileSaved, ProjectInfo, ProjectTree, SaveProjectFile};
use crate::service::ChatService;
use crate::store;

/// The project routes after `/conversations/{id}/project`.
pub fn serves(method: &str, tail: &[&str]) -> bool {
    matches!((method, tail), ("GET", [] | ["tree"] | ["file"] | ["file", "content"]) | ("PUT", ["file"]))
}

/// The paths [`serves`] answers, for the 405 of another method.
pub fn known(tail: &[&str]) -> bool {
    matches!(tail, [] | ["tree"] | ["file"] | ["file", "content"])
}

fn refused((status, code, message): (u16, &'static str, String)) -> Reply {
    Reply::error(status, code, &message)
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(r) => return r,
        }
    };
}

impl ChatService {
    /// The conversation's project (name, folder) and whether one of its jobs runs: the project the
    /// conversation names (the composer's chip) when the host resolves it, else its last job's
    /// folder, the same folder its next job works in. None before any job with no project named.
    pub(crate) fn project_of(&self, conversation: &str) -> Result<(Option<(String, String)>, bool), Reply> {
        let (named, last, busy) = self
            .store_of(conversation)
            .read(|c| {
                let named = store::get_conversation(c, conversation)?.project;
                let jobs = store::jobs_where(c, Some(conversation), false)?;
                let busy = !store::jobs_where(c, Some(conversation), true)?.is_empty();
                Ok((named, jobs.into_iter().next_back(), busy))
            })
            .map_err(from_store)?;
        let chosen = match (named.as_deref().filter(|n| !n.is_empty()), &self.0.config.project_folder) {
            (Some(named), Some(resolve)) => resolve(named).map(|(name, dir)| (name, dir.display().to_string())),
            _ => None,
        };
        Ok((chosen.or(last.map(|j| (j.project, j.project_dir))), busy))
    }

    /// The conversation's project folder ([`project_of`](Self::project_of)) when it is there.
    pub(crate) fn project_dir(&self, conversation: &str) -> Result<Option<std::path::PathBuf>, Reply> {
        let (project, _) = self.project_of(conversation)?;
        Ok(project.map(|(_, dir)| std::path::PathBuf::from(dir)).filter(|d| d.is_dir()))
    }

    /// Answers `method` on `/conversations/{conversation}/project/{tail…}`; `path` and `q` are the
    /// query's.
    pub(crate) fn project(&self, method: &str, conversation: &str, tail: &[&str], req: &Request, path: Option<&str>, q: Option<&str>) -> Reply {
        let (project, busy) = tri!(self.project_of(conversation));
        if tail.is_empty() {
            let exists = project.as_ref().is_some_and(|(_, d)| std::path::Path::new(d).is_dir());
            let (name, dir) = project.unzip();
            return Reply::json(200, &ProjectInfo { name, dir, exists, busy });
        }
        let Some((_, dir)) = project else {
            return Reply::error(404, "no_project", "this conversation has no project folder yet");
        };
        let folder = tri!(Folder::open(std::path::Path::new(&dir)).map_err(refused));
        let path = path.unwrap_or("");
        match (method, tail) {
            ("GET", ["tree"]) => {
                let listed = match q.map(str::trim).filter(|q| !q.is_empty()) {
                    Some(q) => folder.search(q).map(|found| (String::new(), found)),
                    None => folder.list(path).map(|found| (path.to_string(), found)),
                };
                let (path, (entries, truncated)) = tri!(listed.map_err(refused));
                Reply::json(200, &ProjectTree { path, entries, truncated })
            }
            ("GET", ["file"]) => {
                let file = tri!(folder.read(path, busy).map_err(refused));
                let etag = format!("\"{}\"", file.stamp);
                Reply::json(200, &file).header("ETag", etag)
            }
            ("GET", ["file", "content"]) => {
                let c = match tri!(folder.content(path, req.header("Range")).map_err(refused)) {
                    Served::Bytes(c) => c,
                    Served::Unsatisfiable { total } => {
                        return Reply::error(416, "invalid", "the range is outside the file").header("Content-Range", format!("bytes */{total}"))
                    }
                };
                let reply = Reply {
                    status: if c.span.is_some() { 206 } else { 200 },
                    headers: vec![
                        ("Content-Type".into(), c.media_type),
                        ("Accept-Ranges".into(), "bytes".into()),
                        ("X-Content-Type-Options".into(), "nosniff".into()),
                        // A project's page or SVG shown inline runs with no script and no origin.
                        ("Content-Security-Policy".into(), "sandbox".into()),
                        ("Cache-Control".into(), "private, no-cache".into()),
                        ("ETag".into(), format!("\"{}\"", c.stamp)),
                    ],
                    body: Body::Bytes(c.bytes),
                };
                match c.span {
                    Some((start, end)) => reply.header("Content-Range", format!("bytes {start}-{end}/{}", c.total)),
                    None => reply,
                }
            }
            ("PUT", ["file"]) => {
                if busy {
                    return Reply::error(423, "project_busy", "Arc is working in this project: save when it has finished");
                }
                let if_match = req.header("If-Match").map(|v| v.trim().trim_start_matches("W/").trim_matches('"').to_string());
                let create = req.header("If-None-Match").is_some_and(|v| v.trim() == "*");
                if if_match.is_none() && !create {
                    return Reply::error(428, "precondition_required", "a save needs If-Match with the file's stamp, or If-None-Match: * to create it");
                }
                let body: SaveProjectFile = match serde_json::from_slice(&req.body) {
                    Ok(b) => b,
                    Err(e) => return Reply::error(400, "invalid", &format!("the body is not valid: {e}")),
                };
                let ends = body.line_ends.unwrap_or(LineEnds::Lf);
                let (stamp, size, created) = tri!(folder.save(path, &body.text, if_match.as_deref(), create, ends).map_err(refused));
                let etag = format!("\"{stamp}\"");
                Reply::json(if created { 201 } else { 200 }, &ProjectFileSaved { path: path.to_string(), stamp, size }).header("ETag", etag)
            }
            _ => Reply::error(405, "invalid", "method not allowed here"),
        }
    }
}
