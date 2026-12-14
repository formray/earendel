//! Verifica Earendel's reports (V.1, VerificationWindow.swift `showReport`, `exportReport`): a run's
//! folder is `~/Library/Application Support/Earendel/Verification/<run id>` (the host's
//! `earendel_verify::report::directory`, under the person's home, not the support override). «Show
//! report» opens its `LEGGIMI.txt`; «Export» asks where and runs `earendel-host verification export`.

use std::path::{Path, PathBuf};

/// A run id as the host makes it: 32 lowercase hex digits (the Swift app's check).
pub fn valid_run_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The run's folder under `home`.
pub fn run_dir(home: &Path, id: &str) -> PathBuf {
    home.join("Library/Application Support/Earendel/Verification").join(id)
}

/// What «Show report» opens.
pub fn readable_report(home: &Path, id: &str) -> PathBuf {
    run_dir(home, id).join("LEGGIMI.txt")
}

/// The archive's suggested name (the Swift app's, not translated).
pub fn export_name(id: &str) -> String {
    format!("Earendel-verifica-{}.zip", &id[..id.len().min(8)])
}

/// `earendel-host` arguments for the export.
pub fn export_args(id: &str, destination: &Path) -> Vec<String> {
    vec!["verification".into(), "export".into(), "--run-id".into(), id.into(), "--destination".into(), destination.display().to_string()]
}

/// The save panel's line (macOS shows it as the panel's message).
pub fn export_message(english: bool) -> &'static str {
    if english {
        "Final or partial results and diagnostics of the single run. No conversations or documents. Nothing sent automatically."
    } else {
        "Risultati finali o parziali e diagnostica del singolo run. Senza conversazioni o documenti. Nessun invio automatico."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_run_id_reaches_the_disk_or_the_host() {
        let id = "0123456789abcdef0123456789abcdef";
        assert!(valid_run_id(id));
        for bad in ["", "0123456789ABCDEF0123456789ABCDEF", "../../../../etc/passwd", "0123456789abcdef0123456789abcde", "0123456789abcdef0123456789abcdef0", "0123456789abcdef0123456789abcdeg"] {
            assert!(!valid_run_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_report_and_the_export_are_the_swift_apps() {
        let id = "0123456789abcdef0123456789abcdef";
        let home = Path::new("/Users/p");
        assert_eq!(readable_report(home, id), Path::new("/Users/p/Library/Application Support/Earendel/Verification/0123456789abcdef0123456789abcdef/LEGGIMI.txt"));
        assert_eq!(export_name(id), "Earendel-verifica-01234567.zip");
        assert_eq!(
            export_args(id, Path::new("/tmp/a b.zip")),
            ["verification", "export", "--run-id", id, "--destination", "/tmp/a b.zip"].map(String::from).to_vec()
        );
        assert!(export_message(true).contains("Nothing sent automatically"));
    }
}
