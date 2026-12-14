//! Earendel's workspace security boundary (seam S2), ported from `scripts/developer_workspace.py`.
//!
//! "No model-provided command, environment, absolute path or compiler flag is accepted."
//!
//! Slice ported so far, each with parity proof against the Python implementation:
//! - [`paths::parts`]: workspace path validation (`Workspace._parts`).
//! - [`fsops`]: no-follow, directory-descriptor file operations (`_parent`, `_mkdir`, `_bytes`,
//!   `_atomic`).
//! - [`policy`]: SBPL policy text (`_policy`, `_shell_policy`, `_migration_policy`, `_quote`).
//! - [`ports`]: the run-scoped test-port lease (`_TestPorts`, `_local_addresses`).
//! - [`exec`]: `_execute` and `_environment` (spawn, rlimits, descriptors, drains, timeout,
//!   cancellation, outcome mapping).
//! - [`sweep`]: `_sweep` with `_working_directories`, `_program_path`, `_sandboxed`.
//! - [`probe`]: `_probe` (the canary run, without the workspace's cache).
//!
//! - [`workspace::Workspace`] (slice 3): the rest of `developer_workspace.py` — tool discovery,
//!   seal receipts, [`files`], [`leases`], [`runs`], [`artifacts`] (with byte-exact `zipfile`
//!   and `plistlib` output), [`observe`] and [`staging`] (against the [`staging::DataStore`]
//!   trait). Host helper processes go through [`host`].
//!
//! `unsafe` code lives only in [`ffi`].
#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod artifacts;
pub mod check_profile;
pub mod command_risk;
pub mod exec;
#[allow(unsafe_code)]
pub mod ffi;
pub mod fenced_shell;
pub mod files;
pub mod fsops;
pub mod hash_cache;
pub mod host;
pub mod leases;
pub mod live;
pub mod observe;
pub mod offline;
pub mod offline_html;
pub mod paths;
pub mod policy;
pub mod ports;
pub mod probe;
pub mod recipe;
pub mod registry_proxy;
pub mod runs;
pub mod sessions;
pub mod staging;
pub mod snapshot;
pub mod sweep;
pub mod terminal;
pub mod web;
pub mod toolchains;
pub mod workspace;
#[cfg(test)]
mod workspace_tests;
#[cfg(test)]
mod web_tests;

pub use workspace::{HostConfig, Workspace};

use std::fmt;

/// `MAX_FILE_BYTES = 128 * 1024`
pub const MAX_FILE_BYTES: usize = 128 * 1024;
/// `MAX_ARCHIVE_BYTES = 64 * 1024 * 1024`
pub const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
/// `TEST_PORT_COUNT = 3`: loopback ports a test run or run_command may listen on and connect to.
pub const TEST_PORT_COUNT: usize = 3;
/// `TEST_PORTS_ENV`: their numbers reach the program in this variable.
pub const TEST_PORTS_ENV: &str = "EARENDEL_TEST_PORTS";

/// Closed reasons suitable for job feedback without provider exception text
/// (`class WorkspaceError(ValueError)`). [`WorkspaceError::code`] is the Python message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceError {
    AmbiguousNodeTestScope,
    AppCopyFailed,
    AppNameUnavailable,
    AppNotPackaged,
    AppReceiptChanged,
    AppSigningFailed,
    ArchiveLimit,
    ArtifactChanged,
    BinarySource,
    CargoDisabledUntrustedBuildScripts,
    CommandNotAllowed,
    CommandPathOutsideProject,
    FileMissing,
    FileNotFound,
    FileTooLarge,
    InvalidAppName,
    InvalidAppReceipt,
    InvalidCommand,
    InvalidCommandDirectory,
    InvalidCommandInput,
    InvalidExecutable,
    InvalidExportReason,
    InvalidFileLimit,
    InvalidLoopbackLease,
    InvalidMigrationStage,
    InvalidTestPorts,
    InvalidText,
    LoopbackLeaseUnavailable,
    MemoryTooLarge,
    MissingBuiltProgram,
    MissingCodesign,
    MissingFfmpeg,
    MissingFfprobe,
    MissingMacosSdk,
    MissingNode,
    MissingNpm,
    MissingPython,
    MissingPythonSource,
    MissingRustc,
    MissingTests,
    NoPreviousVersion,
    /// A write onto an existing file that is not listed as a source and too large to keep as
    /// its previous version (review 2026-11-29: a bare file_too_large read as the new content).
    PreviousVersionTooLarge,
    NodeTestRequiresIsolationNone,
    PackageMirrorDownloading,
    PackageMirrorUnavailable,
    ProfilePathForbidden,
    RestrictedFile,
    ScreenPatternUnavailable,
    SourceCreationRequired,
    SourceLimit,
    WebCheckUnavailable,
    SourcesChanged,
    StaleAppBundle,
    TestPortsUnavailable,
    UnknownProfile,
    UnsafePath,
    UnsafeRoot,
    UnverifiedAppContent,
    UnverifiedArtifact,
    WorkspaceBusy,
}

