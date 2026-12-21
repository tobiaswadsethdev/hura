//! A ChatGPT plan's login for Codex, kept on the server and fresh there.
//!
//! `codex login --device-auth` writes `auth.json`: an access token that lives
//! days, a refresh token that changes every time it is used, and the account
//! it is for. The refresh token is exactly what a sandbox must not hold --
//! two sandboxes refreshing one would sign each other out, and the proxy only
//! puts a secret in a header, never in a body -- so no sandbox gets the file.
//! A session's Codex is configured with a model provider whose bearer is a
//! placeholder (see `seed::codex_config`), the runtime's proxy swaps the access
//! token in at `chatgpt.com`, and the runtime asks for that token by running
//! `hurad agent-token codex FILE`, which is [`access_token`]: the token in the
//! file, refreshed first when it is close to expiring.
//!
//! The same arrangement as the runtime's own Codex kit, which routes model
//! calls to `chatgpt.com/backend-api/codex` behind a placeholder bearer and
//! refreshes on the host; measured from the kit inside `sbx` 0.50.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use serde_json::Value;

/// Where a refresh is sent, and the client it is sent as: Codex's own, which
/// is the client the login was made for. From the Codex 0.179 binary.
const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";

/// How long before it expires a token is refreshed: longer than the runtime
/// keeps one before asking again (see `agent_auth`), so a token it holds
/// never expires on the way.
const MARGIN_SECS: u64 = 60 * 60;

/// The parts of `auth.json` hura uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub access_token: String,
    pub refresh_token: String,
    pub account_id: Option<String>,
}

/// A login read from the text of `auth.json`, or why it is not one: an API
/// key's `auth.json`, or one without a refresh token, is not a plan's login.
pub fn parse(text: &str) -> Result<Login, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("not a Codex login: {e}"))?;
    let tokens = &json["tokens"];
    let field = |name: &str| {
        tokens[name]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    Ok(Login {
        access_token: field("access_token").ok_or("the login has no access token")?,
        refresh_token: field("refresh_token").ok_or("the login has no refresh token")?,
        account_id: field("account_id"),
    })
}

/// When a JWT expires, in seconds since the epoch, from its `exp`. `None` for
/// a token that is not a JWT or does not say.
pub fn expires(token: &str) -> Option<u64> {
    use base64::Engine as _;
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    claims["exp"].as_u64()
}

/// Whether the access token should be refreshed before it is handed out: when
/// it expires within [`MARGIN_SECS`], or cannot say when it does.
pub fn stale(login: &Login, now: u64) -> bool {
    expires(&login.access_token).is_none_or(|exp| exp.saturating_sub(now) < MARGIN_SECS)
}

/// What a refresh sends.
pub fn refresh_body(login: &Login) -> String {
    serde_json::json!({
        "client_id": CLIENT_ID,
        "grant_type": "refresh_token",
        "refresh_token": login.refresh_token,
        "scope": "openid profile email",
    })
    .to_string()
}

