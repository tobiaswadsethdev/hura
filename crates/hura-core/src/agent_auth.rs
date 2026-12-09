//! The agent's own sign-ins: as many accounts as you have, kept on the server.
//!
//! The other way to give a session Claude is a `[credentials.NAME]` table of
//! kind `claude-code-oauth`, with a command that prints a token somebody made
//! by running `claude setup-token` in a terminal and saving the output to a
//! file. That is four steps on the server's machine before the first session
//! can start, and none of them can be done from a phone. A sign-in is the same
//! token, made by the same command, with the steps done by `hurad`: a client
//! asks for a sign-in, opens the link the command prints, and sends back the
//! code the page shows (see `hurad/daemon/src/signin.rs` for that half). The
//! token is kept here.
//!
//! **Why that token and not `claude auth login`'s.** A login is an access
//! token that lives hours and a refresh token that changes every time it is
//! used. Given to a sandbox, the refresh token would have to be in its files --
//! the proxy only swaps placeholders in headers, and a refresh sends it in a
//! body -- and two sandboxes refreshing one would log each other out. The
//! `setup-token` token is billed to the same subscription, lasts a year, and
//! is one value every sandbox can stand a placeholder in front of, which is
//! what [`crate::credentials`] is built for.
//!
//! **An account is a credential.** Each one is named by a label you give it,
//! and offered beside the config file's credentials as `claude:<label>`, a name
//! no `[credentials.NAME]` table can have. So everything that already picks a
//! credential picks an account: the create form, a project's defaults, the
//! config file's `providers`, and the one a repository was given last time. A
//! session given none of the agent's credentials gets the default account, and
//! its record says so. A session's account is decided when it is made: the
//! sandbox is given that token, and signing in again later changes what the
//! file holds, not which file it reads.
//!
//! **One file per account, read by the runtime.** The sandbox runtime resolves
//! a secret by running a command on the host, so a token is a file only its
//! owner reads, and the command is the one the config file's own example uses
//! for a token kept in a file. The files are beside the server's other
//! secrets, with the same protection and the same caveat: see
//! [`crate::secrets`]. A client can store a token, forget it, and list the
//! labels, and nothing else.

use std::path::{Path, PathBuf};

use crate::credentials::{Credential, Kind, Source};
use crate::seed::sh_quote;

/// The agents a server can be signed in to, by the name a session's record
/// gives its agent. One today.
pub const AGENTS: [&str; 1] = ["claude"];

/// What a `setup-token` token starts with. Checked on the way in, so a code
/// pasted into the token's place, or a console API key, is refused here
/// rather than at the first request a session makes.
pub const TOKEN_PREFIX: &str = "sk-ant-oat";

/// The file in an agent's directory naming its default account. A dot, which
/// no label starts with, so it is never read as an account.
const DEFAULT_FILE: &str = ".default";

/// How long a label may be.
const MAX_LABEL: usize = 32;

/// One account an agent is signed in to.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Account {
    /// What you called it: `work`.
    pub label: String,
    /// The credential it is offered as: `claude:work`.
    pub name: String,
    /// The one a session given none of the agent's credentials gets.
    pub default: bool,
}

/// A sign-in under way, waiting on the code from its link.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingSignIn {
    /// The account it signs in: a new one, or one signed in again.
    pub label: String,
    pub link: String,
}

/// The accounts the server has for an agent, and how a client can add one.
/// The tokens never leave the server; this is all a client is told.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AgentAuth {
    /// As a session's record names it: `claude`.
    pub agent: String,
    /// By label. One of them is the default whenever there are any.
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// The sign-in under way, when there is one. The server's, not a
    /// client's: two windows on one server see the same.
    #[serde(default)]
    pub pending: Option<PendingSignIn>,
    /// Whether `claude` is on the server, which a sign-in runs. Without it a
    /// token can still be pasted.
    #[serde(default)]
    pub can_sign_in: bool,
}

