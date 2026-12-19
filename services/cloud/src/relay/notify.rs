//! Event kinds, and the APNs payloads made from them. The relay, not the
//! sender, decides a notification's category and interruption level.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::push::clip;

/// A kind's category, interruption level, and what an encrypted one says
/// until the app's extension decrypts it.
pub struct KindInfo {
    pub category: &'static str,
    pub level: &'static str,
    pub generic: &'static str,
}

pub fn kind(name: &str) -> Option<KindInfo> {
    let (category, level, generic) = match name {
        "claude_needs_input" => ("CLAUDE_INPUT", "active", "Claude needs your input"),
        // A permission request the app can answer from the notification, with
        // the Allow and Deny actions its category registers. Carries an
        // `ask_id`.
        "claude_permission" => (
            "CLAUDE_PERMISSION",
            "active",
            "Claude needs your permission",
        ),
        "claude_turn_finished" => ("CLAUDE_TURN", "active", "Claude finished a turn"),
        "claude_failed" => ("CLAUDE_FAILED", "time-sensitive", "A session failed"),
        // Something of yours changed on a tracker, sent by this service. Its
        // text names the ticket, so it is sent encrypted.
        "tracker_change" => (
            "TRACKER_CHANGE",
            "active",
            "Something changed on your trackers",
        ),
        // Nothing to show: the inbox was looked at on another of the account's
        // devices, so the app wakes in the background to clear what it showed.
        "inbox_seen" => ("", "passive", ""),
        "test" => ("TEST", "active", "Test notification"),
        // A session's Live Activity, started, updated or ended with an
        // ActivityKit push rather than shown as an alert.
        "session_activity" => ("", "passive", ""),
        _ => return None,
    };
    Some(KindInfo {
        category,
        level,
        generic,
    })
}

/// Kinds sent as background pushes: no alert, no text, low priority.
pub fn background(kind: &str) -> bool {
    kind == "inbox_seen"
}

/// Either plaintext, or `encrypted`, which only the phone can read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Content {
    Sealed {
        encrypted: String,
    },
    Plain {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subtitle: Option<String>,
        body: String,
    },
}

/// The link a push goes out for.
pub struct LinkInfo<'a> {
    pub id: &'a str,
    pub server_id: &'a str,
    pub label: &'a str,
}

fn label_title(label: &str) -> String {
    let title = clip(label, 100);
    if title.is_empty() {
        "hura".into()
    } else {
        title
    }
}

/// The payload of an alert, or of a background push.
pub fn apns_payload(
    kind: &str,
    content: &Content,
    session: Option<&str>,
    ask_id: Option<&str>,
    link: &LinkInfo,
) -> Value {
    if background(kind) {
        return json!({
            "aps": { "content-available": 1 },
            "hura": { "kind": kind, "server_id": link.server_id, "link_id": link.id },
        });
    }
    let info = kind_info(kind);
    let mut hura = Map::new();
    hura.insert("kind".into(), kind.into());
    hura.insert("server_id".into(), link.server_id.into());
    hura.insert("link_id".into(), link.id.into());
    if let Some(s) = session {
        hura.insert("session".into(), s.into());
    }
    if let Some(a) = ask_id {
        hura.insert("ask_id".into(), a.into());
    }
    let thread = match session {
        Some(s) => format!("{}:{s}", link.server_id),
        None => link.server_id.to_string(),
    };
    let mut aps = Map::new();
    let alert = match content {
        Content::Sealed { encrypted } => {
            // Lets the app's notification service extension replace the text.
            aps.insert("mutable-content".into(), 1.into());
            hura.insert("enc".into(), encrypted.as_str().into());
            json!({ "title": label_title(link.label), "body": info.generic })
        }
        Content::Plain {
            title,
            subtitle,
            body,
        } => {
            let mut alert = json!({ "title": clip(title, 100), "body": clip(body, 500) });
            if let Some(s) = subtitle.as_deref().filter(|s| !s.is_empty()) {
                alert["subtitle"] = clip(s, 100).into();
            }
            alert
        }
    };
    aps.insert("alert".into(), alert);
    aps.insert("sound".into(), "default".into());
    aps.insert("category".into(), info.category.into());
    aps.insert("thread-id".into(), thread.into());
    aps.insert("interruption-level".into(), info.level.into());
    json!({ "aps": aps, "hura": hura })
}

fn kind_info(kind: &str) -> KindInfo {
    self::kind(kind).unwrap_or(KindInfo {
        category: "",
        level: "active",
        generic: "",
    })
}

// ------------------------------------------------------- Live Activities

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Working,
    Permission,
    Input,
    Done,
    Failed,
    Ended,
}

