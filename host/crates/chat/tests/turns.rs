//! The contract's turn rules (docs/0.5.0/chat-protocol.md §4, §5, §6) through the API.

mod common;

use common::*;
use serde_json::{json, Value};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_streams_one_turn_in_order_with_gap_free_seq() {
    let (svc, _) = service("send");
    let conv = conversation(&svc).await;
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let mut stream = Stream::open(
        &svc,
        &format!("/conversations/{conv}/stream?after={}", snap["seq"]),
    )
    .await;
    let hello = stream.next().await.unwrap();
    assert_eq!(
        (hello.0, hello.1.as_str()),
        (None, "hello"),
        "hello first, not numbered"
    );

    let sent = send(
        &svc,
        &conv,
        "c1",
        "Hello\tthere \"friend\" -- it's 3,5\r\nok",
    )
    .await;
    assert_eq!(sent["user"]["status"], "complete");
    assert_eq!(sent["assistant"]["status"], "running");
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    let frames = stream.until(finished(&answer)).await;
    let names: Vec<&str> = frames.iter().map(|f| f.1.as_str()).collect();
    assert_eq!(
        &names[..4],
        [
            "message.created",
            "message.created",
            "conversation.updated",
            "turn.started"
        ]
    );
    assert!(names.contains(&"thinking.delta") || names.contains(&"part.added"));
    assert_eq!(
        names[names.len() - 2..],
        ["message.updated", "turn.finished"]
    );
    let seqs: Vec<i64> = frames.iter().map(|f| f.0.unwrap()).collect();
    for w in seqs.windows(2) {
        assert_eq!(w[1], w[0] + 1, "seq is gap-free: {seqs:?}");
    }
    assert_eq!(frames.last().unwrap().2["data"]["status"], "complete");

    // Fidelity: the question's bytes come back unchanged, in the answer and the snapshot.
    let m = settled(&svc, &conv, &answer).await;
    let text: String = m["parts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["type"] == "text")
        .map(|p| p["text"].as_str().unwrap())
        .collect();
    assert_eq!(text, "You said: Hello\tthere \"friend\" -- it's 3,5\r\nok");
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(
        snap["conversation"]["title"],
        "Hello\tthere \"friend\" -- it's 3,5"
    );
    assert_eq!(snap["conversation"]["current_message_id"], answer.as_str());
    assert_eq!(snap["seq"], seqs.last().copied().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repeated_send_returns_the_first_result_and_a_changed_one_is_refused() {
    let (svc, _) = service("idem");
    let conv = conversation(&svc).await;
    let first = send(&svc, &conv, "same", "one").await;
    let (status, again) = call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/messages"),
        json!({"client_message_id": "same", "text": "one"}),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(again, first);
    let (status, err) = call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/messages"),
        json!({"client_message_id": "same", "text": "two"}),
    )
    .await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (409, Some("id_reused"))
    );
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(
        snap["messages"].as_array().unwrap().len(),
        2,
        "nothing added twice"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_during_a_turn_is_queued_never_refused_and_runs_after() {
    let (svc, release) = service("queue");
    let conv = conversation(&svc).await;
    let first = send(&svc, &conv, "a", "[wait] one").await;
    let second = send(&svc, &conv, "b", "two").await;
    assert_eq!(second["assistant"]["status"], "queued");
    assert_eq!(
        second["user"]["parent_id"], first["assistant"]["id"],
        "the queued question follows the running answer"
    );
    release.notify_one();
    let a = settled(&svc, &conv, first["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(a["status"], "complete");
    let b = settled(&svc, &conv, second["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(b["status"], "complete");
    assert!(b["parts"].to_string().contains("You said: two"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_ends_the_running_and_the_queued_turns_and_a_send_after_it_is_queued() {
    let (svc, _) = service("stop");
    let conv = conversation(&svc).await;
    let (_, empty) = call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/stop"),
        json!({}),
    )
    .await;
    assert_eq!(
        empty,
        json!({"stopping": {"message_ids": [], "job_ids": []}}),
        "nothing running: empty lists"
    );

    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    stream.next().await.unwrap();
    let running = send(&svc, &conv, "a", "[wait] long").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let queued = send(&svc, &conv, "b", "next").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, stop) = call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/stop"),
        json!({"client_id": "w1"}),
    )
    .await;
    assert_eq!(status, 202);
    assert_eq!(stop["stopping"]["message_ids"], json!([running, queued]));
    // Rule 3: a send right after Stop is accepted and waits behind the ending turn.
    let after = send(&svc, &conv, "c", "after stop").await;
    let after_id = after["assistant"]["id"].as_str().unwrap().to_string();
    assert_eq!(after["assistant"]["status"], "queued");

    let frames = stream.until(finished(&after_id)).await;
    let ends: Vec<(String, String)> = frames
        .iter()
        .filter(|f| f.1 == "turn.finished")
        .map(|f| {
            (
                f.2["data"]["message_id"].as_str().unwrap().to_string(),
                f.2["data"]["status"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        ends,
        vec![
            (queued.clone(), "stopped".into()),
            (running.clone(), "stopped".into()),
            (after_id.clone(), "complete".into())
        ]
    );
    let m = settled(&svc, &conv, &running).await;
    assert_eq!(
        m["parts"][0]["text"], "waiting",
        "text written before the Stop stays"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_while_a_job_runs_is_its_correction_and_stop_stops_the_job() {
    let (svc, _) = service("job");
    let conv = conversation(&svc).await;
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    stream.next().await.unwrap();
    let turn = send(&svc, &conv, "a", "[job] [prepare] make a page").await;
    let answer = turn["assistant"]["id"].as_str().unwrap().to_string();
    let started = stream.until(|f| f.1 == "job.file_changed").await;
    let phases: Vec<_> = started.iter().filter(|f| f.1 == "job.progress")
        .map(|f| f.2["data"]["progress"]["phase"].as_str().unwrap()).collect();
    assert_eq!(phases, ["generation", "preparing_file", "preparing_edit", "generation"],
        "rapid phase boundaries survive throttling, duplicate snapshots do not");
    let job_id = started.iter().find(|f| f.1 == "job.started").unwrap().2["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(started
        .iter()
        .any(|f| f.1 == "part.added" && f.2["data"]["part"]["type"] == "job"));

    let correction = send(&svc, &conv, "b", "make it blue").await;
    assert_eq!(
        correction["assistant"]["id"],
        answer.as_str(),
        "the running answer is the one that hears it"
    );
    let frames = stream.until(finished(&answer)).await;
    let got = frames
        .iter()
        .find(|f| f.1 == "job.correction_received")
        .unwrap();
    assert_eq!(got.2["data"]["job_id"], job_id.as_str());
    let done = frames.iter().find(|f| f.1 == "job.finished").unwrap();
    assert_eq!(done.2["data"]["status"], "delivered");
    assert_eq!(
        done.2["data"]["delivery"]["summary"],
        "Done; noted: make it blue"
    );
    assert!(
        !done.2["data"].to_string().contains("verified"),
        "a delivery shows facts, no verdict"
    );
    let (_, job) = call(&svc, "GET", &format!("/jobs/{job_id}"), Value::Null).await;
    assert_eq!(
        job["steps"][0]["status"], "ok",
        "a step's end replaces its start"
    );

    // The next request in this conversation finds the job's folder (the runner works there again).
    let turn = send(&svc, &conv, "l", "[last-job]").await;
    let said = turn["assistant"]["id"].as_str().unwrap().to_string();
    stream.until(finished(&said)).await;
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let text = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == said.as_str()).unwrap()["parts"]
        .to_string();
    assert!(text.contains("/tmp/demo"), "the last job's folder: {text}");

    // A second job, stopped.
    let turn = send(&svc, &conv, "c", "[job] another").await;
    let answer = turn["assistant"]["id"].as_str().unwrap().to_string();
    stream.until(|f| f.1 == "job.started").await;
    let (_, stop) = call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/stop"),
        json!({}),
    )
    .await;
    assert_eq!(stop["stopping"]["job_ids"].as_array().unwrap().len(), 1);
    let frames = stream.until(finished(&answer)).await;
    assert_eq!(
        frames.iter().find(|f| f.1 == "job.finished").unwrap().2["data"]["status"],
        "stopped"
    );
    assert_eq!(frames.last().unwrap().2["data"]["status"], "stopped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answered_cards_are_listed_by_conversation_so_a_reload_draws_them_again() {
    let (svc, _) = service("cards-after-reload");
    let (a, b) = (conversation(&svc).await, conversation(&svc).await);
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();
    let answer = send(&svc, &a, "a", "[ask] colour").await["assistant"]["id"].as_str().unwrap().to_string();
    let in_a = app.until(|f| f.1 == "approval.requested").await.last().unwrap().2["data"]["id"].as_str().unwrap().to_string();
    let (status, _) = call(&svc, "POST", &format!("/approvals/{in_a}"), json!({"answer_id": "k1", "choice": 0})).await;
    assert_eq!(status, 200);
    settled(&svc, &a, &answer).await;
    send(&svc, &b, "b", "[ask] colour").await;
    let in_b = app.until(|f| f.1 == "approval.requested").await.last().unwrap().2["data"]["id"].as_str().unwrap().to_string();

    let ids = |v: &Value| v["approvals"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let (_, all_a) = call(&svc, "GET", &format!("/approvals?conversation={a}&status=all"), Value::Null).await;
    assert_eq!(ids(&all_a), vec![in_a.clone()], "the answered card of this conversation, with its answer");
    assert_eq!(all_a["approvals"][0]["status"], "answered");
    assert_eq!(all_a["approvals"][0]["answer"]["choice"], 0);
    let (_, pending_a) = call(&svc, "GET", &format!("/approvals?conversation={a}"), Value::Null).await;
    assert!(ids(&pending_a).is_empty(), "pending is still the default");
    let (_, answered) = call(&svc, "GET", "/approvals?status=answered", Value::Null).await;
    assert_eq!(ids(&answered), vec![in_a.clone()], "answered means answered: never the pending ones");
    let (_, pending) = call(&svc, "GET", "/approvals", Value::Null).await;
    assert_eq!(ids(&pending), vec![in_b.clone()]);
    let (_, all) = call(&svc, "GET", "/approvals?status=all", Value::Null).await;
    assert_eq!(ids(&all), vec![in_a, in_b], "oldest first");
    let (status, bad) = call(&svc, "GET", "/approvals?status=maybe", Value::Null).await;
    assert_eq!((status, bad["error"]["code"].as_str()), (400, Some("invalid")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_card_waits_for_the_answer_and_a_repeat_keeps_the_first() {
    let (svc, _) = service("ask");
    let conv = conversation(&svc).await;
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();
    let answer = send(&svc, &conv, "a", "[ask] colour").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let frames = app.until(|f| f.1 == "approval.requested").await;
    let approval = frames.last().unwrap().2["data"].clone();
    assert_eq!(approval["options"], json!(["red", "blue"]));
    assert_eq!(approval["conversation_id"], conv.as_str());
    let id = approval["id"].as_str().unwrap();
    let (_, pending) = call(&svc, "GET", "/approvals", Value::Null).await;
    assert_eq!(pending["approvals"].as_array().unwrap().len(), 1);

    let (status, bad) = call(
        &svc,
        "POST",
        &format!("/approvals/{id}"),
        json!({"answer_id": "k1", "choice": 7}),
    )
    .await;
    assert_eq!(
        (status, bad["error"]["code"].as_str()),
        (400, Some("invalid"))
    );
    let (status, a) = call(
        &svc,
        "POST",
        &format!("/approvals/{id}"),
        json!({"answer_id": "k1", "choice": 1}),
    )
    .await;
    assert_eq!((status, a["status"].as_str()), (200, Some("answered")));
    let (_, again) = call(
        &svc,
        "POST",
        &format!("/approvals/{id}"),
        json!({"answer_id": "k1", "choice": 0}),
    )
    .await;
    assert_eq!(
        again["answer"]["choice"], 1,
        "a repeat returns the answer taken"
    );
    let m = settled(&svc, &conv, &answer).await;
    assert!(m["parts"].to_string().contains("You chose option 1."));
    assert_eq!(m["parts"][0]["type"], "approval");

    // «Decidi tu» is a null choice and survives the store.
    let answer = send(&svc, &conv, "b", "[ask] again").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let id = app
        .until(|f| f.1 == "approval.requested")
        .await
        .last()
        .unwrap()
        .2["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, a) = call(
        &svc,
        "POST",
        &format!("/approvals/{id}"),
        json!({"answer_id": "k2", "choice": null}),
    )
    .await;
    assert_eq!(a["answer"]["choice"], Value::Null);
    assert!(a["answer"].as_object().unwrap().contains_key("choice"));
    let m = settled(&svc, &conv, &answer).await;
    assert!(m["parts"].to_string().contains("I decided myself."));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unanswered_card_expires_and_stop_withdraws_one() {
    let config = earendel_chat::Config {
        approval_wait: Box::new(|| std::time::Duration::from_millis(200)),
        ..earendel_chat::Config::default()
    };
    let (svc, _) = service_with("expire", config);
    let conv = conversation(&svc).await;
    let answer = send(&svc, &conv, "a", "[ask] x").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let m = settled(&svc, &conv, &answer).await;
    assert!(m["parts"].to_string().contains("I decided myself."));
    let id = m["parts"][0]["approval_id"].as_str().unwrap();
    let (_, a) = call(
        &svc,
        "POST",
        &format!("/approvals/{id}"),
        json!({"answer_id": "late", "choice": 0}),
    )
    .await;
    assert_eq!(
        a["status"], "expired",
        "an answer after the wait changes nothing"
    );

    let (svc, _) = service("withdraw");
    let conv = conversation(&svc).await;
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    let answer = send(&svc, &conv, "a", "[ask] y").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    stream.until(|f| f.1 == "approval.requested").await;
    call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/stop"),
        json!({}),
    )
    .await;
    let frames = stream.until(finished(&answer)).await;
    assert_eq!(
        frames
            .iter()
            .find(|f| f.1 == "approval.resolved")
            .unwrap()
            .2["data"]["status"],
        "withdrawn"
    );
    assert_eq!(frames.last().unwrap().2["data"]["status"], "stopped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn edit_and_regenerate_add_siblings_and_move_the_branch() {
    let (svc, _) = service("tree");
    let conv = conversation(&svc).await;
    let first = send(&svc, &conv, "a", "first").await;
    let user = first["user"]["id"].as_str().unwrap().to_string();
    let answer = first["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;

    let (status, regen) = call(
        &svc,
        "POST",
        &format!("/messages/{answer}/regenerate"),
        json!({"client_message_id": "r1"}),
    )
    .await;
    assert_eq!(status, 202);
    assert!(regen.get("user").is_none());
    assert_eq!(regen["assistant"]["parent_id"], user.as_str());
    let second = regen["assistant"]["id"].as_str().unwrap().to_string();
    let m = settled(&svc, &conv, &second).await;
    assert!(
        m["parts"].to_string().contains("You said: first"),
        "the regenerated answer reads the same question"
    );

    let (status, edit) = call(
        &svc,
        "POST",
        &format!("/messages/{user}/edit"),
        json!({"client_message_id": "e1", "text": "first, edited"}),
    )
    .await;
    assert_eq!(status, 202);
    assert_eq!(
        edit["user"]["parent_id"],
        Value::Null,
        "a sibling of the first question"
    );
    let third = edit["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &third).await;
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(
        snap["messages"].as_array().unwrap().len(),
        5,
        "nothing deleted"
    );
    assert_eq!(snap["conversation"]["current_message_id"], third.as_str());

    let (status, _) = call(
        &svc,
        "POST",
        &format!("/messages/{answer}/edit"),
        json!({"client_message_id": "e2", "text": "x"}),
    )
    .await;
    assert_eq!(status, 400, "an answer is regenerated, not edited");
    let (status, c) = call(
        &svc,
        "PATCH",
        &format!("/conversations/{conv}"),
        json!({"current_message_id": answer, "pinned": true, "folder_id": null}),
    )
    .await;
    assert_eq!(
        (
            status,
            c["current_message_id"].as_str(),
            c["pinned"].as_bool()
        ),
        (200, Some(answer.as_str()), Some(true))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_call_is_a_part_that_finishes_with_its_output() {
    let (svc, _) = service("tool");
    let conv = conversation(&svc).await;
    let answer = send(&svc, &conv, "a", "[tool] list").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let m = settled(&svc, &conv, &answer).await;
    let call_part = &m["parts"][0];
    assert_eq!(
        (
            call_part["type"].as_str(),
            call_part["status"].as_str(),
            call_part["output"].as_str()
        ),
        (Some("tool_call"), Some("ok"), Some("a.txt\n"))
    );
    assert_eq!(m["parts"][1]["type"], "thinking");
    assert_eq!(m["parts"][1]["duration_ms"], 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_resumes_after_a_seq_and_asks_for_a_snapshot_when_it_is_gone() {
    let (svc, _) = service("resume");
    let conv = conversation(&svc).await;
    let answer = send(&svc, &conv, "a", "one").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    settled(&svc, &conv, &answer).await;
    let mut all = Stream::open(&svc, &format!("/conversations/{conv}/stream?after=0")).await;
    all.next().await.unwrap();
    let frames = all.until(finished(&answer)).await;
    assert_eq!(frames[0].0, Some(1));
    let mid = frames[3].0.unwrap();
    let mut resumed =
        Stream::open(&svc, &format!("/conversations/{conv}/stream?after={mid}")).await;
    resumed.next().await.unwrap();
    let again = resumed.until(finished(&answer)).await;
    assert_eq!(
        again.iter().map(|f| f.0).collect::<Vec<_>>(),
        frames[4..].iter().map(|f| f.0).collect::<Vec<_>>()
    );

    assert!(svc.prune_events(std::time::Duration::ZERO).unwrap() > 0);
    let mut old = Stream::open(&svc, &format!("/conversations/{conv}/stream?after=2")).await;
    assert_eq!(old.next().await.unwrap().1, "hello");
    assert_eq!(old.next().await.unwrap().1, "snapshot_required");
    assert!(
        old.next().await.is_none(),
        "the client reloads the snapshot"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_app_stream_carries_list_events_and_its_own_numbering() {
    let (svc, _) = service("app");
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();
    let conv = conversation(&svc).await;
    let answer = send(&svc, &conv, "a", "hi").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let frames = app.until(finished(&answer)).await;
    let names: Vec<&str> = frames.iter().map(|f| f.1.as_str()).collect();
    assert_eq!(
        names,
        [
            "conversation.created",
            "conversation.updated",
            "turn.started",
            "conversation.updated",
            "turn.finished"
        ]
    );
    assert_eq!(
        frames.iter().map(|f| f.0.unwrap()).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    assert!(frames
        .iter()
        .all(|f| f.2["conversation_id"] == conv.as_str()));
    call(
        &svc,
        "DELETE",
        &format!("/conversations/{conv}"),
        Value::Null,
    )
    .await;
    let gone = app.next().await.unwrap();
    assert_eq!(
        (gone.1.as_str(), gone.2["data"]["id"].as_str()),
        ("conversation.deleted", Some(conv.as_str()))
    );
    let (status, _) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(status, 404);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_ends_what_was_running_as_failed() {
    let dir = temp_dir("restart");
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    let conv;
    let answer;
    {
        let svc = earendel_chat::ChatService::open(
            &dir,
            earendel_chat::Config::default(),
            std::sync::Arc::new(Scripted {
                release: release.clone(),
            }),
        )
        .unwrap();
        conv = conversation(&svc).await;
        answer = send(&svc, &conv, "a", "[wait] forever").await["assistant"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let svc = earendel_chat::ChatService::open(
        &dir,
        earendel_chat::Config::default(),
        std::sync::Arc::new(Scripted { release }),
    )
    .unwrap();
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let m = snap["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == answer.as_str())
        .unwrap()
        .clone();
    assert_eq!(m["status"], "failed");
    assert_eq!(m["error"], earendel_chat::service::RESTARTED);
    // And the conversation works again.
    let next = send(&svc, &conv, "b", "again").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(settled(&svc, &conv, &next).await["status"], "complete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_after_the_job_finished_is_queued_not_a_lost_correction() {
    let (svc, release) = service("jobend");
    let conv = conversation(&svc).await;
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    stream.next().await.unwrap();
    let first = send(&svc, &conv, "a", "[jobend] quick").await["assistant"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    stream.until(|f| f.1 == "job.finished").await;
    let next = send(&svc, &conv, "b", "and now?").await;
    assert_eq!(
        next["assistant"]["status"], "queued",
        "the job has ended: the words wait for their own answer"
    );
    release.notify_one();
    let frames = stream
        .until(finished(next["assistant"]["id"].as_str().unwrap()))
        .await;
    assert!(frames.iter().all(|f| f.1 != "job.correction_received"));
    assert_eq!(settled(&svc, &conv, &first).await["status"], "complete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_message_id_used_by_another_command_is_a_reused_id() {
    let (svc, _) = service("cmid");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "same", "one").await;
    settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let user = sent["user"]["id"].as_str().unwrap();
    let (status, err) = call(
        &svc,
        "POST",
        &format!("/messages/{user}/edit"),
        json!({"client_message_id": "same", "text": "two"}),
    )
    .await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (409, Some("id_reused"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_asked_from_a_job_thread_is_polled_until_answered_or_expired() {
    let (svc, _) = service("poll");
    let conv = conversation(&svc).await;
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    let ask = || earendel_chat::Ask {
        command: Some("rm -rf build".into()),
        reason: Some("deletes files".into()),
        ..Default::default()
    };
    let a = svc
        .request_approval(
            Some(&conv),
            None,
            Some("j1"),
            ask(),
            std::time::Duration::from_secs(60),
        )
        .unwrap();
    assert!(a.id.starts_with("chat-"));
    let shown = stream.until(|f| f.1 == "approval.requested").await;
    assert_eq!(shown.last().unwrap().2["data"]["command"], "rm -rf build");
    assert_eq!(
        svc.poll_approval(&a.id).unwrap().status,
        earendel_chat::model::ApprovalStatus::Pending
    );
    let (status, _) = call(
        &svc,
        "POST",
        &format!("/approvals/{}", a.id),
        json!({"answer_id": "k", "allow": true}),
    )
    .await;
    assert_eq!(status, 200);
    let got = svc.poll_approval(&a.id).unwrap();
    assert_eq!(got.status, earendel_chat::model::ApprovalStatus::Answered);

    let late = svc
        .request_approval(
            Some(&conv),
            None,
            None,
            ask(),
            std::time::Duration::from_millis(50),
        )
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    assert_eq!(
        svc.poll_approval(&late.id).unwrap().status,
        earendel_chat::model::ApprovalStatus::Expired
    );

    let gone = svc
        .request_approval(
            Some(&conv),
            None,
            None,
            ask(),
            std::time::Duration::from_secs(60),
        )
        .unwrap();
    svc.withdraw_approval(&gone.id);
    assert_eq!(
        svc.poll_approval(&gone.id).unwrap().status,
        earendel_chat::model::ApprovalStatus::Withdrawn
    );
}

/// A chat's project is a stored fact (Giuseppe, 2026-12-10, option A): the project a job made is
/// written on the conversation and announced, and the person's move to «Chat» (null) stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_project_a_job_made_is_stored_on_the_conversation() {
    let (svc, _) = service("made-project");
    let conv = conversation(&svc).await;
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream?after={}", snap["seq"])).await;
    let sent = send(&svc, &conv, "p", "[project chat/orione-abc123]").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    let frames = stream.until(finished(&answer)).await;
    assert!(frames.iter().any(|f| f.1 == "conversation.updated" && f.2["data"]["project"] == "chat/orione-abc123"), "the change is announced");
    let (_, got) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(got["conversation"]["project"], "chat/orione-abc123");
    let (status, _) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"project": null})).await;
    assert_eq!(status, 200);
    let (_, got) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(got["conversation"]["project"], Value::Null, "the move to «Chat» stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guarded_project_sends_never_become_corrections_or_queued_work() {
    let (svc, _) = service("guarded-running");
    let chat = "agent_a_fe2134567890abcde1234567890abcde";
    let path = format!("/conversations/{chat}");
    assert_eq!(call(&svc, "POST", "/conversations", json!({"id":chat})).await.0, 201);
    let mut stream = Stream::open(&svc, &format!("{path}/stream")).await;
    stream.next().await.unwrap();
    let turn = send(&svc, chat, "manual", "[job] test").await;
    let answer = &turn["assistant"]["id"];
    stream.until(|f| f.1 == "job.file_changed").await;
    for body in [
        json!({"client_message_id":"pair_a_fe2134567890abcde1234567890abcde","text":"build a UI"}),
        json!({"client_message_id":"resume","parent_id":answer,"text":"Resume the interrupted project job"}),
        json!({"client_message_id":"resume_it","parent_id":answer,"text":"Riprendi il lavoro interrotto sul progetto"}),
        json!({"client_message_id":"check_a9abefe581534b96ac6be6f5c80f876a_1234567890abcdef12345678","parent_id":answer,"text":"Check the current project"}),
    ] {
        let (status, err) = call(&svc, "POST", &format!("{path}/messages"), body).await;
        assert_eq!((status, err["error"]["code"].as_str()), (409, Some("busy")), "{err}");
    }
    let (_, snap) = call(&svc, "GET", &path, Value::Null).await;
    assert_eq!(snap["messages"].as_array().unwrap().len(), 2);
    assert_eq!(snap["conversation"]["current_message_id"], *answer);
    call(&svc, "POST", &format!("{path}/stop"), json!({})).await;
    stream.until(finished(answer.as_str().unwrap())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reviewed_check_stays_with_its_source_project_and_current_turn() {
    let (svc, _) = service("check-origin");
    let source = conversation(&svc).await;
    let sent = send(&svc, &source, "first", "[jobin /tmp/projects/chat/demo/.worktrees/a]").await;
    settled(&svc, &source, sent["assistant"]["id"].as_str().unwrap()).await;
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{source}"), Value::Null).await;
    let job = snap["jobs"][0]["id"].as_str().unwrap();
    let chat = conversation(&svc).await;
    let path = format!("/conversations/{chat}/messages");
    let request = json!({"client_message_id":format!("check_{job}_1234567890abcdef12345678"),"text":"Run the check"});
    let different = send(&svc, &chat, "different", "[project chat/demo/.worktrees/b]").await;
    let leaf = different["assistant"]["id"].as_str().unwrap();
    settled(&svc, &chat, leaf).await;
    let mut bound = request.clone();
    bound["parent_id"] = json!(leaf);
    assert_eq!(call(&svc, "POST", &path, bound.clone()).await.0, 409);
    let same = send(&svc, &chat, "same", "[project chat/demo/.worktrees/a]").await;
    let latest = same["assistant"]["id"].as_str().unwrap();
    settled(&svc, &chat, latest).await;
    assert_eq!(call(&svc, "POST", &path, bound.clone()).await.0, 409);
    bound["parent_id"] = json!(latest);
    let (status, result) = call(&svc, "POST", &path, bound.clone()).await;
    assert_eq!(status, 202, "{result}");
    settled(&svc, &chat, result["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(call(&svc, "POST", &path, bound).await, (200, result));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guarded_project_sends_check_the_saved_leaf_and_preserve_replays() {
    let (svc, _) = service("guarded-leaf");
    let chat = "agent_b_fe2134567890abcde1234567890abcde";
    let path = format!("/conversations/{chat}/messages");
    assert_eq!(call(&svc, "POST", "/conversations", json!({"id":chat})).await.0, 201);
    let first = json!({"client_message_id":"pair_b_fe2134567890abcde1234567890abcde","text":"build a UI"});
    let (status, sent) = call(&svc, "POST", &path, first.clone()).await;
    assert_eq!(status, 202);
    let parent = &sent["assistant"]["id"];
    settled(&svc, chat, parent.as_str().unwrap()).await;
    assert_eq!(call(&svc, "POST", &path, first).await, (200, sent.clone()));
    let resume = json!({"client_message_id":"resume","parent_id":parent,"text":"Resume the interrupted project job"});
    let (status, resumed) = call(&svc, "POST", &path, resume.clone()).await;
    assert_eq!(status, 202);
    assert_eq!(resumed["user"]["parent_id"], *parent);
    settled(&svc, chat, resumed["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(call(&svc, "POST", &path, resume).await, (200, resumed));
    for body in [
        json!({"client_message_id":"pair_other","text":"different assignment"}),
        json!({"client_message_id":"late","parent_id":parent,"text":"Riprendi il lavoro interrotto sul progetto"}),
    ] {
        assert_eq!(call(&svc, "POST", &path, body).await.0, 409);
    }
    // Selecting a non-leaf in another window must not enable an old resume button.
    let selected = call(&svc, "PATCH", &format!("/conversations/{chat}"), json!({"current_message_id":parent})).await;
    assert_eq!(selected.1["current_message_id"], *parent);
    let stale = json!({"client_message_id":"stale","parent_id":parent,"text":"Resume the interrupted project job"});
    assert_eq!(call(&svc, "POST", &path, stale).await.0, 409);
    // A plain send still follows the current branch.
    assert_eq!(send(&svc, chat, "ordinary", "hello").await["assistant"]["status"], "running");
}


#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_first_active_answer_can_replace_an_automatic_title() {
    use earendel_chat::service::{Config, Runner, TurnEnd, TurnFuture, TurnInput, TurnSink};
    use std::sync::Arc;
    use tokio::sync::Notify;
    struct Naming(Arc<Notify>);
    impl Runner for Naming {
        fn run(&self, _: TurnInput, sink: TurnSink) -> TurnFuture {
            let gate = self.0.clone();
            Box::pin(async move {
                gate.notified().await;
                sink.suggest_title("Transit  routes").unwrap();
                assert!(!sink.suggest_title("A second suggestion").unwrap());
                sink.text("Ready").unwrap();
                TurnEnd::complete()
            })
        }
    }
    let gate = Arc::new(Notify::new());
    let svc = earendel_chat::ChatService::open(&temp_dir("provisional-title"), Config::default(), Arc::new(Naming(gate.clone()))).unwrap();
    let question = "Please make a map of transit routes";
    for (i, chosen) in [None, Some("My own title"), Some(question)].into_iter().enumerate() {
        let conv = conversation(&svc).await;
        let url = format!("/conversations/{conv}");
        let mut stream = Stream::open(&svc, &format!("{url}/stream")).await;
        let sent = send(&svc, &conv, "first", question).await;
        if let Some(title) = chosen {
            assert_eq!(call(&svc, "PATCH", &url, json!({"title":title})).await.0, 200);
        }
        gate.notify_one();
        let frames = stream.until(finished(sent["assistant"]["id"].as_str().unwrap())).await;
        let changes: Vec<_> = frames.iter().filter(|f| f.1 == "conversation.updated").map(|f| &f.2["data"]).collect();
        if i == 0 {
            let first = changes.iter().find(|c| c["title"] == question).unwrap();
            let renamed = changes.iter().find(|c| c["title"] == "Transit routes").unwrap();
            assert_eq!(first["updated_at"], renamed["updated_at"]);
            assert_eq!(first["last_read_at"], renamed["last_read_at"]);
        }
        let expected = chosen.unwrap_or("Transit routes");
        assert_eq!(call(&svc, "GET", &url, Value::Null).await.1["conversation"]["title"], expected);
        let sent = send(&svc, &conv, "next", "Another request").await;
        gate.notify_one();
        settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
        assert_eq!(call(&svc, "GET", &url, Value::Null).await.1["conversation"]["title"], expected);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_project_updates_follow_the_message_the_actor_read_and_survive_delivery() {
    let (svc, _) = service("live-project-updates");
    let conv = conversation(&svc).await;
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    stream.next().await.unwrap();
    let turn = send(&svc, &conv, "a", "[updates]").await;
    let answer = turn["assistant"]["id"].as_str().unwrap();
    let frames = stream.until(|f| f.1 == "job.update").await;
    let first = &frames.last().unwrap().2["data"];
    assert_eq!(first["update"]["after_message_id"], answer);
    let b = send(&svc, &conv, "b", "How is it going?").await;
    let c = send(&svc, &conv, "c", "And the tests?").await;
    assert_eq!(c["user"]["parent_id"], b["user"]["id"]);
    let frames = stream.until(finished(answer)).await;
    let replies: Vec<_> = frames.iter().filter(|f| f.1 == "job.update").collect();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0].2["data"]["update"]["after_message_id"], b["user"]["id"]);
    assert_eq!(replies[1].2["data"]["update"]["after_message_id"], c["user"]["id"]);
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let job = &snap["jobs"][0];
    assert_eq!(job["status"], "delivered");
    assert_eq!(job["updates"].as_array().unwrap().len(), 3);
    assert_eq!(job["updates"][2]["text"], "Running the checks.");
    assert_eq!(job["steps"].as_array().unwrap().len(), 60);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_sign_in_rejects_text_and_delegation_before_saving_an_answer() {
    use earendel_chat::model::{ApprovalKind, ApprovalStatus};
    let (svc, _) = service("browser-sign-in");
    let conv = conversation(&svc).await;
    for choice in [0, 1] {
        let ask = earendel_chat::Ask {
            kind: Some(ApprovalKind::Question),
            reason: Some("browser_sign_in".into()),
            question: Some("Ready to read this page?".into()),
            options: Some(vec!["Close".into(), "Read".into()]),
            ..Default::default()
        };
        let card = svc
            .request_approval(Some(&conv), None, None, ask, std::time::Duration::from_secs(60))
            .unwrap();
        let path = format!("/approvals/{}", card.id);
        for body in [
            json!({"answer_id":"bad", "text":"unexpected content"}),
            json!({"answer_id":"bad", "choice":1, "text":"unexpected content"}),
            json!({"answer_id":"bad", "choice":null}),
            json!({"answer_id":"bad", "choice":2}),
            json!({"answer_id":"bad", "allow":true}),
        ] {
            let (status, response) = call(&svc, "POST", &path, body).await;
            assert_eq!(status, 400);
            assert!(!response.to_string().contains("unexpected content"));
            let pending = svc.poll_approval(&card.id).unwrap();
            assert_eq!(pending.status, ApprovalStatus::Pending);
            assert!(pending.answer.is_none());
        }
        let body = json!({"answer_id":"explicit", "choice":choice});
        let (status, result) = call(&svc, "POST", &path, body).await;
        assert_eq!(status, 200);
        assert_eq!(result["answer"]["choice"], choice);
        assert!(result["answer"].get("text").is_none());
    }
}
