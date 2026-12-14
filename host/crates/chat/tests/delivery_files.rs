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
