use super::*;
use serde_json::Map;
use earendel_job::journal::Journal;
use std::cell::RefCell;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("earendel-lessons-{name}-{}-{}", std::process::id(), now_s()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const GAME: &str = "Fammi un gioco in una pagina HTML: una navicella che salta gli ostacoli, con i suoni quando salta e quando perde";
const GAME_LIKE: &str = "Crea un gioco HTML con effetti sonori: il giocatore raccoglie monete e sente un suono a ogni moneta";
const CSV: &str = "Scrivi uno script Python che legge un file CSV di spese e stampa il totale per categoria";

/// A real journal of a job that wrote two files and ran one command that passed and one that failed.
fn journal(root: &Path, id: &str) -> PathBuf {
    let j = Journal::start(root, id, json!({"request": GAME}), &Default::default()).unwrap();
    let call = j.intent(1, "write_file", &json!({"path": "index.html", "content": "<html>"}));
    j.result(&call, &json!({"ok": true}), None, None);
    j.intent(1, "write_file", &json!({"path": "game.js", "content": "x"}));
    let mut what = Map::new();
    what.insert("line".into(), json!("node --check game.js"));
    j.command(what, ".", &json!({"ok": true, "exit_code": 0, "stdout": ""}), "t");
    let mut what = Map::new();
    what.insert("line".into(), json!("node test.js"));
    j.command(what, ".", &json!({"ok": false, "exit_code": 1, "stderr": "boom"}), "t");
    j.end("delivered", &json!("finished"), None);
    j.path().to_path_buf()
}

fn finished(job_id: &str, chat: &str, request: &str, runtime: &str, at: i64) -> Finished {
    Finished { job_id: job_id.into(), chat_id: chat.into(), request: request.into(), runtime: runtime.into(), ok: true, reason: "finished".into(), journal: None, ended_at: at }
}

fn items_of<'a>(store: &'a Value, kind: &str) -> Vec<&'a Value> {
    store["items"].as_array().unwrap().iter().filter(|i| i["type"] == kind).collect()
}

#[test]
fn the_persons_words_classify_the_delivery() {
    assert_eq!(classify("funziona, grazie!"), Signal::Confirm);
    assert_eq!(classify("ok"), Signal::Confirm);
    assert_eq!(classify("Perfetto"), Signal::Confirm);
    assert_eq!(classify("non funziona, la pagina è bianca"), Signal::Correction);
    assert_eq!(classify("manca il punteggio"), Signal::Correction);
    assert_eq!(classify("ok ma non si sentono i suoni, non sento niente"), Signal::Correction);
    assert_eq!(classify("It doesn't work when I click"), Signal::Correction);
    assert_eq!(classify("aggiungi anche un livello più difficile"), Signal::Iteration);
    assert_eq!(classify("che ore sono a Tokyo?"), Signal::Unknown);
    // Whole words, not pieces of words.
    assert_eq!(classify("aggiungi una funzionalità di esportazione"), Signal::Iteration);
    assert_eq!(classify("aggiungi un pannello di debug"), Signal::Iteration);
    assert_eq!(classify("which frameworks did you use?"), Signal::Unknown);
    assert_eq!(classify("non c'è problema, va bene così"), Signal::Confirm);
    // A long new request with a «non» inside is not a complaint.
    let long = "Ora fammi una seconda versione del programma che legge tutti i file della cartella indicata, li ordina per data, \
                scrive un riepilogo in un file di testo e non usa librerie esterne di nessun tipo, solo quelle standard";
    assert_eq!(classify(long), Signal::Iteration);
}

#[test]
fn feedback_does_not_read_code_identifiers_as_the_persons_verdict() {
    assert_eq!(classify("Add missing_ranges.py with missing_ranges(xs)."), Signal::Iteration);
    assert_eq!(classify("Aggiungi anche la colonna errore_medio."), Signal::Iteration);
    assert_eq!(classify("Now log the error_count and the failed_jobs field."), Signal::Iteration);
    assert_eq!(classify("Aggiungi sbagliato_flag alla lista."), Signal::Iteration);
    assert_eq!(classify("Add works_today to the export."), Signal::Iteration);
    assert_eq!(classify("The _missing_ value is still a problem."), Signal::Correction);
    assert_eq!(classify("Il risultato di errore_medio è __sbagliato__."), Signal::Correction);
    assert_eq!(classify("The error_count column is missing."), Signal::Correction);
    assert_eq!(classify("It works, but failed_jobs is wrong."), Signal::Correction);
}

