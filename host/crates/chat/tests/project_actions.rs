//! The native UI talks to these authenticated routes. Never run a real provider in tests.
mod common;

use common::*;
use earendel_chat::{ChatService, Config};
use serde_json::{json, Value};

fn app(level: &'static str) -> ChatService {
    let dir = temp_dir("explicit-projects");
    for project in ["studio", "other"] {
        std::fs::create_dir(dir.join(project)).unwrap();
    }
    service_with(
        "actions",
        Config {
            project_folder: Some(Box::new(move |name| {
                matches!(name, "studio" | "other").then(|| (name.into(), dir.join(name)))
            })),
            terminal_level: Some(Box::new(move || level.into())),
            ..Config::default()
        },
    )
    .0
}

async fn chat(svc: &ChatService, name: &str) -> String {
    let (status, data) = call(svc, "POST", "/conversations", json!({"project":name})).await;
    assert_eq!(status, 201);
    data["id"].as_str().unwrap().into()
}

#[tokio::test]
async fn project_decision_available_in_sibling_chat_and_removable_there() {
    let s = app("protected");
    let a = chat(&s, "studio").await;
    let b = chat(&s, "studio").await;
    let c = chat(&s, "other").await;
    let (code, saved) = call(
        &s,
        "POST",
        "/project-notes",
        json!({
            "conversation_id":a,"project":"studio","text":"  Totals include tax. "
        }),
    )
    .await;
    assert_eq!(code, 201, "{saved}");
    assert_eq!(saved["text"], "Totals include tax.");
    assert_eq!(saved["conversation_id"], a);
    let list = format!("/project-notes?conversation_id={b}&project=studio");
    let outside = format!("/project-notes?conversation_id={c}&project=other");
    assert_eq!(
        call(&s, "GET", &outside, Value::Null).await.1["notes"],
        json!([])
    );
    let remove = "/project-notes/remove";
    assert_eq!(
        call(
            &s,
            "POST",
            remove,
            json!({"conversation_id":c,"project":"other","id":saved["id"]})
        )
        .await
        .0,
        404
    );
    assert_eq!(
        call(&s, "GET", &list, Value::Null).await.1["notes"],
        json!([saved])
    );
    assert_eq!(
        call(
            &s,
            "POST",
            remove,
            json!({"conversation_id":b,"project":"studio","id":saved["id"]})
        )
        .await
        .0,
        200
    );
    assert_eq!(
        call(&s, "GET", &list, Value::Null).await.1["notes"],
        json!([])
    );
}

#[tokio::test]
async fn a_panel_left_open_while_the_project_changed_cannot_read_or_send() {
    let s = app("open");
    let id = chat(&s, "studio").await;
    assert_eq!(
        call(
            &s,
            "PATCH",
            &format!("/conversations/{id}"),
            json!({"project":"other"})
        )
        .await
        .0,
        200
    );
    for route in ["/project-notes", "/assignments"] {
        let path = format!("{route}?conversation_id={id}&project=studio");
        let (code, body) = call(&s, "GET", &path, Value::Null).await;
        assert_eq!(
            (code, body["error"]["code"].as_str()),
            (409, Some("project_changed"))
        );
    }
    for (route, cmd) in [
        (
            "/project-notes",
            json!({"conversation_id":id,"project":"studio","text":"do not save"}),
        ),
        (
            "/project-notes/remove",
            json!({"conversation_id":id,"project":"studio","id":"x"}),
        ),
        (
            "/assignments",
            json!({"conversation_id":id,"project":"studio","agent":"invalid","task":"do not run"}),
        ),
    ] {
        let (code, body) = call(&s, "POST", route, cmd).await;
        assert_eq!(
            (code, body["error"]["code"].as_str()),
            (409, Some("project_changed"))
        );
    }
}

