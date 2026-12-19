//! The relay end to end, against a real Postgres and a kept APNs: what the
//! Worker's tests checked, ported with it.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::apns::{Answer, Apns, Push, PushType};
use crate::tests::{Test, service};

const APNS_TOKEN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SERVER: &str = "h_abcdefghijklmnop";
const START: &str = "5555555555555555555555555555555555555555555555555555555555555555";
const UPDATE: &str = "6666666666666666666666666666666666666666666666666666666666666666";

struct Device {
    id: String,
    secret: String,
}

struct Link {
    id: String,
    token: String,
}

fn now_s() -> i64 {
    super::now_ms() / 1000
}

impl Test {
    async fn relay(
        &self,
        method: Method,
        path: &str,
        auth: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call(method, &format!("/relay{path}"), auth, body)
            .await
    }

    async fn device(&self) -> Device {
        let (status, v) = self
            .relay(
                Method::POST,
                "/v1/devices",
                None,
                Some(json!({ "apns_token": APNS_TOKEN, "environment": "sandbox" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        Device {
            id: v["device_id"].as_str().unwrap().into(),
            secret: v["device_secret"].as_str().unwrap().into(),
        }
    }

    async fn link(&self, d: &Device, server: &str, label: &str) -> Link {
        let (status, v) = self
            .relay(
                Method::POST,
                "/v1/servers",
                Some(&d.secret),
                Some(json!({ "server_id": server, "label": label })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        Link {
            id: v["link_id"].as_str().unwrap().into(),
            token: v["push_token"].as_str().unwrap().into(),
        }
    }

    async fn post(&self, l: &Link, event: Value) -> (StatusCode, Value) {
        self.relay(Method::POST, "/v1/events", Some(&l.token), Some(event))
            .await
    }

    fn pushes(&self) -> Vec<Push> {
        let Apns::Kept { sent, .. } = self.state.apns.as_ref() else {
            unreachable!()
        };
        sent.lock().unwrap().clone()
    }

    fn clear_pushes(&self) {
        let Apns::Kept { sent, .. } = self.state.apns.as_ref() else {
            unreachable!()
        };
        sent.lock().unwrap().clear();
    }

    fn answer(&self, status: u16, reason: &str) {
        let Apns::Kept { answers, .. } = self.state.apns.as_ref() else {
            unreachable!()
        };
        answers.lock().unwrap().push(Answer {
            status,
            apns_id: None,
            reason: Some(reason.into()),
        });
    }

    async fn sql(&self, sql: &str, value: i64, id: &str) {
        sqlx::query(sql)
            .bind(value)
            .bind(id)
            .execute(&self.state.db)
            .await
            .unwrap();
    }

    async fn activity_tokens(&self, link: &Link) -> Vec<String> {
        sqlx::query_scalar("select token from relay_activities where link_id = $1")
            .bind(&link.id)
            .fetch_all(&self.state.db)
            .await
            .unwrap()
    }

    async fn tick(&self) {
        super::tick(&self.state.db, &self.state.apns, super::now_ms())
            .await
            .unwrap();
    }
}

static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn event_id() -> String {
    format!(
        "h_testboot01-{}",
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

fn event(extra: Value) -> Value {
    let mut e = json!({
        "event_id": event_id(),
        "kind": "claude_needs_input",
        "title": "fix-tests",
        "subtitle": "studio",
        "body": "Claude is asking to use Bash",
        "session": "fix-tests",
    });
    merge(&mut e, extra);
    e
}

fn activity(extra: Value) -> Value {
    let mut e = json!({
        "event_id": event_id(),
        "kind": "session_activity",
        "session": "fix-tests",
        "phase": "working",
        "at": now_s() - 10,
        "title": "Fix the tests",
        "subtitle": "studio",
        "body": "Claude is working",
    });
    merge(&mut e, extra);
    e
}

/// `extra` over `e`, a null taking the field out.
fn merge(e: &mut Value, extra: Value) {
    for (k, v) in extra.as_object().unwrap() {
        if v.is_null() {
            e.as_object_mut().unwrap().remove(k);
        } else {
            e[k] = v.clone();
        }
    }
}

macro_rules! service_or_skip {
    () => {
        match service().await {
            Some(t) => t,
            None => return,
        }
    };
}

// ------------------------------------------------------------------ basics

#[tokio::test]
async fn reports_health_and_404s_unknown_routes() {
    let t = service_or_skip!();
    let (status, v) = t.relay(Method::GET, "/v1/health", None, None).await;
    assert_eq!(
        (status, v),
        (StatusCode::OK, json!({ "ok": true, "version": "1" }))
    );
    let (status, v) = t.relay(Method::GET, "/v1/nope", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(v["error"]["code"], "not_found");
}

#[tokio::test]
async fn rejects_bodies_that_are_not_json_objects() {
    let t = service_or_skip!();
    for body in [json!([1]), json!("x"), json!(null)] {
        let (status, v) = t.relay(Method::POST, "/v1/devices", None, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert_eq!(v["error"]["code"], "bad_request");
    }
}

// ----------------------------------------------------------------- devices

#[tokio::test]
async fn registers_validates_and_rate_limits_devices() {
    let t = service_or_skip!();
    let d = t.device().await;
    assert!(super::is_id(&d.id, "d_"));
    assert!(d.secret.starts_with("hud_") && d.secret.len() == 47);
    for bad in [
        json!({ "apns_token": "zz", "environment": "sandbox" }),
        json!({ "apns_token": APNS_TOKEN, "environment": "staging" }),
        json!({ "environment": "sandbox" }),
    ] {
        let (status, _) = t.relay(Method::POST, "/v1/devices", None, Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    for _ in 1..10 {
        t.device().await;
    }
    let (status, v) = t
        .relay(
            Method::POST,
            "/v1/devices",
            None,
            Some(json!({ "apns_token": APNS_TOKEN, "environment": "sandbox" })),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(v["error"]["code"], "rate_limited");
}

#[tokio::test]
async fn only_lets_a_device_manage_itself_and_deleting_it_removes_its_links() {
    let t = service_or_skip!();
    let d = t.device().await;
    let other = t.device().await;
    let body = json!({ "apns_token": "b".repeat(64), "environment": "production" });
    let path = format!("/v1/devices/{}", d.id);
    let (status, _) = t
        .relay(Method::PUT, &path, Some(&other.secret), Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, v) = t
        .relay(Method::PUT, &path, Some(&d.secret), Some(body))
        .await;
    assert_eq!((status, v), (StatusCode::OK, json!({ "device_id": d.id })));

    let l = t.link(&d, SERVER, "studio").await;
    let (status, _) = t.relay(Method::DELETE, &path, Some(&d.secret), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = t.relay(Method::GET, "/v1/link", Some(&l.token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn reports_what_apns_said_to_a_test() {
    let t = service_or_skip!();
    let d = t.device().await;
    let path = format!("/v1/devices/{}/test", d.id);
    let (_, v) = t.relay(Method::POST, &path, Some(&d.secret), None).await;
    assert_eq!(v["sent"], true);
    assert_eq!(v["apns_status"], 200);
    t.answer(400, "BadDeviceToken");
    let (_, v) = t.relay(Method::POST, &path, Some(&d.secret), None).await;
    assert_eq!(
        v,
        json!({ "sent": false, "apns_status": 400, "apns_id": null, "apns_reason": "BadDeviceToken" })
    );
}

// ------------------------------------------------------------------- links

#[tokio::test]
async fn creates_lists_renames_and_deletes_links() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    assert!(l.token.starts_with("hup_"));
    let (_, v) = t
        .relay(Method::GET, "/v1/servers", Some(&d.secret), None)
        .await;
    let links = v["links"].as_array().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0]["link_id"], l.id.as_str());
    assert_eq!(links[0]["label"], "studio");
    assert_eq!(links[0]["last_event_at"], Value::Null);
    let created = links[0]["created_at"].as_str().unwrap();
    assert!(created.ends_with('Z') && created.len() == 24, "{created}");

    let path = format!("/v1/servers/{}", l.id);
    let (status, _) = t
        .relay(
            Method::PATCH,
            &path,
            Some(&d.secret),
            Some(json!({ "label": "Mac" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, v) = t.relay(Method::GET, "/v1/link", Some(&l.token), None).await;
    assert_eq!(
        v,
        json!({ "link_id": l.id, "label": "Mac", "device_enabled": true })
    );

    let other = t.device().await;
    let (status, _) = t
        .relay(Method::DELETE, &path, Some(&other.secret), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = t.relay(Method::DELETE, &path, Some(&d.secret), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = t.relay(Method::GET, "/v1/link", Some(&l.token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn validates_link_fields() {
    let t = service_or_skip!();
    let d = t.device().await;
    for bad in [
        json!({ "server_id": "h_short", "label": "x" }),
        json!({ "server_id": SERVER }),
    ] {
        let (status, _) = t
            .relay(Method::POST, "/v1/servers", Some(&d.secret), Some(bad))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (status, _) = t
        .relay(
            Method::POST,
            "/v1/servers",
            Some("hud_nobody"),
            Some(json!({ "server_id": SERVER, "label": "x" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // An empty label is the server's ID.
    t.link(&d, SERVER, "  ").await;
    let (_, v) = t
        .relay(Method::GET, "/v1/servers", Some(&d.secret), None)
        .await;
    assert_eq!(v["links"][0]["label"], SERVER);
}

// ------------------------------------------------------------------ events

#[tokio::test]
async fn sends_a_notification_with_the_payload_the_relay_decides() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    let (status, v) = t
        .post(
            &l,
            event(json!({ "kind": "claude_permission", "ask_id": "toolu_01abc" })),
        )
        .await;
    assert_eq!((status, v), (StatusCode::OK, json!({ "sent": true })));
    let p = &t.pushes()[0];
    assert_eq!(p.token, APNS_TOKEN);
    assert_eq!(p.environment, "sandbox");
    assert_eq!(p.push_type, PushType::Alert);
    assert_eq!(
        p.payload,
        json!({
            "aps": {
                "alert": { "title": "fix-tests", "subtitle": "studio", "body": "Claude is asking to use Bash" },
                "sound": "default",
                "category": "CLAUDE_PERMISSION",
                "thread-id": format!("{SERVER}:fix-tests"),
                "interruption-level": "active",
            },
            "hura": {
                "kind": "claude_permission", "server_id": SERVER, "link_id": l.id,
                "session": "fix-tests", "ask_id": "toolu_01abc",
            },
        })
    );
    let (_, v) = t
        .relay(Method::GET, "/v1/servers", Some(&d.secret), None)
        .await;
    assert!(v["links"][0]["last_event_at"].is_string());
}

#[tokio::test]
async fn sends_inbox_seen_as_a_background_push_with_nothing_to_show() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    let bare = json!({ "event_id": event_id(), "kind": "inbox_seen" });
    let (_, v) = t.post(&l, bare).await;
    assert_eq!(v, json!({ "sent": true }));
    let p = &t.pushes()[0];
    assert_eq!(p.push_type, PushType::Background);
    assert_eq!(
        p.payload,
        json!({ "aps": { "content-available": 1 }, "hura": { "kind": "inbox_seen", "server_id": SERVER, "link_id": l.id } })
    );
    let (status, _) = t
        .post(
            &l,
            json!({ "event_id": event_id(), "kind": "inbox_seen", "title": "x" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn validates_events() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    for bad in [
        event(json!({ "kind": "nope" })),
        event(json!({ "event_id": "has space" })),
        event(json!({ "session": "Fix_Tests" })),
        event(json!({ "title": null })),
        // A permission request carries its id, and nothing else does.
        event(json!({ "kind": "claude_permission" })),
        event(json!({ "ask_id": "toolu_01" })),
        // Encrypted, or text: not both.
        event(json!({ "encrypted": "abc" })),
        event(
            json!({ "title": null, "subtitle": null, "body": null, "encrypted": "not base64url!" }),
        ),
        event(json!({ "phase": "working" })),
        event(json!({ "at": 1 })),
        event(json!({ "since": 5 })),
    ] {
        let (status, v) = t.post(&l, bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad} → {v}");
    }
    let (status, _) = t
        .relay(
            Method::POST,
            "/v1/events",
            Some("hup_nobody"),
            Some(event(json!({}))),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(t.pushes().is_empty());
}

#[tokio::test]
async fn sends_encrypted_events_with_generic_text_and_clips_long_text() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    let sealed =
        event(json!({ "title": null, "subtitle": null, "body": null, "encrypted": "c2VhbGVk" }));
    t.post(&l, sealed).await;
    let aps = &t.pushes()[0].payload["aps"];
    assert_eq!(
        aps["alert"],
        json!({ "title": "studio", "body": "Claude needs your input" })
    );
    assert_eq!(aps["mutable-content"], 1);
    assert_eq!(t.pushes()[0].payload["hura"]["enc"], "c2VhbGVk");

    t.post(&l, event(json!({ "title": "t".repeat(300), "body": "b".repeat(900), "subtitle": null, "session": null })))
        .await;
    let p = &t.pushes()[1].payload;
    let alert = &p["aps"]["alert"];
    assert_eq!(alert["title"].as_str().unwrap().chars().count(), 100);
    assert_eq!(alert["body"].as_str().unwrap().chars().count(), 500);
    assert!(alert.get("subtitle").is_none());
    assert_eq!(p["aps"]["thread-id"], SERVER);
    assert!(p["hura"].get("session").is_none());
}

#[tokio::test]
async fn acknowledges_duplicates_and_rate_limits_events_per_link() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    let e = event(json!({}));
    assert_eq!(t.post(&l, e.clone()).await.1, json!({ "sent": true }));
    assert_eq!(
        t.post(&l, e).await.1,
        json!({ "sent": false, "reason": "duplicate" })
    );
    assert_eq!(t.pushes().len(), 1);
    for _ in 1..30 {
        assert_eq!(t.post(&l, event(json!({}))).await.0, StatusCode::OK);
    }
    let (status, v) = t.post(&l, event(json!({}))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(v["error"]["code"], "rate_limited");
    // Other links are counted apart.
    let l2 = t.link(&d, "h_qrstuvwxyzabcdef", "laptop").await;
    assert_eq!(t.post(&l2, event(json!({}))).await.0, StatusCode::OK);
}

#[tokio::test]
async fn disables_a_device_apns_no_longer_knows_until_the_app_updates_it() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    t.answer(410, "Unregistered");
    let gone = json!({ "sent": false, "reason": "device_unregistered" });
    assert_eq!(t.post(&l, event(json!({}))).await.1, gone);
    assert_eq!(t.post(&l, event(json!({}))).await.1, gone);
    assert_eq!(t.pushes().len(), 1);
    let (_, v) = t.relay(Method::GET, "/v1/link", Some(&l.token), None).await;
    assert_eq!(v["device_enabled"], false);

    let token = "c".repeat(64);
    t.relay(
        Method::PUT,
        &format!("/v1/devices/{}", d.id),
        Some(&d.secret),
        Some(json!({ "apns_token": token, "environment": "sandbox" })),
    )
    .await;
    assert_eq!(
        t.post(&l, event(json!({}))).await.1,
        json!({ "sent": true })
    );
    assert_eq!(t.pushes()[1].token, token);
}

#[tokio::test]
async fn asks_for_a_retry_when_apns_fails_and_the_retry_goes_through() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    let e = event(json!({}));
    t.answer(503, "ServiceUnavailable");
    let (status, v) = t.post(&l, e.clone()).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(v["error"]["code"], "apns_error");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("ServiceUnavailable")
    );
    assert_eq!(t.post(&l, e).await.1, json!({ "sent": true }));
}

// --------------------------------------------------------- live activities

async fn activity_setup(t: &Test, start: bool, update: bool) -> (Device, Link) {
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    if start {
        let (status, _) = t
            .relay(
                Method::PUT,
                &format!("/v1/devices/{}/activity-token", d.id),
                Some(&d.secret),
                Some(json!({ "token": START })),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    if update {
        let (status, _) = t
            .relay(
                Method::PUT,
                &format!("/v1/servers/{}/activities/fix-tests", l.id),
                Some(&d.secret),
                Some(json!({ "token": UPDATE.to_uppercase() })),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    (d, l)
}

#[tokio::test]
async fn keeps_and_forgets_activity_tokens_for_their_own_device_and_links_only() {
    let t = service_or_skip!();
    let (d, l) = activity_setup(&t, true, true).await;
    assert_eq!(t.activity_tokens(&l).await, vec![UPDATE.to_string()]);
    let other = t.device().await;
    let body = json!({ "token": START });
    let start_path = format!("/v1/devices/{}/activity-token", d.id);
    let session_path = format!("/v1/servers/{}/activities/fix-tests", l.id);
    let (status, _) = t
        .relay(
            Method::PUT,
            &start_path,
            Some(&other.secret),
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = t
        .relay(
            Method::PUT,
            &session_path,
            Some(&other.secret),
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for bad in [
        json!({ "token": "zz" }),
        json!({ "token": "a".repeat(10) }),
        json!({}),
    ] {
        let (status, _) = t
            .relay(Method::PUT, &start_path, Some(&d.secret), Some(bad.clone()))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = t
            .relay(Method::PUT, &session_path, Some(&d.secret), Some(bad))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let bad_session = format!("/v1/servers/{}/activities/Fix_Tests", l.id);
    let (status, _) = t
        .relay(Method::PUT, &bad_session, Some(&d.secret), Some(body))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Only while it is still the session's.
    let (status, _) = t
        .relay(
            Method::DELETE,
            &session_path,
            Some(&d.secret),
            Some(json!({ "token": "7".repeat(64) })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(t.activity_tokens(&l).await.len(), 1);
    let (status, _) = t
        .relay(Method::DELETE, &session_path, Some(&d.secret), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(t.activity_tokens(&l).await.is_empty());
}

#[tokio::test]
async fn starts_an_activity_and_keeps_what_comes_while_it_starts() {
    let t = service_or_skip!();
    let (d, l) = activity_setup(&t, true, false).await;
    let e = activity(json!({}));
    let at = e["at"].clone();
    assert_eq!(
        t.post(&l, e).await.1,
        json!({ "sent": true, "activity": "start" })
    );
    let p = &t.pushes()[0];
    assert_eq!(
        (p.token.as_str(), p.push_type),
        (START, PushType::LiveActivity)
    );
    assert_eq!(
        p.payload,
        json!({
            "aps": {
                "timestamp": at,
                "event": "start",
                "content-state": { "phase": "working", "at": at, "title": "Fix the tests", "subtitle": "studio", "body": "Claude is working" },
                "attributes-type": "SessionActivityAttributes",
                "attributes": { "server_id": SERVER, "link_id": l.id, "session": "fix-tests" },
                "alert": { "title": "studio", "body": "Claude is working" },
            },
        })
    );
    assert_eq!(t.activity_tokens(&l).await, vec![String::new()]);

    let next = activity(
        json!({ "phase": "permission", "ask_id": "toolu_01", "since": 1000, "body": "Bash: npm test" }),
    );
    assert_eq!(
        t.post(&l, next).await.1,
        json!({ "sent": false, "reason": "activity_starting" })
    );
    assert_eq!(t.pushes().len(), 1);

    let path = format!("/v1/servers/{}/activities/fix-tests", l.id);
    let (status, _) = t
        .relay(
            Method::PUT,
            &path,
            Some(&d.secret),
            Some(json!({ "token": UPDATE })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let p = &t.pushes()[1];
    assert_eq!(p.token, UPDATE);
    let aps = &p.payload["aps"];
    assert_eq!(aps["event"], "update");
    assert_eq!(aps["content-state"]["phase"], "permission");
    assert_eq!(aps["content-state"]["ask_id"], "toolu_01");
    assert_eq!(aps["content-state"]["since"], 1000);
    assert_eq!(aps["content-state"]["body"], "Bash: npm test");
    assert_eq!(
        t.post(&l, activity(json!({}))).await.1,
        json!({ "sent": true, "activity": "update" })
    );
}

#[tokio::test]
async fn starts_anew_when_an_activity_has_waited_eight_hours_for_its_token() {
    let t = service_or_skip!();
    let (_, l) = activity_setup(&t, true, false).await;
    t.post(&l, activity(json!({}))).await;
    t.sql(
        "update relay_activities set updated_at = $1 where link_id = $2",
        super::now_ms() - 8 * super::HOUR_MS - 1,
        &l.id,
    )
    .await;
    let (_, v) = t.post(&l, activity(json!({ "phase": "input" }))).await;
    assert_eq!(v, json!({ "sent": true, "activity": "start" }));
    assert_eq!(t.pushes()[1].token, START);
}

#[tokio::test]
async fn keeps_a_finished_turns_activity_and_ends_it_half_an_hour_on() {
    let t = service_or_skip!();
    let (_, l) = activity_setup(&t, true, true).await;
    let (_, other) = activity_setup(&t, true, true).await;
    assert_eq!(
        t.post(&l, activity(json!({ "phase": "done" }))).await.1,
        json!({ "sent": true, "activity": "update" })
    );
    t.post(&other, activity(json!({ "phase": "done" }))).await;
    // The next turn carries on in the finished one's activity.
    assert_eq!(
        t.post(&other, activity(json!({}))).await.1,
        json!({ "sent": true, "activity": "update" })
    );
    t.clear_pushes();
    t.tick().await;
    assert!(t.pushes().is_empty());

    let ago = super::now_ms() - 30 * 60_000 - 1;
    for link in [&l, &other] {
        t.sql(
            "update relay_activities set updated_at = $1 where link_id = $2",
            ago,
            &link.id,
        )
        .await;
    }
    t.tick().await;
    let pushes = t.pushes();
    assert_eq!(pushes.len(), 1);
    assert_eq!(pushes[0].token, UPDATE);
    assert_eq!(pushes[0].payload["aps"]["event"], "end");
    assert_eq!(pushes[0].payload["aps"]["content-state"]["phase"], "done");
    assert!(t.activity_tokens(&l).await.is_empty());
    assert_eq!(t.activity_tokens(&other).await.len(), 1);
}

#[tokio::test]
async fn ends_an_activity_whose_session_ended_and_renews_one_seven_hours_on() {
    let t = service_or_skip!();
    let (_, l) = activity_setup(&t, true, true).await;
    let (_, v) = t.post(&l, activity(json!({ "phase": "ended" }))).await;
    assert_eq!(v, json!({ "sent": true, "activity": "end" }));
    assert!(
        t.pushes()[0].payload["aps"]["dismissal-date"]
            .as_i64()
            .unwrap()
            <= now_s()
    );
    assert!(t.activity_tokens(&l).await.is_empty());

    let (_, l) = activity_setup(&t, true, true).await;
    t.clear_pushes();
    t.sql(
        "update relay_activities set started_at = $1 where link_id = $2",
        super::now_ms() - 7 * super::HOUR_MS - 1,
        &l.id,
    )
    .await;
    assert_eq!(
        t.post(&l, activity(json!({ "phase": "done" }))).await.1["activity"],
        "update"
    );
    assert_eq!(
        t.post(&l, activity(json!({}))).await.1,
        json!({ "sent": true, "activity": "start" })
    );
    let events: Vec<(String, String)> = t
        .pushes()
        .iter()
        .map(|p| {
            (
                p.payload["aps"]["event"].as_str().unwrap().into(),
                p.token.clone(),
            )
        })
        .collect();
    assert_eq!(
        events,
        [
            ("update".into(), UPDATE.into()),
            ("end".into(), UPDATE.into()),
            ("start".into(), START.into())
        ]
    );
}

#[tokio::test]
async fn validates_activity_events_and_does_nothing_with_nothing_to_send() {
    let t = service_or_skip!();
    let (_, l) = activity_setup(&t, false, false).await;
    assert_eq!(
        t.post(&l, activity(json!({}))).await.1,
        json!({ "sent": false, "reason": "no_activity" })
    );
    let (_, l) = activity_setup(&t, true, false).await;
    for phase in ["done", "failed", "ended"] {
        assert_eq!(
            t.post(&l, activity(json!({ "phase": phase }))).await.1,
            json!({ "sent": false, "reason": "no_activity" })
        );
    }
    for bad in [
        activity(json!({ "phase": "sleeping" })),
        activity(json!({ "phase": null })),
        activity(json!({ "session": null })),
        activity(json!({ "at": -1 })),
        activity(json!({ "at": 1.5 })),
        activity(json!({ "at": "now" })),
        activity(json!({ "since": -1 })),
        activity(json!({ "phase": "permission" })),
        activity(json!({ "phase": "input", "ask_id": "toolu_01" })),
    ] {
        let (status, v) = t.post(&l, bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad} → {v}");
    }
    assert!(t.pushes().is_empty());
    // A time in the future is taken as now.
    t.post(
        &l,
        activity(json!({ "at": now_s() + 10_000, "since": now_s() + 10_000 })),
    )
    .await;
    let aps = &t.pushes()[0].payload["aps"];
    assert!(aps["timestamp"].as_i64().unwrap() <= now_s());
    assert!(aps["content-state"]["since"].as_i64().unwrap() <= now_s());
}

#[tokio::test]
async fn starts_anew_when_the_activitys_token_is_gone_and_forgets_a_refused_start_token() {
    let t = service_or_skip!();
    let (_, l) = activity_setup(&t, true, true).await;
    t.answer(410, "Unregistered");
    assert_eq!(
        t.post(&l, activity(json!({ "phase": "input" }))).await.1,
        json!({ "sent": true, "activity": "start" })
    );
    assert_eq!(t.activity_tokens(&l).await, vec![String::new()]);
    let (_, v) = t.relay(Method::GET, "/v1/link", Some(&l.token), None).await;
    assert_eq!(v["device_enabled"], true);

    let (d, l) = activity_setup(&t, true, false).await;
    t.answer(400, "BadDeviceToken");
    assert_eq!(
        t.post(&l, activity(json!({}))).await.1,
        json!({ "sent": false, "reason": "no_activity" })
    );
    let start: Option<String> =
        sqlx::query_scalar("select activity_token from relay_devices where id = $1")
            .bind(&d.id)
            .fetch_one(&t.state.db)
            .await
            .unwrap();
    assert_eq!(start, None);
    assert_eq!(
        t.post(&l, event(json!({}))).await.1,
        json!({ "sent": true })
    );
}

// ---------------------------------------------- one activity for everything

async fn agents_setup(t: &Test, update: bool) -> (Device, Link) {
    let d = t.device().await;
    let l = t.link(&d, SERVER, "studio").await;
    let (status, _) = t
        .relay(
            Method::PUT,
            &format!("/v1/devices/{}/activity-token", d.id),
            Some(&d.secret),
            Some(json!({ "token": START, "style": "agents" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    if update {
        let (status, _) = t
            .relay(
                Method::PUT,
                &format!("/v1/devices/{}/agents-activity", d.id),
                Some(&d.secret),
                Some(json!({ "token": UPDATE })),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    (d, l)
}

#[tokio::test]
async fn starts_one_activity_for_the_device_and_puts_every_session_in_it() {
    let t = service_or_skip!();
    let (_, l) = agents_setup(&t, false).await;
    assert_eq!(
        t.post(&l, activity(json!({}))).await.1,
        json!({ "sent": true, "activity": "start" })
    );
    let aps = &t.pushes()[0].payload["aps"];
    assert_eq!(aps["attributes-type"], "AgentsActivityAttributes");
    assert_eq!(aps["attributes"], json!({ "kind": "agents" }));
    assert_eq!(aps["content-state"]["active"], 1);

    let (d, l) = agents_setup(&t, true).await;
    let other = t.link(&d, "h_qrstuvwxyzabcdef", "laptop").await;
    t.post(&l, activity(json!({}))).await;
    t.post(
        &other,
        activity(json!({
            "session": "docs", "phase": "permission", "ask_id": "toolu_01", "encrypted": "c2VhbGVk",
            "title": null, "subtitle": null, "body": null,
        })),
    )
    .await;
    let last = t.pushes().pop().unwrap();
    assert_eq!(last.token, UPDATE);
    let state = &last.payload["aps"]["content-state"];
    assert_eq!(
        (state["active"].clone(), state["waiting"].clone()),
        (json!(2), json!(1))
    );
    let rows: Vec<(Value, Value)> = state["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["server_id"].clone(), r["session"].clone()))
        .collect();
    assert_eq!(
        rows,
        [
            (json!("h_qrstuvwxyzabcdef"), json!("docs")),
            (json!(SERVER), json!("fix-tests"))
        ]
    );
    assert_eq!(state["rows"][0]["enc"], "c2VhbGVk");
}

#[tokio::test]
async fn agents_keep_an_older_event_from_undoing_a_newer_and_end_with_the_last_session() {
    let t = service_or_skip!();
    let (d, l) = agents_setup(&t, true).await;
    let now = now_s();
    t.post(&l, activity(json!({ "phase": "input", "at": now })))
        .await;
    t.post(&l, activity(json!({ "at": now - 60 }))).await;
    let last = t.pushes().pop().unwrap();
    assert_eq!(
        last.payload["aps"]["content-state"]["rows"][0]["phase"],
        "input"
    );

    t.post(&l, activity(json!({ "session": "docs" }))).await;
    t.post(&l, activity(json!({ "phase": "ended" }))).await;
    assert_eq!(t.pushes().pop().unwrap().payload["aps"]["event"], "update");
    assert_eq!(
        t.post(&l, activity(json!({ "session": "docs", "phase": "ended" })))
            .await
            .1,
        json!({ "sent": true, "activity": "end" })
    );
    let left: Option<String> =
        sqlx::query_scalar("select token from relay_agent_activities where device_id = $1")
            .bind(&d.id)
            .fetch_optional(&t.state.db)
            .await
            .unwrap();
    assert_eq!(left, None);
}

#[tokio::test]
async fn agents_keep_what_comes_while_starting_and_settle_finished_turns() {
    let t = service_or_skip!();
    let (d, l) = agents_setup(&t, false).await;
    t.post(&l, activity(json!({}))).await;
    assert_eq!(
        t.post(&l, activity(json!({ "phase": "input" }))).await.1,
        json!({ "sent": false, "reason": "activity_starting" })
    );
    t.relay(
        Method::PUT,
        &format!("/v1/devices/{}/agents-activity", d.id),
        Some(&d.secret),
        Some(json!({ "token": UPDATE })),
    )
    .await;
    let pushes = t.pushes();
    assert_eq!(pushes.len(), 2);
    assert_eq!(pushes[1].token, UPDATE);
    assert_eq!(
        pushes[1].payload["aps"]["content-state"]["rows"][0]["phase"],
        "input"
    );

    t.post(&l, activity(json!({ "phase": "done" }))).await;
    t.clear_pushes();
    t.tick().await;
    assert!(t.pushes().is_empty());
    t.sql(
        "update relay_agent_rows set updated_at = $1 where device_id = $2",
        super::now_ms() - 30 * 60_000 - 1,
        &d.id,
    )
    .await;
    t.tick().await;
    let pushes = t.pushes();
    assert_eq!(pushes.len(), 1);
    assert_eq!(pushes[0].payload["aps"]["event"], "end");
}

#[tokio::test]
async fn refuses_a_style_it_does_not_know() {
    let t = service_or_skip!();
    let d = t.device().await;
    let (status, _) = t
        .relay(
            Method::PUT,
            &format!("/v1/devices/{}/activity-token", d.id),
            Some(&d.secret),
            Some(json!({ "token": START, "style": "grid" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ------------------------------------------------------------------ cleanup

#[tokio::test]
async fn prunes_old_idempotency_registration_and_activity_rows() {
    let t = service_or_skip!();
    let (_, l) = activity_setup(&t, false, true).await;
    t.post(&l, event(json!({}))).await;
    let old = super::now_ms() - 25 * super::HOUR_MS;
    sqlx::query("update relay_events set created_at = $1")
        .bind(old)
        .execute(&t.state.db)
        .await
        .unwrap();
    sqlx::query("update relay_registrations set at = $1")
        .bind(old)
        .execute(&t.state.db)
        .await
        .unwrap();
    t.sql(
        "update relay_activities set updated_at = $1 where link_id = $2",
        old,
        &l.id,
    )
    .await;
    t.tick().await;
    for table in ["relay_events", "relay_registrations", "relay_activities"] {
        let (n,): (i64,) = sqlx::query_as(&format!("select count(*) from {table}"))
            .fetch_one(&t.state.db)
            .await
            .unwrap();
        assert_eq!(n, 0, "{table}");
    }
}

// ------------------------------------------------- this service, in-process

#[tokio::test]
async fn the_service_sends_through_its_own_relay_without_a_request() {
    let t = service_or_skip!();
    let d = t.device().await;
    let l = t.link(&d, SERVER, "hura cloud").await;
    let relay = crate::push::Relay::Local {
        db: t.state.db.clone(),
        apns: t.state.apns.clone(),
    };
    relay.check(&l.token).await.unwrap();
    assert!(relay.check("hup_nobody").await.is_err());
    let e = crate::push::event(&event_id(), "c2VhbGVk".into());
    assert_eq!(relay.send(&l.token, &e).await, crate::push::Sent::Done);
    assert_eq!(t.pushes()[0].payload["hura"]["kind"], "tracker_change");
    assert!(matches!(
        relay.send("hup_nobody", &e).await,
        crate::push::Sent::Refused(_)
    ));
}