#[test]
fn the_journal_gives_the_facts_and_their_lines() {
    let root = scratch("facts");
    let facts = facts_of_journal(&journal(&root, "job-facts"));
    assert_eq!(facts["files"], json!(["index.html", "game.js"]));
    assert_eq!(facts["passed"], json!(["node --check game.js"]));
    assert_eq!(facts["failed"], json!(["node test.js"]));
    assert_eq!(facts["end"]["outcome"], json!("delivered"));
    assert!(facts["evidence"][0].as_str().unwrap().starts_with("job-facts.jsonl#"), "{facts}");
}

#[test]
fn a_job_with_a_correction_produces_a_lesson_and_its_fix_says_what_worked() {
    let root = scratch("lesson");
    let mut store = empty();
    after_job(&mut store, &finished("j1", "c1", GAME, "html", 100), facts_of_journal(&journal(&root, "j1")));
    assert_eq!(store["jobs"][0]["outcome"], json!("pending"));
    let changed = on_message(&mut store, "c1", "non si sentono i suoni quando salta", 110).unwrap();
    assert_eq!(changed.outcome, "failure");
    let lessons = items_of(&store, "lesson");
    assert_eq!(lessons.len(), 1);
    let lesson = lessons[0];
    assert_eq!(lesson["source_job"], json!("j1"));
    assert!(lesson["text"].as_str().unwrap().contains("non si sentono i suoni"), "{lesson}");
    assert_eq!(lesson["kind"]["runtime"], json!("html"));
    assert!(lesson["kind"]["domains"].as_array().unwrap().contains(&json!("audio")), "{lesson}");
    assert!(lesson["evidence"].as_array().is_some_and(|e| !e.is_empty()), "the journal lines are its evidence");
    assert_eq!(lesson["needs_writing"], json!(true));
    // The iteration that fixed it, confirmed: the lesson learns what worked; the job is iteration 1.
    after_job(&mut store, &finished("j2", "c1", "usa WebAudio per i suoni", "html", 200), json!({"files": ["game.js"], "passed": ["node --check game.js"]}));
    assert_eq!(store["jobs"][1]["iteration"], json!(1));
    assert_eq!(store["jobs"][1]["fix_of"], json!("j1"));
    let changed = on_message(&mut store, "c1", "ora funziona!", 210).unwrap();
    assert_eq!(changed.outcome, "success");
    let lesson = items_of(&store, "lesson")[0].clone();
    assert_eq!(lesson["fixed_by"], json!("j2"));
    assert!(lesson["text"].as_str().unwrap().contains("ha funzionato: file game.js"), "{lesson}");
}

#[test]
fn a_success_produces_a_recipe() {
    let root = scratch("recipe");
    let mut store = empty();
    after_job(&mut store, &finished("j1", "c1", GAME, "html", 100), facts_of_journal(&journal(&root, "j1")));
    let changed = on_message(&mut store, "c1", "funziona benissimo, grazie", 110).unwrap();
    assert_eq!(changed.outcome, "success");
    let recipes = items_of(&store, "recipe");
    assert_eq!(recipes.len(), 1);
    assert_eq!(recipes[0]["steps"]["files"], json!(["index.html", "game.js"]));
    assert_eq!(recipes[0]["steps"]["passed"], json!(["node --check game.js"]));
    assert!(items_of(&store, "lesson").is_empty());
    // A second message changes nothing: the job already has its outcome.
    assert!(on_message(&mut store, "c1", "non funziona", 120).is_none());
}