impl WorkspaceError {
    /// Every reason, for the JSON boundary (`WorkspaceError::from_code`).
    pub const ALL: &'static [WorkspaceError] = &[
        WorkspaceError::AmbiguousNodeTestScope,
        WorkspaceError::AppCopyFailed,
        WorkspaceError::AppNameUnavailable,
        WorkspaceError::AppNotPackaged,
        WorkspaceError::AppReceiptChanged,
        WorkspaceError::AppSigningFailed,
        WorkspaceError::ArchiveLimit,
        WorkspaceError::ArtifactChanged,
        WorkspaceError::BinarySource,
        WorkspaceError::CargoDisabledUntrustedBuildScripts,
        WorkspaceError::CommandNotAllowed,
        WorkspaceError::CommandPathOutsideProject,
        WorkspaceError::FileMissing,
        WorkspaceError::FileNotFound,
        WorkspaceError::FileTooLarge,
        WorkspaceError::InvalidAppName,
        WorkspaceError::InvalidAppReceipt,
        WorkspaceError::InvalidCommand,
        WorkspaceError::InvalidCommandDirectory,
        WorkspaceError::InvalidCommandInput,
        WorkspaceError::InvalidExecutable,
        WorkspaceError::InvalidExportReason,
        WorkspaceError::InvalidFileLimit,
        WorkspaceError::InvalidLoopbackLease,
        WorkspaceError::InvalidMigrationStage,
        WorkspaceError::InvalidTestPorts,
        WorkspaceError::InvalidText,
        WorkspaceError::LoopbackLeaseUnavailable,
        WorkspaceError::MemoryTooLarge,
        WorkspaceError::MissingBuiltProgram,
        WorkspaceError::MissingCodesign,
        WorkspaceError::MissingFfmpeg,
        WorkspaceError::MissingFfprobe,
        WorkspaceError::MissingMacosSdk,
        WorkspaceError::MissingNode,
        WorkspaceError::MissingNpm,
        WorkspaceError::MissingPython,
        WorkspaceError::MissingPythonSource,
        WorkspaceError::MissingRustc,
        WorkspaceError::MissingTests,
        WorkspaceError::NoPreviousVersion,
        WorkspaceError::PreviousVersionTooLarge,
        WorkspaceError::NodeTestRequiresIsolationNone,
        WorkspaceError::PackageMirrorDownloading,
        WorkspaceError::PackageMirrorUnavailable,
        WorkspaceError::ProfilePathForbidden,
        WorkspaceError::RestrictedFile,
        WorkspaceError::ScreenPatternUnavailable,
        WorkspaceError::SourceCreationRequired,
        WorkspaceError::WebCheckUnavailable,
        WorkspaceError::SourceLimit,
        WorkspaceError::SourcesChanged,
        WorkspaceError::StaleAppBundle,
        WorkspaceError::TestPortsUnavailable,
        WorkspaceError::UnknownProfile,
        WorkspaceError::UnsafePath,
        WorkspaceError::UnsafeRoot,
        WorkspaceError::UnverifiedAppContent,
        WorkspaceError::UnverifiedArtifact,
        WorkspaceError::WorkspaceBusy,
    ];

    /// The exact `str(WorkspaceError)` of the Python implementation.
    pub fn code(self) -> &'static str {
        match self {
            WorkspaceError::AmbiguousNodeTestScope => "ambiguous_node_test_scope",
            WorkspaceError::AppCopyFailed => "app_copy_failed",
            WorkspaceError::AppNameUnavailable => "app_name_unavailable",
            WorkspaceError::AppNotPackaged => "app_not_packaged",
            WorkspaceError::AppReceiptChanged => "app_receipt_changed",
            WorkspaceError::AppSigningFailed => "app_signing_failed",
            WorkspaceError::ArchiveLimit => "archive_limit",
            WorkspaceError::ArtifactChanged => "artifact_changed",
            WorkspaceError::BinarySource => "binary_source",
            WorkspaceError::CargoDisabledUntrustedBuildScripts => {
                "cargo_disabled_untrusted_build_scripts"
            }
            WorkspaceError::CommandNotAllowed => "command_not_allowed",
            WorkspaceError::CommandPathOutsideProject => "command_path_outside_project",
            WorkspaceError::FileMissing => "file_missing",
            WorkspaceError::FileNotFound => "file_not_found",
            WorkspaceError::FileTooLarge => "file_too_large",
            WorkspaceError::InvalidAppName => "invalid_app_name",
            WorkspaceError::InvalidAppReceipt => "invalid_app_receipt",
            WorkspaceError::InvalidCommand => "invalid_command",
            WorkspaceError::InvalidCommandDirectory => "invalid_command_directory",
            WorkspaceError::InvalidCommandInput => "invalid_command_input",
            WorkspaceError::InvalidExecutable => "invalid_executable",
            WorkspaceError::InvalidExportReason => "invalid_export_reason",
            WorkspaceError::InvalidFileLimit => "invalid_file_limit",
            WorkspaceError::InvalidLoopbackLease => "invalid_loopback_lease",
            WorkspaceError::InvalidMigrationStage => "invalid_migration_stage",
            WorkspaceError::InvalidTestPorts => "invalid_test_ports",
            WorkspaceError::InvalidText => "invalid_text",
            WorkspaceError::LoopbackLeaseUnavailable => "loopback_lease_unavailable",
            WorkspaceError::MemoryTooLarge => "memory_too_large",
            WorkspaceError::MissingBuiltProgram => "missing_built_program",
            WorkspaceError::MissingCodesign => "missing_codesign",
            WorkspaceError::MissingFfmpeg => "missing_ffmpeg",
            WorkspaceError::MissingFfprobe => "missing_ffprobe",
            WorkspaceError::MissingMacosSdk => "missing_macos_sdk",
            WorkspaceError::MissingNode => "missing_node",
            WorkspaceError::MissingNpm => "missing_npm",
            WorkspaceError::MissingPython => "missing_python",
            WorkspaceError::MissingPythonSource => "missing_python_source",
            WorkspaceError::MissingRustc => "missing_rustc",
            WorkspaceError::MissingTests => "missing_tests",
            WorkspaceError::NoPreviousVersion => "no_previous_version",
            WorkspaceError::PreviousVersionTooLarge => "previous_version_too_large",
            WorkspaceError::NodeTestRequiresIsolationNone => "node_test_requires_isolation_none",
            WorkspaceError::ProfilePathForbidden => "profile_path_forbidden",
            WorkspaceError::RestrictedFile => "restricted_file",
            WorkspaceError::ScreenPatternUnavailable => "screen_pattern_unavailable",
            WorkspaceError::WebCheckUnavailable => "web_check_unavailable",
            WorkspaceError::PackageMirrorDownloading => "package_mirror_downloading",
            WorkspaceError::PackageMirrorUnavailable => "package_mirror_unavailable",
            WorkspaceError::SourceCreationRequired => "source_creation_required",
            WorkspaceError::SourceLimit => "source_limit",
            WorkspaceError::SourcesChanged => "sources_changed",
            WorkspaceError::StaleAppBundle => "stale_app_bundle",
            WorkspaceError::TestPortsUnavailable => "test_ports_unavailable",
            WorkspaceError::UnknownProfile => "unknown_profile",
            WorkspaceError::UnsafePath => "unsafe_path",
            WorkspaceError::UnsafeRoot => "unsafe_root",
            WorkspaceError::UnverifiedAppContent => "unverified_app_content",
            WorkspaceError::UnverifiedArtifact => "unverified_artifact",
            WorkspaceError::WorkspaceBusy => "workspace_busy",
        }
    }

    /// The reason whose Python message is `code`.
    pub fn from_code(code: &str) -> Option<WorkspaceError> {
        Self::ALL.iter().copied().find(|error| error.code() == code)
    }
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for WorkspaceError {}
