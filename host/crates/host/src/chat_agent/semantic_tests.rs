use super::*;

struct Decision {
    compact: bool,
    reply: Value,
    requests: Vec<Value>,
}

impl ModelStream for Decision {
    fn compact_router(&mut self) -> bool { self.compact }

    fn start(&mut self, body: &Value, _: f64) -> Result<(), StreamError> {
        self.requests.push(body.clone());
        Ok(())
    }

    fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
        Ok(Some(self.reply.clone()))
    }
}

fn run(mut body: Value, stream: &mut Decision) -> Result<Value, Raise> {
    route_selected(&mut body, false, None, None, &mut Routes::new(), None, stream)?.ok_or_else(|| Raise::new("MissingRoute", "no route"))
}

#[test]
fn the_selected_model_decides_software_delivery_even_when_the_inputs_name_documents() {
    let said = "CSV einlesen, als PDF ausgeben. Ich möchte das vollständige Programm als gepacktes Projekt.";
    let mut stream = Decision {
        compact: true, requests: vec![],
        reply: json!({"message":{"content":r#"{"route":"develop","delivery":"project_zip"}"#},"done":true}),
    };
    let route = run(json!({"model":"qwen3.8:27b","messages":[{"role":"user","content":said}]}), &mut stream).unwrap();
    assert_eq!(stream.requests.len(), 1);
    let request = &stream.requests[0];
    assert_eq!(request["model"], "qwen3.8:27b");
    assert_eq!(request["options"]["earendel_selected_router"], true);
    let develop = request["format"]["oneOf"].as_array().unwrap().iter()
        .find(|b| b["properties"]["route"]["enum"] == json!(["develop"])).unwrap();
    assert_eq!(develop["properties"]["delivery"]["enum"], json!(["auto","project_zip"]));
    assert_eq!(route["source"], "model");
    assert_eq!(route["route"], "develop");
    assert_eq!(route["delivery"], "project_zip");
    assert!(route["runtime"].is_null());
}

#[test]
fn the_cloud_route_gets_only_the_authenticated_turn_and_keeps_the_tool_decision() {
    let model = "cloud/openai/gpt-test";
    let mut body = json!({"model":"qwen3.5:9b","messages":[{"role":"assistant","content":"private chat history"},{"role":"user","content":"交付整个项目的压缩包"}]});
    body[crate::cloud_projects::JOB_KEY] = json!(model);
    body[TEXT_KEY] = json!({"f":{"name":"private filename","text":"private attachment"}});
    body[DELIVERED_KEY] = json!({"root":"/private/project-path","files":["secret.py"]});
    let mut stream = Decision {
        compact:true, requests:vec![],
        reply:json!({"message":{"tool_calls":[{"function":{"name":"start_project","arguments":{"delivery":"project_zip"}}}]},"done":true}),
    };
    let route = run(body, &mut stream).unwrap();
    assert_eq!(route["model"], model);
    assert_eq!(route["delivery"], "project_zip");
    assert_eq!(stream.requests.len(), 1);
    assert_eq!(stream.requests[0]["model"], model);
    assert_eq!(stream.requests[0]["messages"].as_array().unwrap().len(), 2);
    assert_eq!(stream.requests[0]["messages"][1]["content"], "交付整个项目的压缩包");
    let sent = stream.requests[0].to_string();
    for private_data in ["private chat history", "private filename", "private attachment", "/private/project-path", "secret.py"] {
        assert!(!sent.contains(private_data));
    }
}

#[test]
fn empty_or_unstructured_router_outputs_cannot_authorize_work() {
    let body = json!({"messages":[{"role":"user","content":"Scrivi un programma Python"}]});
    for compact in [true, false] {
        let mut stream = Decision { compact, reply:json!({"message":{"content":"I made a project."},"done":true}), requests:vec![] };
        let error = run(body.clone(), &mut stream).unwrap_err();
        assert_eq!(error.kind, "RoutingUnavailable");
        assert_eq!(stream.requests.len(), 1);
    }
}

#[test]
fn an_unresolved_cloud_choice_never_opens_a_transport() {
    let mut stream = Decision { compact: false, requests: vec![], reply: Value::Null };
    let body = json!({"model":"cloud/openai/gpt-test","messages":[{"role":"user","content":"Summarize this."}]});
    assert_eq!(run(body, &mut stream).unwrap_err().kind, "RoutingUnavailable");
    assert!(stream.requests.is_empty());
}

#[test]
fn unsupported_delivery_values_and_older_project_calls_leave_delivery_unspecified() {
    for args in [json!({"runtime":"python"}), json!({"runtime":"python","delivery":"upload_elsewhere"})] {
        let call = json!({"function":{"name":"start_project","arguments":args}});
        let action = action_from_call(&call).unwrap().unwrap();
        assert_eq!(action["route"], "develop");
        assert_eq!(action["runtime"], "python");
        assert!(action.get("delivery").is_none());
    }
}
