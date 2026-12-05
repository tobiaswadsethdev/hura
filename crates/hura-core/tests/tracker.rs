//! Reading tickets, against a tracker on loopback.
//!
//! The parsers are unit-tested against captured answers; what this covers is
//! everything between them and the wire: the curl configuration, the
//! credential going in on stdin, the one search a Jira tracker makes.
//!
//! It stands up thirty lines of HTTP on `127.0.0.1` rather than mocking the
//! module, because the question worth asking is "does curl send what we
//! think", and that does not survive being answered by a fake in the same
//! process.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Sender, channel};

use hura_core::tracker::markdown::Markdown;
use hura_core::tracker::{
    Editable, FieldChange, FilterRead, JqlFilter, Kind, Relation, ReviewQueue, Source, Stored,
    comment, delete_comment, inbox, review_pick, save, transition,
};

/// One request the stand-in received.
#[derive(Debug)]
struct Seen {
    method: String,
    path: String,
    auth: String,
    body: String,
}

/// A tracker on loopback that answers `requests` requests with `respond`.
fn answering(requests: usize, seen: Sender<Seen>, respond: fn(&str, &str) -> (u16, String)) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for _ in 0..requests {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            serve(stream, &seen, respond);
        }
    });
    port
}

fn serve(mut stream: TcpStream, seen: &Sender<Seen>, respond: fn(&str, &str) -> (u16, String)) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();

    let mut length = 0usize;
    let mut auth = String::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some(v) = header.strip_prefix("Content-Length: ") {
            length = v.trim().parse().unwrap_or(0);
        }
        if let Some(v) = header.strip_prefix("Authorization: ") {
            auth = v.trim().to_string();
        }
    }
    let mut body = vec![0u8; length];
    if length > 0 {
        reader.read_exact(&mut body).unwrap();
    }
    let body = String::from_utf8_lossy(&body).into_owned();

    let (status, payload) = respond(&method, &path);
    let answer = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(answer.as_bytes());
    let _ = stream.flush();
    let _ = seen.send(Seen {
        method,
        path,
        auth,
        body,
    });
}

/// One search for what is yours, after one question about who you are: the
/// answer to that question is what puts each ticket in its group.
#[test]
fn a_jira_tracker_is_one_search_grouped_by_whose_it_is() {
    let (tx, rx) = channel();
    // `/myself`, then the search.
    let port = answering(2, tx, |_, path| {
        if path.contains("/myself") {
            return (200, r#"{"accountId":"me-1"}"#.to_string());
        }
        let body = r#"{"issues":[
            {"key":"PROJ-12","fields":{
              "summary":"Add changelog","status":{"name":"To Do"},
              "issuetype":{"name":"Story"},"updated":"2026-09-28T10:00:00.000+0000",
              "assignee":{"accountId":"me-1"},
              "comment":{"total":1,"comments":[
                {"created":"2026-09-28T09:00:00.000+0000",
                 "author":{"accountId":"me-1","displayName":"Tobias"}}]}}},
            {"key":"PROJ-13","fields":{
              "summary":"Reported, handed on","status":{"name":"To Do"},
              "issuetype":{"name":"Bug"},"assignee":{"accountId":"them-2"}}}]}"#;
        (200, body.to_string())
    });
    let source = Source {
        kind: Kind::Jira,
        name: "work".into(),
        site: Some(format!("http://127.0.0.1:{port}")),
        email: Some("you@example.com".into()),
        ..Default::default()
    };

    let got = inbox(
        &[Stored {
            source,
            token: Some("a-token".into()),
        }],
        "tobias",
    );
    assert!(got.warnings.is_empty(), "{:?}", got.warnings);
    let groups: Vec<(&str, Relation)> = got
        .tasks
        .iter()
        .map(|t| (t.key.as_str(), t.relation))
        .collect();
    assert_eq!(
        groups,
        [
            ("PROJ-12", Relation::Assigned),
            ("PROJ-13", Relation::Created)
        ]
    );
    assert_eq!(got.tasks[0].comments, Some(1));
    assert!(
        got.tasks[0].last_comment_mine,
        "the comment is the credential owner's"
    );
    assert_eq!(got.read, ["work"]);
    assert!(
        got.pulls.is_empty() && got.pulls_read.is_empty(),
        "Jira has none"
    );

    let seen: Vec<Seen> = rx.try_iter().collect();
    // The token arrived, as Jira Cloud's Basic of email and token, through
    // curl's stdin, since it is in no argument this process passed.
    assert!(
        seen.iter().all(|s| s.auth.starts_with("Basic ")),
        "{seen:?}"
    );
    let paths: Vec<String> = seen.into_iter().map(|s| s.path).collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    let search = paths.iter().find(|p| p.contains("/search/jql")).unwrap();
    assert!(
        search.contains("reporter%20%3D%20currentUser%28%29"),
        "{search}"
    );
    assert!(
        search.contains("assignee") && search.contains("comment"),
        "{search}"
    );
}

