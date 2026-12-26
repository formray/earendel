//! Verified artifacts and exports: `_check_artifact`, `_record_artifact`, `_invalidate_artifacts`,
//! `_check_app`, `package_app` (ad-hoc signing), `copy_app_to`, `artifacts`, `export_zip`,
//! `export_source_zip`, and the byte-exact `plistlib.dumps` / `zipfile` output they need.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::exec::uuid4_hex;
use crate::files::is_symlink;
use crate::host::HostError;
use crate::workspace::{digest, executable_file, Error, Kind, Marker, Result, Row, Workspace};
use crate::{WorkspaceError, MAX_ARCHIVE_BYTES};

/// Chat inputs remain usable by the project, but are never automatic exports.
/// Match just the reserved top-level staging directory, not similarly named files.
pub fn is_chat_input(path: &str) -> bool {
    path.split_once('/').and_then(|(first, _)| first.strip_prefix("earendel-inputs-"))
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Only compare bounded, regular files. The archive is never extracted or forwarded.
fn project_copy<'a>(bytes: &[u8], rows: impl Iterator<Item = &'a Row>, limit: usize) -> bool {
    use std::{collections::BTreeMap, io::{Cursor, Read}};
    let mut expected: BTreeMap<_, _> = rows.map(|r| (r.path.as_str(), r)).collect();
    if expected.values().all(|r| r.kind == Kind::Artifact)
        || expected.values().map(|r| r.bytes).sum::<u64>() > limit as u64 { return false; }
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    let mut prefix = None;
    for i in 0..zip.len() {
        let Ok(member) = zip.by_index(i) else { return false };
        if member.is_dir() { continue; }
        if !matches!(member.unix_mode().unwrap_or(0) & 0o170000, 0 | 0o100000) { return false; }
        let name = member.name();
        let (directory, path) = if expected.contains_key(name) {
            ("", name)
        } else {
            let Some(pair) = name.split_once('/') else { return false };
            if pair.0.is_empty() || pair.0 == "." || pair.0 == ".." { return false; }
            pair
        };
        if prefix.get_or_insert_with(|| directory.to_owned()) != directory { return false; }
        let Some(row) = expected.remove(path) else { return false };
        if member.size() != row.bytes { return false; }
        let mut content = Vec::new();
        if member.take(row.bytes + 1).read_to_end(&mut content).is_err() || digest(&content) != row.sha256 { return false; }
    }
    // The host can seal a native build after the program created its ZIP.
    // The canonical export retains it. No workspace asset may be missing.
    expected.values().all(|r| r.kind == Kind::Artifact)
}

/// The Mach-O magics `_record_artifact` and `package_app` accept.
const MACHO: &[[u8; 4]] = &[
    [0xcf, 0xfa, 0xed, 0xfe],
    [0xfe, 0xed, 0xfa, 0xcf],
    [0xca, 0xfe, 0xba, 0xbe],
];

fn is_macho(payload: &[u8]) -> bool {
    payload.len() >= 4 && MACHO.iter().any(|magic| payload[..4] == magic[..])
}

/// `re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9 _-]{0,63}', name)`
fn valid_app_name(name: &str) -> bool {
    pycompat::pyre!(r"[A-Za-z0-9][A-Za-z0-9 _-]{0,63}").is_fullmatch(name)
}

/// `json.dumps(value, sort_keys=True, separators=(',', ':')).encode()`
fn compact_sorted(value: &Value) -> Vec<u8> {
    pycompat::json::Dumps::new()
        .sorted(true)
        .compact()
        .dumps(value)
        .into_bytes()
}

/// What `package_app` returns: `{'path', 'executable', 'bytes', 'sha256', 'files'}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packaged {
    pub path: String,
    pub executable: String,
    pub bytes: u64,
    pub sha256: String,
    pub files: Vec<Row>,
}

impl Packaged {
    pub fn to_json(&self) -> Value {
        json!({"path": self.path, "executable": self.executable, "bytes": self.bytes, "sha256": self.sha256,
               "files": self.files.iter().map(Row::to_json).collect::<Vec<_>>()})
    }
}

