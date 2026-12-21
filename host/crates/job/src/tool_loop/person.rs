use super::*;

const MAX_CHARS: usize = 600;
const UPDATE_INTERVAL: f64 = 60.0;

#[derive(Debug, Clone, Default)]
pub(super) struct Updates {
    next_prompt: Option<f64>,
    last: Option<(usize, f64, String)>,
    remind_reply: bool,
}

pub(super) fn update_tool() -> Value {
    json!({"type":"function","function":{
        "name": dt::USER_MESSAGE,
        "description":"Send a short reply or a useful progress update in this chat without waiting or ending the job. Keep working. Report observed facts, never private reasoning or guessed percentages.",
        "parameters":{"type":"object","properties":{
            "message":{"type":"string","maxLength":MAX_CHARS,"description":"One or two sentences for the person, in their language."}
        },"required":["message"]}
    }})
}

impl Job {
    /// Only prompt on ordinary actor turns. No timer wakes a model or interrupts generation.
    pub(super) fn prompt_update(&self, received: bool, now: f64) {
        let prompt = self.tl(|t| {
            let updates = &mut t.updates;
            let due = *updates.next_prompt.get_or_insert(now + UPDATE_INTERVAL);
            let prompt = if received {
                updates.remind_reply = true;
                "Reply to the person's latest message now with send_message_to_user, then continue the work. A progress question keeps the original task."
            } else if std::mem::take(&mut updates.remind_reply) {
                "If the person asked a question, answer it with send_message_to_user. Thinking and tool notes are not chat replies."
            } else if now >= due {
                "If something material has changed, use send_message_to_user to briefly explain what you have done and what remains. Skip repeats."
            } else {
                return None;
            };
            updates.next_prompt = Some(now + UPDATE_INTERVAL);
            Some(prompt)
        });
        if let Some(text) = prompt {
            self.host_note(text);
        }
    }

    pub(super) fn send_update(&self, arguments: &Value, now: f64) -> Value {
        let Some(send) = &self.user_message else {
            return Reason::UnknownTool.with_detail("This job has no live chat.");
        };
        let message = arguments["message"].as_str().unwrap_or("").trim();
        let lower = message.to_ascii_lowercase();
        if message.is_empty() || message.chars().count() > MAX_CHARS
            || ["<think", "</think", "<|channel|>", "<tool_call", "<analysis>", "<reasoning>"]
                .iter().any(|marker| lower.contains(marker))
        {
            return Reason::InvalidArguments.with_detail("Send only a short public message (1 to 600 characters).");
        }
        let (received, repeat) = self.tl(|t| {
            let n = t.delivered_corrections.len();
            let repeated = t.updates.last.as_ref().is_some_and(|(anchor, at, text)|
                n == *anchor && (now - at < UPDATE_INTERVAL || text == message));
            (n, repeated)
        });
        if repeat {
            return json!({"ok":true,"sent":false,"unchanged":true,"detail":"Already updated. Continue the project."});
        }
        // No job state lock during the chat transaction. A failed write is never a sent receipt.
        if !send(message, received) {
            return json!({"ok":false,"sent":false,"reason":"chat_unavailable","detail":"Continue the project."});
        }
        self.tl(|t| {
            t.updates.last = Some((received, now, message.to_owned()));
            t.updates.next_prompt = Some(now + UPDATE_INTERVAL);
            t.updates.remind_reply = false;
        });
        json!({"ok":true,"sent":true,"detail":"Continue working."})
    }
}

impl Job {
    /// `ask_person`: a card in the app with the options and «Decidi tu»; the job waits within its
    /// deadline. No answer, «Decidi tu» or a refusal is a result the model reads.
    pub(super) async fn ask_person(&self, h: &Host<'_>, arguments: &Value, turn: i64) -> JR<Value> {
        let Some(gate) = crate::person_questions::installed() else {
            return Ok(Value::from_iter([("ok", json!(false)), ("reason", Reason::UnknownTool.value()), ("tools", self.offered_tool_names(h))]));
        };
        self.ask_person_with(gate, h, arguments, turn).await
    }

