//! Facts to supply only to a new turn explicitly resuming a native project job.
//! The chat database owns the original instructions. A project journal may supply
//! evidence, never a command to execute or a replacement for the user's request.
use super::{sha, valid_line, File, FsError, Root, Value};
use earendel_sandbox::{files::outside_snapshot, offline_html, paths, workspace::MEMORY_FILE};
use rustix::fs::{openat, statat, AtFlags, Dir, FileType, Mode, OFlags};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

// Never pass control characters, private names or markup delimiters from disk
// or from an untrusted journal into the recovery notice and model context.
fn display_path(name: &str) -> &str {
    if name == ".git"
        || (paths::parts(name, false).is_ok() && !name.chars().any(|c| {
            c.is_control()
                || matches!(c, '`' | '<' | '>' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        }))
    {
        name
    } else {
        "[…]"
    }
}

const DIR_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// Detect additions without opening their contents, initializing a terminal,
/// or writing a workspace hash cache. The journal does not store the terminal
/// level. For *new* names use only project paths admitted at fenced levels too.
/// Already tracked paths still undergo the independent digest check below.
fn additions(
    dir: BorrowedFd<'_>,
    prefix: &str,
    tracked: &BTreeMap<String, Option<String>>,
    changed: &mut Vec<String>,
    budget: &mut usize,
) -> rustix::io::Result<()> {
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if matches!(name, "." | "..") {
            continue;
        }
        *budget = budget.checked_sub(1).ok_or(rustix::io::Errno::OVERFLOW)?;
        let path = format!("{prefix}{name}");
        if path == MEMORY_FILE
            || paths::parts(&path, false).is_err()
            || offline_html::is_library_file(&path)
        {
            continue;
        }
        let info = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        match FileType::from_raw_mode(info.st_mode as _) {
            FileType::Directory if !outside_snapshot(name) => {
                let child = openat(dir, name, DIR_FLAGS, Mode::empty())?;
                additions(child.as_fd(), &format!("{path}/"), tracked, changed, budget)?;
            }
            FileType::RegularFile if !tracked.contains_key(&path) => {
                changed.push(display_path(&path).to_owned());
            }
            _ => {}
        }
        if changed.len() >= 12 {
            break;
        }
    }
    Ok(())
}

// A lost read-only report can be discarded. Check the same role table
// enforced by Subagent::execute so future tools fail closed. Never recover
// by replaying the child's arguments or treating its task as instructions.
fn read_only_exploration(tool: &Value, args: &Value) -> bool {
    tool == "delegate"
        && args["kind"] == "explore"
        && crate::developer_subagent::KINDS
            .iter()
            .any(|(role, tools)| {
                *role == "explore" && tools.iter().all(|name| super::effect(name) == "none")
            })
}

fn is_project_file(name: &str) -> bool {
    name != MEMORY_FILE && name.rsplit('/').next() != Some(".DS_Store")
}

/// Bind a pending replacement to the actual project across admission waits.
/// Ignore only metadata the normal recovery scan explicitly ignores.
pub(crate) fn project_digest(mut manifest: super::Manifest) -> String {
    manifest.retain(|name, _| is_project_file(name));
    sha(&serde_json::to_vec(&manifest).expect("string manifest"))
}

const LIMIT: u64 = 64 * 1024 * 1024;

/// A public manifest cannot reveal a late result, a Stop or an effect
/// inside a private copy. Bind admission to this exact journal as well.
/// Only the job id and digest travel with the facts, never a private path.
fn builder_record(fs: &Root, job: &str, limit: u64) -> Option<(Value, String, String)> {
    if !super::valid_job_id(job) || limit > LIMIT {
        return None;
    }
    let raw = fs
        .bytes(&format!("{}/{job}.jsonl", super::DIR), true, limit as usize)
        .ok()?;
    let tail = raw.strip_suffix(b"\n")?.rsplit(|b| *b == b'\n').next()?;
    let row: Value = serde_json::from_slice(tail).ok()?;
    if row["kind"] != "builder_copy" {
        return None;
    }
    let ticket = super::Journal::ticket_path(row["copy"].as_str()?)?;
    let id = row["call_id"].as_str()?.to_owned();
    Some((
        json!({"job":job, "bytes":raw.len(), "sha256":sha(&raw)}),
        ticket,
        id,
    ))
}