/// What `export_source_zip` returns: `{'payload', 'sha256', 'sources'}` (sources without kind).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceExport {
    pub payload: Vec<u8>,
    pub sha256: String,
    /// `{'path', 'bytes', 'sha256'}` per exported source.
    pub sources: Vec<(String, u64, String)>,
}

impl Workspace {
    /// `_check_artifact(relative, retired)`: the bytes of a verified (or, when `retired`, a
    /// formerly sealed) artifact, unchanged since it was recorded.
    pub(crate) fn check_artifact(&self, relative: &str, retired: bool) -> Result<Vec<u8>> {
        let previous = match self.verified.get(relative) {
            Some(row) => Some(row.clone()),
            None if retired => self.retired_app_files.get(relative).cloned(),
            None => None,
        };
        let Some(previous) = previous else {
            return Err(WorkspaceError::UnverifiedArtifact.into());
        };
        let payload = self.root.bytes(relative, true, MAX_ARCHIVE_BYTES)?;
        let info = self.root.path().join(relative).symlink_metadata()?;
        if digest(&payload) != previous.sha256
            || (previous.executable && info.mode() & 0o100 == 0)
            || previous
                .mode
                .is_some_and(|mode| info.mode() & 0o7777 != mode)
        {
            return Err(WorkspaceError::ArtifactChanged.into());
        }
        Ok(payload)
    }

    /// `_record_artifact(relative)`: a freshly built executable Mach-O becomes verified. Public for
    /// the parity helper (Python tests call `_record_artifact` directly); it refuses anything that
    /// is not an executable Mach-O inside the workspace, as the run path does.
    pub fn record_artifact(&mut self, relative: &str) -> Result<()> {
        let payload = self.root.bytes(relative, true, MAX_ARCHIVE_BYTES)?;
        let info = self.root.path().join(relative).symlink_metadata()?;
        if info.mode() & 0o100 == 0 || !is_macho(&payload) {
            return Err(WorkspaceError::InvalidExecutable.into());
        }
        self.verified.insert(
            relative.to_owned(),
            Row {
                path: relative.to_owned(),
                bytes: payload.len() as u64,
                sha256: digest(&payload),
                kind: Kind::Artifact,
                executable: true,
                mode: None,
            },
        );
        Ok(())
    }

    /// `_invalidate_artifacts()`: sealed app files move to the retired set; nothing stays verified.
    /// What was built from the sources is no longer current: a run outside this workspace (a job's
    /// command on a [`Workspace::command_runner`] twin) changed them.
    pub fn forget_built(&mut self) {
        self.invalidate_artifacts();
    }

    pub(crate) fn invalidate_artifacts(&mut self) {
        let sealed: Vec<(String, Row)> = self
            .verified
            .iter()
            .filter(|(path, row)| path.contains(".app/Contents/") && row.mode.is_some())
            .map(|(p, r)| (p.clone(), r.clone()))
            .collect();
        for (path, row) in sealed {
            self.retired_app_files.insert(path, row);
        }
        self.verified.clear();
    }