#[tokio::test]
async fn only_the_person_selects_an_agent_and_only_in_an_open_saved_workspace() {
    for level in ["protected", "ask", "open"] {
        let s = app(level);
        let id = chat(&s, "studio").await;
        let mut data =
            json!({"conversation_id":id,"project":"studio","agent":"/bin/sh","task":"invalid"});
        let (code, body) = call(&s, "POST", "/assignments", data.clone()).await;
        if level == "open" {
            assert_eq!(code, 400, "{body}");
        } else {
            assert_eq!((code, body["error"]["code"].as_str()), (409, Some("level")));
        }
        data["cwd"] = json!("/");
        assert_eq!(call(&s, "POST", "/assignments", data).await.0, 400);
        let mut grok =
            json!({"conversation_id":id,"project":"studio","agent":"grok","task":"review"});
        if level != "open" {
            assert_eq!(call(&s, "POST", "/assignments", grok.clone()).await.0, 409);
        }
        grok["local_model"] = json!("local");
        assert_eq!(call(&s, "POST", "/assignments", grok).await.0, 400);
        let path = format!("/assignments?conversation_id={id}&project=studio");
        assert_eq!(
            call(&s, "GET", &path, Value::Null).await.1["assignments"],
            json!([])
        );
        assert_eq!(
            call(
                &s,
                "POST",
                "/assignments/stop",
                json!({"conversation_id":id,"id":"none"})
            )
            .await
            .0,
            404
        );
        let path = "/project-notes?conversation_id=temporary%3Aone&project=studio";
        assert_eq!(call(&s, "GET", path, Value::Null).await.0, 400);
    }
}

#[tokio::test]
async fn local_codex_declines_an_unknown_provider_without_falling_back() {
    let s = app("open");
    let id = chat(&s, "studio").await;
    let assignment = json!({"conversation_id": id, "project":"studio", "agent":"codex-local",
        "local_model":"https://unlisted.invalid","task":"stay local"});
    let (status, error) = call(&s, "POST", "/assignments", assignment).await;
    assert_eq!(
        (status, error["error"]["code"].as_str()),
        (409, Some("model_unavailable"))
    );
    let path = format!("/assignments?conversation_id={id}&project=studio");
    assert_eq!(
        call(&s, "GET", &path, Value::Null).await.1["assignments"],
        json!([])
    );
}

#[tokio::test]
async fn proposals_are_host_owned_and_only_authorized_for_the_active_open_project() {
    for level in ["protected", "ask", "open"] {
        let s = app(level);
        let id = chat(&s, "studio").await;
        for path in ["/assignments/apply", "/assignments/undo"] {
            let mut action = json!({"conversation_id":id,"project":"studio","id":"missing"});
            let (code, body) = call(&s, "POST", path, action.clone()).await;
            if level == "open" {
                assert_eq!(code, 404, "{body}");
            } else {
                assert_eq!((code, body["error"]["code"].as_str()), (409, Some("level")));
            }
            action["project"] = json!("other");
            let (code, body) = call(&s, "POST", path, action.clone()).await;
            assert_eq!(
                (code, body["error"]["code"].as_str()),
                (409, Some("project_changed"))
            );
            action["project"] = json!("studio");
            action["proposal"] = json!({"state":"pending","files":[]});
            assert_eq!(call(&s, "POST", path, action).await.0, 400);
        }
        if level != "open" {
            continue;
        }
        for (agent, mode, source, reviewer, expected) in [
            ("claude", "edit", None, None, 400),
            ("grok", "edit", None, None, 400),
            ("codex", "edit", Some("missing"), None, 400),
            ("codex", "edit", None, Some("other"), 400),
            ("codex", "review", None, Some("claude"), 400),
            ("codex", "review", Some("missing"), None, 400),
            ("claude", "review", Some("missing"), None, 404),
            ("grok", "review", Some("missing"), None, 404),
        ] {
            let action = json!({"conversation_id":id,"project":"studio","agent":agent,
                "mode":mode,"source_id":source,"reviewer":reviewer,"task":"test"});
            let (code, body) = call(&s, "POST", "/assignments", action).await;
            assert_eq!(code, expected, "{body}");
        }
        let path = format!("/assignments?conversation_id={id}&project=studio");
        assert_eq!(
            call(&s, "GET", &path, Value::Null).await.1,
            json!({"assignments":[],"plans":{},"checks":{}})
        );
    }
}
