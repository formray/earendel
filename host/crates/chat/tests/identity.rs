//! The chat's session as the host's one identity (contract §2.2): `admits` says whether a request
//! carries it by the same rules as the API (bearer; or the cookie under the chat's own host names),
//! and the cookie reaches every `/earendel/` route, not only the chat's.

mod common;

use common::*;
use earendel_chat::{api, Request};

fn req(headers: &[(&str, &str)]) -> Request {
    Request {
        method: "GET".into(),
        target: "/earendel/memory".into(),
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: vec![],
    }
}

#[test]
fn the_session_is_the_bearer_or_the_cookie_under_the_chats_own_names_and_origins() {
    let (svc, _) = service("identity");
    let token = svc.token();
    let bearer = format!("Bearer {token}");
    let cookie = format!("{}={token}", api::COOKIE);

    assert!(svc.admits(&req(&[("Authorization", &bearer)])), "the native app and the shell");
    assert!(svc.admits(&req(&[("Cookie", &cookie), ("Host", "127.0.0.1:47321")])), "the page, same origin");
    assert!(svc.admits(&req(&[("Cookie", &cookie), ("Host", "127.0.0.1:47321"), ("Origin", "http://127.0.0.1:47321")])));

    assert!(!svc.admits(&req(&[])), "nothing");
    assert!(!svc.admits(&req(&[("Authorization", "Bearer an-open-webui-login")])), "another bearer is not the chat's");
    assert!(!svc.admits(&req(&[("Cookie", &format!("{}=wrong", api::COOKIE))])));
    assert!(!svc.admits(&req(&[("Cookie", &cookie), ("Host", "evil.example:47321")])), "a DNS-rebinding page");
    assert!(!svc.admits(&req(&[("Authorization", &bearer), ("Origin", "http://evil.example")])), "another origin, even with the token");
    assert!(!svc.admits(&req(&[("Cookie", &cookie), ("Host", "127.0.0.1:47321"), ("Origin", "http://127.0.0.1:5173")])), "a project's preview");
}

#[test]
fn the_cookie_reaches_every_earendel_route_and_nothing_else() {
    let set = earendel_chat::page::session_cookie("abc");
    assert!(set.contains("Path=/earendel/;") || set.ends_with("Path=/earendel/"), "{set}");
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict"), "{set}");
}

#[tokio::test]
async fn every_cookie_the_chat_sets_has_the_one_path_and_an_older_one_beside_it_does_not_lock_out() {
    let (svc, _) = service("identity-cookies");
    for path in ["/session", "/session/rotate"] {
        let reply = svc
            .handle(Request {
                method: "POST".into(),
                target: format!("{}{path}", earendel_chat::BASE),
                headers: vec![("Authorization".into(), format!("Bearer {}", svc.token()))],
                body: vec![],
            })
            .await;
        let set = reply.headers.iter().find(|(k, _)| k == "Set-Cookie").map(|(_, v)| v.clone()).unwrap();
        assert!(set.ends_with("Path=/earendel/"), "{path}: {set}");
    }
    // A browser keeps a cookie of an earlier path beside the new one and sends both, older first.
    let both = format!("{c}=stale-token; {c}={t}", c = api::COOKIE, t = svc.token());
    assert!(svc.admits(&req(&[("Cookie", &both), ("Host", "127.0.0.1:47321")])));
}
