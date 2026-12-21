/// A browser entry point does not replace the requested project checks. Even
/// before a file exists, the normal actor can choose how to write and test it.
#[test]
fn html_with_project_checks_keeps_the_actor_and_its_configured_reasoning() {
    for request in [
        "Build and test a new offline web project. Make a route editor in index.html. Drag stops to change distances. Open it in the browser.",
        "Build and test a new project. Create a single HTML page named stops.html. Click a stop to select it.",
        "Create a single HTML page named panel.html with unit tests.",
        "Crea una pagina HTML denominata parco.html. Verifica il progetto con esempi diversi.",
        "Build a single HTML page named clock.html. Test both controls in the browser.",
        "Create a single HTML page named form.html, then verify the keyboard shortcuts.",
        "Crea un unico file HTML chiamato sala.html. Prova i pulsanti prima della consegna.",
        "Create a single HTML page named synth.html. Open it in your browser and exercise the controls before delivery.",
        "Build a single HTML page named station.html. Click both buttons and inspect the resulting state.",
        "Create a single HTML page named map.html. Preview it in the integrated browser.",
        "Crea una pagina HTML chiamata lettore.html. Aprila nel browser e usa i controlli.",
        "Crea una pagina HTML chiamata cinema.html. Premi i due pulsanti e osserva lo stato.",
        "Crea una pagina HTML chiamata museo.html e controlla che la ricerca funzioni.",
    ] {
        let ws = MemWs::with(&[]);
        *ws.web.lock().unwrap() = Some(json!({"ok":true,"console":[]}));
        let cancel = Flag::default();
        let actor = Script::new(vec![json!({"raise":"thinking_budget"}), turn(vec![])]);
        let h = host(&ws, &cancel, Some(&actor), None, None);
        let wire = earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"node","source":"model"}));
        assert_eq!(wire["static_format"], "html", "{wire}");
        let job = tool_job(wire);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(2);
        job.with_state(|st| st.tl.cfg.think_level = Some("effort:high".into()));
        block(job.run_tool_loop(&h)).unwrap();
        let menus = actor.tools.lock().unwrap();
        assert_eq!(menus.len(), 2, "{request}");
        for menu in menus.iter() {
            let tools = tool_names(menu);
            assert!(tools.contains(&"check_web".to_owned()) && tools.contains(&"write_file".to_owned()), "{request}: {tools:?}");
        }
        let options = actor.options.lock().unwrap();
        assert_eq!(options[0]["think"], "high", "{request}");
        assert!(options[0].get("thinking_budget_tokens").is_none());
        // Recovery still acts without reasoning, but never switches to a tool-free reply.
        assert_eq!(options[1]["think"], false);
        assert!(crate::developer_checker::source_paths(&ws).is_empty());
    }
}

#[test]
fn quoted_check_instructions_and_literal_html_still_use_direct_generation() {
    let source = "<!doctype html><html><title>Guide</title><p>Build and test a project with unit tests.</p></html>";
    for request in [
        format!("Create a single HTML file named guide.html. Copy this source exactly: {source}"),
        "Create a single HTML file named guide.html. Print the text \"Build and test a project with unit tests.\"".to_string(),
        "Create a single HTML file named guide.html. Print the text \"Test both buttons.\"".to_string(),
        "Create a single HTML file named guide.html. Include a button labelled \"Open this in the browser\".".to_string(),
        "Create a single HTML file named guide.html. Add exercise data and a click counter.".to_string(),
        "Create a single HTML file named guide.html. Include a test data table and a check box.".to_string(),
    ] {
        let ws = MemWs::with(&[]);
        *ws.web.lock().unwrap() = Some(json!({"ok":true,"console":[]}));
        let cancel = Flag::default();
        let actor = Script::new(vec![json!({"content":source,"done_reason":"stop"})]);
        let h = host(&ws, &cancel, Some(&actor), None, None);
        let job = tool_job(earendel_core::developer_intent::routed_contract(&request, &json!({"runtime":"node"})));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        block(job.run_tool_loop(&h)).unwrap();
        assert_eq!(actor.tools.lock().unwrap()[0], json!([]));
        assert_eq!(ws.read_file(&json!("guide.html")).unwrap(), json!(source));
    }
}
