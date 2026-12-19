//! The push relay: how `hurad`, and this service, reach a phone. It holds the
//! APNs key and is the only thing that talks to Apple. Its API is
//! `docs/relay-api.md`, served under `/relay`, so its routes keep their own
//! paths beside the service's.
//!
//! **Its own API, not the service's.** The relay was a Cloudflare Worker,
//! and `hurad` and the app speak to it as they did there: its credentials are
//! its device secrets and push tokens, not accounts, and its errors are
//! `{"error": {"code", "message"}}`.
//!
//! **This service tells a phone through it in-process** (see
//! [`crate::push::Relay`]), unless `HURA_CLOUD_RELAY` names another.

use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use crate::Shared;

pub mod apns;
pub mod notify;
#[cfg(test)]
mod tests;

use apns::{Apns, PushType, dead_activity_token, dead_token};
use notify::{Activity, AgentRow, Content, Event, LinkInfo, Phase};

const VERSION: &str = "1";
const REGISTRATIONS_PER_HOUR: i64 = 10;
const EVENTS_PER_MINUTE: i64 = 30;
const LINKS_PER_DEVICE: i64 = 50;
const MAX_BODY: usize = 16 * 1024;
const HOUR_MS: i64 = 3600 * 1000;
const DAY_MS: i64 = 24 * HOUR_MS;
/// How long an alert waits at APNs for a phone that is away.
const ALERT_EXPIRY_SECONDS: u64 = 6 * 3600;
/// An activity lasts at most eight hours, and an ended one shows for four more.
const ACTIVITY_MS: i64 = 12 * HOUR_MS;
/// A Live Activity push that arrives an hour late says something long since
/// replaced.
const ACTIVITY_EXPIRY_SECONDS: u64 = 3600;
/// What an activity's token is while it is being started, until the phone
/// gives the real one. Never valid hex, so never mistaken for a token.
const STARTING_TOKEN: &str = "";
/// How long a started activity is taken to be waiting for its token. The
/// phone gives it when the app next runs, which may be much later; until then
/// another start would put the session on the Lock Screen twice. ActivityKit
/// ends an activity after eight hours, so one still waiting by then never
/// started.
const STARTING_MS: i64 = 8 * HOUR_MS;
/// A session keeps its activity from turn to turn, but ActivityKit ends one
/// after eight hours: a turn that begins after this long gets a new one.
const RENEW_MS: i64 = 7 * HOUR_MS;
/// How long a finished turn's activity stays on the Lock Screen.
const DONE_LINGER_MS: i64 = 30 * 60 * 1000;
/// How often finished activities are ended and old rows cleared.
const EVERY: Duration = Duration::from_secs(5 * 60);

pub fn router() -> Router<Shared> {
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/devices", post(register_device))
        .route(
            "/v1/devices/{device}",
            put(update_device).delete(delete_device),
        )
        .route("/v1/devices/{device}/test", post(test_device))
        .route(
            "/v1/devices/{device}/activity-token",
            put(set_start_token).delete(delete_start_token),
        )
        .route(
            "/v1/devices/{device}/agents-activity",
            put(set_agents_token).delete(delete_agents_token),
        )
        .route("/v1/servers", post(create_link).get(list_links))
        .route(
            "/v1/servers/{link}",
            axum::routing::patch(rename_link).delete(delete_link),
        )
        .route(
            "/v1/servers/{link}/activities/{session}",
            put(set_activity_token).delete(delete_activity_token),
        )
        .route("/v1/link", get(check_link_route))
        .route("/v1/events", post(post_event_route))
        .fallback(async || Fail::not_found())
}

// ---------------------------------------------------------------- answers

/// A request the relay will not do, as `docs/relay-api.md` answers it.
#[derive(Debug)]
pub struct Fail {
    pub status: StatusCode,
    code: &'static str,
    message: String,
    retry_after: Option<&'static str>,
}

type Answer = Result<Response, Fail>;

impl Fail {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Fail {
            status,
            code,
            message: message.into(),
            retry_after: None,
        }
    }

    fn bad(message: impl Into<String>) -> Self {
        Fail::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }

    fn unauthorized() -> Self {
        Fail::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing or invalid credential",
        )
    }

    fn not_found() -> Self {
        Fail::new(StatusCode::NOT_FOUND, "not_found", "not found")
    }

    fn rate_limited(message: &str, retry_after: &'static str) -> Self {
        Fail {
            retry_after: Some(retry_after),
            ..Fail::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", message)
        }
    }

    fn apns(answer: &apns::Answer) -> Self {
        Fail::new(StatusCode::BAD_GATEWAY, "apns_error", answer.describe())
    }

    /// Logged with what went wrong; answered without it.
    fn internal(cause: impl std::fmt::Display) -> Self {
        eprintln!("relay: error: {cause}");
        Fail::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "internal error",
        )
    }

    pub fn body(&self) -> Value {
        json!({ "error": { "code": self.code, "message": self.message } })
    }
}

impl From<sqlx::Error> for Fail {
    fn from(e: sqlx::Error) -> Self {
        Fail::internal(e)
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let mut response = (self.status, axum::Json(self.body())).into_response();
        if let Some(wait) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from_static(wait));
        }
        response
    }
}

fn ok(status: StatusCode, body: Value) -> Answer {
    Ok((status, axum::Json(body)).into_response())
}

