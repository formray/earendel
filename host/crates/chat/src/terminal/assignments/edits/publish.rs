//! Two-phase file replacement. Stage everything in the same pinned parent
//! directories, exchange existing files atomically, keep originals until
//! SQLite commits, and reverse prior operations if any later check fails.
use super::{conflict, new_id, Proposal, Root, StoreError, FILE_LIMIT, R};
use rustix::fs::{self, AtFlags, Mode, OFlags, RenameFlags};
use rustix::io::{fcntl_dupfd_cloexec, Errno};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

struct Step<'a> {
    dir: OwnedFd,
    name: String,
    temp: String,
    old: Option<&'a str>,
    new: Option<&'a str>,
    cleanup: bool,
}

impl Drop for Step<'_> {
    fn drop(&mut self) {
        if self.cleanup {
            let _ = fs::unlinkat(&self.dir, self.temp.as_str(), AtFlags::empty());
        }
    }
}

fn matches(dir: &OwnedFd, name: &str, want: Option<&str>) -> R<u32> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd = match fs::openat(dir, name, flags, Mode::empty()) {
        Err(Errno::NOENT) if want.is_none() => return Ok(0o600),
        other => other.map_err(|_| conflict())?,
    };
    let file = File::from(fd);
    let meta = file.metadata()?;
    let text = want.ok_or_else(conflict)?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.len() != text.len() as u64
        || meta.mode() & 0o7000 != 0
    {
        return Err(conflict());
    }
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes != text.as_bytes() {
        return Err(conflict());
    }
    Ok(meta.mode() & 0o777)
}

impl Step<'_> {
    fn stage(&mut self) -> R<()> {
        let mode = matches(&self.dir, &self.name, self.old)?;
        if let Some(text) = self.new {
            let flags =
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let fd = fs::openat(
                &self.dir,
                self.temp.as_str(),
                flags,
                Mode::RUSR | Mode::WUSR,
            )
            .map_err(|_| conflict())?;
            self.cleanup = true;
            let mut file = File::from(fd);
            file.write_all(text.as_bytes())?;
            fs::fchmod(&file, Mode::from_bits_truncate(mode as _)).map_err(|_| conflict())?;
            file.sync_all()?;
        }
        Ok(())
    }

    fn exchange(&mut self, reverse: bool) -> R<()> {
        let (old, new) = if reverse {
            (self.new, self.old)
        } else {
            (self.old, self.new)
        };
        matches(&self.dir, &self.name, old)?;
        let (from, to, flags) = match (old, new) {
            (Some(_), Some(_)) => (&self.temp, &self.name, RenameFlags::EXCHANGE),
            (None, Some(_)) => (&self.temp, &self.name, RenameFlags::NOREPLACE),
            (Some(_), None) => (&self.name, &self.temp, RenameFlags::NOREPLACE),
            _ => return Err(conflict()),
        };
        fs::renameat_with(&self.dir, from.as_str(), &self.dir, to.as_str(), flags)
            .map_err(|_| conflict())?;
        // Never unlink the displaced file until its content has been
        // checked and the DB committed (or we have restored the original).
        self.cleanup = reverse && self.new.is_some();
        Ok(())
    }
}

pub(super) fn write(
    cwd: &Path,
    proposal: &Proposal,
    undo: bool,
    commit: impl FnOnce() -> R<()>,
) -> R<()> {
    let root = Root::from_resolved(cwd.to_owned());
    let mut steps = Vec::new();
    for change in &proposal.files {
        let (dir, name) = root
            .parent(&change.path, false, false, |fd, name| {
                Ok((fcntl_dupfd_cloexec(fd, 3)?, name.to_owned()))
            })
            .map_err(|_| conflict())?;
        let (before, after) = (change.before.as_deref(), Some(change.after.as_str()));
        let mut step = Step {
            dir,
            name,
            temp: format!(".earendel-proposal-{}", new_id()),
            old: if undo { after } else { before },
            new: if undo { before } else { after },
            cleanup: false,
        };
        step.stage()?;
        steps.push(step);
    }
    let mut changed = 0;
    let result = (|| {
        for step in &mut steps {
            if step.new.is_some() {
                matches(&step.dir, &step.temp, step.new)?;
            }
            step.exchange(false)?;
            changed += 1;
            if step.old.is_some() {
                matches(&step.dir, &step.temp, step.old)?;
            }
        }
        for step in &steps {
            matches(&step.dir, &step.name, step.new)?;
        }
        commit()
    })();
    if let Err(e) = result {
        let mut rollback = true;
        for step in steps[..changed].iter_mut().rev() {
            if step.exchange(true).is_err() {
                rollback = false;
            }
        }
        if !rollback {
            return Err(StoreError::new("recovery_required","Concurrent change during rollback. Check the project and its .earendel-proposal- backups."));
        }
        return Err(e);
    }
    for step in &mut steps {
        step.cleanup = step.old.is_some();
    }
    Ok(())
}