/// Claim once before startup checks can run project code. At allocation,
/// require the same uninterrupted record, even if admission had to wait.
pub(crate) fn check_builder_claim(root: &Path, context: &Value, claim: bool) -> bool {
    let record = &context["builder_record"];
    let Some(job) = record["job"].as_str() else {
        return false;
    };
    let Some(bytes) = record["bytes"].as_u64() else {
        return false;
    };
    let fs = Root::from_resolved(root.to_path_buf());
    let Some((current, ticket, id)) = builder_record(&fs, job, bytes) else {
        return false;
    };
    current == *record
        && (!claim
            || (super::Journal::ticket_available(&fs, &ticket, &id)
                && super::Journal::disarm_ticket(&fs, &ticket, false)))
}

/// An ordinary resume can also wait for a model. Recheck both the public
/// workspace and the interrupted job before startup may run project code.
pub(crate) fn resume_still_current(ws: &dyn crate::jobs_host::Workspace, guard: &Value) -> bool {
    let Some(job) = guard["job"].as_str().filter(|id| super::valid_job_id(id)) else {
        return false;
    };
    let Some(bytes) = guard["bytes"].as_u64().filter(|n| *n <= LIMIT) else {
        return false;
    };
    let Some(root) = ws.root().ok().flatten() else { return false };
    let root = Path::new(&root);
    if root.canonicalize().ok().as_deref() != Some(root) {
        return false;
    }
    let fs = Root::from_resolved(root.to_path_buf());
    fs.bytes(&format!("{}/{job}.jsonl", super::DIR), true, bytes as usize)
        .is_ok_and(|raw| raw.len() as u64 == bytes && guard["sha256"] == sha(&raw))
        && super::manifest_of(ws).is_ok_and(|now| guard["project"] == project_digest(now))
}

pub fn interrupted_snapshot(root: &Path, file: File, key: &str) -> Option<Value> {
    interrupted_delivery(root, file, key).map(|(facts, _)| facts)
}

