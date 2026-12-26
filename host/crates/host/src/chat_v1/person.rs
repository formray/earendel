//! `ask_person` for Arc in Earendel's own chat (contract §3.6, §7): a question card with 2 or 3
//! options, «Decidi tu» and a free field; the turn waits for the answer within the approval wait.
//! The limits, the options' checks and the answer the model reads are the job's
//! (`earendel_job::person_questions`, `tool_loop/person.rs`); the card is the chat's own approval.

use earendel_chat::model::{ApprovalAnswer, ApprovalKind};
use earendel_chat::{Ask, TurnSink};
use earendel_job::person_questions as pq;
use serde_json::{json, Value};

pub const NAME: &str = pq::NAME;

/// The job's tool with the chat's wording: no `finish` here, the answer is the reply itself.
pub fn tool() -> Value {
    let mut t = pq::tool().clone();
    t["function"]["description"] = json!(
        "Ask the person to choose when the request leaves a choice only they can make (a format, a behaviour, which of two readings), never for what you can find out yourself. You wait for the answer. With no answer, choose yourself and say which and why in your reply."
    );
    t
}

/// The model's result for an answer (None: no answer in time or the card withdrawn).
pub fn result(options: &[String], answer: Option<&ApprovalAnswer>) -> Value {
    let chosen = answer.and_then(|a| match (&a.text, a.choice) {
        (Some(text), _) if !text.trim().is_empty() => Some((text.trim().to_string(), true)),
        (_, Some(Some(i))) => options.get(i as usize).map(|o| (o.clone(), false)),
        _ => None,
    });
    match chosen {
        Some((text, true)) => json!({
            "ok": true, "answer": text, "written": true,
            "detail": "The person wrote this answer in their own words instead of choosing an option: follow it."
        }),
        Some((option, false)) => json!({"ok": true, "answer": option}),
        None => json!({
            "ok": true, "answer": null,
            "detail": "The person left the choice to you or did not answer in time: choose, and say which and why in your reply."
        }),
    }
}

/// One call: (ok, the result the model reads). `asked`: questions already asked in this turn.
pub fn call(sink: &TurnSink, args: &Value, asked: &mut usize) -> (bool, String) {
    if *asked >= pq::PER_JOB {
        let r = json!({"ok": false, "reason": "too_many_questions", "detail": "You already asked the person the most questions a turn may: decide yourself and say which and why in your reply."});
        return (false, r.to_string());
    }
    let question = args["question"].as_str().unwrap_or("").trim().to_string();
    if question.is_empty() || question.chars().count() > pq::QUESTION_CHARS {
        let r = json!({"ok": false, "reason": "invalid_question", "detail": "Ask one short question (at most 500 characters)."});
        return (false, r.to_string());
    }
    let options = match pq::options(&args["options"]) {
        Ok(o) => o,
        Err(reason) => {
            let r = json!({"ok": false, "reason": reason, "detail": "Give 2 or 3 different short options (at most 80 characters each)."});
            return (false, r.to_string());
        }
    };
    *asked += 1;
    let ask = Ask {
        kind: Some(ApprovalKind::Question),
        question: Some(question),
        options: Some(options.clone()),
        job_id: None,
        command: None,
        reason: None,
        outside_sandbox: None,
        text: None,
        delegation: None,
    };
    let answer = earendel_job::bridge::block_on(sink.ask(ask)).ok().flatten();
    (true, result(&options, answer.as_ref()).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(choice: Option<Option<i64>>, text: Option<&str>) -> ApprovalAnswer {
        ApprovalAnswer { allow: None, always: None, choice, text: text.map(str::to_string), answered_at: 1 }
    }

    #[test]
    fn the_model_reads_the_option_the_persons_own_words_or_that_the_choice_is_its_own() {
        let options = vec!["CSV".to_string(), "Excel".to_string()];
        assert_eq!(result(&options, Some(&answer(Some(Some(1)), None))), json!({"ok": true, "answer": "Excel"}));
        let own = result(&options, Some(&answer(Some(None), Some("both, please"))));
        assert_eq!((own["answer"].as_str(), own["written"].as_bool()), (Some("both, please"), Some(true)));
        for none in [result(&options, Some(&answer(Some(None), None))), result(&options, None), result(&options, Some(&answer(Some(Some(7)), None)))] {
            assert!(none["answer"].is_null() && none["detail"].as_str().unwrap().contains("choose"), "{none}");
        }
    }

    #[test]
    fn the_tool_keeps_the_jobs_parameters_and_drops_finish() {
        let t = tool();
        assert_eq!(t["function"]["name"], NAME);
        assert_eq!(t["function"]["parameters"], pq::tool()["function"]["parameters"]);
        assert!(!t["function"]["description"].as_str().unwrap().contains("finish"));
    }
}
