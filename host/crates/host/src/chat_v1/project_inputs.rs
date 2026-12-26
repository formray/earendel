//! Inputs for a project job already admitted from the current chat turn. A successful
//! copy belongs to that project. Never link the editable copy to the chat's bytes.
use crate::at_references::open_dir;
use earendel_chat::model::{Attachment, AttachmentSource, Message, Role};
use earendel_chat::service::{TurnInput, TurnSink};
use earendel_chat::store::{self, Store};
use rustix::fs::{self as fd, AtFlags, Mode, OFlags};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::path::Path;

pub(super) fn stage(sink: &TurnSink, input: &TurnInput, dir: &Path) -> Result<Vec<String>, String> {
    let chat = &sink.conversation_id;
    let fail = || {
        earendel_i18n::pick(
            "Non ho potuto copiare e verificare gli allegati nel progetto. Controlla i file e lo spazio disponibile.",
            "I could not copy and verify the project inputs. Check the files and available storage.",
        )
        .to_owned()
    };
    if input.conversation.id != *chat || input.message_id != sink.message_id {
        return Err(fail());
    }
    stage_current(sink.service().store_of(chat), chat, &input.history, dir, || sink.stopped()).map_err(|_| fail())
}

fn stage_current(db: &Store, chat: &str, history: &[Message], dir: &Path, stopped: impl Fn() -> bool) -> io::Result<Vec<String>> {
    let Some(last) = history.last().filter(|m| m.role == Role::User) else {
        return Ok(vec![]);
    };
    if last.conversation_id != chat {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut uploads = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // message_id in the attachment row records its first use. Only an explicit
    // reference on the current question can grant another copy of that upload.
    for reference in &last.attachments {
        if !seen.insert(&reference.attachment_id) {
            continue;
        }
        let a = db
            .read(|c| store::get_attachment(c, &reference.attachment_id))
            .map_err(|_| io::ErrorKind::NotFound)?;
        if a.source != AttachmentSource::Upload || a.url.is_some() {
            continue;
        }
        if a.conversation_id.as_deref() != Some(chat)
            || store::attachment_ref(&a) != *reference
            || a.name != earendel_chat::attachments::clean_name(&a.name)
            || a.sha256.len() != 64
            || !a.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || a.size < 0
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        uploads.push(a);
    }
    if uploads.is_empty() {
        return Ok(vec![]);
    }
    let project = open_dir(dir).map_err(io::Error::other)?;
    let folder = format!("earendel-inputs-{}", store::new_id());
    fd::mkdirat(&project, folder.as_str(), Mode::from_raw_mode(0o700))?;
    let created = fd::statat(&project, folder.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
    let flags = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let inputs = match fd::openat(&project, folder.as_str(), flags, Mode::empty()) {
        Ok(dir) => dir,
        Err(error) => {
            remove_empty(&project, &folder, &created);
            return Err(error.into());
        }
    };
    let mut made = Vec::new();
    let result = (|| {
        let opened = fd::fstat(&inputs)?;
        if opened.st_dev != created.st_dev || opened.st_ino != created.st_ino {
            return Err(io::ErrorKind::InvalidData.into());
        }
        for upload in uploads {
            let source = open_upload(db, &upload)?;
            let (name, mut file) = create_copy(&inputs, &upload.name, made.len())?;
            made.push((name, fd::fstat(&file)?));
            copy_checked(source, &mut file, &upload, &stopped)?;
        }
        if stopped() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if !same_entry(&project, &folder, &created) || made.iter().any(|(name, stat)| !same_entry(&inputs, name, stat)) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(made.iter().map(|(name, _)| format!("{folder}/{name}")).collect())
    })();
    if result.is_err() {
        // Never recursively delete a project path. Leave replacements and
        // unexpected entries untouched, even if they prevent removing the folder.
        for (name, stat) in made {
            if same_entry(&inputs, &name, &stat) {
                let _ = fd::unlinkat(&inputs, name.as_str(), AtFlags::empty());
            }
        }
        remove_empty(&project, &folder, &created);
    }
    result
}

fn remove_empty(dir: &OwnedFd, name: &str, expected: &fd::Stat) {
    if same_entry(dir, name, expected) {
        let _ = fd::unlinkat(dir, name, AtFlags::REMOVEDIR);
    }
}

fn same_entry(dir: &OwnedFd, name: &str, expected: &fd::Stat) -> bool {
    fd::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|s| s.st_dev == expected.st_dev && s.st_ino == expected.st_ino)
}

fn open_upload(db: &Store, a: &Attachment) -> io::Result<File> {
    use std::os::unix::fs::MetadataExt;
    let shard = open_dir(&db.files_dir().join(&a.sha256[..2])).map_err(io::Error::other)?;
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let file = File::from(fd::openat(&shard, a.sha256.as_str(), flags, Mode::empty())?);
    let info = file.metadata()?;
    if !info.is_file() || info.nlink() != 1 || info.len() != a.size as u64 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

fn create_copy(inputs: &OwnedFd, name: &str, count: usize) -> io::Result<(String, File)> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    // Let the actual filesystem resolve case and Unicode collisions. Keep the
    // extension even when a long name needs shortening to fit the byte limit.
    for n in 1..=count + 1 {
        let prefix = if n > 1 {
            format!("{n}-")
        } else if name.starts_with('.') || name.len() > 255 {
            "input-".into()
        } else {
            String::new()
        };
        let start = name.ceil_char_boundary((name.len() + prefix.len()).saturating_sub(255));
        let candidate = format!("{prefix}{}", &name[start..]);
        match fd::openat(inputs, candidate.as_str(), flags, Mode::from_raw_mode(0o600)) {
            Ok(file) => return Ok((candidate, File::from(file))),
            Err(rustix::io::Errno::EXIST) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn copy_checked(source: File, out: &mut File, a: &Attachment, stopped: &impl Fn() -> bool) -> io::Result<()> {
    let mut hash = Sha256::new();
    let mut source = source.take(a.size as u64 + 1);
    let mut buf = [0; 64 * 1024];
    loop {
        if stopped() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    if source.limit() != 1 || store::hex(&hash.finalize()) != a.sha256 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    out.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use earendel_chat::model::{AttachmentRef, MessageStatus, TextStatus};
    use std::{fs, os::unix::fs::symlink, path::PathBuf};

    struct Fixture {
        root: PathBuf,
        project: PathBuf,
        db: Store,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir()
                .canonicalize()
                .unwrap()
                .join(format!("chat-project-{}", store::new_id()));
            fs::create_dir(&root).unwrap();
            let project = root.join("project");
            fs::create_dir(&project).unwrap();
            Self {
                db: Store::open_memory(root.join("files")).unwrap(),
                root,
                project,
            }
        }

        fn add(&self, name: &str, bytes: &[u8], source: AttachmentSource) -> AttachmentRef {
            let file = Attachment {
                id: store::new_id(),
                name: name.into(),
                media_type: "application/octet-stream".into(),
                size: bytes.len() as i64,
                sha256: self.db.put_bytes(bytes).unwrap(),
                created_at: 1,
                source,
                conversation_id: Some("chat".into()),
                message_id: Some("first-link".into()),
                project_path: None,
                url: None,
                text_status: TextStatus::None,
            };
            self.db.write(|tx| store::insert_attachment(&tx.tx, &file, None, None)).unwrap();
            store::attachment_ref(&file)
        }

        fn stage(&self, history: &[Message]) -> std::io::Result<Vec<String>> {
            stage_current(&self.db, "chat", history, &self.project, || false)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }

    fn question(attachments: Vec<AttachmentRef>) -> Message {
        Message {
            id: "now".into(),
            conversation_id: "chat".into(),
            parent_id: None,
            role: Role::User,
            status: MessageStatus::Complete,
            created_at: 1,
            updated_at: 1,
            model: None,
            parts: vec![],
            attachments,
            references: vec![],
            skills: vec![],
            usage: None,
            error: None,
            client_message_id: None,
            feedback: None,
            reasoning: None,
        }
    }

    #[test]
    fn only_explicit_local_uploads_on_the_current_question() {
        let f = Fixture::new();
        let old = question(vec![f.add("old.txt", b"secret", AttachmentSource::Upload)]);
        let mut current = question(
            [
                AttachmentSource::Url,
                AttachmentSource::Arc,
                AttachmentSource::Job,
                AttachmentSource::Import,
            ]
            .into_iter()
            .map(|s| f.add("other.txt", b"other", s))
            .collect(),
        );
        assert!(f.stage(&[old.clone(), current.clone()]).unwrap().is_empty());
        assert_eq!(fs::read_dir(&f.project).unwrap().count(), 0);
        let upload = f.add("Città 1.csv", b"a,b", AttachmentSource::Upload);
        current.attachments.extend([upload.clone(), upload]);
        let paths = f.stage(&[old, current]).unwrap();
        assert_eq!(paths.len(), 1);
        assert!(paths[0].starts_with("earendel-inputs-") && paths[0].ends_with("/Città 1.csv"));
        assert_eq!(fs::read(f.project.join(&paths[0])).unwrap(), b"a,b");
    }

    #[test]
    fn same_names_never_overwrite_another_input_or_the_original_bytes() {
        let f = Fixture::new();
        let input = [question(vec![
            f.add("data.csv", b"1", AttachmentSource::Upload),
            f.add("data.csv", b"2", AttachmentSource::Upload),
        ])];
        let files = f.stage(&input).unwrap();
        let again = f.stage(&input).unwrap();
        assert_eq!(files.len(), 2);
        assert_ne!(files, again);
        assert_eq!(fs::read(f.project.join(&files[0])).unwrap(), b"1");
        assert_eq!(fs::read(f.project.join(&files[1])).unwrap(), b"2");
        fs::write(f.project.join(&files[0]), b"edit").unwrap();
        assert_eq!(f.db.get_bytes(&store::sha256_hex(b"1")).unwrap(), b"1");
    }

    #[test]
    fn stale_reference_traversal_and_cross_chat_are_rejected() {
        let f = Fixture::new();
        for bad in ["../escape", "/absolute", "sub\\name", "..", ""] {
            assert!(f.stage(&[question(vec![f.add(bad, b"x", AttachmentSource::Upload)])]).is_err());
        }
        let mut a = f.add("in.txt", b"x", AttachmentSource::Upload);
        a.size += 1;
        assert!(f.stage(&[question(vec![a.clone()])]).is_err());
        a.size -= 1;
        let mut other = question(vec![a]);
        other.conversation_id = "other".into();
        assert!(stage_current(&f.db, "other", &[other], &f.project, || false).is_err());
        assert_eq!(fs::read_dir(&f.project).unwrap().count(), 0);
    }

    #[test]
    fn stop_mid_copy_leaves_no_partial_file() {
        let f = Fixture::new();
        let input = [question(vec![f.add("in.csv", &[42; 256], AttachmentSource::Upload)])];
        let stopped = std::cell::Cell::new(false);
        let result = stage_current(&f.db, "chat", &input, &f.project, || stopped.replace(true));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::read_dir(&f.project).unwrap().count(), 0);
    }

    #[test]
    fn corrupt_or_redirected_second_input_rolls_back_only_this_batch() {
        let f = Fixture::new();
        let valid = f.add("ok.csv", b"ok", AttachmentSource::Upload);
        let first = f.stage(&[question(vec![valid.clone()])]).unwrap();
        let input = [question(vec![valid, f.add("bad.csv", b"bad", AttachmentSource::Upload)])];
        let object = f.db.bytes_path(&store::sha256_hex(b"bad"));
        for bytes in [b"cut".as_slice(), b"too long"] {
            fs::write(&object, bytes).unwrap();
            assert!(f.stage(&input).is_err());
        }
        fs::remove_file(&object).unwrap();
        fs::write(f.root.join("outside"), b"bad").unwrap();
        symlink(f.root.join("outside"), &object).unwrap();
        assert!(f.stage(&input).is_err());
        symlink(&f.project, f.root.join("alias")).unwrap();
        assert!(stage_current(
            &f.db,
            "chat",
            &[question(vec![input[0].attachments[0].clone()])],
            &f.root.join("alias"),
            || false
        )
        .is_err());
        assert_eq!(fs::read_dir(&f.project).unwrap().count(), 1);
        assert_eq!(fs::read(f.project.join(&first[0])).unwrap(), b"ok");
        assert_eq!(fs::read(f.root.join("outside")).unwrap(), b"bad");
    }
}