/// What a client asks of an agent's accounts.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum AgentAuthOp {
    /// Start signing in the account `label`, new or not: the answer's
    /// `pending` has the link to open.
    Begin { label: String },
    /// The code the sign-in page showed. Ends the sign-in either way.
    Finish { code: String },
    /// Stop one under way.
    Cancel,
    /// A token made elsewhere, for a server with no `claude` to run.
    Token { label: String, token: String },
    /// Forget an account's token.
    SignOut { label: String },
    /// Make an account the one a session gets when it is given none.
    MakeDefault { label: String },
}

/// Where the tokens are kept: a directory per agent, a file per account.
pub fn dir() -> PathBuf {
    crate::state::dir().join("agent-auth")
}

/// The agent's directory, or an error for an agent that is not one of
/// [`AGENTS`]: it becomes a path, so it is checked against the list rather
/// than trusted.
fn agent_dir(dir: &Path, agent: &str) -> Result<PathBuf, String> {
    AGENTS
        .iter()
        .find(|a| **a == agent)
        .map(|a| dir.join(a))
        .ok_or_else(|| format!("hura has no sign-in for `{agent}`"))
}

/// A label as it is kept, or why it cannot be one. It becomes a file name and
/// half a credential's name, so it is a slug: lower-case letters, digits and
/// `-`, starting with a letter or a digit.
pub fn label(text: &str) -> Result<String, String> {
    let label = text.trim().to_ascii_lowercase();
    if label.is_empty() {
        return Err("an account needs a name, like work or personal".into());
    }
    if label.len() > MAX_LABEL {
        return Err(format!(
            "an account's name is at most {MAX_LABEL} characters"
        ));
    }
    if !label
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        || label.starts_with('-')
    {
        return Err(format!(
            "`{}` can't name an account: use letters, digits and -",
            text.trim()
        ));
    }
    Ok(label)
}

/// The credential name an account is offered as.
pub fn credential_name(agent: &str, label: &str) -> String {
    format!("{agent}:{label}")
}

fn has_token(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|t| !t.trim().is_empty())
}

/// The labels with a token, sorted, and which of them is the default: the one
/// [`DEFAULT_FILE`] names while it is still there, else the first.
fn accounts_at(agent_dir: &Path) -> (Vec<String>, Option<String>) {
    let mut labels: Vec<String> = std::fs::read_dir(agent_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| label(n).as_deref() == Ok(n.as_str()))
        .filter(|n| has_token(&agent_dir.join(n)))
        .collect();
    labels.sort();
    let named = std::fs::read_to_string(agent_dir.join(DEFAULT_FILE))
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|l| labels.contains(l));
    let default = named.or_else(|| labels.first().cloned());
    (labels, default)
}

/// `agent`'s accounts, by label.
pub fn accounts(agent: &str) -> Vec<Account> {
    accounts_in(&dir(), agent)
}

pub fn accounts_in(dir: &Path, agent: &str) -> Vec<Account> {
    let Ok(agent_dir) = agent_dir(dir, agent) else {
        return Vec::new();
    };
    let (labels, default) = accounts_at(&agent_dir);
    labels
        .into_iter()
        .map(|label| Account {
            name: credential_name(agent, &label),
            default: default.as_deref() == Some(label.as_str()),
            label,
        })
        .collect()
}

/// Store a token as `agent`'s account `label`, replacing any it had.
pub fn store(agent: &str, label: &str, token: &str) -> Result<(), String> {
    store_in(&dir(), agent, label, token)
}

fn store_in(dir: &Path, agent: &str, label: &str, token: &str) -> Result<(), String> {
    let path = agent_dir(dir, agent)?.join(self::label(label)?);
    let token = token.trim();
    if !token.starts_with(TOKEN_PREFIX) {
        return Err(format!(
            "that is not a Claude subscription token, which starts with {TOKEN_PREFIX}"
        ));
    }
    if token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("a token has no spaces or line breaks in it".into());
    }
    crate::state::write_private(&path, token).map_err(|e| format!("could not store the token: {e}"))
}

/// Forget an account. Forgetting one that is not there is the end state asked
/// for rather than a failure. The default moves to the first left, by the rule
/// in [`accounts_at`].
pub fn forget(agent: &str, label: &str) -> Result<(), String> {
    forget_in(&dir(), agent, label)
}

