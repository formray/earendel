//! Focus the first tool menu for a requested repair to a named, present source.
//! The model still decides whether to call the tool. A filename by itself
//! never starts a job, reads the source or authorizes a change.
use earendel_core::developer_intent;

pub(super) fn target(request: &str) -> Option<&str> {
    let text = earendel_core::rea_intent::rea_unquoted(request);
    if text != request || request.contains(['\n', '@', '#']) {
        return None;
    }
    let lower = text.to_lowercase();
    if developer_intent::excluded(&lower)
        || pycompat::pyre!(r"\b(?:how|why|if|whether|come|perché|se|solo lettura|read.only|without|senza|never|non (?:lo |la |mi )?(?:corregg|ripar|sistem)\w*|do not|don.t|before|prima di|instead|invece|https?|online|web|pdf)\b").is_search(&lower)
    {
        return None;
    }
    let action = pycompat::pyre!(concat!(
        r"(?:^|[.!?,;])\s*(?:(?:please|per favore)[, ]+\s*)?",
        r"(?:(?:can|could|would) you (?:please )?|(?:mi |puoi |potresti |riesci a ))?",
        r"(?:fix|repair|debug|corregg(?:i|ere|ilo|ila|erlo|erla)|ripar(?:a|i|are|alo|arlo)|",
        r"sistem(?:a|i|are|alo|arlo)|rimetti in funzione|rimettere in funzione)\b"
    ));
    if !action.is_search(&lower) {
        return None;
    }
    let mut names = request.split(|c: char| !c.is_alphanumeric() && !"_./-".contains(c))
        .map(|w| w.trim_end_matches('.'))
        .filter(|w| w.rsplit_once('.').is_some_and(|(_, ext)| developer_intent::source_runtime(ext).is_some()));
    let name = names.next()?;
    names.next().is_none().then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_repairs_only_for_an_explicit_action_and_one_source() {
        for (request, source) in [
            ("Please fix the crash in src/report.py.", "src/report.py"),
            ("Il calendario si blocca. Mi sistemi eventi.js?", "eventi.js"),
            ("Nel progetto il file api.rs è rotto, riesci a correggerlo?", "api.rs"),
            ("Could you repair launch.sh?", "launch.sh"),
        ] {
            assert_eq!(target(request), Some(source), "{request}");
        }
        for request in [
            "How to fix src/report.py?", "Fix that problem.", "Correggi a.py e b.py.",
            "Non correggere api.rs.", "Non toccare a.py. Mi spieghi come funziona?",
            "Fix a.py if I confirm.", "Please fix the calendar in April.pdf.",
            "Translate «Repair launch.sh».", "Diagnose this.\n> Fix a.py",
            "Fix a.py and search the web.", "How bad is the fix in launch.sh?",
        ] {
            assert!(target(request).is_none(), "{request}");
        }
    }
}