/// Who the token is in each account, then that account's cards by assignee
/// and by creator, with a bearer token. A card that is both is assigned, and
/// a self-hosted site is wherever the tracker says.
#[test]
fn a_fizzy_tracker_reads_its_accounts_cards_by_whose_they_are() {
    let (tx, rx) = channel();
    // `/my/identity`, then the two searches of the one account, each asked
    // for its second page to find that it has none.
    let port = answering(5, tx, |_, path| {
        if path == "/my/identity" {
            return (
                200,
                r#"{"id":"i","accounts":[{"id":"a","name":"Acme","slug":"/555",
                    "user":{"id":"me-1","name":"Tobias"}}]}"#
                    .to_string(),
            );
        }
        let both = r#"{"number":4,"title":"Both","closed":false,
            "url":"https://fizzy.example.com/555/cards/4",
            "board":{"name":"Website"},"column":{"name":"Doing"},
            "last_active_at":"2026-11-09T10:00:00Z"}"#;
        let created = r#"{"number":9,"title":"Handed on","closed":false,
            "board":{"name":"Website"}}"#;
        let body = if path.contains("page=2") {
            "[]".to_string()
        } else if path.contains("assignee_ids") {
            format!("[{both}]")
        } else {
            format!("[{both},{created}]")
        };
        (200, body)
    });
    let source = Source {
        kind: Kind::Fizzy,
        name: "cards".into(),
        site: Some(format!("http://127.0.0.1:{port}")),
        ..Default::default()
    };

    let got = inbox(
        &[Stored {
            source,
            token: Some("a-token".into()),
        }],
        "tobias",
    );
    assert!(got.warnings.is_empty(), "{:?}", got.warnings);
    let rows: Vec<(&str, Relation, &str)> = got
        .tasks
        .iter()
        .map(|t| (t.key.as_str(), t.relation, t.status.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("#4", Relation::Assigned, "Doing"),
            ("#9", Relation::Created, "Maybe?")
        ]
    );
    assert_eq!(got.tasks[0].id, "555/4");
    assert_eq!(got.tasks[0].branch, "tobias/4-both");
    assert_eq!(got.read, ["cards"]);
    assert!(got.pulls_read.is_empty(), "Fizzy has no pull requests");

    let seen: Vec<Seen> = rx.try_iter().collect();
    assert!(seen.iter().all(|s| s.auth == "Bearer a-token"), "{seen:?}");
    let paths: Vec<String> = seen.into_iter().map(|s| s.path).collect();
    assert_eq!(
        paths,
        [
            "/my/identity",
            "/555/cards?assignee_ids%5B%5D=me-1",
            "/555/cards?assignee_ids%5B%5D=me-1&page=2",
            "/555/cards?creator_ids%5B%5D=me-1",
            "/555/cards?creator_ids%5B%5D=me-1&page=2",
        ]
    );
}

