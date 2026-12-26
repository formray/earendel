//! Automatic archiving without a window (gap B.6): today's app archives, on each refresh of its
//! sidebar, the chats untouched for `EarendelAutoArchiveDays` days (never the pinned ones, never one
//! working or waiting for an answer, never the one on screen; packaging/ArcSettings.swift
//! `SessionSettings.toArchive`, EarendelWindow.swift `autoArchive`). The host does it itself, so a
//! chat is archived with no window open.

mod common;

use common::*;
use earendel_chat::Config;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

const DAY: i64 = 86_400_000;

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

/// A service whose archiving clock is `later` milliseconds ahead of the wall clock.
fn ahead(name: &str) -> (earendel_chat::ChatService, Arc<tokio::sync::Notify>, Arc<AtomicI64>) {
    let later = Arc::new(AtomicI64::new(0));
    let shift = later.clone();
    let clock = Config { clock: Some(Box::new(move || now_ms() + shift.load(Ordering::SeqCst))), ..Config::default() };
    let (svc, release) = service_with(name, clock);
    (svc, release, later)
}

async fn archived(svc: &earendel_chat::ChatService) -> Vec<String> {
    let (_, list) = call(svc, "GET", "/conversations?archived=true", Value::Null).await;
    let mut ids: Vec<String> = list["conversations"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
    ids.sort();
    ids
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_archived_while_the_choice_is_never() {
    let (svc, _, later) = ahead("archive-never");
    conversation(&svc).await;
    later.store(400 * DAY, Ordering::SeqCst);
    assert_eq!(svc.archive_idle().unwrap(), Vec::<String>::new(), "0 (Mai) is the default");
    assert!(archived(&svc).await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chats_untouched_for_the_chosen_days_go_to_the_archive_except_pinned_busy_or_open() {
    let (svc, release, later) = ahead("archive-sweep");
    let old = conversation(&svc).await;
    let pinned = conversation(&svc).await;
    call(&svc, "PATCH", &format!("/conversations/{pinned}"), json!({"pinned": true})).await;
    let working = conversation(&svc).await;
    send(&svc, &working, "w", "[wait] still going").await;
    let asking = conversation(&svc).await;
    send(&svc, &asking, "a", "[ask] colour").await;
    // A project job's command card, asked from its own thread with no turn running.
    let card = conversation(&svc).await;
    let ask = earendel_chat::Ask { command: Some("rm -rf build".into()), ..Default::default() };
    svc.request_approval(Some(&card), None, Some("j1"), ask, std::time::Duration::from_secs(3600)).unwrap();
    let open = conversation(&svc).await;
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();

    let (status, _) = call(&svc, "PATCH", "/preferences", json!({"EarendelAutoArchiveDays": 30})).await;
    assert_eq!(status, 200);
    later.store(29 * DAY, Ordering::SeqCst);
    assert_eq!(svc.archive_idle().unwrap(), Vec::<String>::new(), "29 days is not 30");

    // The chat on screen: the window marks it read (last_read_at) on open and on focus; read 2
    // minutes ago, it stays.
    later.store(31 * DAY, Ordering::SeqCst);
    call(&svc, "PATCH", &format!("/conversations/{open}"), json!({"last_read_at": now_ms() + 31 * DAY - 2 * 60_000})).await;

    assert_eq!(svc.archive_idle().unwrap(), vec![old.clone()]);
    assert_eq!(archived(&svc).await, vec![old.clone()]);
    let frames = app.until(|f| f.1 == "conversation.updated" && f.2["data"]["id"] == old.as_str()).await;
    assert_eq!(frames.last().unwrap().2["data"]["archived"], true, "every window hears it");
    assert_eq!(svc.archive_idle().unwrap(), Vec::<String>::new(), "an archived chat is not archived again");

    // Read an hour ago, the same chat goes too; the busy ones never.
    later.store(31 * DAY + 58 * 60_000, Ordering::SeqCst);
    assert_eq!(svc.archive_idle().unwrap(), vec![open.clone()]);
    let mut expected = vec![old, open];
    expected.sort();
    assert_eq!(archived(&svc).await, expected, "not {pinned}, {working}, {asking} or {card}");
    release.notify_waiters();
}

/// Choosing the days in Settings archives at once, as today's app does at its next refresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn choosing_the_days_archives_at_once() {
    let (svc, _, later) = ahead("archive-on-choice");
    let old = conversation(&svc).await;
    later.store(8 * DAY, Ordering::SeqCst);
    assert!(archived(&svc).await.is_empty());
    let (status, _) = call(&svc, "PATCH", "/preferences", json!({"EarendelAutoArchiveDays": 7})).await;
    assert_eq!(status, 200);
    assert_eq!(archived(&svc).await, vec![old]);
}

/// A chat taken out of the archive is touched by that change, so the next sweep leaves it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_taken_back_from_the_archive_stays_out() {
    let (svc, _, later) = ahead("archive-unarchive");
    let old = conversation(&svc).await;
    call(&svc, "PATCH", "/preferences", json!({"EarendelAutoArchiveDays": 7})).await;
    later.store(8 * DAY, Ordering::SeqCst);
    assert_eq!(svc.archive_idle().unwrap(), vec![old.clone()]);
    // The person takes it back now (the sweep's clock back on the wall clock, where the change is).
    later.store(0, Ordering::SeqCst);
    let (status, c) = call(&svc, "PATCH", &format!("/conversations/{old}"), json!({"archived": false})).await;
    assert_eq!((status, c["archived"].as_bool()), (200, Some(false)), "{c}");
    assert_eq!(svc.archive_idle().unwrap(), Vec::<String>::new(), "{c}");
    later.store(6 * DAY, Ordering::SeqCst);
    assert_eq!(svc.archive_idle().unwrap(), Vec::<String>::new(), "its days start again");
    later.store(8 * DAY, Ordering::SeqCst);
    assert_eq!(svc.archive_idle().unwrap(), vec![old], "untouched again for the days chosen");
}

/// A window resuming from the last conversation creation must see both the preference
/// change and the resulting archive notification, even if they committed before it read.
#[tokio::test]
async fn a_resuming_window_replays_the_archive_preference_and_its_effect() {
    let (svc, _, later) = ahead("archive-replay");
    let old = conversation(&svc).await;
    let before = svc.store().stream_seq(earendel_chat::store::APP).unwrap();
    later.store(8 * DAY, Ordering::SeqCst);
    let (status, saved) = call(&svc, "PATCH", "/preferences", json!({"EarendelAutoArchiveDays": 7, "EarendelSidebarWidth": 264.5})).await;
    assert_eq!(status, 200);
    assert_eq!(archived(&svc).await, vec![old.clone()]);

    let mut app = Stream::open(&svc, &format!("/stream?after={before}")).await;
    assert_eq!(app.next().await.unwrap().1, "hello");
    let prefs = app.next().await.unwrap();
    assert_eq!(prefs.1, "preferences.updated", "{prefs:?}");
    assert_eq!(prefs.0, Some(before + 1));
    assert_eq!(prefs.2["data"], saved);
    assert_eq!(saved["EarendelSidebarWidth"], 264.5);
    let change = app.next().await.unwrap();
    assert_eq!(change.1, "conversation.updated", "{change:?}");
    assert_eq!(change.0, Some(before + 2));
    assert_eq!(change.2["data"]["id"], old);
    assert_eq!(change.2["data"]["archived"], true);
}