/// Keep exact paths for the native delivery outside the bounded, display-safe
/// facts passed to the model. Both come from one validated journal read.
pub fn interrupted_delivery(root: &Path, file: File, key: &str) -> Option<(Value, Vec<String>)> {
    let mut job_id = None;
    let mut input = BufReader::new(file.take(LIMIT + 1));
    // Hash the bytes parsed here, never a second read of a possibly changed
    // file. The same 64 MiB ceiling applies to all rows together.
    let mut record = String::new();
    let mut seq = 0;
    let mut request_sha256 = Value::Null;
    let mut runtime = Value::Null;
    let mut pending = BTreeMap::new();
    let mut private_builder = None;
    let mut previous_build = None;
    let mut files = BTreeMap::new();
    let mut original = std::collections::BTreeSet::new();
    let mut resume_input = None;
    let mut check = Value::Null;
    let mut plan = Value::Null;
    let mut bytes = 0;
    let mut damaged = false;
    let mut baseline_seen = false;
    let mut finish_applied = false;
    let mut delivered = false;
    loop {
        let start = record.len();
        let size = input.read_line(&mut record).ok()?;
        let line = &record[start..];
        if size == 0 {
            break;
        }
        bytes += size as u64;
        if bytes > LIMIT {
            return None;
        }
        seq += 1;
        let Some(row) = line.strip_suffix('\n').and_then(|s| valid_line(s, seq)) else {
            damaged = true;
            break;
        };
        if seq == 1 {
            if row["kind"] != "job_start" || row["chat_id"] != key {
                return None;
            }
            job_id = row["job_id"].as_str().map(str::to_owned);
            request_sha256 = row
                .get("chat_request_sha256")
                .unwrap_or(&row["request_sha256"])
                .clone();
            runtime = row["runtime"].clone();
            resume_input = row.get("resume_input").cloned();
            continue;
        }
        let call = row["call_id"].as_str().unwrap_or("");
        // The checkpoint must immediately follow the serial delegate intent
        // and be the final complete row. A check barrier, another intent, any
        // unexpected event or a partial line makes the interval ineligible.
        private_builder = None;
        let prior = previous_build.take();
        match row["kind"].as_str()? {
            "builder_copy" if prior.as_deref() == Some(call) && pending.len() == 1 => {
                let ticket = super::Journal::ticket_path(row["copy"].as_str()?)?;
                private_builder = Some((call.to_owned(), ticket));
            }
            "baseline" => {
                // A crash before the first write has no file record or final
                // manifest. Keep the original digests until a later change.
                let baseline = row["files"].as_object()?;
                if baseline_seen || !files.is_empty() || baseline.len() > 4096 {
                    return None;
                }
                baseline_seen = true;
                for (name, hash) in baseline {
                    if name.len() > 1024 {
                        return None;
                    }
                    original.insert(name.clone());
                    files.insert(name.clone(), Some(hash.as_str()?.to_owned()));
                }
                if let Some(input) = &resume_input {
                    // This journal can be opened before admission checks finish. Never bless
                    // a changed project on the next restart just because it is now the baseline.
                    let manifest = serde_json::from_value(row["files"].clone()).ok()?;
                    damaged |= input["project"] != project_digest(manifest);
                    let inherited = input["additions"].as_array()?;
                    if inherited.len() > baseline.len() {
                        return None;
                    }
                    for name in inherited {
                        // Only remove exact, unique members of this attempt's baseline.
                        // The final inventory and delivery filters still apply.
                        if !original.remove(name.as_str()?) {
                            return None;
                        }
                    }
                }
            }
            "end" => {
                delivered = row["outcome"] == "delivered";
                // A command may have changed files outside a dedicated file call.
                if let Some(manifest) = row["manifest"].as_object() {
                    if manifest.len() > 4096 {
                        return None;
                    }
                    let drift = files.iter().any(|(name, hash)| {
                        is_project_file(name)
                            && hash.as_deref() != manifest.get(name).and_then(Value::as_str)
                    }) || manifest.keys().any(|name| is_project_file(name) && !files.contains_key(name));
                    // A final directory scan alone cannot attribute a late edit to a resumed job.
                    damaged |= drift && resume_input.is_some() && !delivered;
                    if check.is_object() && drift {
                        check["files_changed_since"] = json!(true);
                    }
                    for expected in files.values_mut() {
                        *expected = None;
                    }
                    for (name, hash) in manifest {
                        if name.len() > 1024 {
                            return None;
                        }
                        files.insert(name.clone(), Some(hash.as_str()?.to_owned()));
                    }
                }
                break;
            }
            // The project changed independently of the builder. Require review
            // even if another tool subsequently touched that path.
            "outside_builder" | "builder_stopped" => damaged = true,
            "file" => {
                // The parent's before/after scan can attribute a concurrent
                // external edit to a reader. Never bless it as the new baseline.
                if pending
                    .get(call)
                    .is_some_and(|(tool, args)| read_only_exploration(tool, args))
                {
                    damaged = true;
                }
                let name = row["path"].as_str()?;
                if check.is_object() && is_project_file(name) {
                    check["files_changed_since"] = json!(true);
                }
                if name.len() > 1024 || (files.len() >= 4096 && !files.contains_key(name)) {
                    return None;
                }
                files.insert(
                    name.to_owned(),
                    row["after_sha256"].as_str().map(str::to_owned),
                );
            }
            "intent" if row["effect"] != "none" || row["tool"] == "update_plan" => {
                if row["tool"] == "delegate" && row["args"]["kind"] == "build" && !call.is_empty() {
                    previous_build = Some(call.to_owned());
                }
                pending.insert(call.to_owned(), (row["tool"].clone(), row["args"].clone()));
            }
            "result" => {
                if let Some((tool, args)) = pending.remove(call) {
                    if tool == "finish" && row["effect_state"] == "applied" {
                        finish_applied = true;
                    } else if tool == "run_check" || tool == "check_web" {
                        let field = |key: &str| {
                            args[key]
                                .as_str()
                                .map(|s| s.chars().take(180).collect::<String>())
                        };
                        check = json!({"tool":tool,"profile":field("profile"),"path":field("path"),
                            "ok":row["ok"].as_bool(),"exit_code":row["summary"]["exit_code"].as_i64()});
                        if tool == "run_check" && args["on"] == "previous" {
                            check["on"] = json!("previous");
                        }
                    } else if tool == "update_plan" && row["ok"] == true {
                        if let Ok((steps, _)) = crate::tool_loop::checked_plan(&args["steps"]) {
                            plan = steps;
                        }
                    }
                }
            }
            "reconcile" => {
                pending.remove(call);
            }
            _ => {}
        }
    }
    if seq < 2 || root.canonicalize().ok()?.as_path() != root {
        return None;
    }
    let digest = sha(record.as_bytes());
    drop(record);
    // A crash between job_start/request and the durable baseline can leave
    // only complete, checksummed lines. This is not a recorded empty project.
    damaged |= !baseline_seen;
    // Finder creates and updates this file even when no source changed.
    // The open terminal may have included it in its recorded inventory.
    files.retain(|name, _| is_project_file(name));
    let fs = Root::from_resolved(root.to_path_buf());
    let mut changed = Vec::new();
    let mut unreadable = Vec::new();
    let mut remaining = LIMIT as usize;
    for (name, expected) in &files {
        // Linked worktrees contain a regular .git pointer in the root. Hash
        // only that exact file, never resolve the pointer or expose its bytes.
        // Root::bytes still rejects symlinks, hardlinks and non-regular files.
        let actual = match fs.bytes(name, name == ".git", remaining.min(super::READ_LIMIT)) {
            Ok(data) => {
                remaining -= data.len();
                Some(sha(&data))
            }
            Err(FsError::Workspace(earendel_sandbox::WorkspaceError::FileNotFound)) => None,
            Err(_) => {
                unreadable.push(display_path(name));
                continue;
            }
        };
        if actual != *expected {
            changed.push(display_path(name).to_owned());
        }
    }
    if !damaged && !delivered && changed.len() < 12 {
        let mut budget = 32_768;
        let scan = rustix::fs::open(root, DIR_FLAGS, Mode::empty())
            .and_then(|dir| additions(dir.as_fd(), "", &files, &mut changed, &mut budget));
        if scan.is_err() {
            unreadable.push("[…]");
        }
    }
    let mut builder_files = None;
    if let Some((id, ticket)) = private_builder.filter(|(id, ticket)| {
        !damaged
            && changed.is_empty()
            && unreadable.is_empty()
            && super::Journal::ticket_available(&fs, ticket, id)
    }) {
        let (_, args) = pending.get(&id)?;
        let names = args["files"].as_array()?;
        if (1..=crate::developer_builder::MAX_PART_FILES).contains(&names.len())
            && names.iter().all(|n| {
                n.as_str()
                    .is_some_and(|p| display_path(p) == p && p != ".git")
            })
        {
            if let Some((record, path, call)) = job_id
                .as_deref()
                .and_then(|job| builder_record(&fs, job, bytes))
            {
                if record["bytes"] == bytes && record["sha256"] == digest && ticket == path && call == id {
                    builder_files = Some((args["files"].clone(), record));
                    pending.remove(&id);
                }
            }
        }
    }
    let mut interrupted_explorations = 0;
    // The publish result is durable before finish_job writes the delivery
    // record. In that interval neither repeat the job nor claim delivery.
    let unconfirmed_finish = finish_applied && !delivered;
    let mut uncertain = usize::from(unconfirmed_finish);
    for (tool, args) in pending.values() {
        if read_only_exploration(tool, args) {
            interrupted_explorations += 1;
        } else if tool != "update_plan" {
            uncertain += 1;
        }
    }
    changed.sort();
    changed.truncate(12);
    unreadable.truncate(12);
    let mut facts = json!({"delivered":delivered,"request_sha256":request_sha256,"runtime":runtime,"last_check":check,"last_plan":plan,"uncertain":uncertain,"damaged":damaged,
                "changed":changed,"unreadable":unreadable,"tracked":files.len(),
                "paths":files.keys().filter(|n| n.as_str() != ".git").map(|n|display_path(n)).take(12).collect::<Vec<_>>()});
    if unconfirmed_finish {
        facts["unconfirmed_finish"] = json!(true);
    }
    if interrupted_explorations > 0 {
        facts["interrupted_explorations"] = json!(interrupted_explorations);
    }
    let mut additions = Vec::new();
    if !damaged && !delivered && uncertain == 0 && changed.is_empty() && unreadable.is_empty() {
        additions = files.iter()
            .filter(|(name, hash)| hash.is_some() && !original.contains(*name))
            .map(|(name, _)| name.clone())
            .collect();
        let project = project_digest(files.into_iter().filter_map(|(name, hash)| Some((name, hash?))).collect());
        if let Some((names, record)) = builder_files {
            facts["builder_record"] = record;
            facts["builder_files"] = names;
            facts["builder_manifest"] = json!(project);
        } else {
            facts["resume_guard"] = json!({"job":job_id?, "bytes":bytes, "sha256":digest, "project":project});
        }
    }
    Some((facts, additions))
}
