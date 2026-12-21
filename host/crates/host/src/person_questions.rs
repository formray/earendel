//! A job's questions to the person (`ask_person`, docs/design/tool-parity.md G5), shown by the app
//! as a card like a command approval: the options, and «Decidi tu» first (the default).
//!
//! - `GET /earendel/questions` → `{"pending": [{id, question, options, chat_id, seconds_left}]}`
//! - `POST /earendel/questions/<id>` with `{"choice": n}` (0-based option), `{"choice": null}`
//!   («Decidi tu») or `{"text": "…"}` (the card's free field, at most [`ANSWER_CHARS`]), and the
//!   card's `answer_id` (see [`answer_id`])
//!
//! A question waits at most the approval wait (Impostazioni › Sicurezza, 2 to 30 minutes); then it
//! counts as «Decidi tu». The signed-in person only, as the command route.

use crate::arc_settings::ArcSettings;
pub use earendel_job::person_questions::{Answer, ANSWER_CHARS};
use earendel_job::person_questions::Questions;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const ROUTE: &str = "/earendel/questions";
/// Questions kept at once: more are answered «Decidi tu» at once.
const MAX_PENDING: usize = 10;

struct Pending {
    id: String,
    question: String,
    options: Vec<String>,
    chat: String,
    at: Instant,
    /// None waiting, then the answer (Arc for «Decidi tu», expired or withdrawn).
    answer: Option<Answer>,
    /// The person's answer as it was taken: the card's answer id and the reply sent then.
    taken: Option<(String, Value)>,
}

/// The card's own answer id (`answer_id`: 1 to 64 letters, digits, `-` or `_`). The app sends the
/// same one on every send of one card, so a repeat (the first reply was lost or late) is told apart
/// from a second answer: the repeat gets the reply of the answer taken, with `"repeat": true`;
/// anything else on a closed request is a 404 as before.
pub fn answer_id(body: &Value) -> Option<String> {
    let id = body.get("answer_id")?.as_str()?;
    let ok = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| id.to_string())
}

/// The reply of an answer already taken with this `answer_id`, marked as a repeat.
pub fn repeat(taken: &Option<(String, Value)>, answer_id: Option<&str>) -> Option<Value> {
    let (id, row) = taken.as_ref()?;
    (Some(id.as_str()) == answer_id).then(|| {
        let mut row = row.clone();
        row["repeat"] = json!(true);
        row
    })
}

pub struct Store {
    /// arc-settings.json, for the wait; None uses the default wait.
    file: Option<PathBuf>,
    pending: Mutex<Vec<Pending>>,
}

impl Store {
    pub fn new(file: Option<PathBuf>) -> Store {
        Store { file, pending: Mutex::new(Vec::new()) }
    }

