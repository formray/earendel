//! Local Mac preview. Activated at package build time, also for a Finder
//! launch and Restart Now. No model or account state is copied into it.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

/// The default and the release's recorded address are always refused by
/// test isolation. Stay outside even the entire release engine scan range.
pub const ENGINE_PORT: u16 = 11580;

const HOME: &str = "Library/Application Support/Earendel Preview 0.8/Home";
const SUPPORT: &str = "Library/Application Support/Earendel";

/// Variables inherited from the launcher or a previous shell must not
/// redirect the private preview to a different profile or model service.
pub fn discard_inherited(name: &std::ffi::OsStr, value: &std::ffi::OsStr, isolated: bool) -> bool {
    // An isolated test may further restrict Protected commands to the local package mirror.
    if isolated && name == "EARENDEL_TEST_OFFLINE_REGISTRIES" && value == "1" {
        return false;
    }
    let name = name.to_string_lossy();
    name.starts_with("EARENDEL_") || name.starts_with("OLLAMA_")
}

/// On a Tauri restart the application inherits the home of its previous run.
pub fn account(home: &Path) -> &Path {
    if home.ends_with(HOME) {
        home.ancestors().nth(Path::new(HOME).components().count()).unwrap_or(home)
    } else {
        home
    }
}

pub fn profile(home: &Path) -> (PathBuf, PathBuf) {
    let private = account(home).join(HOME);
    let support = private.join(SUPPORT);
    (private, support)
}

/// Seed the engine *before* setup is allowed to start. Validate rather than
/// overwrite existing settings on every retry. A broken or mismatched file
/// would otherwise select the engine's default download policy.
pub fn prepare(support: &Path, models: &Path, english: bool) -> Result<(), String> {
    if !models.is_absolute() || !models.join("offers").is_dir() {
        return Err(if english {
            format!("Connect the disk containing {} and try again. No models will be downloaded.", models.display())
        } else {
            format!("Collega il disco con {} e riprova. Nessun modello verrà scaricato.", models.display())
        });
    }
    let path = support.join("model-engine.json");
    let invalid = || if english {
        format!("Cannot use the private preview settings. Check {}.", path.display())
    } else {
        format!("Impossibile usare le impostazioni dell’anteprima. Controlla {}.", path.display())
    };
    fs::create_dir_all(support).map_err(|_| invalid())?;
    if path.is_symlink() {
        return Err(invalid());
    }
    match fs::read(&path) {
        Ok(b) => {
            let v: Value = serde_json::from_slice(&b).map_err(|_| invalid())?;
            if v["models_dir"] != json!(models) || v["allow_pull"] != false || v["engine"] != "embedded" {
                return Err(invalid());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let config = json!({"engine": "embedded", "models_dir": models, "allow_pull": false});
            let out = fs::OpenOptions::new().create_new(true).write(true).open(&path).map_err(|_| invalid())?;
            serde_json::to_writer_pretty(out, &config).map_err(|_| invalid())?;
        }
        Err(_) => return Err(invalid()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicitly_isolated_preview_keeps_the_offline_registry_restriction() {
        let offline = "EARENDEL_TEST_OFFLINE_REGISTRIES";
        assert!(!discard_inherited(offline.as_ref(), "1".as_ref(), true));
        assert!(discard_inherited(offline.as_ref(), "1".as_ref(), false));
        for value in ["", "0", "true", "1 ", "01"] {
            assert!(discard_inherited(offline.as_ref(), value.as_ref(), true));
        }
        for name in ["EARENDEL_TEST_ISOLATION", "EARENDEL_TEST_OFFLINE_REGISTRIES_OTHER",
                     "EARENDEL_TERMINAL", "EARENDEL_SUPPORT_DIR", "EARENDEL_ENGINE_PORT", "OLLAMA_HOST"] {
            assert!(discard_inherited(name.as_ref(), "1".as_ref(), true));
        }
        assert!(!discard_inherited("LANG".as_ref(), "it_IT.UTF-8".as_ref(), true));
    }

    fn scratch(case: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("preview-{case}-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        home
    }

    #[test]
    fn new_and_restarted_previews_keep_their_own_settings_and_only_reference_the_weights() {
        let home = scratch("new");
        let models = home.join("External SSD/models");
        fs::create_dir_all(models.join("offers")).unwrap();
        fs::write(models.join("offers/sample"), b"keep").unwrap();
        let (private, support) = profile(&home);
        assert_eq!(profile(&private), (private.clone(), support.clone()));
        assert_eq!(account(&private), home);
        let release = home.join(SUPPORT);
        fs::create_dir_all(&release).unwrap();
        fs::write(release.join("model-engine.json"), b"release").unwrap();
        prepare(&support, &models, true).unwrap();
        let settings = support.join("model-engine.json");
        let mut v: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
        assert_eq!(v, json!({"engine": "embedded", "models_dir": models, "allow_pull": false}));
        v["memory_mode"] = json!("one");
        let saved = v.to_string();
        fs::write(&settings, &saved).unwrap();
        prepare(&support, &models, true).unwrap();
        assert_eq!(fs::read_to_string(settings).unwrap(), saved);
        assert!(!support.join("models").exists());
        assert_eq!(fs::read(models.join("offers/sample")).unwrap(), b"keep");
        assert_eq!(fs::read(release.join("model-engine.json")).unwrap(), b"release");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn no_fallback_on_missing_disk_or_unsafe_settings() {
        let home = scratch("absent");
        let models = home.join("absent");
        let (_, support) = profile(&home);
        assert!(prepare(&support, &models, true).is_err());
        assert!(!models.exists());
        fs::create_dir_all(models.join("offers")).unwrap();
        fs::create_dir_all(&support).unwrap();
        let settings = support.join("model-engine.json");
        for bad in [json!({"models_dir": models, "allow_pull": true}), json!({"models_dir": "/elsewhere", "allow_pull": false}), Value::Null] {
            let bytes = bad.to_string();
            fs::write(&settings, &bytes).unwrap();
            assert!(prepare(&support, &models, false).is_err());
            assert_eq!(fs::read_to_string(&settings).unwrap(), bytes);
        }
        fs::remove_dir_all(home).unwrap();
    }
}