    /// `_check_app(relative, retired)`: the bundle holds exactly its three sealed files.
    pub(crate) fn check_app(&self, relative: &str, retired: bool) -> Result<Vec<String>> {
        let name =
            crate::paths::py_stem(relative.rsplit('/').next().unwrap_or(relative)).to_owned();
        let files = vec![
            format!("{relative}/Contents/MacOS/{name}"),
            format!("{relative}/Contents/Info.plist"),
            format!("{relative}/Contents/_CodeSignature/CodeResources"),
        ];
        let directories = [
            relative.to_owned(),
            format!("{relative}/Contents"),
            format!("{relative}/Contents/MacOS"),
            format!("{relative}/Contents/_CodeSignature"),
        ];
        let app = self.root.path().join(relative);
        if is_symlink(&app) || !app.is_dir() {
            return Err(WorkspaceError::UnsafePath.into());
        }
        // os.walk(app, followlinks=False): every entry below must be one of the allowed ones.
        let mut pending = vec![app];
        while let Some(directory) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&directory) else {
                continue;
            };
            let mut children = Vec::new();
            for entry in entries {
                let Ok(entry) = entry else { break };
                let candidate = entry.path();
                let Ok(inside) = candidate.strip_prefix(self.root.path()) else {
                    return Err(WorkspaceError::UnverifiedAppContent.into());
                };
                let inside = inside.to_string_lossy().into_owned();
                if is_symlink(&candidate)
                    || !(directories.contains(&inside) || files.contains(&inside))
                {
                    return Err(WorkspaceError::UnverifiedAppContent.into());
                }
                if candidate.is_dir() {
                    children.push(candidate);
                }
            }
            pending.extend(children.into_iter().rev());
        }
        for path in &files {
            self.check_artifact(path, retired)?;
        }
        Ok(files)
    }

    /// `package_app(name)`: seal a verified Mach-O using fixed host tooling; never execute its code.
    pub fn package_app(&mut self, name: &str) -> Result<Packaged> {
        self.package_executable(name, "build/app", None)
    }

    pub(crate) fn package_executable(&mut self, name: &str, executable: &str, cancel: Option<&crate::exec::Event>) -> Result<Packaged> {
        if !valid_app_name(name) {
            return Err(WorkspaceError::InvalidAppName.into());
        }
        if self.busy() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        let payload = self.check_artifact(executable, false)?;
        if self.read_seal_receipt()? != self.seal_receipt {
            return Err(WorkspaceError::AppReceiptChanged.into());
        }
        if !executable_file("/usr/bin/codesign") {
            return Err(WorkspaceError::MissingCodesign.into());
        }
        let relative = format!("build/{name}.app");
        let binary = format!("{relative}/Contents/MacOS/{name}");
        let info = format!("{relative}/Contents/Info.plist");
        let resources = format!("{relative}/Contents/_CodeSignature/CodeResources");
        let app_root = self.root.path().join(&relative);
        if app_root.exists() || is_symlink(&app_root) {
            self.check_app(&relative, true)?;
        }
        let display = if cancel.is_some() { name.strip_suffix(" - Earendel").unwrap_or(name) } else { name };
        let identifier = digest(&compact_sorted(&json!([self.root_text, display])));
        let plist = plist_xml(&[
            ("CFBundleName", Plist::Text(display)),
            ("CFBundleDisplayName", Plist::Text(display)),
            ("CFBundleExecutable", Plist::Text(name)),
            (
                "CFBundleIdentifier",
                Plist::Text(&format!("org.earendel.project.{}", &identifier[..16])),
            ),
            ("CFBundlePackageType", Plist::Text("APPL")),
            ("CFBundleVersion", Plist::Text("1")),
            ("CFBundleShortVersionString", Plist::Text("1.0")),
            ("LSMinimumSystemVersion", Plist::Text("11.0")),
            ("NSHighResolutionCapable", Plist::Bool(true)),
        ]);
        let private_relative = format!(".earendel-tmp/package-{}", uuid4_hex());
        self.root.mkdir(&private_relative)?;
        let private = self.root.path().join(&private_relative);
        let staged = private.join(format!("{name}.app"));
        let staged_relative = format!("{private_relative}/{name}.app");
        let backup = private.join("previous.app");
        let mut receipt_written = false;
        let mut promoted = false;
        let mut marker = None;
        let attempt = (|| -> Result<()> {
            self.root.atomic(
                &format!("{staged_relative}/Contents/MacOS/{name}"),
                &payload,
                true,
                0o755,
            )?;
            self.root.atomic(
                &format!("{staged_relative}/Contents/Info.plist"),
                &plist,
                true,
                0o644,
            )?;
            let home = private.to_string_lossy().into_owned();
            let environment = [
                ("PATH", "/usr/bin:/bin"),
                ("HOME", home.as_str()),
                ("TMPDIR", home.as_str()),
            ];
            let staged_text = staged.to_string_lossy().into_owned();
            for argv in [
                vec![
                    "/usr/bin/codesign",
                    "--force",
                    "--sign",
                    "-",
                    staged_text.as_str(),
                ],
                vec![
                    "/usr/bin/codesign",
                    "--verify",
                    "--strict",
                    staged_text.as_str(),
                ],
            ] {
                let result = self
                    .host_run(&argv, Some(&environment), Duration::from_secs(15))
                    .map_err(host_error)?;
                if result.code != 0 {
                    return Err(WorkspaceError::AppSigningFailed.into());
                }
            }
            let mut sealed = Vec::new();
            for (final_path, local, mode) in [
                (
                    &binary,
                    format!("{staged_relative}/Contents/MacOS/{name}"),
                    0o755u32,
                ),
                (
                    &info,
                    format!("{staged_relative}/Contents/Info.plist"),
                    0o644,
                ),
                (
                    &resources,
                    format!("{staged_relative}/Contents/_CodeSignature/CodeResources"),
                    0o644,
                ),
            ] {
                let content = self.root.bytes(&local, true, MAX_ARCHIVE_BYTES)?;
                if *final_path == binary && !is_macho(&content) {
                    return Err(WorkspaceError::InvalidExecutable.into());
                }
                std::fs::set_permissions(
                    self.root.path().join(&local),
                    std::fs::Permissions::from_mode(mode),
                )?;
                sealed.push(Row {
                    path: final_path.clone(),
                    bytes: content.len() as u64,
                    sha256: digest(&content),
                    kind: Kind::Artifact,
                    executable: mode == 0o755,
                    mode: Some(mode),
                });
            }
            if self.check_artifact(executable, false)? != payload {
                return Err(WorkspaceError::ArtifactChanged.into());
            }
            let packaged = Marker {
                executable: binary.clone(),
                info: info.clone(),
                path: relative.clone(),
                build_sha256: digest(&payload),
            };
            let mut receipt_files = self.retired_app_files.clone();
            for (path, row) in self.verified.iter() {
                if path.contains(".app/Contents/") && row.mode.is_some() {
                    receipt_files.insert(path.clone(), row.clone());
                }
            }
            for row in &sealed {
                receipt_files.insert(row.path.clone(), row.clone());
            }
            let mut keys: Vec<&String> = receipt_files.keys().collect();
            keys.sort();
            let files: Vec<Value> = keys
                .iter()
                .filter_map(|k| receipt_files.get(k))
                .map(Row::to_json)
                .collect();
            let receipt = compact_sorted(
                &json!({"version": 1, "root": self.root_text, "files": files, "packaged": packaged.to_json()}),
            );
            self.validate_seal_receipt(&receipt)?;
            if cancel.is_some_and(crate::exec::Event::is_set) {
                return Err(Error::Aborted);
            }
            // Persist before replacing old bytes. Interrupted promotion fails closed.
            self.atomic_checked(".earendel/app-seals.json", &receipt, true, 0o600)?;
            receipt_written = true;
            if app_root.exists() {
                self.check_app(&relative, true)?;
                self.rename(&app_root, &backup)?;
            }
            if let Err(error) = self.rename(&staged, &app_root) {
                if backup.exists() {
                    self.rename(&backup, &app_root)?;
                }
                return Err(error);
            }
            promoted = true;
            for row in sealed {
                self.verified.insert(row.path.clone(), row);
            }
            self.seal_receipt = Some(receipt);
            marker = Some(packaged);
            Ok(())
        })();
        let attempt = attempt.map_err(|error| match error {
            Error::Os(_) | Error::Timeout => Error::Workspace(WorkspaceError::AppSigningFailed),
            other => other,
        });
        if receipt_written && !promoted {
            let previous = self.seal_receipt.clone();
            self.restore_seal_receipt(previous.as_deref())?;
        }
        // A failed restore must retain the previous verified bundle for recovery.
        if promoted || !backup.exists() {
            let _ = std::fs::remove_dir_all(&private);
        }
        attempt?;
        self.packaged_app = marker;
        let rows: Vec<Row> = [&binary, &info, &resources]
            .iter()
            .filter_map(|path| self.verified.get(path).cloned())
            .collect();
        let sha256 = digest(&compact_sorted(&Value::Array(
            rows.iter().map(Row::to_json).collect(),
        )));
        Ok(Packaged {
            path: relative,
            executable: binary,
            bytes: rows.iter().map(|r| r.bytes).sum(),
            sha256,
            files: rows,
        })
    }

    /// `copy_app_to(directory, name)`: copy the sealed app bundle to a user folder (the Desktop)
    /// under a free name.
    pub fn copy_app_to(&mut self, directory: &Path, name: &str) -> Result<PathBuf> {
        if !valid_app_name(name) {
            return Err(WorkspaceError::InvalidAppName.into());
        }
        if self.busy() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        let Some(packaged) = self.packaged_app.clone() else {
            return Err(WorkspaceError::AppNotPackaged.into());
        };
        let files = self.check_app(&packaged.path, false)?;
        if is_symlink(directory) || !directory.is_dir() {
            return Err(WorkspaceError::UnsafePath.into());
        }
        let folder = crate::policy::PyPath::new(&directory.to_string_lossy());
        let target = (1..100)
            .map(|index| {
                PathBuf::from(
                    folder
                        .join(&if index == 1 {
                            format!("{name}.app")
                        } else {
                            format!("{name} {index}.app")
                        })
                        .as_string(),
                )
            })
            .find(|candidate| !candidate.exists() && !is_symlink(candidate))
            .ok_or(Error::Workspace(WorkspaceError::AppNameUnavailable))?;
        // D10 (security review L2, stricter than Python): `ditto` copies by path, and `build/` is
        // writable by sandboxed code, so a leftover could swap the bundle between the check and the
        // copy for another one that still passes `codesign --verify` (model code may run codesign).
        // The copy is made from the verified bytes instead: read without following links, checked
        // against the seal, staged in `.earendel/` (write-denied to every profile) with the sealed
        // modes, and copied from there.
        let stage_relative = format!(".earendel/app-copy-{}", uuid4_hex());
        let bundle = packaged
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&packaged.path)
            .to_owned();
        let staged = (|| -> Result<()> {
            for file in &files {
                let row = self
                    .verified
                    .get(file)
                    .cloned()
                    .ok_or(Error::Workspace(WorkspaceError::UnverifiedArtifact))?;
                let content = self.root.bytes(file, true, MAX_ARCHIVE_BYTES)?;
                if digest(&content) != row.sha256 {
                    return Err(WorkspaceError::ArtifactChanged.into());
                }
                let inside = &file[packaged.path.len()..];
                let mode = row
                    .mode
                    .unwrap_or(if row.executable { 0o755 } else { 0o644 });
                self.root.atomic(
                    &format!("{stage_relative}/{bundle}{inside}"),
                    &content,
                    true,
                    mode,
                )?;
                std::fs::set_permissions(
                    self.root
                        .path()
                        .join(format!("{stage_relative}/{bundle}{inside}")),
                    std::fs::Permissions::from_mode(mode),
                )?;
            }
            Ok(())
        })();
        let stage = self.root.path().join(&stage_relative);
        if let Err(error) = staged {
            let _ = std::fs::remove_dir_all(&stage);
            return Err(error);
        }
        let source = self.path_of(&format!("{stage_relative}/{bundle}"));
        let target_text = target.to_string_lossy().into_owned();
        for argv in [
            vec!["/usr/bin/ditto", source.as_str(), target_text.as_str()],
            vec![
                "/usr/bin/codesign",
                "--verify",
                "--strict",
                target_text.as_str(),
            ],
        ] {
            let ok = matches!(self.host_run(&argv, Some(&[("PATH", "/usr/bin:/bin")]), Duration::from_secs(30)), Ok(result) if result.code == 0);
            if !ok {
                let _ = std::fs::remove_dir_all(&target);
                let _ = std::fs::remove_dir_all(&stage);
                return Err(WorkspaceError::AppCopyFailed.into());
            }
        }
        let _ = std::fs::remove_dir_all(&stage);
        Ok(target)
    }

    /// `artifacts()`: the sources plus every verified artifact (re-checked), in path order.
    pub fn artifacts(&self) -> Result<Vec<Row>> {
        let mut rows = self.sources()?;
        let mut verified: Vec<&String> = self.verified.keys().collect();
        verified.sort();
        for relative in verified {
            self.check_artifact(relative, false)?;
            rows.extend(self.verified.get(relative).cloned());
        }
        Ok(rows)
    }

    /// Room for build/app after the project's sources and already sealed members. Account for
    /// both ZIP headers (30 + 46 bytes plus the name twice), the 22-byte end record and deflate's
    /// worst-case expansion. The exporter still checks the final bytes after any HTML embedding.
    pub(crate) fn build_export_budget(&self, sources: &[Row]) -> usize {
        let overhead = |name: &str| 76 + 2 * name.len();
        let limit = self.limits().2;
        let mut room = limit.saturating_sub(22 + overhead("build/app"));
        for row in sources.iter().chain(self.verified.iter().filter(|(p, _)| *p != "build/app").map(|(_, r)| r)) {
            room = room.saturating_sub(overhead(&row.path));
            room = room.saturating_sub(crate::ffi::deflate_bound(row.bytes as usize));
        }
        room.saturating_sub(crate::ffi::deflate_bound(room) - room)
    }

    /// `export_zip()`: the sources and verified artifacts as a deterministic ZIP.
    pub fn export_zip(&self) -> Result<Vec<u8>> {
        self.export_project_zip(None).map(|(bytes, _)| bytes)
    }

    /// Build the host's canonical archive. Omit a job-created delivery ZIP only if its
    /// contents exactly duplicate the project's files, optionally under one folder.
    /// Host-verified build artifacts are also included in the canonical export.
    pub fn export_project_zip(&self, declared: Option<(&str, &str)>) -> Result<(Vec<u8>, bool)> {
        if self.busy() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        let mut rows = self.artifacts()?;
        let (_, _, max_archive) = self.limits();
        let mut others = self.other_files()?;
        rows.retain(|row| !is_chat_input(&row.path));
        others.retain(|row| !is_chat_input(&row.path));
        let matched = declared.is_some_and(|(path, hash)| {
            let all = rows.iter().chain(&others);
            let Some(copy) = all.clone().find(|row| row.path == path && row.sha256 == hash) else { return false };
            if copy.bytes > max_archive as u64 { return false; }
            let Ok(bytes) = self.root.bytes(path, self.named(path).unwrap_or(false), max_archive) else { return false };
            digest(&bytes) == hash && project_copy(&bytes, all.filter(|r| r.path != path), max_archive)
        });
        if let Some((path, _)) = declared.filter(|_| matched) {
            rows.retain(|row| row.path != path);
            others.retain(|row| row.path != path);
        }
        if rows.iter().map(|r| r.bytes).sum::<u64>() > max_archive as u64 {
            return Err(WorkspaceError::ArchiveLimit.into());
        }
        // What a command left that is no source (a chart, a table past the size of a source) is
        // part of the delivery too: each one that still fits goes in, smallest first.
        others.sort_by(|a, b| a.bytes.cmp(&b.bytes).then(a.path.cmp(&b.path)));
        let mut total: u64 = rows.iter().map(|r| r.bytes).sum();
        for row in others.into_iter().filter(|row| row.sha256.len() == 64) {
            if total + row.bytes <= max_archive as u64 {
                total += row.bytes;
                rows.push(row);
            }
        }
        let mut archive = ZipWriter::default();
        let mut remaining = max_archive;
        for row in &rows {
            // Each file read back by its level's rule ([`Workspace::named`]): at the open level the
            // listing holds hidden names (`.util.py`) the fenced rule refuses.
            let internal = row.kind == Kind::Artifact || self.named(&row.path)?;
            let (payload, executable) = self.root.bytes_with_executable(&row.path, internal, MAX_ARCHIVE_BYTES)?;
            if digest(&payload) != row.sha256 {
                return Err(WorkspaceError::ArtifactChanged.into());
            }
            let payload = crate::offline_html::package(&row.path, payload, remaining).map_err(|_| WorkspaceError::ArchiveLimit)?;
            remaining -= payload.len();
            archive.add(
                &row.path,
                &payload,
                if row.executable || (row.kind != Kind::Artifact && executable) { 0o755 } else { 0o644 },
            )?;
        }
        let value = archive.finish();
        if value.len() > max_archive {
            return Err(WorkspaceError::ArchiveLimit.into());
        }
        Ok((value, matched))
    }

    /// `export_source_zip(reason)`: export incomplete admitted sources, never verified build
    /// artifacts.
    pub fn export_source_zip(&self, reason: &str) -> Result<SourceExport> {
        if !pycompat::pyre!(r"[a-z][a-z0-9_]{0,63}").is_fullmatch(reason) {
            return Err(WorkspaceError::InvalidExportReason.into());
        }
        if self.busy() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        let before = self.sources()?;
        let mut sources = Vec::new();
        let mut contents = Vec::new();
        let (_, _, max_archive) = self.limits();
        for row in &before {
            if is_chat_input(&row.path) {
                continue;
            }
            if row
                .path
                .split('/')
                .any(|part| pycompat::text::lower(part).ends_with(".app"))
            {
                continue;
            }
            #[cfg(test)]
            {
                let hook = self
                    .hooks
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .read
                    .take();
                if let Some(mut hook) = hook {
                    hook(&row.path);
                    self.hooks.lock().unwrap_or_else(|e| e.into_inner()).read = Some(hook);
                }
            }
            let payload = self.source_bytes(&row.path)?;
            if payload.len() as u64 != row.bytes || digest(&payload) != row.sha256 {
                return Err(WorkspaceError::SourcesChanged.into());
            }
            sources.push((row.path.clone(), row.bytes, row.sha256.clone()));
            contents.push(payload);
        }
        let has_source = sources
            .iter()
            .zip(&contents)
            .any(|((path, _, _), payload)| {
                path != "earendel_macos.rs"
                    && !pycompat::text::strip(&String::from_utf8_lossy(payload)).is_empty()
            });
        if !has_source {
            return Err(WorkspaceError::SourceCreationRequired.into());
        }
        let listed: Vec<Value> = sources
            .iter()
            .map(|(path, bytes, sha)| json!({"path": path, "bytes": bytes, "sha256": sha}))
            .collect();
        let report = compact_sorted(
            &json!({"incomplete": true, "reason": reason, "verification": "incomplete", "verified_build": false, "sources": listed}),
        );
        if sources.iter().map(|(_, b, _)| *b).sum::<u64>() + report.len() as u64
            > max_archive as u64
        {
            return Err(WorkspaceError::ArchiveLimit.into());
        }
        let mut archive = ZipWriter::default();
        // The pages leave as the verified export does (pinned scripts inside): opened from disk,
        // an incomplete page still runs (lavori-veloci 2026-11-24: THREE undefined). The report
        // lists the authored sources' hashes.
        let mut remaining = max_archive.saturating_sub(report.len());
        for ((path, _, _), payload) in sources.iter().zip(&contents) {
            let packaged = crate::offline_html::package(path, payload.clone(), remaining).map_err(|_| WorkspaceError::ArchiveLimit)?;
            remaining = remaining.saturating_sub(packaged.len());
            archive.add(&format!("sources/{path}"), &packaged, 0o644)?;
        }
        archive.add("earendel-report.json", &report, 0o644)?;
        let value = archive.finish();
        if value.len() > max_archive {
            return Err(WorkspaceError::ArchiveLimit.into());
        }
        if self.sources()? != before {
            return Err(WorkspaceError::SourcesChanged.into());
        }
        Ok(SourceExport {
            sha256: digest(&value),
            payload: value,
            sources,
        })
    }
}