impl Phase {
    pub fn parse(s: &str) -> Option<Phase> {
        serde_json::from_value(Value::String(s.into())).ok()
    }

    /// The phases that can start an activity when none is showing.
    pub fn starting(self) -> bool {
        matches!(self, Phase::Working | Phase::Permission | Phase::Input)
    }

    fn waiting(self) -> bool {
        matches!(self, Phase::Permission | Phase::Input)
    }

    /// What an activity's start says, since its real text may be encrypted.
    fn start_body(self) -> &'static str {
        match self {
            Phase::Working => "Claude is working",
            Phase::Permission => "Claude needs your permission",
            Phase::Input => "Claude needs your input",
            _ => "",
        }
    }

    /// T3 Code's order: waiting on you first, then failed, working and done.
    fn rank(self) -> u8 {
        match self {
            Phase::Permission | Phase::Input => 0,
            Phase::Failed => 1,
            Phase::Working => 2,
            _ => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    Update,
    End,
}

impl Event {
    pub fn as_str(self) -> &'static str {
        match self {
            Event::Start => "start",
            Event::Update => "update",
            Event::End => "end",
        }
    }
}

/// A session's state, as a Live Activity shows it. Kept as JSON in the
/// database, in the shape the Worker kept it in, so its rows carried over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub session: String,
    pub phase: Phase,
    /// Unix seconds: when the session moved into the phase.
    pub at: i64,
    /// Unix seconds: when the turn began, which the phone counts from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_id: Option<String>,
    #[serde(flatten)]
    pub content: Content,
}

fn content_state(a: &Activity, body_max: usize) -> Map<String, Value> {
    let mut state = Map::new();
    state.insert("phase".into(), json!(a.phase));
    state.insert("at".into(), a.at.into());
    if let Some(since) = a.since {
        state.insert("since".into(), since.into());
    }
    if let Some(ask) = &a.ask_id {
        state.insert("ask_id".into(), ask.as_str().into());
    }
    match &a.content {
        Content::Sealed { encrypted } => {
            state.insert("enc".into(), encrypted.as_str().into());
        }
        Content::Plain {
            title,
            subtitle,
            body,
        } => {
            state.insert("title".into(), clip(title, 100).into());
            if let Some(s) = subtitle.as_deref().filter(|s| !s.is_empty()) {
                state.insert("subtitle".into(), clip(s, 100).into());
            }
            state.insert("body".into(), clip(body, body_max).into());
        }
    }
    state
}

/// The ActivityKit push for one session's activity.
pub fn activity_payload(a: &Activity, event: Event, link: &LinkInfo, now_s: i64) -> Value {
    let mut aps = Map::new();
    aps.insert("timestamp".into(), a.at.into());
    aps.insert("event".into(), event.as_str().into());
    aps.insert("content-state".into(), Value::Object(content_state(a, 500)));
    match event {
        Event::Start => {
            aps.insert("attributes-type".into(), "SessionActivityAttributes".into());
            aps.insert(
                "attributes".into(),
                json!({ "server_id": link.server_id, "link_id": link.id, "session": a.session }),
            );
            // APNs wants an alert to start an activity; this one makes no sound.
            aps.insert(
                "alert".into(),
                json!({ "title": label_title(link.label), "body": a.phase.start_body() }),
            );
        }
        Event::End => {
            // An activity only ends to go: a finished turn is an update, which
            // the relay ends later.
            aps.insert("dismissal-date".into(), now_s.into());
        }
        Event::Update => {}
    }
    json!({ "aps": aps })
}

// ---------------------------------------- one activity for every session

/// A session's row in a device's one activity: its latest event, and whose.
#[derive(Clone, Debug)]
pub struct AgentRow {
    pub activity: Activity,
    pub server_id: String,
}

/// The most an activity's push may be, under APNs' 4 KB, with room to spare.
const AGENTS_PAYLOAD_BYTES: usize = 3800;

pub fn order_rows(rows: &[AgentRow]) -> Vec<&AgentRow> {
    let mut ordered: Vec<&AgentRow> = rows.iter().collect();
    ordered.sort_by(|a, b| {
        a.activity
            .phase
            .rank()
            .cmp(&b.activity.phase.rank())
            .then(b.activity.at.cmp(&a.activity.at))
    });
    ordered
}