fn no_content() -> Answer {
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ---------------------------------------------------------- small helpers

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn sha256hex(s: &str) -> String {
    crate::token::hash(s)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A column of unix milliseconds as the Worker showed it: ISO 8601, in UTC,
/// to the millisecond.
fn iso(column: &str) -> String {
    format!(
        "to_char(to_timestamp({column} / 1000.0) at time zone 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')"
    )
}

const B32: &[u8] = b"abcdefghijklmnopqrstuvwxyz234567";

/// `prefix` and 16 random base32 characters.
fn new_id(prefix: &str) -> Result<String, Fail> {
    let mut bytes = [0u8; 16];
    rand::TryRng::try_fill_bytes(&mut rand::rngs::SysRng, &mut bytes).map_err(Fail::internal)?;
    Ok(format!(
        "{prefix}{}",
        bytes
            .iter()
            .map(|b| B32[(b & 31) as usize] as char)
            .collect::<String>()
    ))
}

fn new_secret(prefix: &str) -> Result<String, Fail> {
    crate::token::mint(prefix).map_err(|e| Fail::internal(e.message()))
}

fn is_id(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix)
        .is_some_and(|r| r.len() == 16 && r.bytes().all(|b| B32.contains(&b)))
}

fn is_hex_token(s: &str) -> bool {
    (64..=200).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_session(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let h = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, rest) = h.split_once(char::is_whitespace)?;
    let token = rest.trim();
    (scheme.eq_ignore_ascii_case("bearer")
        && !token.is_empty()
        && !token.contains(char::is_whitespace))
    .then_some(token)
}

type Body = Map<String, Value>;

fn read_json(bytes: &[u8]) -> Result<Body, Fail> {
    if bytes.len() > MAX_BODY {
        return Err(Fail::bad("body too large"));
    }
    match serde_json::from_slice(bytes) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(Fail::bad("body must be a JSON object")),
        Err(_) => Err(Fail::bad("body is not valid JSON")),
    }
}

fn present(body: &Body, key: &str) -> bool {
    body.get(key).is_some_and(|v| !v.is_null())
}

/// A string field: at most `max` characters, and `check`ed when given.
fn text<'a>(
    body: &'a Body,
    key: &str,
    max: usize,
    check: Option<fn(&str) -> bool>,
) -> Result<Option<&'a str>, Fail> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(v)) => {
            if check.is_some_and(|c| !c(v)) {
                return Err(Fail::bad(format!("{key} is malformed")));
            }
            if v.chars().count() > max {
                return Err(Fail::bad(format!("{key} is too long")));
            }
            Ok(Some(v))
        }
        Some(_) => Err(Fail::bad(format!("{key} must be a string"))),
    }
}

fn required<'a>(
    body: &'a Body,
    key: &str,
    max: usize,
    check: Option<fn(&str) -> bool>,
) -> Result<&'a str, Fail> {
    text(body, key, max, check)?.ok_or_else(|| Fail::bad(format!("{key} is required")))
}

fn device_fields(body: &Body) -> Result<(String, String), Fail> {
    let token = required(body, "apns_token", 200, Some(is_hex_token))?.to_ascii_lowercase();
    let environment = required(
        body,
        "environment",
        20,
        Some(|s| s == "sandbox" || s == "production"),
    )?;
    Ok((token, environment.to_string()))
}

/// A Live Activity token: hex, as ActivityKit hands it out.
fn activity_token(body: &Body) -> Result<String, Fail> {
    Ok(required(body, "token", 200, Some(is_hex_token))?.to_ascii_lowercase())
}

/// A whole number of seconds, no later than now.
fn seconds(body: &Body, key: &str, now_s: i64) -> Result<Option<i64>, Fail> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_i64().filter(|n| *n >= 0) {
            // A clock ahead of the relay's would hold off every later update.
            Some(n) => Ok(Some(n.min(now_s))),
            None => Err(Fail::bad(format!(
                "{key} must be a whole number of seconds"
            ))),
        },
    }
}

// ------------------------------------------------------------ credentials

#[derive(sqlx::FromRow, Clone, Debug)]
struct Device {
    id: String,
    apns_token: String,
    environment: String,
    disabled_at: Option<i64>,
    /// The push-to-start token for Live Activities, when the app gave one.
    activity_token: Option<String>,
    /// `agents` for one activity showing every session; none for one each.
    activity_style: Option<String>,
}

const DEVICE_COLUMNS: &str =
    "id, apns_token, environment, disabled_at, activity_token, activity_style";

#[derive(sqlx::FromRow, Clone, Debug)]
struct Link {
    id: String,
    device_id: String,
    server_id: String,
    label: String,
}

impl Link {
    fn info(&self) -> LinkInfo<'_> {
        LinkInfo {
            id: &self.id,
            server_id: &self.server_id,
            label: &self.label,
        }
    }
}

