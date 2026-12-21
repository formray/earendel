//! A patch replaces one previously learned guide. The user can inspect both
//! texts and restore the old one without accepting arbitrary text from a client.
//! Reference documents and candidates must keep their separate approval path.
use super::*;

static MUTATION: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn lock() -> std::sync::MutexGuard<'static, ()> {
    MUTATION.lock().unwrap_or_else(|e| e.into_inner())
}

fn revision(path: &Path) -> Option<(String, Value)> {
    let sidecar = path.with_extension("json");
    for file in [path, &sidecar] {
        let m = file.symlink_metadata().ok()?;
        if !m.is_file() || m.len() > 32 * 1024 {
            return None;
        }
    }
    let body = read_text(path).ok()?;
    let meta: Value = serde_json::from_str(&read_text(&sidecar).ok()?).ok()?;
    if meta["confirmed_by"] != "person"
        || !meta["source"].is_null()
        || (!meta["job"].is_string() && meta["origin"] != "experience")
        || !body.starts_with("description: ")
    {
        return None;
    }
    Some((body, meta))
}

// Numbered slots are created by archive_from when the next patch or manual
// archive displaces a previous one. Only the canonical positive integers count.
pub(super) fn slots(dir: &Path, name: &str) -> PyResult<Vec<u64>> {
    if !dir.is_dir() || is_symlink(dir) {
        return Ok(vec![]);
    }
    guard(dir)?;
    let prefix = format!("{name}.");
    let mut slots = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| os_error(&e, dir))? {
        let file = entry.map_err(|e| os_error(&e, dir))?.file_name();
        let Some(slot) = file
            .to_str()
            .and_then(|f| f.strip_prefix(&prefix)?.strip_suffix(".md"))
        else {
            continue;
        };
        if let Ok(n) = slot.parse::<u64>() {
            if n > 0 && n.to_string() == slot {
                slots.push(n);
            }
        }
    }
    Ok(slots)
}

// After Archive then Undo, the previous patch is in the last numbered slot.
fn prior(dir: &Path, name: &str) -> Option<PathBuf> {
    let recent = dir.join(format!("{name}.md"));
    if recent.symlink_metadata().is_ok() {
        return Some(recent);
    }
    let n = slots(dir, name).ok()?.into_iter().max()?;
    Some(dir.join(format!("{name}.{n}.md")))
}

struct Review {
    page: Value,
    previous_meta: Value,
}

fn pair(ctx: &Ctx, name: &str) -> Option<Review> {
    if !name_re().is_fullmatch(name) || name.len() > NAME_CHARS || !enabled(ctx).ok()? {
        return None;
    }
    let root = base(ctx).ok()?;
    let active = root.join("promoted");
    let archive = root.join("archived");
    if is_symlink(&active) || is_symlink(&archive) {
        return None;
    }
    let (current, meta) = revision(&active.join(format!("{name}.md")))?;
    let (previous, previous_meta) = revision(&prior(&archive, name)?)?;
    if meta["status"] != "learned"
        || (meta["action"] != "patch" && !meta["rollback"].is_string())
        || previous_meta["status"] != "archived"
        || previous_meta["was"] != "learned"
        || previous_meta["archived_why"] != "replaced"
        || current == previous
    {
        return None;
    }
    let token = text::sha256_hex(
        json!([name, current, meta, previous, previous_meta])
            .to_string()
            .as_bytes(),
    );
    Some(Review {
        page: json!({"current":current,"previous":previous,"token":token}),
        previous_meta,
    })
}

pub fn review(ctx: &Ctx, name: &str) -> Option<Value> {
    let _guard = lock();
    pair(ctx, name).map(|p| p.page)
}

/// Archive the current revision via the same path as an ordinary patch. Both
/// originals stay on disk. A second review can therefore reverse a rollback.
pub fn rollback(ctx: &Ctx, name: &str, token: &str) -> PyResult<bool> {
    let _guard = lock();
    let Some(Review {
        page,
        mut previous_meta,
    }) = pair(ctx, name)
    else {
        return Ok(false);
    };
    if page["token"] != token {
        return Ok(false);
    }
    let active = base(ctx)?.join("promoted");
    let md = active.join(format!("{name}.md"));
    let fields = previous_meta.as_object_mut().expect("checked revision");
    for key in ["archived", "archived_why", "was"] {
        fields.remove(key);
    }
    previous_meta["status"] = json!("learned");
    previous_meta["rollback"] = json!(ctx.today);
    archive_from(ctx, &active, name, "replaced")?;
    let saved = write(&md.with_extension("json"), &previous_meta.to_string())
        .and_then(|_| write(&md, page["previous"].as_str().expect("checked revision")));
    if let Err(e) = saved {
        restore_unlocked(ctx, name)?;
        return Err(e);
    }
    log_person(ctx, "rollback", name);
    Ok(true)
}