#[test]
fn a_similar_request_finds_the_lesson_and_a_different_one_does_not() {
    let mut store = empty();
    after_job(&mut store, &finished("j1", "c1", GAME, "html", 100), json!({}));
    on_message(&mut store, "c1", "non si sentono i suoni", 110).unwrap();
    let (block, ids) = select(&store, GAME_LIKE, "html", &NoEmbed);
    assert_eq!(ids.len(), 1, "{block}");
    assert!(block.starts_with("<learned "), "{block}");
    assert!(block.contains("lesson (job j1"), "{block}");
    assert!(block.contains("non si sentono i suoni"), "{block}");
    // Another runtime, another domain: nothing.
    assert_eq!(select(&store, CSV, "python", &NoEmbed), (String::new(), Vec::new()));
    // Two unrelated scripts of the same runtime, no domain words: neither sees the other's note.
    let mut store = store;
    after_job(&mut store, &finished("j3", "c3", "Scrivi uno script Python che rinomina le foto di una cartella", "python", 300), json!({}));
    on_message(&mut store, "c3", "non rinomina niente", 310).unwrap();
    assert!(select(&store, "Scrivi uno script Python che manda un promemoria ogni mattina", "python", &NoEmbed).1.is_empty());
    assert_eq!(select(&store, "Uno script Python per rinominare le foto della cartella Vacanze", "python", &NoEmbed).1.len(), 1, "a like request does");
    // Same runtime but no shared domain: nothing either.
    assert!(select(&store, "Una pagina HTML con un modulo di contatto e tre campi", "html", &NoEmbed).1.is_empty());
}

#[test]
fn the_brief_block_remembers_what_it_showed_and_the_outcome_weighs_it() {
    let dir = scratch("weight");
    let path = dir.join("k.json");
    update(&path, |s| {
        after_job(s, &finished("j1", "c1", GAME, "html", 100), json!({}));
        on_message(s, "c1", "manca il suono", 110);
    });
    let block = brief_block(&path, "c2", GAME_LIKE, "html", &NoEmbed);
    assert!(block.contains("manca il suono"), "{block}");
    // The job of chat c2 was shown L1 and the person corrects it: the lesson loses weight.
    update(&path, |s| {
        after_job(s, &finished("j2", "c2", GAME_LIKE, "html", 200), json!({}));
        assert_eq!(s["jobs"][1]["shown"], json!(["L1"]));
        on_message(s, "c2", "non funziona niente", 210);
    });
    let store = load(&path);
    let lesson = store["items"].as_array().unwrap().iter().find(|i| i["id"] == "L1").unwrap();
    assert_eq!(lesson["contradictions"], json!(1));
    assert!(weight(lesson) < 0.5);
    // Twice corrected after being shown: under the threshold, no longer offered.
    let mut again = store.clone();
    again["items"][0]["contradictions"] = json!(3);
    assert!(select(&again, GAME_LIKE, "html", &NoEmbed).1.iter().all(|id| id != "L1"));
}

#[test]
fn a_job_that_delivered_nothing_is_not_judged() {
    for reason in ["needs_clarification", "cancelled", "error"] {
        assert!(!delivered(&Finished { reason: reason.into(), ..finished("j", "c", GAME, "html", 1) }), "{reason}");
    }
    assert!(delivered(&Finished { ok: false, reason: "tests_failed".into(), ..finished("j", "c", GAME, "html", 1) }), "a failed delivery is judged");
}

#[test]
fn a_lease_held_by_a_job_stops_the_writer() {
    let dir = scratch("lease");
    let path = dir.join("k.json");
    update(&path, |s| {
        after_job(s, &finished("j1", "c1", GAME, "html", 100), json!({}));
        on_message(s, "c1", "manca il suono", 110);
    });
    let lease = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let held = lease.clone().try_lock_owned().unwrap();
    let writer = FakeWriter(RefCell::default(), "Per un gioco HTML: usare WebAudio.");
    assert_eq!(write_pending(&path, &writer, &NoEmbed, &|| true, Some(&lease)), 0);
    assert!(writer.0.borrow().is_empty());
    drop(held);
    assert_eq!(write_pending(&path, &writer, &NoEmbed, &|| true, Some(&lease)), 1);
}

#[test]
fn no_chat_no_record_and_no_block() {
    let mut store = empty();
    after_job(&mut store, &finished("j1", "", GAME, "html", 100), json!({}));
    assert!(store["jobs"].as_array().unwrap().is_empty());
    let dir = scratch("nochat");
    assert_eq!(brief_block(&dir.join("k.json"), "", GAME, "html", &NoEmbed), "");
}