async fn device(db: &PgPool, id: &str) -> Result<Option<Device>, Fail> {
    Ok(sqlx::query_as(&format!(
        "select {DEVICE_COLUMNS} from relay_devices where id = $1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?)
}

/// The device whose secret the request carries; when `path` is given, only
/// that one: a valid secret for another device is as good as none.
async fn auth_device(db: &PgPool, headers: &HeaderMap, path: Option<&str>) -> Result<Device, Fail> {
    let secret = bearer(headers)
        .filter(|s| s.starts_with("hud_"))
        .ok_or_else(Fail::unauthorized)?;
    let row: Option<Device> = sqlx::query_as(&format!(
        "select {DEVICE_COLUMNS} from relay_devices where secret_hash = $1"
    ))
    .bind(sha256hex(secret))
    .fetch_optional(db)
    .await?;
    row.filter(|d| path.is_none_or(|p| p == d.id))
        .ok_or_else(Fail::unauthorized)
}

/// The link a push token is for, and its device.
async fn auth_link(db: &PgPool, token: Option<&str>) -> Result<(Link, Device), Fail> {
    let token = token
        .filter(|t| t.starts_with("hup_"))
        .ok_or_else(Fail::unauthorized)?;
    let link: Link = sqlx::query_as(
        "select id, device_id, server_id, label from relay_links where token_hash = $1",
    )
    .bind(sha256hex(token))
    .fetch_optional(db)
    .await?
    .ok_or_else(Fail::unauthorized)?;
    let device = device(db, &link.device_id)
        .await?
        .ok_or_else(Fail::unauthorized)?;
    Ok((link, device))
}

/// A device ID from the path, which is not found unless it is one.
fn device_path(id: &str) -> Result<&str, Fail> {
    is_id(id, "d_").then_some(id).ok_or_else(Fail::not_found)
}

// ----------------------------------------------------------- device routes

async fn health() -> Answer {
    ok(StatusCode::OK, json!({ "ok": true, "version": VERSION }))
}

async fn register_device(
    State(state): State<Shared>,
    headers: HeaderMap,
    extensions: Extensions,
    bytes: Bytes,
) -> Answer {
    let connection = extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
    let ip = state.limits.address(&headers, connection);
    let now = now_ms();
    let (recent,): (i64,) =
        sqlx::query_as("select count(*) from relay_registrations where ip = $1 and at > $2")
            .bind(&ip)
            .bind(now - HOUR_MS)
            .fetch_one(&state.db)
            .await?;
    if recent >= REGISTRATIONS_PER_HOUR {
        return Err(Fail::rate_limited("too many registrations", "3600"));
    }
    let (token, environment) = device_fields(&read_json(&bytes)?)?;
    let id = new_id("d_")?;
    let secret = new_secret("hud_")?;
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "insert into relay_devices (id, secret_hash, apns_token, environment, created_at, updated_at)
         values ($1, $2, $3, $4, $5, $5)",
    )
    .bind(&id)
    .bind(sha256hex(&secret))
    .bind(&token)
    .bind(&environment)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query("insert into relay_registrations (ip, at) values ($1, $2)")
        .bind(&ip)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    ok(
        StatusCode::CREATED,
        json!({ "device_id": id, "device_secret": secret }),
    )
}

async fn update_device(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Answer {
    let dev = auth_device(&state.db, &headers, Some(device_path(&id)?)).await?;
    let (token, environment) = device_fields(&read_json(&bytes)?)?;
    sqlx::query(
        "update relay_devices set apns_token = $1, environment = $2, updated_at = $3, disabled_at = null
         where id = $4",
    )
    .bind(token)
    .bind(environment)
    .bind(now_ms())
    .bind(&dev.id)
    .execute(&state.db)
    .await?;
    ok(StatusCode::OK, json!({ "device_id": dev.id }))
}

async fn delete_device(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Answer {
    let dev = auth_device(&state.db, &headers, Some(device_path(&id)?)).await?;
    // Its links, and everything of theirs, go with it.
    sqlx::query("delete from relay_devices where id = $1")
        .bind(&dev.id)
        .execute(&state.db)
        .await?;
    no_content()
}

async fn test_device(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Answer {
    let dev = auth_device(&state.db, &headers, Some(device_path(&id)?)).await?;
    let payload = notify::apns_payload(
        "test",
        &Content::Plain {
            title: "hura".into(),
            subtitle: None,
            body: "Test notification from the hura relay".into(),
        },
        None,
        None,
        &LinkInfo {
            id: "l_test",
            server_id: "relay",
            label: "hura",
        },
    );
    let r = state
        .apns
        .send(
            &dev.apns_token,
            &dev.environment,
            &payload,
            ALERT_EXPIRY_SECONDS,
            PushType::Alert,
        )
        .await;
    if r.ok() && dev.disabled_at.is_some() {
        sqlx::query("update relay_devices set disabled_at = null where id = $1")
            .bind(&dev.id)
            .execute(&state.db)
            .await?;
    } else if dead_token(r.reason.as_deref()) {
        sqlx::query("update relay_devices set disabled_at = $1 where id = $2")
            .bind(now_ms())
            .bind(&dev.id)
            .execute(&state.db)
            .await?;
    }
    log("device test", &dev.id, &r);
    ok(
        StatusCode::OK,
        json!({
            "sent": r.ok(),
            "apns_status": r.status,
            "apns_id": r.apns_id,
            "apns_reason": r.reason,
        }),
    )
}

/// The device's push-to-start token, which starts a Live Activity, and with
/// `style: "agents"` that it shows one activity for every session. An app from
/// before that sends no style, and gets one per session.
async fn set_start_token(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Answer {
    let dev = auth_device(&state.db, &headers, Some(device_path(&id)?)).await?;
    let body = read_json(&bytes)?;
    let token = activity_token(&body)?;
    let style = text(&body, "style", 20, Some(|s| s == "agents"))?;
    sqlx::query("update relay_devices set activity_token = $1, activity_style = $2 where id = $3")
        .bind(token)
        .bind(style)
        .bind(&dev.id)
        .execute(&state.db)
        .await?;
    no_content()
}

async fn delete_start_token(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Answer {
    let dev = auth_device(&state.db, &headers, Some(device_path(&id)?)).await?;
    sqlx::query("update relay_devices set activity_token = null where id = $1")
        .bind(&dev.id)
        .execute(&state.db)
        .await?;
    no_content()
}

// ------------------------------------------------------------- link routes

async fn create_link(State(state): State<Shared>, headers: HeaderMap, bytes: Bytes) -> Answer {
    let dev = auth_device(&state.db, &headers, None).await?;
    let body = read_json(&bytes)?;
    let server_id = required(&body, "server_id", 64, Some(|s| is_id(s, "h_")))?;
    let label = required(&body, "label", 100, None)?.trim();
    let label = if label.is_empty() { server_id } else { label };
    let (count,): (i64,) = sqlx::query_as("select count(*) from relay_links where device_id = $1")
        .bind(&dev.id)
        .fetch_one(&state.db)
        .await?;
    if count >= LINKS_PER_DEVICE {
        return Err(Fail::bad(format!(
            "a device can have at most {LINKS_PER_DEVICE} links"
        )));
    }
    let id = new_id("l_")?;
    let token = new_secret("hup_")?;
    sqlx::query(
        "insert into relay_links (id, device_id, server_id, label, token_hash, created_at)
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&id)
    .bind(&dev.id)
    .bind(server_id)
    .bind(label)
    .bind(sha256hex(&token))
    .bind(now_ms())
    .execute(&state.db)
    .await?;
    ok(
        StatusCode::CREATED,
        json!({ "link_id": id, "push_token": token }),
    )
}

async fn list_links(State(state): State<Shared>, headers: HeaderMap) -> Answer {
    let dev = auth_device(&state.db, &headers, None).await?;
    let rows: Vec<(String, String, String, String, Option<String>)> = sqlx::query_as(&format!(
        "select id, server_id, label, {}, {} from relay_links
         where device_id = $1 order by created_at",
        iso("created_at"),
        iso("last_event_at"),
    ))
    .bind(&dev.id)
    .fetch_all(&state.db)
    .await?;
    let links: Vec<Value> = rows
        .into_iter()
        .map(|(id, server_id, label, created_at, last_event_at)| {
            json!({
                "link_id": id,
                "server_id": server_id,
                "label": label,
                "created_at": created_at,
                "last_event_at": last_event_at,
            })
        })
        .collect();
    ok(StatusCode::OK, json!({ "links": links }))
}

/// A new label, for when the server is renamed on the phone: it is the title
/// of a notification the phone could not decrypt.
async fn rename_link(
    State(state): State<Shared>,
    Path(link): Path<String>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Answer {
    if !is_id(&link, "l_") {
        return Err(Fail::not_found());
    }
    let dev = auth_device(&state.db, &headers, None).await?;
    let body = read_json(&bytes)?;
    let label = required(&body, "label", 100, None)?.trim();
    if label.is_empty() {
        return Err(Fail::bad("label must not be empty"));
    }
    let r = sqlx::query("update relay_links set label = $1 where id = $2 and device_id = $3")
        .bind(label)
        .bind(&link)
        .bind(&dev.id)
        .execute(&state.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(Fail::not_found());
    }
    no_content()
}

async fn delete_link(
    State(state): State<Shared>,
    Path(link): Path<String>,
    headers: HeaderMap,
) -> Answer {
    if !is_id(&link, "l_") {
        return Err(Fail::not_found());
    }
    let dev = auth_device(&state.db, &headers, None).await?;
    let r = sqlx::query("delete from relay_links where id = $1 and device_id = $2")
        .bind(&link)
        .bind(&dev.id)
        .execute(&state.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(Fail::not_found());
    }
    no_content()
}

/// The link, when it is the device's own, and the session from the path.
async fn activity_target(
    db: &PgPool,
    headers: &HeaderMap,
    link: &str,
    session: &str,
) -> Result<(Device, Link), Fail> {
    if !is_id(link, "l_") {
        return Err(Fail::not_found());
    }
    let dev = auth_device(db, headers, None).await?;
    if !is_session(session) {
        return Err(Fail::bad("session is malformed"));
    }
    let owned: Link = sqlx::query_as(
        "select id, device_id, server_id, label from relay_links where id = $1 and device_id = $2",
    )
    .bind(link)
    .bind(&dev.id)
    .fetch_optional(db)
    .await?
    .ok_or_else(Fail::not_found)?;
    Ok((dev, owned))
}

/// The update token of the activity showing one session. An activity the
/// relay started has been waiting for it, perhaps through events that changed
/// what it should show: the latest of those goes to it now.
async fn set_activity_token(
    State(state): State<Shared>,
    Path((link, session)): Path<(String, String)>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Answer {
    let (dev, link) = activity_target(&state.db, &headers, &link, &session).await?;
    let token = activity_token(&read_json(&bytes)?)?;
    let was: Option<(String, Option<String>)> = sqlx::query_as(
        "select token, pending from relay_activities where link_id = $1 and session = $2",
    )
    .bind(&link.id)
    .bind(&session)
    .fetch_optional(&state.db)
    .await?;
    let now = now_ms();
    sqlx::query(
        "insert into relay_activities (link_id, session, token, updated_at, started_at)
         values ($1, $2, $3, $4, $4)
         on conflict (link_id, session) do update set token = excluded.token,
             updated_at = excluded.updated_at,
             started_at = coalesce(relay_activities.started_at, excluded.started_at),
             pending = null",
    )
    .bind(&link.id)
    .bind(&session)
    .bind(&token)
    .bind(now)
    .execute(&state.db)
    .await?;
    let Some((STARTING_TOKEN, Some(pending))) = was.as_ref().map(|(t, p)| (t.as_str(), p.clone()))
    else {
        return no_content();
    };
    let Ok(a) = serde_json::from_str::<Activity>(&pending) else {
        return no_content();
    };
    let event = if a.phase == Phase::Ended {
        Event::End
    } else {
        Event::Update
    };
    let r = state
        .apns
        .send(
            &token,
            &dev.environment,
            &notify::activity_payload(&a, event, &link.info(), now / 1000),
            ACTIVITY_EXPIRY_SECONDS,
            PushType::LiveActivity,
        )
        .await;
    // Best effort: the phone has done its part, and the next event will
    // update the activity anyway.
    log("activity caught up", &link.id, &r);
    if r.ok() && event == Event::End {
        forget_activity(&state.db, &link.id, &session).await?;
    } else if r.ok() && !a.phase.starting() {
        sqlx::query("update relay_activities set done = $1 where link_id = $2 and session = $3")
            .bind(&pending)
            .bind(&link.id)
            .bind(&session)
            .execute(&state.db)
            .await?;
    }
    no_content()
}

/// The activity has ended or been dismissed on the phone. With its token, only
/// when that is still the session's: an older activity of the session going
/// away must not take the newer one's token with it.
async fn delete_activity_token(
    State(state): State<Shared>,
    Path((link, session)): Path<(String, String)>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Answer {
    let (_, link) = activity_target(&state.db, &headers, &link, &session).await?;
    if bytes.is_empty() {
        forget_activity(&state.db, &link.id, &session).await?;
    } else {
        let token = activity_token(&read_json(&bytes)?)?;
        sqlx::query(
            "delete from relay_activities where link_id = $1 and session = $2 and token = $3",
        )
        .bind(&link.id)
        .bind(&session)
        .bind(token)
        .execute(&state.db)
        .await?;
    }
    no_content()
}

async fn forget_activity(db: &PgPool, link: &str, session: &str) -> Result<(), Fail> {
    sqlx::query("delete from relay_activities where link_id = $1 and session = $2")
        .bind(link)
        .bind(session)
        .execute(db)
        .await?;
    Ok(())
}

// ----------------------------------------------------------- server routes

async fn check_link_route(State(state): State<Shared>, headers: HeaderMap) -> Answer {
    ok(
        StatusCode::OK,
        check_link(&state.db, bearer(&headers)).await?,
    )
}

/// `GET /v1/link`: what a push token is for.
pub async fn check_link(db: &PgPool, token: Option<&str>) -> Result<Value, Fail> {
    let (link, device) = auth_link(db, token).await?;
    Ok(json!({
        "link_id": link.id,
        "label": link.label,
        "device_enabled": device.disabled_at.is_none(),
    }))
}

async fn post_event_route(State(state): State<Shared>, headers: HeaderMap, bytes: Bytes) -> Answer {
    // The credential first, so a stranger learns nothing of what is malformed.
    let (link, device) = auth_link(&state.db, bearer(&headers)).await?;
    let body = read_json(&bytes)?;
    ok(
        StatusCode::OK,
        event(&state.db, &state.apns, link, device, &body).await?,
    )
}

/// `POST /v1/events` with `token`: what this service sends a phone through
/// when the relay is its own.
pub async fn post_event(
    db: &PgPool,
    apns: &Apns,
    token: Option<&str>,
    body: &Body,
) -> Result<Value, Fail> {
    let (link, device) = auth_link(db, token).await?;
    event(db, apns, link, device, body).await
}

async fn event(
    db: &PgPool,
    apns: &Apns,
    link: Link,
    device: Device,
    body: &Body,
) -> Result<Value, Fail> {
    let event_id = required(
        body,
        "event_id",
        100,
        Some(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
        }),
    )?;
    let kind = required(body, "kind", 40, None)?;
    if notify::kind(kind).is_none() {
        return Err(Fail::bad(format!("unknown kind {}", Value::from(kind))));
    }
    // A background kind carries nothing to show, and is refused with text.
    let background = notify::background(kind);
    if background
        && ["title", "subtitle", "body", "encrypted"]
            .iter()
            .any(|k| present(body, k))
    {
        return Err(Fail::bad(format!("{kind} carries no text")));
    }
    let encrypted = if background {
        Some("")
    } else {
        text(
            body,
            "encrypted",
            3000,
            Some(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            }),
        )?
    };
    let content = match encrypted {
        Some(encrypted) => {
            if ["title", "subtitle", "body"]
                .iter()
                .any(|k| present(body, k))
            {
                return Err(Fail::bad(
                    "send either encrypted or title, subtitle and body",
                ));
            }
            Content::Sealed {
                encrypted: encrypted.to_string(),
            }
        }
        None => Content::Plain {
            title: required(body, "title", 1000, None)?.to_string(),
            subtitle: text(body, "subtitle", 1000, None)?.map(str::to_string),
            body: required(body, "body", 4000, None)?.to_string(),
        },
    };
    // A hura session name, which the app opens when the notification is
    // tapped.
    let activity = kind == "session_activity";
    let session = text(body, "session", 64, Some(is_session))?;
    if activity && session.is_none() {
        return Err(Fail::bad("session is required"));
    }
    let phase = if activity {
        let phase = required(body, "phase", 20, None)?;
        Some(
            Phase::parse(phase)
                .ok_or_else(|| Fail::bad(format!("unknown phase {}", Value::from(phase))))?,
        )
    } else {
        if body.contains_key("phase") {
            return Err(Fail::bad("phase is only for session_activity"));
        }
        None
    };
    // The request a permission notification answers. Required for that kind,
    // whose Allow and Deny would otherwise answer nothing, and refused on any
    // other, so an id never rides along where nothing will use it. A Live
    // Activity waiting on a permission request carries one too.
    let ask_id = text(
        body,
        "ask_id",
        100,
        Some(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }),
    )?;
    let asks = kind == "claude_permission" || phase == Some(Phase::Permission);
    if asks && ask_id.is_none() {
        let what = if activity { "permission" } else { kind };
        return Err(Fail::bad(format!("ask_id is required for {what}")));
    }
    if !asks && ask_id.is_some() {
        return Err(Fail::bad("ask_id is only for a permission request"));
    }

    let now = now_ms();
    let now_s = now / 1000;
    let (at, since) = if activity {
        (
            seconds(body, "at", now_s)?.unwrap_or(now_s),
            seconds(body, "since", now_s)?,
        )
    } else {
        for key in ["at", "since"] {
            if body.contains_key(key) {
                return Err(Fail::bad(format!("{key} is only for session_activity")));
            }
        }
        (now_s, None)
    };

    let (recent,): (i64,) =
        sqlx::query_as("select count(*) from relay_events where link_id = $1 and created_at > $2")
            .bind(&link.id)
            .bind(now - 60 * 1000)
            .fetch_one(db)
            .await?;
    if recent >= EVENTS_PER_MINUTE {
        return Err(Fail::rate_limited("too many events", "60"));
    }
    let inserted = sqlx::query(
        "insert into relay_events (link_id, event_id, created_at) values ($1, $2, $3)
         on conflict do nothing",
    )
    .bind(&link.id)
    .bind(event_id)
    .bind(now)
    .execute(db)
    .await?;
    if inserted.rows_affected() == 0 {
        return Ok(json!({ "sent": false, "reason": "duplicate" }));
    }
    if device.disabled_at.is_some() {
        return Ok(json!({ "sent": false, "reason": "device_unregistered" }));
    }
    let sending = Sending {
        db,
        apns,
        link: &link,
        device: &device,
        event_id,
        now,
    };

    if let Some(phase) = phase {
        let a = Activity {
            session: session.unwrap_or_default().to_string(),
            phase,
            at,
            since,
            ask_id: ask_id.map(str::to_string),
            content,
        };
        if device.activity_style.as_deref() == Some("agents") {
            return sending.agents(a).await;
        }
        return sending.activity(a).await;
    }

    let payload = notify::apns_payload(kind, &content, session, ask_id, &link.info());
    let push_type = if background {
        PushType::Background
    } else {
        PushType::Alert
    };
    let r = apns
        .send(
            &device.apns_token,
            &device.environment,
            &payload,
            ALERT_EXPIRY_SECONDS,
            push_type,
        )
        .await;
    log(&format!("event {kind}"), &link.id, &r);
    if r.ok() {
        sending.delivered().await?;
        return Ok(json!({ "sent": true }));
    }
    if dead_token(r.reason.as_deref()) {
        sqlx::query("update relay_devices set disabled_at = $1 where id = $2")
            .bind(now)
            .bind(&device.id)
            .execute(db)
            .await?;
        return Ok(json!({ "sent": false, "reason": "device_unregistered" }));
    }
    Err(sending.failed(&r).await)
}

/// One event on its way to a phone.
struct Sending<'a> {
    db: &'a PgPool,
    apns: &'a Apns,
    link: &'a Link,
    device: &'a Device,
    event_id: &'a str,
    now: i64,
}

impl Sending<'_> {
    async fn delivered(&self) -> Result<(), Fail> {
        sqlx::query("update relay_links set last_event_at = $1 where id = $2")
            .bind(self.now)
            .bind(&self.link.id)
            .execute(self.db)
            .await?;
        Ok(())
    }

    /// Not delivered: the event ID is forgotten so the sender's retry goes
    /// through.
    async fn failed(&self, r: &apns::Answer) -> Fail {
        if let Err(e) = sqlx::query("delete from relay_events where link_id = $1 and event_id = $2")
            .bind(&self.link.id)
            .bind(self.event_id)
            .execute(self.db)
            .await
        {
            return e.into();
        }
        Fail::apns(r)
    }

    async fn push(&self, token: &str, payload: &Value) -> apns::Answer {
        self.apns
            .send(
                token,
                &self.device.environment,
                payload,
                ACTIVITY_EXPIRY_SECONDS,
                PushType::LiveActivity,
            )
            .await
    }

    /// A session's Live Activity: updated or ended when the phone gave the
    /// relay its token, started when it gave a push-to-start token instead,
    /// and nothing otherwise.
    async fn activity(&self, a: Activity) -> Result<Value, Fail> {
        let (db, link, now) = (self.db, self.link, self.now);
        let send = |token: String, event: Event| {
            let payload = notify::activity_payload(&a, event, &link.info(), now / 1000);
            async move { self.push(&token, &payload).await }
        };
        let mut row: Option<(String, i64, Option<i64>)> = sqlx::query_as(
            "select token, updated_at, started_at from relay_activities
             where link_id = $1 and session = $2",
        )
        .bind(&link.id)
        .bind(&a.session)
        .fetch_optional(db)
        .await?;
        if let Some((token, updated_at, _)) = &row
            && token == STARTING_TOKEN
        {
            // Started, and the phone hasn't yet said where its updates go: it
            // says so when the app next runs. Another start would put the
            // session on the Lock Screen twice, so this is kept for then.
            if now - updated_at < STARTING_MS {
                sqlx::query(
                    "update relay_activities set pending = $1 where link_id = $2 and session = $3",
                )
                .bind(serde_json::to_string(&a).unwrap_or_default())
                .bind(&link.id)
                .bind(&a.session)
                .execute(db)
                .await?;
                return Ok(json!({ "sent": false, "reason": "activity_starting" }));
            }
            // Long enough that it never did: the start was lost, or the phone
            // said no.
            forget_activity(db, &link.id, &a.session).await?;
            row = None;
        }
        if let Some((token, _, Some(started_at))) = &row
            && a.phase.starting()
            && now - started_at > RENEW_MS
        {
            // Old enough that ActivityKit is about to end it, or has: taken
            // away at once, and a new one started below.
            let r = send(token.clone(), Event::End).await;
            log("activity renewed", &link.id, &r);
            forget_activity(db, &link.id, &a.session).await?;
            row = None;
        }
        if let Some((token, _, _)) = row {
            // A finished turn's activity stays, showing it done, so the next
            // turn carries on in the same one rather than putting the session
            // on the Lock Screen twice; `end_finished` takes it away if no
            // turn comes.
            let event = if a.phase == Phase::Ended {
                Event::End
            } else {
                Event::Update
            };
            let r = send(token, event).await;
            if r.ok() {
                if event == Event::End {
                    forget_activity(db, &link.id, &a.session).await?;
                } else {
                    let done = (!a.phase.starting())
                        .then(|| serde_json::to_string(&a).unwrap_or_default());
                    sqlx::query(
                        "update relay_activities set updated_at = $1, done = $2
                         where link_id = $3 and session = $4",
                    )
                    .bind(now)
                    .bind(done)
                    .bind(&link.id)
                    .bind(&a.session)
                    .execute(db)
                    .await?;
                }
                self.delivered().await?;
                return Ok(json!({ "sent": true, "activity": event.as_str() }));
            }
            if !dead_activity_token(r.reason.as_deref()) {
                return Err(self.failed(&r).await);
            }
            // The activity is gone, ended or dismissed on the phone: another
            // is started below if this phase would.
            forget_activity(db, &link.id, &a.session).await?;
            log("activity token gone", &link.id, &r);
        }

        let Some(start) = self
            .device
            .activity_token
            .clone()
            .filter(|_| a.phase.starting())
        else {
            return Ok(json!({ "sent": false, "reason": "no_activity" }));
        };
        let r = send(start, Event::Start).await;
        if r.ok() {
            sqlx::query(
                "insert into relay_activities (link_id, session, token, updated_at, started_at)
                 values ($1, $2, $3, $4, $4)
                 on conflict (link_id, session) do update set token = excluded.token,
                     updated_at = excluded.updated_at, started_at = excluded.started_at,
                     done = null, pending = null",
            )
            .bind(&link.id)
            .bind(&a.session)
            .bind(STARTING_TOKEN)
            .bind(now)
            .execute(db)
            .await?;
            self.delivered().await?;
            return Ok(json!({ "sent": true, "activity": "start" }));
        }
        if dead_activity_token(r.reason.as_deref()) {
            forget_start_token(db, &self.device.id, &r).await?;
            return Ok(json!({ "sent": false, "reason": "no_activity" }));
        }
        Err(self.failed(&r).await)
    }

    /// A session's event, for a device that shows one activity for all of
    /// them: the session's row is set, or taken out when the session is gone,
    /// and the activity is sent every row.
    async fn agents(&self, a: Activity) -> Result<Value, Fail> {
        let (db, link, device, now) = (self.db, self.link, self.device, self.now);
        if a.phase == Phase::Ended {
            sqlx::query(
                "delete from relay_agent_rows where device_id = $1 and link_id = $2 and session = $3",
            )
            .bind(&device.id)
            .bind(&link.id)
            .bind(&a.session)
            .execute(db)
            .await?;
        } else {
            // An event older than the one the row has is a retry a newer one
            // overtook, and leaves it be.
            sqlx::query(
                "insert into relay_agent_rows (device_id, link_id, session, state, at, done, updated_at)
                 values ($1, $2, $3, $4, $5, $6, $7)
                 on conflict (device_id, link_id, session) do update set state = excluded.state,
                     at = excluded.at, done = excluded.done, updated_at = excluded.updated_at
                 where excluded.at >= relay_agent_rows.at",
            )
            .bind(&device.id)
            .bind(&link.id)
            .bind(&a.session)
            .bind(serde_json::to_string(&a).unwrap_or_default())
            .bind(a.at)
            .bind(if a.phase.starting() { 0 } else { 1 })
            .bind(now)
            .execute(db)
            .await?;
        }
        match push_agents(db, self.apns, device, now, a.phase.starting()).await? {
            Agents::Failed(r) => Err(self.failed(&r).await),
            Agents::Starting => Ok(json!({ "sent": false, "reason": "activity_starting" })),
            Agents::None => Ok(json!({ "sent": false, "reason": "no_activity" })),
            Agents::Sent(event) => {
                self.delivered().await?;
                Ok(json!({ "sent": true, "activity": event.as_str() }))
            }
        }
    }
}

async fn forget_start_token(db: &PgPool, device: &str, r: &apns::Answer) -> Result<(), Fail> {
    sqlx::query("update relay_devices set activity_token = null where id = $1")
        .bind(device)
        .execute(db)
        .await?;
    log("activity start token gone", device, r);
    Ok(())
}

// ------------------------------------------ one activity for every session

/// The update token of a device's one activity. One a push started has been
/// waiting for it, perhaps through events that changed what it should show:
/// what it shows now goes to it at once.
async fn set_agents_token(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Answer {
    let dev = auth_device(&state.db, &headers, Some(device_path(&id)?)).await?;
    let token = activity_token(&read_json(&bytes)?)?;
    let was: Option<(String,)> =
        sqlx::query_as("select token from relay_agent_activities where device_id = $1")
            .bind(&dev.id)
            .fetch_optional(&state.db)
            .await?;
    let now = now_ms();
    sqlx::query(
        "insert into relay_agent_activities (device_id, token, updated_at, started_at)
         values ($1, $2, $3, $3)
         on conflict (device_id) do update set token = excluded.token, updated_at = excluded.updated_at",
    )
    .bind(&dev.id)
    .bind(&token)
    .bind(now)
    .execute(&state.db)
    .await?;
    if was.is_some_and(|(t,)| t == STARTING_TOKEN) {
        // Best effort: the phone has done its part, and the next event will
        // update the activity anyway.
        let out = push_agents(&state.db, &state.apns, &dev, now, false).await?;
        eprintln!("relay: agents caught up: device {} {out:?}", dev.id);
    }
    no_content()
}

/// The device's activity has ended or been dismissed on the phone. With its
/// token, only when that is still the device's.
async fn delete_agents_token(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Answer {
    let dev = auth_device(&state.db, &headers, Some(device_path(&id)?)).await?;
    if bytes.is_empty() {
        sqlx::query("delete from relay_agent_activities where device_id = $1")
            .bind(&dev.id)
            .execute(&state.db)
            .await?;
    } else {
        let token = activity_token(&read_json(&bytes)?)?;
        sqlx::query("delete from relay_agent_activities where device_id = $1 and token = $2")
            .bind(&dev.id)
            .bind(token)
            .execute(&state.db)
            .await?;
    }
    no_content()
}

/// Every session's row a device's activity shows, with the server each is
/// from.
async fn agent_rows(db: &PgPool, device: &str) -> Result<Vec<AgentRow>, Fail> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "select r.state, l.server_id from relay_agent_rows r
         join relay_links l on l.id = r.link_id where r.device_id = $1",
    )
    .bind(device)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(state, server_id)| {
            Some(AgentRow {
                activity: serde_json::from_str(&state).ok()?,
                server_id,
            })
        })
        .collect())
}

#[derive(Debug)]
enum Agents {
    Sent(Event),
    Starting,
    None,
    Failed(apns::Answer),
}

/// Sends a device's rows to its one activity: an update where it has one,
/// the end when no session is left to show, and a start, when `may_start`,
/// if a session is working or waiting and nothing shows yet.
async fn push_agents(
    db: &PgPool,
    apns: &Apns,
    device: &Device,
    now: i64,
    may_start: bool,
) -> Result<Agents, Fail> {
    let rows = agent_rows(db, &device.id).await?;
    let send = async |token: &str, event: Event| {
        apns.send(
            token,
            &device.environment,
            &notify::agents_payload(&rows, event, now / 1000),
            ACTIVITY_EXPIRY_SECONDS,
            PushType::LiveActivity,
        )
        .await
    };
    let forget = async || {
        sqlx::query("delete from relay_agent_activities where device_id = $1")
            .bind(&device.id)
            .execute(db)
            .await
    };
    let mut act: Option<(String, i64, i64)> = sqlx::query_as(
        "select token, updated_at, started_at from relay_agent_activities where device_id = $1",
    )
    .bind(&device.id)
    .fetch_optional(db)
    .await?;
    if let Some((token, updated_at, _)) = &act
        && token == STARTING_TOKEN
    {
        // Started, and the phone hasn't said where its updates go yet: the
        // rows are kept, and go to it when it does.
        if now - updated_at < STARTING_MS {
            return Ok(Agents::Starting);
        }
        forget().await?;
        act = None;
    }
    let live = rows.iter().any(|r| r.activity.phase.starting());
    if let Some((token, _, started_at)) = &act
        && may_start
        && live
        && now - started_at > RENEW_MS
    {
        // ActivityKit ends an activity after eight hours: a new one before
        // then.
        let r = send(token, Event::End).await;
        log("agents renewed", &device.id, &r);
        forget().await?;
        act = None;
    }
    if let Some((token, _, _)) = act {
        let event = if rows.is_empty() {
            Event::End
        } else {
            Event::Update
        };
        let r = send(&token, event).await;
        if r.ok() {
            if event == Event::End {
                forget().await?;
            } else {
                sqlx::query(
                    "update relay_agent_activities set updated_at = $1 where device_id = $2",
                )
                .bind(now)
                .bind(&device.id)
                .execute(db)
                .await?;
            }
            return Ok(Agents::Sent(event));
        }
        if !dead_activity_token(r.reason.as_deref()) {
            return Ok(Agents::Failed(r));
        }
        // Ended or dismissed on the phone: started again below if it would be.
        forget().await?;
        log("agents token gone", &device.id, &r);
    }
    let Some(start) = device
        .activity_token
        .as_deref()
        .filter(|_| may_start && live)
    else {
        return Ok(Agents::None);
    };
    let r = send(start, Event::Start).await;
    if r.ok() {
        sqlx::query(
            "insert into relay_agent_activities (device_id, token, updated_at, started_at)
             values ($1, $2, $3, $3)
             on conflict (device_id) do update set token = excluded.token,
                 updated_at = excluded.updated_at, started_at = excluded.started_at",
        )
        .bind(&device.id)
        .bind(STARTING_TOKEN)
        .bind(now)
        .execute(db)
        .await?;
        return Ok(Agents::Sent(Event::Start));
    }
    if dead_activity_token(r.reason.as_deref()) {
        forget_start_token(db, &device.id, &r).await?;
        return Ok(Agents::None);
    }
    Ok(Agents::Failed(r))
}

// ---------------------------------------------------------------- the timer

/// Forever, from the start of the process: what the Worker's cron did.
pub async fn run(state: Shared) {
    loop {
        tokio::time::sleep(EVERY).await;
        if let Err(e) = tick(&state.db, &state.apns, now_ms()).await {
            eprintln!("relay: tick: {}", e.message);
        }
    }
}

/// Clears idempotency, rate-limit and stale activity rows, and ends the
/// activities whose turn finished half an hour ago.
pub async fn tick(db: &PgPool, apns: &Apns, now: i64) -> Result<(), Fail> {
    for (sql, before) in [
        (
            "delete from relay_events where created_at < $1",
            now - DAY_MS,
        ),
        (
            "delete from relay_registrations where at < $1",
            now - HOUR_MS,
        ),
        (
            "delete from relay_activities where updated_at < $1",
            now - ACTIVITY_MS,
        ),
        (
            "delete from relay_agent_activities where updated_at < $1",
            now - ACTIVITY_MS,
        ),
        // A row no event has touched in a day is a session its server stopped
        // telling about: it went away mid-turn.
        (
            "delete from relay_agent_rows where updated_at < $1",
            now - DAY_MS,
        ),
    ] {
        sqlx::query(sql).bind(before).execute(db).await?;
    }
    end_finished(db, apns, now).await?;
    settle_agents(db, apns, now).await
}

/// Ends the activities whose turn finished half an hour ago with no other
/// since, taking them off the Lock Screen.
async fn end_finished(db: &PgPool, apns: &Apns, now: i64) -> Result<(), Fail> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "delete from relay_activities where done is not null and updated_at < $1
         returning link_id, token, done",
    )
    .bind(now - DONE_LINGER_MS)
    .fetch_all(db)
    .await?;
    for (link_id, token, done) in rows {
        let link: Option<Link> =
            sqlx::query_as("select id, device_id, server_id, label from relay_links where id = $1")
                .bind(&link_id)
                .fetch_optional(db)
                .await?;
        let Some(link) = link else { continue };
        let Some(dev) = device(db, &link.device_id).await? else {
            continue;
        };
        let Ok(mut a) = serde_json::from_str::<Activity>(&done) else {
            continue;
        };
        if dev.disabled_at.is_some() {
            continue;
        }
        // Newer than what it shows, so iOS doesn't drop it as stale.
        a.at = now / 1000;
        let r = apns
            .send(
                &token,
                &dev.environment,
                &notify::activity_payload(&a, Event::End, &link.info(), now / 1000),
                ACTIVITY_EXPIRY_SECONDS,
                PushType::LiveActivity,
            )
            .await;
        log("activity done", &link.id, &r);
    }
    Ok(())
}

/// Takes away the rows whose turn finished half an hour ago with no other
/// since, and tells each device's activity, which ends when none are left.
async fn settle_agents(db: &PgPool, apns: &Apns, now: i64) -> Result<(), Fail> {
    let mut ids: Vec<String> = sqlx::query_scalar(
        "delete from relay_agent_rows where done = 1 and updated_at < $1 returning device_id",
    )
    .bind(now - DONE_LINGER_MS)
    .fetch_all(db)
    .await?;
    ids.sort();
    ids.dedup();
    for id in ids {
        let Some(dev) = device(db, &id).await? else {
            continue;
        };
        if dev.disabled_at.is_some() {
            continue;
        }
        let out = push_agents(db, apns, &dev, now, false).await?;
        eprintln!("relay: agents settled: device {id} {out:?}");
    }
    Ok(())
}

/// One line per push, with what APNs said. Never a secret.
fn log(what: &str, about: &str, r: &apns::Answer) {
    match &r.reason {
        Some(reason) => eprintln!("relay: {what}: {about} apns {} {reason}", r.status),
        None => eprintln!("relay: {what}: {about} apns {}", r.status),
    }
}