fn forget_in(dir: &Path, agent: &str, label: &str) -> Result<(), String> {
    let agent_dir = agent_dir(dir, agent)?;
    let label = self::label(label)?;
    // What was learnt about it goes with it: a new account under the same
    // name is another account.
    let _ = std::fs::remove_file(models_path(&agent_dir, &label));
    let _ = std::fs::remove_dir_all(home_path(&agent_dir, &label));
    match std::fs::remove_file(agent_dir.join(&label)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("could not forget the token: {e}")),
    }
}

/// Make an account the default.
pub fn make_default(agent: &str, label: &str) -> Result<(), String> {
    make_default_in(&dir(), agent, label)
}

fn make_default_in(dir: &Path, agent: &str, label: &str) -> Result<(), String> {
    let agent_dir = agent_dir(dir, agent)?;
    let label = self::label(label)?;
    if !has_token(&agent_dir.join(&label)) {
        return Err(format!("there is no account called {label}"));
    }
    crate::state::write_private(&agent_dir.join(DEFAULT_FILE), &label)
        .map_err(|e| format!("could not change the default: {e}"))
}

/// Every account of every agent, as the credentials they are offered as.
pub fn credentials_in(dir: &Path) -> Vec<Credential> {
    AGENTS
        .iter()
        .flat_map(|agent| {
            let agent_dir = agent_dir(dir, agent).expect("an agent from the list");
            accounts_in(dir, agent)
                .into_iter()
                .map(move |a| credential_at(&a.name, &agent_dir.join(&a.label)))
        })
        .collect()
}

/// The credential a session of `agent` is given when it is given none of the
/// agent's by name: the default account, or `None` with no accounts.
pub fn default_in(dir: &Path, agent: &str) -> Option<Credential> {
    let agent_dir = agent_dir(dir, agent).ok()?;
    let (_, default) = accounts_at(&agent_dir);
    default.map(|label| credential_at(&credential_name(agent, &label), &agent_dir.join(label)))
}

fn credential_at(name: &str, path: &Path) -> Credential {
    // `script_path` because on Windows the runtime runs this through Git
    // Bash, which wants forward slashes; see `credentials::for_this_host`.
    Credential::value(
        name,
        Kind::ClaudeOauth,
        Source::Command(format!(
            "tr -d '\\r\\n' < {}",
            sh_quote(&crate::host::script_path(path))
        )),
    )
}

/// How long an account's model list is believed before it is asked again.
pub const MODELS_FRESH: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// How long `claude` has to say what it offers.
const PROBE_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Where an account's model list is kept, with when it was learnt.
fn models_path(agent_dir: &Path, label: &str) -> PathBuf {
    agent_dir.join(format!(".models-{label}.json"))
}

