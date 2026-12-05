//! Copies of project files and trees that cost nothing where the volume can clone.
//!
//! On APFS, `clonefile(2)` makes a copy-on-write clone: the new file or tree shares the data
//! blocks of the original until one side is written. A job's starting snapshot
//! (`Root::clone_tree`, one clone of the project folder's top entries), its undo copies
//! (`Root::clone_file`) and a builder's isolated copy at the open level are made this way.
//!
//! The platform seam is `crate::ffi`'s `clonefile`, `fclonefileat` and `clonefileat`: they return
//! `ENOTSUP` where the platform cannot clone, and every caller then copies bytes as before (the
//! journal's per-file blob copy, the builder's per-file copy). Another platform (Windows: ReFS block
//! cloning) supplies those three functions. Links are never followed: a link is cloned as a link.

/// How a copy was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// A copy-on-write clone: no data was copied.
    Cloned,
    /// The bytes were copied.
    Copied,
}

impl How {
    pub fn as_str(self) -> &'static str {
        match self {
            How::Cloned => "cloned",
            How::Copied => "copied",
        }
    }
}