/// The push for a device's one activity: every session's row in T3 Code's
/// order, as many as fit, and how many there are of each kind, which count
/// them all whether or not they fit.
pub fn agents_payload(rows: &[AgentRow], event: Event, now_s: i64) -> Value {
    let ordered = order_rows(rows);
    let count = |f: fn(Phase) -> bool| ordered.iter().filter(|r| f(r.activity.phase)).count();
    let waiting = count(Phase::waiting);
    let mut aps = json!({
        "timestamp": now_s,
        "event": event.as_str(),
        "content-state": {
            "active": count(Phase::starting),
            "waiting": waiting,
            "failed": count(|p| p == Phase::Failed),
            "rows": [],
        },
    });
    match event {
        Event::Start => {
            aps["attributes-type"] = "AgentsActivityAttributes".into();
            aps["attributes"] = json!({ "kind": "agents" });
            let body = match waiting {
                0 => "An agent is working".to_string(),
                1 => "An agent needs you".to_string(),
                n => format!("{n} agents need you"),
            };
            // APNs wants an alert to start an activity; this one makes no sound.
            aps["alert"] = json!({ "title": "hura", "body": body });
        }
        Event::End => aps["dismissal-date"] = now_s.into(),
        Event::Update => {}
    }
    let mut payload = json!({ "aps": aps });
    for r in ordered {
        let mut row = Map::new();
        row.insert("server_id".into(), r.server_id.as_str().into());
        row.insert("session".into(), r.activity.session.as_str().into());
        row.extend(content_state(&r.activity, 200));
        let list = payload["aps"]["content-state"]["rows"]
            .as_array_mut()
            .expect("rows");
        list.push(Value::Object(row));
        if payload.to_string().len() > AGENTS_PAYLOAD_BYTES {
            payload["aps"]["content-state"]["rows"]
                .as_array_mut()
                .expect("rows")
                .pop();
            break;
        }
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: LinkInfo = LinkInfo {
        id: "l_aaaaaaaaaaaaaaaa",
        server_id: "h_aaaaaaaaaaaaaaaa",
        label: "studio",
    };

    #[test]
    fn an_encrypted_alert_shows_the_label_and_the_generic_body() {
        let p = apns_payload(
            "claude_permission",
            &Content::Sealed {
                encrypted: "abc".into(),
            },
            Some("fix-tests"),
            Some("toolu_1"),
            &LINK,
        );
        assert_eq!(
            p,
            json!({
                "aps": {
                    "alert": { "title": "studio", "body": "Claude needs your permission" },
                    "sound": "default",
                    "category": "CLAUDE_PERMISSION",
                    "thread-id": "h_aaaaaaaaaaaaaaaa:fix-tests",
                    "interruption-level": "active",
                    "mutable-content": 1,
                },
                "hura": {
                    "kind": "claude_permission",
                    "server_id": "h_aaaaaaaaaaaaaaaa",
                    "link_id": "l_aaaaaaaaaaaaaaaa",
                    "session": "fix-tests",
                    "ask_id": "toolu_1",
                    "enc": "abc",
                },
            })
        );
    }

    #[test]
    fn an_activity_is_kept_in_the_workers_shape() {
        let kept =
            r#"{"session":"docs","phase":"permission","at":5,"askId":"toolu_1","encrypted":"e"}"#;
        let a: Activity = serde_json::from_str(kept).unwrap();
        assert_eq!(a.ask_id.as_deref(), Some("toolu_1"));
        assert_eq!(serde_json::to_string(&a).unwrap(), kept);
        let plain = r#"{"session":"docs","phase":"working","at":5,"title":"t","body":"b"}"#;
        let a: Activity = serde_json::from_str(plain).unwrap();
        assert!(matches!(a.content, Content::Plain { subtitle: None, .. }));
        assert_eq!(serde_json::to_string(&a).unwrap(), plain);
    }

    #[test]
    fn agents_rows_are_ordered_and_cut_to_fit() {
        let row = |session: &str, phase, at| AgentRow {
            activity: Activity {
                session: session.into(),
                phase,
                at,
                since: None,
                ask_id: None,
                content: Content::Sealed {
                    encrypted: "e".repeat(400),
                },
            },
            server_id: "h_aaaaaaaaaaaaaaaa".into(),
        };
        let rows: Vec<AgentRow> = (0..20)
            .map(|i| row(&format!("s{i}"), Phase::Working, i))
            .chain([
                row("waits", Phase::Input, 1),
                row("broke", Phase::Failed, 1),
            ])
            .collect();
        let p = agents_payload(&rows, Event::Update, 100);
        let state = &p["aps"]["content-state"];
        assert_eq!(state["active"], 21);
        assert_eq!(state["waiting"], 1);
        assert_eq!(state["failed"], 1);
        let shown = state["rows"].as_array().unwrap();
        assert!(shown.len() < 22);
        assert_eq!(shown[0]["session"], "waits");
        assert_eq!(shown[1]["session"], "broke");
        assert_eq!(shown[2]["session"], "s19");
        assert!(p.to_string().len() <= AGENTS_PAYLOAD_BYTES);
    }
}