/// A home of the account's own for the `claude` that asks, so what it keeps
/// between runs is the account's and not whoever runs the server: Claude Code
/// learns some of an account's models after it starts, and remembers them.
fn home_path(agent_dir: &Path, label: &str) -> PathBuf {
    agent_dir.join(format!(".home-{label}"))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Learnt {
    /// Seconds since the epoch.
    at: u64,
    models: Vec<crate::ops::ModelChoice>,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// The models each account offers, by the credential it is: what the last
/// [`learn_models`] found. An account not asked yet is not in it, and a form
/// offers [`crate::ops::model_choices`] for it.
pub fn account_models_in(
    dir: &Path,
) -> std::collections::BTreeMap<String, Vec<crate::ops::ModelChoice>> {
    AGENTS
        .iter()
        .flat_map(|agent| {
            let agent_dir = agent_dir(dir, agent).expect("an agent from the list");
            accounts_in(dir, agent).into_iter().filter_map(move |a| {
                let learnt = read_learnt(&agent_dir, &a.label)?;
                Some((a.name, learnt.models))
            })
        })
        .collect()
}

fn read_learnt(agent_dir: &Path, label: &str) -> Option<Learnt> {
    let text = std::fs::read_to_string(models_path(agent_dir, label)).ok()?;
    serde_json::from_str(&text).ok()
}

/// The accounts whose model list is missing or older than [`MODELS_FRESH`],
/// as (agent, label).
pub fn stale_in(dir: &Path) -> Vec<(String, String)> {
    AGENTS
        .iter()
        .flat_map(|agent| {
            let agent_dir = agent_dir(dir, agent).expect("an agent from the list");
            accounts_in(dir, agent).into_iter().filter_map(move |a| {
                let fresh = read_learnt(&agent_dir, &a.label)
                    .is_some_and(|l| now().saturating_sub(l.at) < MODELS_FRESH.as_secs());
                (!fresh).then(|| (agent.to_string(), a.label))
            })
        })
        .collect()
}

/// Ask Claude Code, as the account `label`, which models it offers, and keep
/// the answer for [`account_models_in`].
///
/// The handshake a chat's Agent SDK opens with, `initialize`, and nothing
/// after it: the answer lists the models the way a session's own model menu
/// does, those only some accounts have included (measured, 2.1.308: an
/// account with Mythos lists it, and a token that is no account's lists only
/// the five every account has). No prompt is sent, so nothing is billed.
pub fn learn_models(agent: &str, label: &str) -> Result<Vec<crate::ops::ModelChoice>, String> {
    learn_models_in(&dir(), agent, label)
}

pub fn learn_models_in(
    dir: &Path,
    agent: &str,
    label: &str,
) -> Result<Vec<crate::ops::ModelChoice>, String> {
    let agent_dir = agent_dir(dir, agent)?;
    let label = self::label(label)?;
    let login = login_at(&agent_dir, &label)?;
    let claude = claude().ok_or("`claude` is not installed on the server")?;
    let reply = initialize(&claude, &login)?;
    let models = models_of(&reply)?;
    let learnt = Learnt {
        at: now(),
        models: models.clone(),
    };
    let json = serde_json::to_string(&learnt).map_err(|e| e.to_string())?;
    crate::state::write_private(&models_path(&agent_dir, &label), &json)
        .map_err(|e| format!("could not keep the account's models: {e}"))?;
    Ok(models)
}

/// What `claude` on the server needs to run as a signed-in account: its token,
/// and a home of the account's own, so what Claude Code keeps between runs is
/// that account's and not whoever runs the server.
pub struct Login {
    token: String,
    home: PathBuf,
}

impl Login {
    /// Make `command` -- a `claude` -- run as this account.
    pub fn apply(&self, command: &mut std::process::Command) {
        command
            .env("CLAUDE_CONFIG_DIR", &self.home)
            .env("CLAUDE_CODE_OAUTH_TOKEN", &self.token)
            // The server's own key would be preferred to the token, and
            // answer for a different account.
            .env_remove("ANTHROPIC_API_KEY");
    }
}

impl std::fmt::Debug for Login {
    // Never the token, even in a debug print.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("home", &self.home)
            .finish_non_exhaustive()
    }
}

/// A login as a token, with a home of its own, for a test elsewhere in the
/// crate to run `claude` as.
#[cfg(test)]
pub(crate) fn login_for_test(token: &str, home: &Path) -> Login {
    crate::state::private_dir(home).unwrap();
    Login {
        token: token.to_string(),
        home: home.to_path_buf(),
    }
}

fn login_at(agent_dir: &Path, label: &str) -> Result<Login, String> {
    let token = std::fs::read_to_string(agent_dir.join(label))
        .map_err(|e| format!("could not read the account's token: {e}"))?
        .trim()
        .to_string();
    let home = home_path(agent_dir, label);
    crate::state::private_dir(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    Ok(Login { token, home })
}

/// The signed-in account a session given `providers` runs on, to run `claude`
/// as: the account it names, or the default when it names none of Claude's
/// credentials -- the rule the sandboxed backend gives it the token by.
/// `None` when it is given a config file's Claude credential, whose value hura
/// never reads, and when nothing is signed in.
pub fn login_for(providers: &[String], configured: &[Credential]) -> Option<Login> {
    login_for_in(&dir(), providers, configured)
}

pub fn login_for_in(dir: &Path, providers: &[String], configured: &[Credential]) -> Option<Login> {
    let agent_dir = agent_dir(dir, "claude").ok()?;
    let named = providers.iter().find_map(|p| p.strip_prefix("claude:"));
    let label = match named {
        Some(label) => self::label(label).ok()?,
        None if providers.iter().any(|p| {
            configured
                .iter()
                .any(|c| &c.name == p && c.kind == Kind::ClaudeOauth)
        }) =>
        {
            return None;
        }
        None => accounts_at(&agent_dir).1?,
    };
    if !has_token(&agent_dir.join(&label)) {
        return None;
    }
    login_at(&agent_dir, &label).ok()
}

/// Run `claude` as an account, send it `initialize`, and answer with its reply.
fn initialize(claude: &Path, login: &Login) -> Result<serde_json::Value, String> {
    use std::io::{BufRead as _, Write as _};
    let mut command = crate::host::command(claude);
    login.apply(&mut command);
    let mut child = command
        .args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
        ])
        .args([
            "--verbose",
            "--no-session-persistence",
            "--setting-sources",
            "",
        ])
        .current_dir(&login.home)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("could not run `claude`: {e}"))?;
    let request = serde_json::json!({
        "type": "control_request",
        "request_id": "hura-models",
        "request": { "subtype": "initialize" },
    });
    let sent = child
        .stdin
        .as_mut()
        .map(|stdin| writeln!(stdin, "{request}").and_then(|()| stdin.flush()));
    let stdout = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Some(stdout) = stdout else { return };
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if message["type"] == "control_response" {
                let _ = tx.send(message);
                break;
            }
        }
    });
    let answer = match sent {
        Some(Ok(())) => rx
            .recv_timeout(PROBE_WAIT)
            .map_err(|_| format!("`claude` said nothing in {}s", PROBE_WAIT.as_secs())),
        _ => Err("could not ask `claude`".to_string()),
    };
    let _ = child.kill();
    let _ = child.wait();
    let message = answer?;
    let response = &message["response"];
    if response["subtype"] == "error" {
        return Err(format!(
            "`claude` refused: {}",
            response["error"].as_str().unwrap_or("no reason given")
        ));
    }
    Ok(response["response"].clone())
}