fn host_error(error: HostError) -> Error {
    match error {
        HostError::Os(errno) => Error::Os(errno),
        HostError::Value => Error::Value,
        HostError::Timeout => Error::Timeout,
    }
}

// ---------------------------------------------------------------------------------------------
// plistlib.dumps

/// A plist value of the bundle's Info.plist.
pub enum Plist<'a> {
    Text(&'a str),
    Bool(bool),
}

/// `xml.sax.saxutils`-style escaping plistlib applies to strings (`&`, `<`, `>`); `\r\n` and
/// `\r` become `\n`.
fn plist_escape(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `plistlib.dumps(dict)` (FMT_XML, sort_keys=True) for a flat dict of strings and booleans.
pub fn plist_xml(entries: &[(&str, Plist<'_>)]) -> Vec<u8> {
    let mut sorted: Vec<&(&str, Plist<'_>)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n",
    );
    for (key, value) in sorted {
        out.push_str(&format!("\t<key>{}</key>\n", plist_escape(key)));
        match value {
            Plist::Text(text) => {
                out.push_str(&format!("\t<string>{}</string>\n", plist_escape(text)))
            }
            Plist::Bool(true) => out.push_str("\t<true/>\n"),
            Plist::Bool(false) => out.push_str("\t<false/>\n"),
        }
    }
    out.push_str("</dict>\n</plist>\n");
    out.into_bytes()
}

// ---------------------------------------------------------------------------------------------
// zipfile

/// CRC-32 (IEEE, reflected), as `zlib.crc32`.
pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::LazyLock<[u32; 256]> = std::sync::LazyLock::new(|| {
        let mut table = [0u32; 256];
        for (index, slot) in table.iter_mut().enumerate() {
            let mut value = index as u32;
            for _ in 0..8 {
                value = if value & 1 != 0 {
                    0xedb8_8320 ^ (value >> 1)
                } else {
                    value >> 1
                };
            }
            *slot = value;
        }
        table
    });
    let mut crc = !0u32;
    for byte in data {
        crc = TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

struct Entry {
    name: Vec<u8>,
    flags: u16,
    crc: u32,
    compressed: u32,
    size: u32,
    offset: u32,
    external: u32,
}

/// The archive `zipfile.ZipFile(BytesIO(), 'w', ZIP_DEFLATED)` writes for `writestr(ZipInfo(name),
/// data)` members with `create_system = 3`, `external_attr = (S_IFREG | mode) << 16` and the
/// default date (1980-01-01 00:00:00): local header (version 20, sizes and CRC rewritten after
/// compression, no data descriptor), raw deflate from the system zlib, central directory with
/// `create_version` 20, and the end record. UTF-8 names that are not ASCII set flag 0x800.
/// Members and offsets stay below 4 GiB, so no ZIP64 records appear (the exports are capped at
/// 64 MiB).
#[derive(Default)]
pub struct ZipWriter {
    out: Vec<u8>,
    entries: Vec<Entry>,
}

const DOS_DATE: u16 = 1 << 5 | 1; // (1980 - 1980) << 9 | 1 << 5 | 1
const DOS_TIME: u16 = 0;

impl ZipWriter {
    pub fn add(&mut self, name: &str, data: &[u8], mode: u32) -> Result<()> {
        let compressed = crate::ffi::raw_deflate(data)?;
        let flags: u16 = if name.is_ascii() { 0 } else { 0x800 };
        let entry = Entry {
            name: name.as_bytes().to_vec(),
            flags,
            crc: crc32(data),
            compressed: compressed.len() as u32,
            size: data.len() as u32,
            offset: self.out.len() as u32,
            external: (0o100000 | mode) << 16,
        };
        let out = &mut self.out;
        out.extend_from_slice(b"PK\x03\x04");
        // struct "<4s2B4HL2L2H": extract_version (20) and reserved (0) are one byte each.
        out.push(20);
        out.push(0);
        out.extend_from_slice(&entry.flags.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes()); // ZIP_DEFLATED
        out.extend_from_slice(&DOS_TIME.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&entry.crc.to_le_bytes());
        out.extend_from_slice(&entry.compressed.to_le_bytes());
        out.extend_from_slice(&entry.size.to_le_bytes());
        out.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(&entry.name);
        out.extend_from_slice(&compressed);
        self.entries.push(entry);
        Ok(())
    }

    pub fn finish(mut self) -> Vec<u8> {
        let start = self.out.len() as u32;
        for entry in &self.entries {
            let out = &mut self.out;
            out.extend_from_slice(b"PK\x01\x02");
            out.push(20); // create_version
            out.push(3); // create_system (Unix)
            out.push(20); // extract_version
            out.push(0); // reserved
            out.extend_from_slice(&entry.flags.to_le_bytes());
            out.extend_from_slice(&8u16.to_le_bytes());
            out.extend_from_slice(&DOS_TIME.to_le_bytes());
            out.extend_from_slice(&DOS_DATE.to_le_bytes());
            out.extend_from_slice(&entry.crc.to_le_bytes());
            out.extend_from_slice(&entry.compressed.to_le_bytes());
            out.extend_from_slice(&entry.size.to_le_bytes());
            out.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra
            out.extend_from_slice(&0u16.to_le_bytes()); // comment
            out.extend_from_slice(&0u16.to_le_bytes()); // disk number start
            out.extend_from_slice(&0u16.to_le_bytes()); // internal_attr
            out.extend_from_slice(&entry.external.to_le_bytes());
            out.extend_from_slice(&entry.offset.to_le_bytes());
            out.extend_from_slice(&entry.name);
        }
        let size = self.out.len() as u32 - start;
        let count = self.entries.len() as u16;
        let out = &mut self.out;
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment length
        self.out
    }
}
