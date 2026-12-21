//! A project worker must ask through the card the native chat actually displays.
use earendel_chat::{ChatService, Config, Runner, TurnFuture, TurnInput, TurnSink};
use earendel_host::{chat_v1::gate, person_questions};
use earendel_job::person_questions::{self as pq, Answer};
use serde_json::json;
use std::sync::Arc;

struct Idle;
impl Runner for Idle {
    fn run(&self, _: TurnInput, _: TurnSink) -> TurnFuture {
        unreachable!()
    }
}

#[test]
fn native_job_questions_use_the_conversation_and_retire_on_stop() {
    let dir = std::env::temp_dir().join(format!("ea-question-{}", earendel_chat::store::new_id()));
    std::fs::create_dir(&dir).unwrap();
    let service = ChatService::open(&dir, Config::default(), Arc::new(Idle)).unwrap();
    gate::attach(service.clone());
    person_questions::install();
    let gate = pq::installed().unwrap();
    for chat in ["c1", "temporary:c2"] {
        let ask = || gate.ask("Which format?", &["Long".into(), "Short".into()], &gate::key(chat,"m1","j1"));
        let id = ask();
        assert!(id.starts_with("chat-"), "a legacy card cannot reach a native project: {id}");
        let card = service.poll_approval(&id).unwrap();
        assert_eq!(card.conversation_id.as_deref(), Some(chat));
        assert_eq!(card.job_id.as_deref(), Some("j1"));
        assert_eq!(card.message_id.as_deref(), Some("m1"));
        assert_eq!(card.question.as_deref(), Some("Which format?"));
        assert!(gate.answer(&id).is_none());
        service.answer(&id, serde_json::from_value(json!({"answer_id":"choice-a","choice":1})).unwrap()).unwrap();
        assert!(matches!(gate.answer(&id), Some(Answer::Choice(1))));
        let id = ask();
        service.answer(&id, serde_json::from_value(json!({"answer_id":"choice-b","text":"Both"})).unwrap()).unwrap();
        assert!(matches!(gate.answer(&id), Some(Answer::Text(t)) if t=="Both"));
        let id = ask();
        service.answer(&id, serde_json::from_value(json!({"answer_id":"choice-c","choice":null})).unwrap()).unwrap();
        assert!(matches!(gate.answer(&id), Some(Answer::Arc)));
        let id = ask();
        gate.withdraw(&id);
        assert!(matches!(gate.answer(&id), Some(Answer::Arc)));
    }
    let legacy = gate.ask("Original?", &[], "older-chat");
    assert!(!legacy.starts_with("chat-"));
    assert!(gate.answer(&legacy).is_none());
    gate.withdraw(&legacy);
    std::fs::remove_dir_all(dir).unwrap();
}
