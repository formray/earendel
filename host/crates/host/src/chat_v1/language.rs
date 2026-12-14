//! The chat's language is the host's own (`<support>/language`, earendel-i18n, which the 0.5 app
//! writes at every start): 6a saw an English chat over a host that wrote its job phases, cards and
//! notes in Italian, because the page's choice never reached the host.

use std::path::Path;

pub struct HostLanguage;

impl earendel_chat::AppLanguage for HostLanguage {
    fn english(&self) -> Option<bool> {
        spoken_in(&earendel_i18n::file(), std::env::var("EARENDEL_LANGUAGE").ok())
    }
    fn set(&self, english: bool) -> Result<(), String> {
        write(&earendel_i18n::file(), english)
    }
}

/// What the host speaks: `EARENDEL_LANGUAGE` when it names a language (a developer's override),
/// else the file; None when neither says.
pub fn spoken_in(file: &Path, env: Option<String>) -> Option<bool> {
    env.as_deref()
        .and_then(earendel_i18n::parse)
        .or_else(|| std::fs::read_to_string(file).ok().and_then(|t| earendel_i18n::parse(&t)))
}

pub fn write(file: &Path, english: bool) -> Result<(), String> {
    let dir = file.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let partial = dir.join(".language.partial");
    std::fs::write(&partial, if english { "en\n" } else { "it\n" }).map_err(|e| e.to_string())?;
    std::fs::rename(&partial, file).map_err(|e| e.to_string())
}

/// A Mac without the 0.5 app, which writes the file at every start: the host learns the chat's
/// language once. A file already there is the app's and stays.
pub fn fill(file: &Path, english: bool) {
    if !file.exists() {
        if let Err(e) = write(file, english) {
            eprintln!("[earendel-host] chat: the host's language file: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_says_the_language_and_an_existing_one_is_kept() {
        let dir = std::env::temp_dir().join(format!("earendel-chat-language-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("support/language");
        assert_eq!(spoken_in(&file, None), None, "no file: nothing to follow");
        fill(&file, true);
        assert_eq!((spoken_in(&file, None), std::fs::read_to_string(&file).unwrap()), (Some(true), "en\n".to_string()));
        fill(&file, false);
        assert_eq!(spoken_in(&file, None), Some(true), "the app's file stays");
        write(&file, false).unwrap();
        assert_eq!(spoken_in(&file, None), Some(false));
        assert_eq!(spoken_in(&file, Some("en".into())), Some(true), "the developer's override");
        assert_eq!(spoken_in(&file, Some("fr".into())), Some(false), "an override that names no language is not one");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