    fn wait(&self) -> Duration {
        let settings = self.file.as_deref().map(ArcSettings::read_at).unwrap_or_default();
        Duration::from_secs(settings.approval_minutes * 60)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn expire(&self, list: &mut [Pending]) {
        let wait = self.wait();
        for p in list.iter_mut().filter(|p| p.answer.is_none() && p.at.elapsed() >= wait) {
            p.answer = Some(Answer::Arc);
        }
    }

    pub fn listing(&self) -> Value {
        let mut list = self.lock();
        self.expire(&mut list);
        let wait = self.wait().as_secs();
        let rows: Vec<Value> = list
            .iter()
            .filter(|p| p.answer.is_none())
            .map(|p| json!({"id": p.id, "question": p.question, "options": p.options, "chat_id": p.chat, "seconds_left": wait.saturating_sub(p.at.elapsed().as_secs())}))
            .collect();
        json!({"pending": rows})
    }

    /// `GET /earendel/questions` and `POST /earendel/questions/<id>`.
    pub fn answer_route(&self, method: &str, route: &str, body: &[u8]) -> (i64, Value) {
        match (method, route.strip_prefix(ROUTE).unwrap_or(route)) {
            ("GET", "") => (200, self.listing()),
            ("POST", rest) if rest.len() > 1 && rest.starts_with('/') => {
                let v = serde_json::from_slice::<Value>(body).unwrap_or(Value::Null);
                let key = answer_id(&v);
                {
                    let mut list = self.lock();
                    self.expire(&mut list);
                    if let Some(row) = list.iter().find(|p| p.id == rest[1..] && p.answer.is_some()).and_then(|p| repeat(&p.taken, key.as_deref())) {
                        return (200, row);
                    }
                }
                let answer = match (v.get("choice"), v.get("text")) {
                    (_, Some(text)) => match text.as_str().map(str::trim) {
                        Some("") | None => return (400, json!({"reason": "text_required"})),
                        Some(text) if text.chars().count() > ANSWER_CHARS => return (400, json!({"reason": "text_too_long"})),
                        Some(text) => Answer::Text(text.to_string()),
                    },
                    (Some(Value::Null), None) => Answer::Arc,
                    (Some(n), None) => match n.as_u64() {
                        Some(n) => Answer::Choice(n as usize),
                        None => return (400, json!({"reason": "choice_required"})),
                    },
                    (None, None) => return (400, json!({"reason": "choice_required"})),
                };
                let mut list = self.lock();
                self.expire(&mut list);
                let Some(p) = list.iter_mut().find(|p| p.id == rest[1..] && p.answer.is_none()) else { return (404, json!({"reason": "not_found"})) };
                if matches!(answer, Answer::Choice(i) if i >= p.options.len()) {
                    return (400, json!({"reason": "no_such_option"}));
                }
                let row = match &answer {
                    Answer::Choice(i) => json!({"id": p.id, "choice": i}),
                    Answer::Text(text) => json!({"id": p.id, "choice": null, "text": text}),
                    Answer::Arc => json!({"id": p.id, "choice": null}),
                };
                p.answer = Some(answer);
                p.taken = key.map(|key| (key, row.clone()));
                (200, row)
            }
            _ => (404, json!({})),
        }
    }
}

impl Questions for Store {
    fn ask(&self, question: &str, options: &[String], chat: &str) -> String {
        let mut list = self.lock();
        self.expire(&mut list);
        // Answered questions stay a minute for the asker to read, then go.
        let keep = self.wait() + Duration::from_secs(60);
        list.retain(|p| p.answer.is_none() || p.at.elapsed() < keep);
        let id = format!("ask-{}", &crate::resident_model::io::uuid4_hex()[..12]);
        let full = list.iter().filter(|p| p.answer.is_none()).count() >= MAX_PENDING;
        list.push(Pending {
            id: id.clone(),
            question: question.to_string(),
            options: options.to_vec(),
            chat: chat.to_string(),
            at: Instant::now(),
            answer: if full { Some(Answer::Arc) } else { None },
            taken: None,
        });
        id
    }

    fn answer(&self, id: &str) -> Option<Answer> {
        let mut list = self.lock();
        self.expire(&mut list);
        list.iter().find(|p| p.id == id).map(|p| p.answer.clone()).unwrap_or(Some(Answer::Arc))
    }

    fn withdraw(&self, id: &str) {
        let mut list = self.lock();
        if let Some(p) = list.iter_mut().find(|p| p.id == id && p.answer.is_none()) {
            p.answer = Some(Answer::Arc);
        }
    }
}

/// The host's one store, read by the jobs and the app's route.
pub fn shared() -> &'static Store {
    static SHARED: OnceLock<Store> = OnceLock::new();
    SHARED.get_or_init(|| Store::new(crate::arc_settings::path()))
}

