//! A job's delivered ZIP is a copy of the project's sources, not a document of the person's: it
//! never goes to the documents indexer, so delivering a job never loads the engine's embedding
//! model (0.5 stored it in Open WebUI with `process=false`). A ZIP the person attaches is still
//! indexed as before.

mod common;

use common::*;
use earendel_chat::attachments;
use earendel_chat::documents::{self, Embedder};
use earendel_chat::model::{AttachmentSource, TextStatus};
use earendel_chat::Config;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Records every text it is asked to embed.
struct Recorded(Arc<Mutex<Vec<String>>>);

impl Embedder for Recorded {
    fn model(&self) -> String {
        "recorded".into()
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        self.0.lock().unwrap().extend(texts.iter().cloned());
        Ok(texts.iter().map(|t| vec![t.len() as f32, 1.0]).collect())
    }
}

async fn status(svc: &earendel_chat::ChatService, id: &str) -> String {
    let (code, a) = call(svc, "GET", &format!("/attachments/{id}"), json!(null)).await;
    assert_eq!(code, 200, "{a}");
    a["text_status"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_jobs_delivered_zip_is_never_queued_for_the_documents_index() {
    let embedded = Arc::new(Mutex::new(Vec::new()));
    let (svc, _) = service_with("delivery-zip", Config { embedder: Some(Arc::new(Recorded(embedded.clone()))), ..Config::default() });
    let conv = conversation(&svc).await;
    // A ZIP an earlier build delivered and left `pending`: the indexer's start must not take it up.
    let earlier = attachments::put(&svc, "progetto.zip", "application/zip", b"PK\x03\x04 the project's sources", AttachmentSource::Job, Some(&conv), None, None, None, None).unwrap();
    svc.store()
        .write(|tx| Ok(tx.tx.execute("UPDATE attachments SET text_status = 'pending' WHERE id = ?1", [&earlier.id])?))
        .unwrap();
    documents::start_indexer(&svc);

    let delivered = attachments::put(&svc, "progetto.zip", "application/zip", b"PK\x03\x04 the project's sources", AttachmentSource::Job, Some(&conv), None, None, None, None).unwrap();
    assert_eq!(delivered.text_status, TextStatus::None, "a delivered ZIP is not a document to search");

    // The indexer reads its queue in order: once a file queued after the ZIP is indexed, the ZIP
    // would have been too.
    let notes = attachments::put(&svc, "notes.txt", "text/plain", b"The pump runs at noon.", AttachmentSource::Upload, Some(&conv), None, None, None, None).unwrap();
    for _ in 0..200 {
        if status(&svc, &notes.id).await == "ready" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(status(&svc, &notes.id).await, "ready", "the person's file is indexed");
    assert_eq!(status(&svc, &delivered.id).await, "none", "the delivered ZIP was never indexed");
    assert_eq!(status(&svc, &earlier.id).await, "pending", "the earlier build's ZIP was not taken up at start");
    assert!(embedded.lock().unwrap().iter().all(|t| !t.contains("project's sources")), "{:?}", embedded.lock().unwrap());

    // A ZIP the person attaches still goes to the index.
    let mine = attachments::put(&svc, "mine.zip", "application/zip", b"PK\x03\x04 mine", AttachmentSource::Upload, Some(&conv), None, None, None, None).unwrap();
    assert_eq!(mine.text_status, TextStatus::Pending);
}

/// Replace a file after its text was extracted but before the index is committed.
#[tokio::test]
async fn a_slow_index_never_restores_the_previous_revision_of_an_arc_file() {
    struct During(Mutex<Option<Box<dyn FnOnce() + Send>>>);
    impl Embedder for During {
        fn model(&self) -> String { "during".into() }
        fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
            if let Some(run) = self.0.lock().unwrap().take() { run(); }
            Ok(vec![vec![1., 0.]; texts.len()])
        }
    }
    let during = Arc::new(During(Mutex::new(None)));
    let (svc, _) = service_with("index-replacement", Config { embedder: Some(during.clone()), ..Config::default() });
    let conv = conversation(&svc).await;
    let a = attachments::put(&svc, "version.txt", "text/plain", b"previous", AttachmentSource::Arc, Some(&conv), None, None, None, None).unwrap();
    let (worker, id) = (svc.clone(), a.id.clone());
    *during.0.lock().unwrap() = Some(Box::new(move || {
        attachments::replace_written(&worker, &id, "text/plain", b"revised").unwrap();
    }));
    documents::index(&svc, &a.id).unwrap();
    assert_eq!(status(&svc, &a.id).await, "pending");
    assert!(documents::search(&svc, "previous", Some(&conv), 10).unwrap().hits.is_empty());
    documents::index(&svc, &a.id).unwrap();
    let hits = documents::search(&svc, "revised", Some(&conv), 10).unwrap().hits;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].passage, "revised");
}

#[tokio::test]
async fn duplicate_queue_entries_embed_each_upload_once() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (svc, _) = service_with("index-queue", Config { embedder: Some(Arc::new(Recorded(calls.clone()))), ..Config::default() });
    let conv = conversation(&svc).await;
    let add = |name, bytes: &[u8]| attachments::put(&svc, name, "text/plain", bytes, AttachmentSource::Upload, Some(&conv), None, None, None, None).unwrap();
    let file = add("first.txt", b"first");
    documents::start_indexer(&svc); // also queues the pending file
    documents::queue(&svc, &file.id);
    let last = add("last.txt", b"last");
    for _ in 0..200 {
        if status(&svc, &last.id).await == "ready" { break; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*calls.lock().unwrap(), ["first", "last"]);
}

#[tokio::test]
async fn a_scoped_file_edit_never_clobbers_a_newer_version() {
    let (svc, _) = service_with("delivery-stale-revision", Config::default());
    let conv = conversation(&svc).await;
    let original = attachments::put(&svc, "minutes.docx", "application/octet-stream", b"v1", AttachmentSource::Arc, Some(&conv), None, None, None, None).unwrap();
    let next = attachments::replace_written_if_current(&svc, &original.id, "", b"v2", Some(&original.sha256)).unwrap();
    assert!(attachments::replace_written_if_current(&svc, &original.id, "", b"late edit", Some(&original.sha256)).is_err());
    let (status, current) = call(&svc, "GET", &format!("/attachments/{}", original.id), json!(null)).await;
    assert_eq!(status, 200);
    assert_eq!(current["sha256"], next.sha256);
}
