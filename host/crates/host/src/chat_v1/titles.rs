//! A sidebar label from the question, once Arc has identified the subject.
//! Never send a background prompt, inspect private reasoning, or copy a
//! passage from an attachment. Only the user's words can become the label.

use earendel_chat::model::{Part, ToolStatus};

fn key(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

fn visible(word: &str) -> bool {
    word.chars().count() <= 32 && !word.starts_with("sk-") &&
        word.chars().all(|c| c.is_alphabetic() || matches!(c, '-' | '’' | '\''))
}

fn common(w: &str) -> bool {
    matches!(w, "the" | "a" | "an" | "this" | "that" | "please" | "me" | "you" | "can" | "could" | "would" |
        "make" | "create" | "write" | "tell" | "explain" | "how" | "is" | "why" | "are" | "what" | "do" | "does" |
        "in" | "on" | "about" | "for" | "and" | "to" | "with" | "from" | "or" | "of" | "my" | "your" | "it" |
        "la" | "il" | "gli" | "le" | "lo" | "i" | "un" | "una" | "questo" | "questa" | "come" | "perché" |
        "cosa" | "che" | "è" | "sono" | "si" | "mi" | "puoi" | "vorrei" | "fai" | "spiega" | "spiegami" |
        "prepara" | "crea" | "fammi" | "di" | "da" | "dal" | "della" | "del" | "con" | "per" | "su" | "e" | "o" |
        "file" | "document" | "documento")
}

/// Find a short contiguous subject, preserving the user's language. One
/// internal connector can join supported nouns ("list of parts").
fn topic(question: &str, answer: &str, file: Option<&str>) -> Option<String> {
    let line = question.lines().map(str::trim).find(|s| !s.is_empty())?;
    let words: Vec<_> = line.split_whitespace().take(64).map(|w|
        w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    let terms: Vec<_> = words.iter().map(|w| key(w)).collect();
    if terms.iter().any(|w| matches!(w.as_str(), "secret" | "token" | "password" | "passphrase" | "credenziali" | "bearer")) {
        return None;
    }
    let stem = file.and_then(|name| name.rsplit_once('.'));
    let hints = stem.map(|(base, _)| base).unwrap_or_default();
    let evidence: std::collections::HashSet<_> = hints.split(['-', '_', ' ']).chain(answer.split_whitespace().take(120))
        .map(key).collect();
    let mut best = None;
    let mut score = 1;
    for start in 0..words.len() {
        let mut count = 0;
        for i in start..words.len().min(start + 5) {
            let term = terms[i].as_str();
            if !visible(term) { break; }
            if common(term) {
                if i > start && matches!(term, "di" | "del" | "della" | "of" | "per" | "for") { continue; }
                break;
            }
            if !evidence.contains(term) { break; }
            count += 1;
            if count > score && words[start..=i].join(" ").chars().count() <= 42 {
                score = count;
                best = Some(words[start..=i].join(" "));
            }
        }
    }
    if let Some(subject) = best {
        let mut chars = subject.chars();
        return Some(chars.next()?.to_uppercase().chain(chars).collect());
    }
    let (base, ext) = stem?;
    if !visible(&base.to_lowercase()) || !matches!(ext.to_ascii_lowercase().as_str(), "pdf" | "docx" | "xlsx" | "pptx" | "csv" | "md" | "txt" | "epub") {
        return None;
    }
    let mentioned = words.iter().find(|w| w.eq_ignore_ascii_case(file.unwrap_or_default()))?;
    Some(format!("{} · {}", mentioned.rsplit_once('.')?.0, ext.to_ascii_uppercase()))
}

pub(super) fn subject(question: &str, answer: &str, parts: &[Part]) -> Option<String> {
    let file = parts.iter().rev().find_map(|p| match p {
        Part::ToolCall { name, status: ToolStatus::Ok, output: Some(result), .. } if name == "write_file" => {
            let receipt: serde_json::Value = serde_json::from_str(result).ok()?;
            Some(receipt["file"]["name"].as_str()?.to_owned())
        }
        _ => None,
    });
    topic(question, answer, file.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subjects_stay_in_the_question() {
        let q = "Mi puoi spiegare come funziona la memoria virtuale e quali vantaggi offre?";
        assert_eq!(topic(q, "La memoria virtuale permette di astrarre gli indirizzi fisici.", None).as_deref(), Some("Memoria virtuale"));
        assert_eq!(topic("Can you tell me about orbital mechanics and its history?", "Orbital mechanics studies motion.", None).as_deref(), Some("Orbital mechanics"));
        assert_eq!(topic("Spiegami la fotosintesi clorofilliana in parole semplici", "Parliamo di altro", None), None);
        assert_eq!(topic("Explain my private token in this file", "Private token ABC12345", None), None);
        assert_eq!(topic("Buongiorno!", "Buongiorno!", None), None);
        assert_eq!(topic("Create a PDF from this spreadsheet.", "", Some("private-client-name.pdf")), None);
        assert_eq!(topic("Prepara un report professionale in pdf dal foglio Excel", "", Some("report_professionale.pdf")).as_deref(), Some("Report professionale"));
        assert_eq!(topic("Prepara il file Chiusura.xlsx con le spese.", "", Some("Chiusura.xlsx")).as_deref(), Some("Chiusura · XLSX"));
    }
}