/// The models in an `initialize` reply, as a form offers them. `default` is
/// left out: a form's own "Default" is the same choice.
fn models_of(reply: &serde_json::Value) -> Result<Vec<crate::ops::ModelChoice>, String> {
    let models = reply["models"]
        .as_array()
        .ok_or("`claude` listed no models")?
        .iter()
        .filter_map(|m| {
            let value = m["value"].as_str()?.trim();
            if value.is_empty() || value == "default" {
                return None;
            }
            // It goes into a command line later, so it is held to what
            // `ops::clean_model` takes now rather than refused at create.
            crate::ops::clean_model(Some(value.to_string())).ok()??;
            Some(crate::ops::ModelChoice {
                model: value.to_string(),
                label: m["displayName"].as_str().unwrap_or(value).to_string(),
                summary: m["description"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect::<Vec<_>>();
    if models.is_empty() {
        return Err("`claude` listed no models".into());
    }
    Ok(models)
}

/// What a client is told about `agent`, less the sign-in under way, which is
/// the server process's to fill in.
pub fn view(agent: &str) -> AgentAuth {
    AgentAuth {
        agent: agent.to_string(),
        accounts: accounts(agent),
        pending: None,
        can_sign_in: claude().is_some(),
    }
}

/// The `claude` command on the server, the one a sign-in, the model list and
/// naming run: on [`crate::host::search_path`], so a server started by a
/// service manager finds it in `~/.local/bin` too.
pub fn claude() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    };
    std::env::split_paths(&crate::host::search_path())
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

/// The link and the token in what `claude setup-token` writes to a terminal.
pub mod output {
    /// The terminal's own sequences taken out, so what is left can be searched:
    /// CSI (`ESC [ ... letter`), OSC (`ESC ] ... BEL` or `ESC \`), and the
    /// two-byte ones. Cursor forward, which the command spaces words with, is
    /// the spaces; a link or a token has none in it either way.
    pub fn plain(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '\u{1b}' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('[') => {
                    let mut params = String::new();
                    for c in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            // Cursor forward is how the command spaces its
                            // words, so it is the spaces it stands for.
                            if c == 'C' {
                                let n = params.parse::<usize>().unwrap_or(1).clamp(1, 200);
                                out.extend(std::iter::repeat_n(' ', n));
                            }
                            break;
                        }
                        params.push(c);
                    }
                }
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some('(' | ')') => {
                    chars.next();
                }
                _ => {}
            }
        }
        out
    }

    /// The sign-in link: the one the command prints for a browser it could not
    /// open, whose page shows a code to paste back rather than sending it to a
    /// port on this machine, which a phone could not reach.
    pub fn link(plain: &str) -> Option<String> {
        plain
            .split(|c: char| c.is_whitespace())
            .find(|w| w.starts_with("https://") && w.contains("/oauth/authorize?"))
            .map(str::to_string)
    }

    /// The token, once the command has printed it.
    pub fn token(plain: &str) -> Option<String> {
        let start = plain.find(super::TOKEN_PREFIX)?;
        let token: String = plain[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        // The prefix alone is the command saying what a token looks like, not
        // one: a real one is over a hundred characters.
        (token.len() > 40).then_some(token)
    }

    /// What the command said when the code was refused, if it was. It does not
    /// exit then: it waits for Enter to try again (measured, 2.1.308).
    pub fn refusal(plain: &str) -> Option<String> {
        let start = plain.find("OAuth error")?;
        let said = &plain[start..];
        let said = said.split("Press Enter").next().unwrap_or(said);
        Some(said.lines().next().unwrap_or(said).trim().to_string())
    }

    /// The last few lines with something on them, for an error that says what
    /// the command said.
    pub fn tail(plain: &str) -> String {
        let lines: Vec<&str> = plain
            .lines()
            .map(str::trim)
            .filter(|l| l.chars().any(char::is_alphanumeric))
            .collect();
        lines[lines.len().saturating_sub(3)..].join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "sk-ant-oat01-abcdefghijklmnopqrstuvwxyz0123456789_ABCDEFGHIJ-xyz";

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("hura-agent-auth-{name}-{}", std::process::id()))
    }

    #[test]
    fn stores_only_a_token() {
        let dir = temp("token");
        assert!(store_in(&dir, "claude", "work", "sk-ant-api03-a-console-key").is_err());
        assert!(store_in(&dir, "claude", "work", "the-code-from-the-page#state").is_err());
        assert!(store_in(&dir, "claude", "work", "sk-ant-oat01-two words").is_err());
        assert!(accounts_in(&dir, "claude").is_empty());

        store_in(&dir, "claude", "Work", &format!("  {TOKEN}\n")).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("claude/work")).unwrap(),
            TOKEN
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_label_is_a_slug_and_an_agent_is_from_the_list() {
        assert_eq!(label(" Work "), Ok("work".into()));
        assert_eq!(label("client-2"), Ok("client-2".into()));
        for bad in [
            "",
            "../secrets.json",
            ".default",
            "-x",
            "two words",
            &"a".repeat(33),
        ] {
            assert!(label(bad).is_err(), "{bad:?}");
        }
        assert!(store_in(Path::new("/nowhere"), "codex", "work", TOKEN).is_err());
    }

    #[test]
    fn the_default_is_the_one_named_while_it_is_there_else_the_first() {
        let dir = temp("default");
        for l in ["work", "personal", "client"] {
            store_in(&dir, "claude", l, TOKEN).unwrap();
        }
        let defaults = |dir: &Path| -> Vec<String> {
            accounts_in(dir, "claude")
                .into_iter()
                .filter(|a| a.default)
                .map(|a| a.label)
                .collect()
        };
        let labels: Vec<String> = accounts_in(&dir, "claude")
            .into_iter()
            .map(|a| a.label)
            .collect();
        assert_eq!(labels, ["client", "personal", "work"]);
        assert_eq!(defaults(&dir), ["client"]);

        make_default_in(&dir, "claude", "work").unwrap();
        assert_eq!(defaults(&dir), ["work"]);
        assert!(make_default_in(&dir, "claude", "nobody").is_err());
        assert_eq!(default_in(&dir, "claude").unwrap().name, "claude:work");

        forget_in(&dir, "claude", "work").unwrap();
        forget_in(&dir, "claude", "work").unwrap();
        assert_eq!(defaults(&dir), ["client"]);
        let names: Vec<String> = credentials_in(&dir).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["claude:client", "claude:personal"]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(default_in(&dir, "claude"), None);
    }

    /// Claude Code's own list, as 2.1.308 answers `initialize` for an
    /// account with Mythos: `default` dropped, the rest kept in its order.
    #[test]
    fn the_models_are_claude_codes_own_list() {
        let reply = serde_json::json!({ "models": [
            { "value": "default", "displayName": "Default (recommended)", "description": "Opus 5.5" },
            { "value": "opus", "displayName": "Opus 5.5", "description": "For complex work" },
            { "value": "claude-fable-5-2", "displayName": "Fable 5.2", "description": "For your toughest challenges" },
            { "value": "claude-mythos-5-2", "displayName": "Mythos 5.2", "description": "" },
            { "value": "rm -rf /", "displayName": "Not a model" },
        ]});
        let models = models_of(&reply).unwrap();
        let shown: Vec<(&str, &str)> = models
            .iter()
            .map(|m| (m.model.as_str(), m.label.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("opus", "Opus 5.5"),
                ("claude-fable-5-2", "Fable 5.2"),
                ("claude-mythos-5-2", "Mythos 5.2"),
            ]
        );
        assert!(models_of(&serde_json::json!({ "models": [] })).is_err());
    }

    /// Against the `claude` on this machine, as a token that is no account's:
    /// the four every account has, kept for the form. Ignored, since it needs
    /// `claude`; nothing is billed, as no prompt is sent.
    #[test]
    #[ignore]
    fn learns_the_models_from_the_installed_claude() {
        let dir = temp("learn");
        store_in(&dir, "claude", "nobody", TOKEN).unwrap();
        let models = learn_models_in(&dir, "claude", "nobody").unwrap();
        let mut names: Vec<&str> = models.iter().map(|m| m.model.as_str()).collect();
        names.sort();
        assert_eq!(names, ["fable", "haiku", "opus", "sonnet"]);
        assert_eq!(account_models_in(&dir)["claude:nobody"], models);
        assert!(stale_in(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn learnt_models_are_by_credential_and_go_stale() {
        let dir = temp("models");
        store_in(&dir, "claude", "work", TOKEN).unwrap();
        store_in(&dir, "claude", "personal", TOKEN).unwrap();
        let agent_dir = dir.join("claude");
        let learnt = |at| Learnt {
            at,
            models: vec![crate::ops::ModelChoice {
                model: "claude-mythos-5-2".into(),
                label: "Mythos 5.2".into(),
                summary: String::new(),
            }],
        };
        let write = |label: &str, l: Learnt| {
            std::fs::write(
                models_path(&agent_dir, label),
                serde_json::to_string(&l).unwrap(),
            )
            .unwrap()
        };
        write("work", learnt(now()));
        write("personal", learnt(now() - MODELS_FRESH.as_secs() - 1));
        let known = account_models_in(&dir);
        assert_eq!(
            known.keys().collect::<Vec<_>>(),
            ["claude:personal", "claude:work"]
        );
        assert_eq!(
            stale_in(&dir),
            [("claude".to_string(), "personal".to_string())]
        );

        forget_in(&dir, "claude", "work").unwrap();
        assert!(!models_path(&agent_dir, "work").exists());
        assert_eq!(
            account_models_in(&dir).keys().collect::<Vec<_>>(),
            ["claude:personal"]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Naming runs as the account the session will: the one it names, else
    /// the default, and none for a config file's Claude credential.
    #[test]
    fn a_session_logs_in_as_its_own_account() {
        let dir = temp("login");
        store_in(&dir, "claude", "work", TOKEN).unwrap();
        store_in(
            &dir,
            "claude",
            "personal",
            "sk-ant-oat01-personal-personal-personal",
        )
        .unwrap();
        make_default_in(&dir, "claude", "work").unwrap();
        let configured = [Credential::value(
            "claude",
            Kind::ClaudeOauth,
            Source::Command("true".into()),
        )];
        let token = |providers: &[&str]| {
            let providers: Vec<String> = providers.iter().map(|p| (*p).to_string()).collect();
            login_for_in(&dir, &providers, &configured).map(|l| l.token)
        };
        assert!(token(&["claude:personal"]).unwrap().contains("personal"));
        assert_eq!(token(&["github"]).as_deref(), Some(TOKEN), "the default");
        assert_eq!(token(&["claude"]), None, "the config file's");
        assert_eq!(token(&["claude:nobody"]), None);
        let login = login_for_in(&dir, &[], &configured).unwrap();
        assert!(!format!("{login:?}").contains("sk-ant"), "{login:?}");
        assert!(login.home.is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_credential_reads_the_file_on_the_host() {
        let c = credential_at("claude:work", Path::new("/state/agent-auth/claude/work"));
        assert_eq!(c.kind, Kind::ClaudeOauth);
        let grant = c.grant("hura-a");
        assert_eq!(grant.env[0].0, "CLAUDE_CODE_OAUTH_TOKEN");
        assert_eq!(
            grant.secrets[0].source,
            sbx_client::SecretSource::Command(
                "tr -d '\\r\\n' < '/state/agent-auth/claude/work'".into()
            )
        );
    }

    #[test]
    fn finds_the_link_and_the_token_in_the_terminal() {
        // Shaped like claude 2.1.308's: spacing as cursor movement, the link
        // on a line of its own, and the prompt after it.
        let screen = "\u{1b}[2K\u{1b}[1CBrowser\u{1b}[1Cdidn't\u{1b}[1Copen?\r\n\r\n\
            https://claude.com/cai/oauth/authorize?code=true&client_id=x&redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback&scope=user%3Ainference&state=s\r\n\r\n\
            \u{1b}]0;claude\u{7}Paste\u{1b}[1Ccode\u{1b}[1Chere\u{1b}[1Cif\u{1b}[1Cprompted\u{1b}[1C>";
        let plain = output::plain(screen);
        let link = output::link(&plain).unwrap();
        assert!(link.starts_with("https://claude.com/cai/oauth/authorize?code=true"));
        assert!(link.ends_with("&state=s"));
        assert!(!plain.contains('\u{1b}'));
        assert_eq!(output::token(&plain), None);

        let done = format!(
            "\u{1b}[32m✓\u{1b}[39m Your token:\r\n\r\n{TOKEN}\r\n\r\nStore this token securely"
        );
        assert_eq!(output::token(&output::plain(&done)).as_deref(), Some(TOKEN));
        assert_eq!(output::token("starts with sk-ant-oat01-"), None);
    }

    #[test]
    fn a_refused_code_is_what_the_command_said() {
        // What 2.1.308 drew for a code Anthropic did not accept.
        let screen = "****************-state\r\n\u{1b}[31mOAuth\u{1b}[1Cerror:\u{1b}[1CRequest failed with status code 400\u{1b}[39mPress\u{1b}[1CEnter\u{1b}[1Cto\u{1b}[1Cretry.";
        assert_eq!(
            output::refusal(&output::plain(screen)).as_deref(),
            Some("OAuth error: Request failed with status code 400")
        );
        assert_eq!(output::refusal("Paste code here if prompted >"), None);
    }

    #[test]
    fn the_tail_is_what_was_said_last() {
        assert_eq!(
            output::tail("one\n\n  two \n---\nthree\nfour\n"),
            "two three four"
        );
    }
}
