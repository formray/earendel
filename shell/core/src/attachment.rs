//! Save a chat attachment as a new file. The page supplies only an id. The host supplies
//! the proposed name and bytes. Only the native save panel supplies a destination.

use crate::http::{self, Endpoint, Request};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Attachment {
    id: String,
    name: String,
    size: usize,
    sha256: String,
}

fn suggested_name(name: &str) -> String {
    let leaf = name.rsplit(['/', '\\', ':']).next().unwrap_or("");
    let clean: String = leaf.chars().filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).collect();
    let name = clean.trim_end().trim_start_matches(|c: char| c.is_whitespace() || c == '.' || c == '~');
    if name.is_empty() { "file".into() } else { name.into() }
}

/// False means the person cancelled. A file Arc can still update must match the metadata
/// that was current when the panel opened, even when the new bytes are the same size.
pub fn save(endpoint: Endpoint, support: &Path, id: &str, choose: impl FnOnce(&str) -> Option<PathBuf>) -> io::Result<bool> {
    if !(1..=64).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let get = |path: &str| -> io::Result<Vec<u8>> {
        let token = crate::token::read(support).ok_or(io::ErrorKind::PermissionDenied)?;
        let reply = http::send(endpoint, &Request::get(path, Some(&token))).map_err(|_| io::ErrorKind::ConnectionAborted)?;
        if reply.status != 200 {
            return Err(io::Error::other("attachment unavailable"));
        }
        Ok(reply.body)
    };
    let path = format!("/earendel/chat/v1/attachments/{id}");
    let meta: Attachment = serde_json::from_slice(&get(&path)?)?;
    if meta.id != id {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let Some(destination) = choose(&suggested_name(&meta.name)) else { return Ok(false) };
    // Avoid a second transfer for a known collision. The final link still checks atomically.
    match fs::symlink_metadata(&destination) {
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let bytes = get(&format!("{path}/content?download=1"))?;
    if bytes.len() != meta.size || format!("{:x}", Sha256::digest(&bytes)) != meta.sha256 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    write_new(&destination, |file| file.write_all(&bytes))?;
    Ok(true)
}

/// Publish only a complete file. Linking a fresh sibling fails atomically on any
/// existing entry, including a dangling symlink or a file created after the panel closed.
fn write_new(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let tmp = path.with_file_name(format!(".earendel-{}-{}.tmp", std::process::id(), time.as_nanos()));
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.write(true).create_new(true).open(&tmp)?;
    let result = write(&mut file).and_then(|_| file.sync_all()).and_then(|_| fs::hard_link(&tmp, path));
    let _ = fs::remove_file(tmp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-save-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn nothing_partial_on_error_and_no_replacement_even_if_a_file_appears_during_the_write() {
        let dir = scratch("race");
        let dest = dir.join("project.zip");
        let interrupted = write_new(&dest, |file| {
            file.write_all(b"half")?;
            assert!(!dest.exists());
            Err(io::Error::other("disk full"))
        });
        assert!(interrupted.is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let collision = write_new(&dest, |file| {
            file.write_all(b"new")?;
            fs::write(&dest, b"keep")
        });
        assert_eq!(collision.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&dest).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn binary_export_has_no_execute_bits_and_preserves_existing_files_and_links() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = scratch("links");
        let original = dir.join("original");
        let missing = dir.join("missing");
        let write = |path: &Path| write_new(path, |file| file.write_all(b"PK\0\xff"));
        write(&original).unwrap();
        assert_eq!(fs::metadata(&original).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(write(&original).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        for (i, target) in [&original, &missing].into_iter().enumerate() {
            let link = dir.join(format!("link{i}"));
            symlink(target, &link).unwrap();
            assert_eq!(write(&link).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read_link(link).unwrap(), *target);
        }
        assert_eq!(fs::read(original).unwrap(), b"PK\0\xff");
        assert!(!missing.exists());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        fs::remove_dir_all(dir).unwrap();
    }
}