    /// [`Self::ask_person`] through `gate` (tests pass their own).
    pub(crate) async fn ask_person_with(&self, gate: &dyn crate::person_questions::Questions, h: &Host<'_>, arguments: &Value, turn: i64) -> JR<Value> {
        use crate::person_questions as pq;
        if self.with_state(|st| st.tl.questions_asked) >= pq::PER_JOB {
            return Ok(Reason::TooManyQuestions.with_detail("You already asked the person the most questions a job may: decide yourself and say which and why in finish."));
        }
        let raw = get(arguments, "question");
        let legacy_question;
        let question = text::strip(match raw.as_str() {
            Some(text) => text,
            None => {
                legacy_question = py::str_or_empty(raw);
                &legacy_question
            }
        });
        if question.is_empty() || question.chars().count() > pq::QUESTION_CHARS {
            return Ok(Reason::InvalidQuestion.with_detail("Ask one short question (at most 500 characters)."));
        }
        let options = match pq::validated_options(get(arguments, "options")) {
            Ok(options) => options,
            Err(reason) => return Ok(reason.with_detail("Give 2 or 3 different short options (at most 80 characters each).")),
        };
        self.tl(|t| t.questions_asked += 1);
        let chat = self.with_state(|st| st.tl.chat_id.clone());
        let left = (self.remaining(h)? - 30.0).max(0.0).min(self.tcfg().person_wait_s);
        let cancel = h.cancel;
        let asked = monotonic();
        let chosen = pq::wait(gate, question, &options, &chat, left, &|| cancel.is_set()).await;
        self.pause_clock(monotonic() - asked, "question");
        if h.cancel.is_set() {
            return Err(JobError::cancelled());
        }
        let answer = match &chosen {
            pq::Answer::Choice(i) => Some(options[*i].as_str()),
            pq::Answer::Text(text) => Some(text.as_str()),
            pq::Answer::Arc => None,
        };
        self.history_push(json!({"step": turn, "phase": "question", "question": text::head(question, 200), "answer": answer}));
        Ok(match (&chosen, answer) {
            (pq::Answer::Text(_), Some(answer)) => json!({
                "ok": true, "answer": answer, "written": true,
                "detail": "The person wrote this answer in their own words instead of choosing an option: follow it."
            }),
            (_, Some(answer)) => json!({"ok": true, "answer": answer}),
            (_, None) => json!({
                "ok": true, "answer": null,
                "detail": "The person left the choice to you or did not answer in time: choose, and say which and why in finish."
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::developer_job::{ClassAttrs, Kind};
    use crate::developer_jobs::JobsConfig;
    use std::sync::{Arc, Mutex};

    #[test]
    fn one_update_does_not_consume_a_work_slot_or_allow_extra_actions() {
        let calls = [dt::USER_MESSAGE, "write_file", dt::USER_MESSAGE, "run_command"]
            .map(|name| json!({"function":{"name":name}}));
        assert_eq!(calls_that_run(&calls, 1), [true, true, false, false]);
    }

    #[test]
    fn updates_are_bounded_and_new_questions_bypass_the_cooldown() {
        let mut job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(),
            JobsConfig::default(), json!({}), json!("local"), Value::Null);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = sent.clone();
        job.user_message = Some(Arc::new(move |text, n| {
            log.lock().unwrap().push((text.to_owned(), n));
            true
        }));
        let send = |text: &str, now| job.send_update(&json!({"message": text}), now);
        for bad in ["  ", "<think>hidden</think>", &"è".repeat(MAX_CHARS + 1)] {
            assert_eq!(send(bad, 0.0)["ok"], false);
        }
        job.prompt_update(false, 0.0);
        assert_eq!(send("  Pronto il primo file. ", 1.0)["sent"], true);
        assert_eq!(send("Ancora al lavoro.", 2.0)["sent"], false);
        job.add_correction("Cosa manca?");
        assert!(job.take_corrections());
        job.prompt_update(true, 3.0);
        assert_eq!(send("Manca il test.", 3.0)["sent"], true);
        let n = job.tl(|t| t.exchanges.len());
        job.prompt_update(false, 4.0);
        assert_eq!(job.tl(|t| t.exchanges.len()), n);
        job.prompt_update(false, 64.0);
        assert!(job.tl(|t| t.exchanges.last().unwrap().last().unwrap()["content"].as_str().unwrap().contains("material")));
        assert_eq!(send("Manca il test.", 65.0)["sent"], false);
        assert_eq!(send("Test superato.", 66.0)["sent"], true);
        assert_eq!(*sent.lock().unwrap(), [("Pronto il primo file.".into(), 0), ("Manca il test.".into(), 1), ("Test superato.".into(), 1)]);
    }
}