/// One account refusing is a warning about it, and the other's cards are
/// still shown; but the tracker is not counted as read, so its missing cards
/// are not announced as having left. Beside each other, the two accounts'
/// cards say which account they are in.
#[test]
fn a_fizzy_account_that_refuses_fails_alone() {
    let (tx, _rx) = channel();
    // `/my/identity`, then the first account's search and its empty second
    // page, then the second account's refusal.
    let port = answering(4, tx, |_, path| {
        if path == "/my/identity" {
            return (
                200,
                r#"{"accounts":[
                    {"name":"Acme","slug":"/555","user":{"id":"me-1"}},
                    {"name":"Gone","slug":"/777","user":{"id":"me-2"}}]}"#
                    .to_string(),
            );
        }
        if path.starts_with("/777") {
            return (403, r#"{"error":"Forbidden"}"#.to_string());
        }
        if path.contains("page=2") {
            return (200, "[]".to_string());
        }
        (
            200,
            r#"[{"number":4,"title":"Kept","closed":false}]"#.to_string(),
        )
    });
    let source = Source {
        kind: Kind::Fizzy,
        name: "cards".into(),
        site: Some(format!("http://127.0.0.1:{port}")),
        hide_created: true,
        ..Default::default()
    };

    let got = inbox(
        &[Stored {
            source,
            token: Some("a-token".into()),
        }],
        "tobias",
    );
    let keys: Vec<&str> = got.tasks.iter().map(|t| t.key.as_str()).collect();
    assert_eq!(keys, ["acme#4"]);
    assert_eq!(got.warnings.len(), 1, "{:?}", got.warnings);
    assert!(
        got.warnings[0].starts_with("cards · Gone: 403"),
        "{:?}",
        got.warnings
    );
    assert!(got.read.is_empty(), "read in part is not read");
}

/// A tracker with JQL filters asks each beside its own search. A ticket of
/// yours a filter matches is one row with the filter's name on it; one that is
/// not yours is `Matched`; a filter with bad JQL is a warning naming it and
/// leaves the rest read. With what you created hidden, the search asks only
/// for what is assigned to you.
#[test]
fn jql_filters_are_merged_into_yours_and_fail_alone() {
    let (tx, rx) = channel();
    // `/myself`, your search, then the two filters.
    let port = answering(4, tx, |_, path| {
        if path.contains("/myself") {
            return (200, r#"{"accountId":"me-1"}"#.to_string());
        }
        if path.contains("broken") {
            return (
                400,
                r#"{"errorMessages":["Field 'broken' does not exist."]}"#.to_string(),
            );
        }
        let mine = r#"{"key":"PROJ-12","fields":{"summary":"Mine","status":{"name":"To Do"},
            "assignee":{"accountId":"me-1"}}}"#;
        let theirs = r#"{"key":"PROJ-40","fields":{"summary":"Theirs","status":{"name":"Ready"},
            "assignee":{"accountId":"them-2"}}}"#;
        let body = if path.contains("Ready") {
            format!(r#"{{"issues":[{mine},{theirs}]}}"#)
        } else {
            format!(r#"{{"issues":[{mine}]}}"#)
        };
        (200, body)
    });
    let mut stored = jira_at(port);
    stored.source.hide_created = true;
    stored.source.jql_filters = vec![
        JqlFilter {
            name: "ready".into(),
            jql: "status = Ready".into(),
        },
        JqlFilter {
            name: "typo".into(),
            jql: "broken = 1".into(),
        },
    ];

    let got = inbox(&[stored], "tobias");
    let rows: Vec<(&str, Relation, Vec<String>)> = got
        .tasks
        .iter()
        .map(|t| (t.key.as_str(), t.relation, t.filters.clone()))
        .collect();
    assert_eq!(
        rows,
        [
            ("PROJ-12", Relation::Assigned, vec!["ready".to_string()]),
            ("PROJ-40", Relation::Matched, vec!["ready".to_string()]),
        ]
    );
    assert_eq!(
        got.read,
        ["work"],
        "a bad filter does not unread the tracker"
    );
    assert_eq!(
        got.filters_read,
        [FilterRead {
            tracker: "work".into(),
            filter: "ready".into()
        }]
    );
    assert_eq!(got.warnings.len(), 1, "{:?}", got.warnings);
    assert!(
        got.warnings[0].starts_with("work · typo:") && got.warnings[0].contains("does not exist"),
        "{:?}",
        got.warnings
    );

    let paths: Vec<String> = rx.try_iter().map(|s| s.path).collect();
    let yours = paths
        .iter()
        .find(|p| p.contains("currentUser"))
        .expect("your own search");
    assert!(!yours.contains("reporter"), "{yours}");
}

