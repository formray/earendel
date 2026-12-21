//! Seed only the first delivery; all follow-ups run through the native chat,
//! its real attachment store and a scripted engine with no inference.
use super::*;
use earendel_chat::model::{AttachmentSource, JobStatus};
use earendel_chat::{Runner, TurnEnd, TurnFuture, TurnInput, TurnSink};

struct Delivered(ArcRunner);

impl Runner for Delivered {
    fn run(&self, input: TurnInput, sink: TurnSink) -> TurnFuture {
        if input.history.len() > 1 {
            return self.0.run(input, sink);
        }
        let project = self.0.projects.join("chat/beacon").canonicalize().unwrap();
        Box::pin(async move {
            let (job, _) = sink.start_job("beacon", project.to_str().unwrap()).unwrap();
            let source = b"print('beacon ready')\n";
            std::fs::write(project.join("beacon.py"), source).unwrap();
            let file = sink.file("beacon.py", "text/plain", source, AttachmentSource::Job, None).unwrap();
            let delivery = serde_json::from_value(json!({
                "summary":"Local build", "commands":[], "checks":[],
                "files":[{"attachment_id":file.id,"name":file.name,"media_type":file.media_type,"size":file.size}]
            }))
            .unwrap();
            job.finish(JobStatus::Delivered, Some(delivery), None).unwrap();
            TurnEnd::complete()
        })
    }
}

async fn send(svc: &ChatService, conv: &str, id: &str, text: &str, attachments: Value) -> Value {
    let body = json!({"client_message_id":id, "text":text, "attachments":attachments});
    let (status, sent) = call(
        svc,
        "POST",
        &format!("/conversations/{conv}/messages"),
        serde_json::to_vec(&body).unwrap(),
        vec![],
    )
    .await;
    assert_eq!(status, 202, "{sent}");
    settled(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await
}

async fn ask(svc: &ChatService, conv: &str, id: &str, text: &str, attachments: Value) -> Value {
    let answer = send(svc, conv, id, text, attachments).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    answer
}

#[tokio::test]
async fn keep_repair_on_the_active_project_and_the_attachment_for_an_explicit_question() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(earendel_chat::store::new_id());
    let projects = root.join("projects");
    for folder in ["chat/beacon", "chat/other"] {
        std::fs::create_dir_all(projects.join(folder)).unwrap();
    }
    let answer = json!({"role":"assistant","content":"Understood."});
    let (port, seen) = fake_engine(vec![
        tool_call("search_document", json!({"text":"ArchiveTag"})),
        answer.clone(),
        tool_call("search_document", json!({"text":"ArchiveTag"})),
        answer.clone(),
        tool_call("query_table", json!({"file":"roster.csv"})),
        answer.clone(),
        tool_call("search_document", json!({"text":"ArchiveTag"})),
        tool_call("query_table", json!({"file":"roster.csv"})),
        answer.clone(),
        tool_call("write_file", json!({"path":"irrelevant.txt","content":"unexpected"})),
        answer,
    ]);
    let runner = Delivered(ArcRunner {
        projects,
        engine_port: Some(port),
        web: None,
    });
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(
        &svc,
        "POST",
        "/conversations",
        br#"{"model":"qwen3.5:9b","project":"chat/beacon"}"#.to_vec(),
        vec![],
    )
    .await;
    let conv = conv["id"].as_str().unwrap();
    let file = upload(&svc, conv, "roster.csv", "text/csv", b"name,code\nArchiveTag,781\n".to_vec()).await;
    let first = ask(&svc, conv, "setup", "Make a small beacon monitor.", json!([file])).await;
    assert!(first["parts"].as_array().unwrap().iter().any(|p| p["type"] == "job"));

    let request = "Il monitor si blocca appena apro la finestra, puoi sistemarlo?";
    let repair = ask(&svc, conv, "repair", request, json!([])).await;
    let calls = seen.lock().unwrap().clone();
    let menu = offered(&calls[0]);
    assert!(menu.iter().any(|s| s == "start_project"), "{menu:?}");
    assert!(
        !menu
            .iter()
            .any(|s| matches!(s.as_str(), "search_document" | "query_table" | "write_file")),
        "{menu:?}"
    );
    assert!(!calls[0]["messages"].to_string().contains("ArchiveTag"));
    assert!(calls[0]["messages"].to_string().contains("beacon.py"));
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0]["messages"].as_array().unwrap().last(),
        calls[1]["messages"].as_array().unwrap().last()
    );
    assert!(!calls[1]["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool"));
    assert!(!repair["parts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "search_document" && p["status"] == "ok"));

    ask(&svc, conv, "read", "Which rows in roster.csv are missing a code?", json!([])).await;
    let calls = seen.lock().unwrap().clone();
    assert!(offered(&calls[2]).iter().any(|s| s == "query_table"));
    assert!(calls[3]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["role"] == "tool" && m["content"].to_string().contains("781")));

    let report = ask(&svc, conv, "report", "The monitor still crashes on startup.", json!([])).await;
    let calls = seen.lock().unwrap().clone();
    assert!(!offered(&calls[4])
        .iter()
        .any(|s| matches!(s.as_str(), "search_document" | "query_table")));
    assert!(!report["parts"].as_array().unwrap().iter().any(|p| p["name"] == "query_table"));
    let refused = send(&svc, conv, "loop", request, json!([])).await;
    assert_eq!(refused["status"], "failed", "{refused}");
    assert_eq!(seen.lock().unwrap().len(), 8);
    assert!(!refused["parts"].as_array().unwrap().iter().any(|p| p["type"] == "tool_call"));

    for project in ["chat/other", "chat/beacon"] {
        let body = serde_json::to_vec(&json!({"project":project})).unwrap();
        let (status, _) = call(&svc, "PATCH", &format!("/conversations/{conv}"), body, vec![]).await;
        assert_eq!(status, 200);
        if project == "chat/other" {
            ask(&svc, conv, "moved", request, json!([])).await;
            assert!(offered(&seen.lock().unwrap()[8]).iter().any(|s| s == "search_document"));
        }
    }

    let explain = ask(
        &svc,
        conv,
        "explain",
        "Non si avvia. Non toccare il codice, spiegami soltanto perché.",
        json!([]),
    )
    .await;
    assert!(!explain["parts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| matches!(p["type"].as_str(), Some("job" | "file"))));
    assert!(!seen.lock().unwrap()[9]["tools"].as_array().into_iter().flatten().any(|t| matches!(
        t["function"]["name"].as_str(),
        Some("start_project" | "write_file" | "search_document")
    )));

    std::fs::remove_dir_all(root).unwrap();
}