/// `auth.json` with a refresh's answer in it: the new tokens over the old,
/// and the rest of the file as it was.
pub fn refreshed(
    text: &str,
    reply: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<String, String> {
    let mut json: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let reply: Value =
        serde_json::from_str(reply).map_err(|e| format!("the refresh answered oddly: {e}"))?;
    if reply["access_token"].as_str().is_none() {
        let why = reply["error_description"]
            .as_str()
            .or(reply["error"].as_str())
            .unwrap_or("no access token in the answer");
        return Err(format!("ChatGPT refused to refresh the login: {why}"));
    }
    for key in ["access_token", "refresh_token", "id_token"] {
        if let Some(v) = reply[key].as_str() {
            json["tokens"][key] = Value::String(v.to_string());
        }
    }
    json["last_refresh"] = Value::String(now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    serde_json::to_string_pretty(&json).map_err(|e| e.to_string())
}

/// The access token in the login at `path`, refreshed first when it is stale.
///
/// Locked across the read, the refresh and the write: a refresh token is
/// good once, and two refreshes of one file at once would leave the second
/// with a token that has already been spent.
pub fn access_token(path: &Path) -> Result<String, String> {
    access_token_with(path, now(), &mut |body| post(TOKEN_URL, body))
}

fn access_token_with(
    path: &Path,
    now: u64,
    post: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<String, String> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))
        .map_err(|e| format!("could not lock the login: {e}"))?;
    lock.lock()
        .map_err(|e| format!("could not lock the login: {e}"))?;
    let result = (|| {
        let text =
            fs::read_to_string(path).map_err(|e| format!("could not read the login: {e}"))?;
        let login = parse(&text)?;
        if !stale(&login, now) {
            return Ok(login.access_token);
        }
        let reply = post(&refresh_body(&login))?;
        let text = refreshed(&text, &reply, chrono::Utc::now())?;
        crate::state::write_private(path, &text)
            .map_err(|e| format!("could not keep the refreshed login: {e}"))?;
        Ok(parse(&text)?.access_token)
    })();
    let _ = lock.unlock();
    result
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// A JSON POST through `curl`, as the rest of the core reaches the network.
/// The body on stdin, so the refresh token is in no process's arguments.
fn post(url: &str, body: &str) -> Result<String, String> {
    let mut child = crate::host::command(crate::host::system_tool("curl"))
        .args(["-sS", "--connect-timeout", "5", "--max-time", "20"])
        .args([
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            url,
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(body.as_bytes())
            .map_err(|e| format!("could not ask ChatGPT: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("could not ask ChatGPT: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "could not reach ChatGPT: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(exp: u64) -> String {
        use base64::Engine as _;
        let enc = |v: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v);
        format!(
            "{}.{}.sig",
            enc(r#"{"alg":"none"}"#),
            enc(&format!(r#"{{"exp":{exp}}}"#))
        )
    }

    fn auth(access: &str, refresh: &str) -> String {
        serde_json::json!({
            "OPENAI_API_KEY": null,
            "tokens": { "id_token": "i", "access_token": access, "refresh_token": refresh, "account_id": "acct" },
            "last_refresh": "2026-12-01T00:00:00Z",
        })
        .to_string()
    }

    #[test]
    fn a_login_is_a_plans_tokens() {
        let login = parse(&auth("a", "r")).unwrap();
        assert_eq!(login.access_token, "a");
        assert_eq!(login.account_id.as_deref(), Some("acct"));
        assert!(
            parse(r#"{"OPENAI_API_KEY":"sk-1"}"#).is_err(),
            "an API key is not a login"
        );
        assert!(parse("nope").is_err());
    }

    #[test]
    fn a_token_is_refreshed_an_hour_before_it_expires() {
        let login = |exp| parse(&auth(&jwt(exp), "r")).unwrap();
        assert!(!stale(&login(10_000), 10_000 - 2 * 3600));
        assert!(stale(&login(10_000), 10_000 - 1800));
        assert!(
            stale(&parse(&auth("not-a-jwt", "r")).unwrap(), 0),
            "one that cannot say is refreshed"
        );
    }

    #[test]
    fn a_refresh_replaces_the_tokens_and_keeps_the_rest() {
        let now = chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let text = refreshed(
            &auth("a", "r"),
            r#"{"access_token":"a2","refresh_token":"r2"}"#,
            now,
        )
        .unwrap();
        let login = parse(&text).unwrap();
        assert_eq!(
            (login.access_token.as_str(), login.refresh_token.as_str()),
            ("a2", "r2")
        );
        assert_eq!(login.account_id.as_deref(), Some("acct"));
        assert!(text.contains("2027-01-15T08:00:00.000Z"));
        let refused = refreshed(&auth("a", "r"), r#"{"error":"invalid_grant"}"#, now).unwrap_err();
        assert!(refused.contains("invalid_grant"), "{refused}");
    }

    #[test]
    fn a_fresh_token_is_handed_out_and_a_stale_one_refreshed_once() {
        let dir = std::env::temp_dir().join(format!("hura-chatgpt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("work");
        fs::write(&file, auth(&jwt(100_000), "r")).unwrap();

        let mut asked = 0;
        let mut post = |body: &str| {
            asked += 1;
            assert!(body.contains(r#""refresh_token":"r""#));
            Ok(format!(
                r#"{{"access_token":"{}","refresh_token":"r2"}}"#,
                jwt(900_000)
            ))
        };
        assert_eq!(
            access_token_with(&file, 10_000, &mut post).unwrap(),
            jwt(100_000)
        );
        assert_eq!(
            access_token_with(&file, 99_000, &mut post).unwrap(),
            jwt(900_000)
        );
        assert_eq!(
            access_token_with(&file, 99_000, &mut post).unwrap(),
            jwt(900_000)
        );
        assert_eq!(asked, 1);
        assert_eq!(
            parse(&fs::read_to_string(&file).unwrap())
                .unwrap()
                .refresh_token,
            "r2"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