/// A tracker with no token yet is a warning naming it, and nothing is asked:
/// a request without a credential is a 401 on a timer.
#[test]
fn a_tracker_without_a_token_is_a_warning_and_no_request() {
    let got = inbox(
        &[Stored {
            source: Source {
                kind: Kind::Jira,
                name: "work".into(),
                site: Some("http://127.0.0.1:9".into()),
                email: Some("you@example.com".into()),
                ..Default::default()
            },
            token: None,
        }],
        "tobias",
    );
    assert!(got.tasks.is_empty());
    assert!(got.read.is_empty(), "nothing was read");
    assert_eq!(got.warnings.len(), 1, "{:?}", got.warnings);
    assert!(got.warnings[0].contains("no token"), "{:?}", got.warnings);
}

/// A token Jira will not accept is one warning, found by the first request,
/// and the search is not attempted: it would fail the same way, after the
/// same wait.
#[test]
fn a_refused_token_is_one_warning_and_no_searches() {
    let (tx, rx) = channel();
    let port = answering(1, tx, |_, _| {
        (
            401,
            r#"{"errorMessages":["Client must be authenticated"]}"#.to_string(),
        )
    });
    let source = Source {
        kind: Kind::Jira,
        name: "work".into(),
        site: Some(format!("http://127.0.0.1:{port}")),
        email: Some("you@example.com".into()),
        ..Default::default()
    };
    let got = inbox(
        &[Stored {
            source,
            token: Some("wrong".into()),
        }],
        "tobias",
    );
    assert!(got.read.is_empty());
    assert_eq!(got.warnings.len(), 1, "{:?}", got.warnings);
    assert!(got.warnings[0].starts_with("work:"), "{:?}", got.warnings);
    let paths: Vec<String> = rx.try_iter().map(|s| s.path).collect();
    assert!(paths.iter().all(|p| p.contains("/myself")), "{paths:?}");
}

fn jira_at(port: u16) -> Stored {
    Stored {
        source: Source {
            kind: Kind::Jira,
            name: "work".into(),
            site: Some(format!("http://127.0.0.1:{port}")),
            email: Some("you@example.com".into()),
            ..Default::default()
        },
        token: Some("a-token".into()),
    }
}