/// Native jobs use a conversation card. Other clients still use [`shared`].
pub fn install() {
    earendel_job::person_questions::install(&crate::chat_v1::gate::GATE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_question_is_listed_with_its_chat_and_answered_once() {
        let store = Store::new(None);
        let id = store.ask("Il file ha l'intestazione?", &options(&["Sì", "No"]), "chat-1");
        assert!(id.starts_with("ask-"));
        let row = store.listing()["pending"][0].clone();
        assert_eq!((row["question"].clone(), row["options"].clone(), row["chat_id"].clone()), (json!("Il file ha l'intestazione?"), json!(["Sì", "No"]), json!("chat-1")));
        assert_eq!(Questions::answer(&store, &id), None, "waiting");
        assert_eq!(store.answer_route("POST", &format!("{ROUTE}/{id}"), br#"{"choice": 5}"#).0, 400, "no such option");
        assert_eq!(store.answer_route("POST", &format!("{ROUTE}/{id}"), br#"{}"#).0, 400);
        assert_eq!(store.answer_route("POST", &format!("{ROUTE}/{id}"), br#"{"choice": 1}"#).0, 200);
        assert_eq!(Questions::answer(&store, &id), Some(Answer::Choice(1)));
        assert_eq!(store.answer_route("POST", &format!("{ROUTE}/{id}"), br#"{"choice": 0}"#).0, 404, "answered once");
        assert_eq!(store.listing()["pending"], json!([]));
    }

    #[test]
    fn the_cards_free_field_answers_with_the_persons_words() {
        let store = Store::new(None);
        let id = store.ask("Che scala?", &options(&["Celsius", "Fahrenheit"]), "chat-2");
        let post = |body: &str| store.answer_route("POST", &format!("{ROUTE}/{id}"), body.as_bytes());
        assert_eq!(post(r#"{"text": "   "}"#).0, 400, "an empty answer is no answer");
        assert_eq!(post(&json!({"text": "x".repeat(ANSWER_CHARS + 1)}).to_string()).0, 400, "too long");
        assert_eq!(post(r#"{"text": 5}"#).0, 400);
        let (code, row) = post(r#"{"text": "  Kelvin, poi Celsius "}"#);
        assert_eq!((code, row["text"].clone()), (200, json!("Kelvin, poi Celsius")));
        assert_eq!(Questions::answer(&store, &id), Some(Answer::Text("Kelvin, poi Celsius".into())));
        assert_eq!(post(r#"{"choice": 0}"#).0, 404, "answered once");
    }

    #[test]
    fn a_repeat_with_the_cards_answer_id_gets_the_answer_taken_not_a_404() {
        let store = Store::new(None);
        let id = store.ask("Che scala?", &options(&["Celsius", "Fahrenheit"]), "chat-3");
        let post = |body: &str| store.answer_route("POST", &format!("{ROUTE}/{id}"), body.as_bytes());
        let (code, first) = post(r#"{"choice": 1, "answer_id": "a-1"}"#);
        assert_eq!((code, first["choice"].clone(), first.get("repeat")), (200, json!(1), None));
        // The app's reply was lost; it sends again with the card's id: the answer taken, not «too late».
        let (code, again) = post(r#"{"choice": 1, "answer_id": "a-1"}"#);
        assert_eq!((code, again["choice"].clone(), again["repeat"].clone()), (200, json!(1), json!(true)));
        // A different button with the same id: still the first answer, which is the one that counts.
        let (code, other) = post(r#"{"choice": 0, "answer_id": "a-1"}"#);
        assert_eq!((code, other["choice"].clone()), (200, json!(1)));
        assert_eq!(Questions::answer(&store, &id), Some(Answer::Choice(1)));
        // Another id, or none, on an answered question is a 404 as before.
        assert_eq!(post(r#"{"choice": 1, "answer_id": "a-2"}"#).0, 404);
        assert_eq!(post(r#"{"choice": 1}"#).0, 404);
        // An expired question was answered by nobody here: the card's id gets a 404.
        let late = store.ask("q", &options(&["a", "b"]), "");
        store.lock().iter_mut().filter(|p| p.id == late).for_each(|p| p.at -= Duration::from_secs(31 * 60));
        assert_eq!(store.answer_route("POST", &format!("{ROUTE}/{late}"), br#"{"choice": 0, "answer_id": "a-3"}"#).0, 404);
        assert_eq!(answer_id(&json!({"answer_id": "../x"})), None);
        assert_eq!(answer_id(&json!({"answer_id": "x".repeat(65)})), None);
    }

    #[test]
    fn decidi_tu_expiry_and_withdraw_leave_the_choice_to_arc() {
        let store = Store::new(None);
        let id = store.ask("q", &options(&["a", "b"]), "");
        assert_eq!(store.answer_route("POST", &format!("{ROUTE}/{id}"), br#"{"choice": null}"#).0, 200);
        assert_eq!(Questions::answer(&store, &id), Some(Answer::Arc));
        let late = store.ask("q", &options(&["a", "b"]), "");
        store.lock().iter_mut().for_each(|p| p.at -= Duration::from_secs(31 * 60));
        assert_eq!(Questions::answer(&store, &late), Some(Answer::Arc), "expired");
        let gone = store.ask("q", &options(&["a", "b"]), "");
        store.withdraw(&gone);
        assert_eq!(Questions::answer(&store, &gone), Some(Answer::Arc));
        assert_eq!(Questions::answer(&store, "ask-unknown"), Some(Answer::Arc));
    }
}