#[test]
fn deleting_from_the_page_removes_it() {
    let dir = scratch("page");
    let path = dir.join("k.json");
    update(&path, |s| {
        after_job(s, &finished("j1", "c1", GAME, "html", 100), json!({}));
        on_message(s, "c1", "non si sentono i suoni", 110);
        after_job(s, &finished("j2", "c2", CSV, "python", 120), json!({}));
        on_message(s, "c2", "perfetto", 130);
    });
    let (code, listed) = answer(&path, "GET", ROUTE);
    assert_eq!(code, 200);
    let ids: Vec<&str> = listed["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["R2", "L1"], "newest first");
    assert_eq!(listed["jobs"], json!({"total": 2, "success": 1, "failure": 1, "pending": 0}));
    assert_eq!(listed["items"][1]["kind"], json!("html · gioco, audio"));
    let (_, en) = earendel_i18n::in_english(|| answer(&path, "GET", ROUTE));
    assert_eq!(en["items"][1]["kind"], json!("html · game, audio"));
    let (code, after) = answer(&path, "DELETE", &format!("{ROUTE}/L1"));
    assert_eq!(code, 200);
    assert_eq!(after["items"].as_array().unwrap().len(), 1);
    assert!(select(&load(&path), GAME_LIKE, "html", &NoEmbed).1.is_empty(), "a deleted lesson never reaches a job");
    assert_eq!(answer(&path, "DELETE", &format!("{ROUTE}/L1")).0, 404);
    assert_eq!(answer(&path, "POST", ROUTE).0, 404);
    assert!(is_route(ROUTE) && is_route(&format!("{ROUTE}/R2")) && !is_route("/earendel/memory/learnedx"));
}

#[test]
fn a_thumb_in_open_webui_is_an_outcome() {
    let dir = scratch("rating");
    let db = dir.join("webui.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch("CREATE TABLE feedback (id TEXT PRIMARY KEY, user_id TEXT, version BIGINT, type TEXT, data JSON, meta JSON, snapshot JSON, created_at BIGINT NOT NULL, updated_at BIGINT NOT NULL);").unwrap();
    let rate = |id: &str, chat: &str, rating: i64, comment: &str, at: i64| {
        let data = json!({"rating": rating, "comment": comment}).to_string();
        let meta = json!({"chat_id": chat, "message_id": "m"}).to_string();
        conn.execute("INSERT INTO feedback VALUES (?1, 'u', 0, 'rating', ?2, ?3, NULL, ?4, ?4)", rusqlite::params![id, data, meta, at]).unwrap();
    };
    rate("old", "c1", 1, "", 50); // before the job ended: not about it
    rate("f1", "c1", -1, "il salto non si vede", 150);
    rate("f2", "c2", 1, "", 160);
    let mut store = empty();
    after_job(&mut store, &finished("j1", "c1", GAME, "html", 100), json!({}));
    after_job(&mut store, &finished("j2", "c2", CSV, "python", 100), json!({}));
    let changed = apply_ratings(&mut store, &db, 200);
    assert_eq!(changed.iter().map(|c| c.outcome.as_str()).collect::<Vec<_>>(), vec!["failure", "success"]);
    assert!(items_of(&store, "lesson")[0]["text"].as_str().unwrap().contains("il salto non si vede"));
    assert_eq!(items_of(&store, "recipe").len(), 1);
    assert!(apply_ratings(&mut store, &db, 300).is_empty(), "each rating once");
}

struct FakeWriter(RefCell<Vec<String>>, &'static str);

impl Writer for FakeWriter {
    fn write(&self, prompt: &str) -> Option<String> {
        self.0.borrow_mut().push(prompt.to_string());
        Some(self.1.to_string())
    }
}

#[test]
fn the_loaded_model_rewrites_pending_items_while_idle_and_bad_rules_are_refused() {
    let dir = scratch("writer");
    let path = dir.join("k.json");
    update(&path, |s| {
        after_job(s, &finished("j1", "c1", GAME, "html", 100), json!({}));
        on_message(s, "c1", "non si sentono i suoni", 110);
    });
    assert_eq!(write_pending(&path, &FakeWriter(RefCell::default(), "x"), &NoEmbed, &|| false, None), 0, "never while the person is active");
    let writer = FakeWriter(RefCell::default(), "Per un gioco HTML con suoni: generare i suoni con WebAudio, non con file audio esterni.");
    assert_eq!(write_pending(&path, &writer, &NoEmbed, &|| true, None), 1);
    assert!(writer.0.borrow()[0].contains("La persona ha corretto la consegna: non si sentono i suoni"));
    let item = load(&path)["items"][0].clone();
    assert!(earendel_i18n::in_english(|| writer_prompt(&item)).contains("The person corrected the delivery: non si sentono i suoni"));
    for (text, rules) in [
        (WRITER_INSTRUCTION, ["una o due frasi", "300 caratteri", "tipo di richiesta", "cosa ha funzionato", "dati personali", "solo con la regola"]),
        (WRITER_INSTRUCTION_EN, ["one or two sentences", "300 characters", "type of request", "what worked", "personal data", "rule only"]),
    ] {
        let mut rest = text;
        for rule in rules {
            rest = rest.split_once(rule).expect("same rules in the same order").1;
        }
    }
    let store = load(&path);
    assert_eq!(store["items"][0]["written_by"], json!("model"));
    assert!(store["items"][0]["text"].as_str().unwrap().contains("WebAudio"));
    assert!(refused("Usa /Users/x/progetto", GAME));
    assert!(refused("una navicella che salta gli ostacoli, con i suoni", GAME), "six words of the request are content");
    assert!(!refused("Per un gioco HTML: usare WebAudio.", GAME));
}

struct FakeEmbed;

impl Embed for FakeEmbed {
    fn embed(&self, text: &str) -> Option<Vec<f32>> {
        // Two directions: sound-ish and anything else.
        Some(if text.contains("suon") || text.contains("sonor") { vec![1.0, 0.0] } else { vec![0.0, 1.0] })
    }
}

#[test]
fn embeddings_rank_when_they_exist() {
    let mut store = empty();
    after_job(&mut store, &finished("j1", "c1", GAME, "html", 100), json!({}));
    on_message(&mut store, "c1", "non si sentono i suoni", 110);
    store["items"][0]["embedding"] = json!([1.0, 0.0]);
    assert_eq!(select(&store, GAME_LIKE, "html", &FakeEmbed).1, vec!["L1"]);
}

#[test]
fn the_next_message_is_the_learned_skills_outcome() {
    // Learned skills (developer_skill_learning) take the person's outcome, not a host verdict: the
    // first message after a job decides it; a correction fails it, anything else lets it stand.
    let mut store = empty();
    after_job(&mut store, &finished("j1", "c1", GAME, "html", 100), json!({}));
    assert_eq!(skill_outcome(&store, "c1", "non funziona, la pagina è bianca"), Some(("j1".into(), false)));
    assert_eq!(skill_outcome(&store, "c1", "perfetto"), Some(("j1".into(), true)));
    assert_eq!(skill_outcome(&store, "c1", "aggiungi anche un livello"), Some(("j1".into(), true)));
    assert_eq!(skill_outcome(&store, "c1", "che ore sono a Tokyo?"), Some(("j1".into(), true)), "no correction");
    assert_eq!(skill_outcome(&store, "c1", "  "), None);
    assert_eq!(skill_outcome(&store, "c2", "perfetto"), None, "another chat");
    on_message(&mut store, "c1", "perfetto", 150);
    assert_eq!(skill_outcome(&store, "c1", "non funziona più"), None, "decided once");
}

#[test]
fn a_job_the_person_let_stand_is_queued_for_a_learned_skill() {
    // The two stores meet on one id: the skill learner keeps the job under the journal's id, the one
    // lessons.rs records (runtime_env.rs `journal_id`, learn.rs). The person's message moves it.
    use earendel_core::developer_skill_learning::{self as dsl, Ctx};
    use earendel_core::skill_usage::pyval::Py;
    let root = scratch("skills");
    let ctx = Ctx { learned_dir: Some(root.join("learned-skills").display().to_string()), home: root.join("home"), today: "2026-11-25".into(), ..Ctx::default() };
    let file = root.join("person.json");
    let py = |v: Value| Py::from_value(&v).unwrap();
    let id = earendel_job::journal::new_job_id();
    for (job, chat) in [(id.as_str(), "c1"), ("other-job", "c2")] {
        let queued = dsl::after_job(&ctx, &json!(job), &py(json!({"ok": true})), &py(json!([])), &py(json!(GAME)), &py(json!("html")), &json!("m"), &Py::None).unwrap();
        assert_eq!(queued["outcome"], "awaiting_person", "{queued:?}");
        update(&file, |s| after_job(s, &finished(job, chat, GAME, "html", 100), json!({})));
    }
    let db = root.join("no-webui.db");
    assert_eq!(spoke_at(&file, &ctx, &db, "c1", "perfetto, grazie", 200).skills_queued, 1);
    assert!(root.join(format!("learned-skills/pending/{id}.json")).is_file());
    assert_eq!(spoke_at(&file, &ctx, &db, "c2", "non funziona, la pagina è bianca", 200).skills_queued, 0);
    assert!(root.join("learned-skills/declined/other-job.json").is_file());
    let _ = std::fs::remove_dir_all(&root);
}

const MIXED_CORRECTION: &str = "The output is correct, but extend_from_slice still copies the entire input into another vector. Restore the original public function signature fn expand(v: &mut Vec<i32>) and keep that single vector throughout. Append doubles of the original elements in order, even when it reallocates. Adapt tests and run them, including empty and negative inputs.";

#[test]
fn feedback_distinguishes_an_unresolved_problem_from_a_new_feature() {
    for reply in [
        MIXED_CORRECTION,
        "Looks good, but the export still drops the last row. Please fix that before adding the footer.",
        "I colori vanno bene, però il grafico taglia ancora le etichette più lunghe.",
        "I valori sono corretti, ma crea ancora una copia di ogni documento. Ripristina la versione precedente.",
        "Funziona, ma continua a duplicare i titoli.",
        "Grazie, ma il programma continua a sovrascrivere i documenti originali. Correggilo.",
        "Funziona, ma hai rimosso la scorciatoia. Ripristina la versione originale.",
        "Great, however it still duplicates records when there is a blank line.",
    ] {
        assert_eq!(classify(reply), Signal::Correction, "{reply}");
    }
    for (reply, expected) in [
        ("Add a button to restore the original settings.", Signal::Iteration),
        ("Aggiungi anche il ripristino delle impostazioni originali.", Signal::Iteration),
        ("Now add a preview, but keep the original format.", Signal::Iteration),
        ("Aggiungi i grafici ma continua a usare lo stesso tema.", Signal::Iteration),
        ("Perfetto, ma vorrei anche un altro tema.", Signal::Confirm),
        ("Looks good, but I still want to add a dark theme.", Signal::Confirm),
        ("Grazie, ma sarebbe ancora meglio con un tema scuro.", Signal::Confirm),
        ("It still works after a restart, thanks!", Signal::Confirm),
        ("Funziona ancora, grazie!", Signal::Confirm),
        ("Thanks. Can you also add a print view?", Signal::Confirm),
        ("Great, but can we add another chart while still keeping the first?", Signal::Confirm),
    ] {
        assert_eq!(classify(reply), expected, "{reply}");
    }
}

#[test]
fn mixed_feedback_declines_the_original_job_and_only_queues_the_confirmed_fix() {
    use earendel_core::developer_skill_learning::{self as dsl, Ctx};
    use earendel_core::skill_usage::pyval::Py;
    let root = scratch("mixed-response");
    let skills = root.join("learned-skills");
    let ctx = Ctx { learned_dir: Some(skills.display().to_string()), home: root.join("home"), ..Ctx::default() };
    let file = root.join("person.json");
    let db = root.join("absent.db");
    let deliver = |id: &str, at| {
        let py = |v: Value| Py::from_value(&v).unwrap();
        let receipt = dsl::after_job(&ctx, &json!(id), &py(json!({"ok":true})), &py(json!([])),
            &Py::s("Update the data processor"), &Py::s("rust"), &json!("local"), &Py::None).unwrap();
        assert_eq!(receipt["outcome"], "awaiting_person");
        update(&file, |s| after_job(s, &finished(id, "chat", "Update the data processor", "rust", at), json!({})));
    };
    deliver("initial", 100);
    let response = spoke_at(&file, &ctx, &db, "chat", MIXED_CORRECTION, 101);
    assert_eq!(response.skills_queued, 0);
    assert_eq!(response.changed[0].outcome, "failure");
    assert!(skills.join("declined/initial.json").is_file());
    assert_eq!(spoke_at(&file, &ctx, &db, "chat", "Thanks", 102).skills_queued, 0);
    assert!(!skills.join("pending/initial.json").exists());
    deliver("revision", 103);
    assert_eq!(spoke_at(&file, &ctx, &db, "chat", "Perfetto, grazie!", 104).skills_queued, 1);
    let store = load(&file);
    assert_eq!(store["jobs"][0]["outcome"], "failure");
    assert_eq!(store["jobs"][1]["fix_of"], "initial");
    assert_eq!(items_of(&store, "lesson")[0]["fixed_by"], "revision");
    assert!(skills.join("pending/revision.json").is_file());
    let _ = std::fs::remove_dir_all(&root);
}
