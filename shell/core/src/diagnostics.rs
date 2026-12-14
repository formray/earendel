//! Settings › Diagnostics › Export runtime diagnostics (N12.28, `EarendelWindow.swift`
//! `exportRuntimeDiagnostics`): a save panel, then `earendel-host diagnostics export --destination D`
//! writes the last 24 hours of the host's allowlisted event store (no conversations or documents).

use std::path::Path;

/// The suggested name, the Swift app's: `Earendel-runtime-<ISO 8601 UTC with ":" as "-">.zip`.
pub fn export_name(unix_seconds: u64) -> String {
    let (days, secs) = (unix_seconds / 86_400, unix_seconds % 86_400);
    let (y, m, d) = civil_from_days(days as i64);
    format!("Earendel-runtime-{y:04}-{m:02}-{d:02}T{:02}-{:02}-{:02}Z.zip", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `earendel-host` arguments for the export.
pub fn export_args(destination: &Path) -> Vec<String> {
    vec!["diagnostics".into(), "export".into(), "--destination".into(), destination.display().to_string()]
}

/// The save panel's line (macOS shows it as the panel's message).
pub fn export_message(english: bool) -> &'static str {
    if english {
        "Last 24 hours, including partial or cancelled requests. No conversations or documents. Nothing sent automatically."
    } else {
        "Ultime 24 ore, incluse richieste parziali o annullate. Senza conversazioni o documenti. Nessun invio automatico."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_archive_is_named_like_the_swift_apps() {
        assert_eq!(export_name(0), "Earendel-runtime-1970-01-01T00-00-00Z.zip");
        assert_eq!(export_name(1_796_386_695), "Earendel-runtime-2026-12-04T12-18-15Z.zip");
        assert_eq!(export_name(951_868_799), "Earendel-runtime-2000-02-29T23-59-59Z.zip", "a leap day");
        assert_eq!(export_name(4_102_444_800), "Earendel-runtime-2100-01-01T00-00-00Z.zip");
        assert_eq!(export_args(Path::new("/tmp/a b.zip")), ["diagnostics", "export", "--destination", "/tmp/a b.zip"].map(String::from).to_vec());
        assert!(export_message(true).contains("No conversations or documents"));
    }
}