/// A save, a move and a comment, as they leave: the method, the path, and a
/// body in the shape Jira takes -- through curl, with the token on stdin.
#[test]
fn a_save_a_move_and_a_comment_go_out_as_jira_takes_them() {
    let (tx, rx) = channel();
    let port = answering(4, tx, |method, _| match method {
        "POST" => (201, r#"{"id":"1"}"#.to_string()),
        _ => (204, String::new()),
    });
    let jira = jira_at(port);

    save(
        &jira,
        "CODE-7",
        &[
            FieldChange {
                id: "summary".into(),
                edit: Editable::Text {
                    value: "A \"quoted\" title".into(),
                },
            },
            FieldChange {
                id: "description".into(),
                edit: Editable::Doc {
                    value: Markdown {
                        text: "**bold**".into(),
                        lost: vec![],
                    },
                },
            },
        ],
    )
    .unwrap();
    transition(&jira, "CODE-7", "21").unwrap();
    comment(&jira, "CODE-7", "on it").unwrap();
    delete_comment(&jira, "CODE-7", "10001").unwrap();

    let seen: Vec<Seen> = rx.try_iter().collect();
    let line: Vec<String> = seen
        .iter()
        .map(|s| format!("{} {}", s.method, s.path))
        .collect();
    assert_eq!(
        line,
        [
            "PUT /rest/api/3/issue/CODE-7",
            "POST /rest/api/3/issue/CODE-7/transitions",
            "POST /rest/api/3/issue/CODE-7/comment",
            "DELETE /rest/api/3/issue/CODE-7/comment/10001",
        ]
    );
    assert!(seen.iter().all(|s| s.auth.starts_with("Basic ")));

    let put: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(
        put["fields"]["summary"], "A \"quoted\" title",
        "survives the curl config"
    );
    assert_eq!(put["fields"]["description"]["type"], "doc");
    let moved: serde_json::Value = serde_json::from_str(&seen[1].body).unwrap();
    assert_eq!(moved, serde_json::json!({ "transition": { "id": "21" } }));
    let said: serde_json::Value = serde_json::from_str(&seen[2].body).unwrap();
    assert_eq!(said["body"]["content"][0]["content"][0]["text"], "on it");
    assert!(seen[3].body.is_empty(), "a delete has no body");
}

/// Jira's refusal of a write is per field, and is what the window says.
#[test]
fn a_refused_save_says_which_field_and_why() {
    let (tx, _rx) = channel();
    let port = answering(1, tx, |_, _| {
        (
            400,
            r#"{"errorMessages":[],"errors":{"customfield_10016":"Number value expected"}}"#
                .to_string(),
        )
    });
    let e = save(
        &jira_at(port),
        "CODE-7",
        &[FieldChange {
            id: "customfield_10016".into(),
            edit: Editable::Number { value: Some(3.0) },
        }],
    )
    .unwrap_err();
    assert!(
        e.contains("customfield_10016: Number value expected"),
        "{e}"
    );
}

/// What Jira answers while a review is picked: the reviewer field among
/// its fields, the ticket waiting with nobody on it, the move to Review.
/// `POST` is the move, and refused when `refuse` says so.
fn picking(method: &str, path: &str, refuse: bool) -> (u16, String) {
    let ok = |body: &str| (200, body.to_string());
    match (method, path.split('?').next().unwrap_or_default()) {
        ("GET", "/rest/api/3/field") => ok(
            r#"[{"id":"customfield_10500","name":"Responsible Reviewer","schema":{"type":"user"}}]"#,
        ),
        ("GET", "/rest/api/3/myself") => ok(r#"{"accountId":"acc-me"}"#),
        ("GET", "/rest/api/3/issue/WEB-7") => {
            ok(r#"{"fields":{"status":{"name":"Ready for Review"},"customfield_10500":null}}"#)
        }
        ("GET", "/rest/api/3/issue/WEB-7/transitions") => {
            ok(r#"{"transitions":[{"id":"41","name":"Pick","to":{"name":"Review"}}]}"#)
        }
        ("PUT", _) => (204, String::new()),
        ("POST", _) if refuse => (
            400,
            r#"{"errorMessages":["Transition not allowed"],"errors":{}}"#.to_string(),
        ),
        ("POST", _) => (204, String::new()),
        _ => (404, String::new()),
    }
}

fn reviewing_at(port: u16) -> Stored {
    let mut jira = jira_at(port);
    jira.source.review = Some(ReviewQueue::default());
    jira
}

/// Picking puts you in the reviewer field and then moves the ticket, the
/// two things a person does on the board, after checking nobody has.
#[test]
fn picking_a_review_sets_the_reviewer_then_moves_the_ticket() {
    let (tx, rx) = channel();
    let port = answering(6, tx, |m, p| picking(m, p, false));
    review_pick(&reviewing_at(port), "WEB-7").unwrap();

    let seen: Vec<Seen> = rx.try_iter().collect();
    let line: Vec<String> = seen
        .iter()
        .map(|s| format!("{} {}", s.method, s.path.split('?').next().unwrap()))
        .collect();
    assert_eq!(
        line,
        [
            "GET /rest/api/3/field",
            "GET /rest/api/3/myself",
            "GET /rest/api/3/issue/WEB-7",
            "GET /rest/api/3/issue/WEB-7/transitions",
            "PUT /rest/api/3/issue/WEB-7",
            "POST /rest/api/3/issue/WEB-7/transitions",
        ]
    );
    let put: serde_json::Value = serde_json::from_str(&seen[4].body).unwrap();
    assert_eq!(
        put,
        serde_json::json!({ "fields": { "customfield_10500": { "accountId": "acc-me" } } })
    );
    let moved: serde_json::Value = serde_json::from_str(&seen[5].body).unwrap();
    assert_eq!(moved, serde_json::json!({ "transition": { "id": "41" } }));
}

/// A move Jira refuses leaves the ticket as it was: the field is put back.
#[test]
fn a_refused_pick_puts_the_reviewer_back() {
    let (tx, rx) = channel();
    let port = answering(7, tx, |m, p| picking(m, p, true));
    let err = review_pick(&reviewing_at(port), "WEB-7").unwrap_err();
    assert!(err.contains("Transition not allowed"), "{err}");

    let seen: Vec<Seen> = rx.try_iter().collect();
    assert_eq!(seen.len(), 7, "{seen:?}");
    let back: serde_json::Value = serde_json::from_str(&seen[6].body).unwrap();
    assert_eq!(seen[6].method, "PUT");
    assert_eq!(
        back,
        serde_json::json!({ "fields": { "customfield_10500": null } })
    );
}

/// The stand-in's port, for answers that link back to it.
static PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

/// A Jira site and a GitHub Enterprise Server on one loopback port: Jira's
/// ready queue holds one ticket whose comment links a pull request on the
/// server, and the server answers both of its GraphQL requests with one body.
fn queue_and_server(method: &str, path: &str) -> (u16, String) {
    let port = PORT.load(std::sync::atomic::Ordering::SeqCst);
    let ok = |body: String| (200, body);
    match (method, path.split('?').next().unwrap_or_default()) {
        ("POST", "/api/graphql") => ok(format!(
            r#"{{"data":{{"viewer":{{"login":"me"}},
               "assigned":{{"nodes":[]}},"created":{{"nodes":[]}},"mine":{{"nodes":[]}},
               "review":{{"nodes":[]}},"assignee":{{"nodes":[]}},
               "p0":{{"pullRequest":{{"number":7,"state":"OPEN","title":"Retry uploads",
                 "url":"http://127.0.0.1:{port}/team/web/pull/7","isDraft":false,
                 "headRefName":"ada/retry","baseRefName":"main","author":{{"login":"ada"}},
                 "repository":{{"nameWithOwner":"team/web"}}}}}}}}}}"#
        )),
        ("GET", "/rest/api/3/myself") => ok(r#"{"accountId":"acc-me"}"#.into()),
        // Yours and what you picked are empty; what waits is one ticket.
        ("GET", "/rest/api/3/search/jql") if path.contains("currentUser") => {
            ok(r#"{"issues":[]}"#.into())
        }
        ("GET", "/rest/api/3/search/jql") => ok(format!(
            r#"{{"issues":[{{"key":"WEB-7","fields":{{"summary":"Retry","comment":{{"total":1,"comments":[
                {{"created":"2026-12-01T10:00:00.000+0100","body":"Ready: http://127.0.0.1:{port}/team/web/pull/7"}}
            ]}}}}}}]}}"#
        )),
        _ => (404, String::new()),
    }
}

/// A pull request on a GitHub Enterprise Server, linked from a ticket waiting
/// for review, is read with the server's own API and lands as ready, with
/// its ticket.
#[test]
fn a_queued_ticket_brings_its_enterprise_pull_request() {
    let (tx, rx) = channel();
    let port = answering(6, tx, queue_and_server);
    PORT.store(port, std::sync::atomic::Ordering::SeqCst);
    let server = Stored {
        source: Source {
            kind: Kind::GitHub,
            name: "ghe".into(),
            site: Some(format!("http://127.0.0.1:{port}")),
            ..Default::default()
        },
        token: Some("ghe-token".into()),
    };
    let got = inbox(&[server, reviewing_at(port)], "hura");
    assert!(got.warnings.is_empty(), "{:?}", got.warnings);
    assert_eq!(got.pulls.len(), 1, "{:?}", got.pulls);
    let p = &got.pulls[0];
    assert_eq!((p.tracker.as_str(), p.key.as_str()), ("ghe", "#7"));
    assert_eq!(p.relation, Relation::Matched);
    assert_eq!(p.repo_url, format!("http://127.0.0.1:{port}/team/web"));
    assert_eq!(p.ticket.as_ref().map(|t| t.key.as_str()), Some("WEB-7"));
    assert_eq!(got.pulls_read, ["ghe"]);

    let seen: Vec<Seen> = rx.try_iter().collect();
    let graphql: Vec<&Seen> = seen.iter().filter(|s| s.path == "/api/graphql").collect();
    assert_eq!(
        graphql.len(),
        2,
        "the inbox's searches and the queue's lookup"
    );
    assert!(graphql.iter().all(|s| s.auth == "Bearer ghe-token"));
    assert!(
        graphql[1].body.contains("pullRequest(number: $n0)"),
        "{}",
        graphql[1].body
    );
}
