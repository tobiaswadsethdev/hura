//! A typed client for `sbx`, the Docker Sandboxes CLI.
//!
//! Everything the rest of hura knows about Docker Sandboxes goes through the
//! [`Sbx`] trait, so a change in the CLI's surface lands in this one file.
//!
//! Measured against v0.47.0 rather than read off its documentation:
//!
//! * every `--json` listing prints one JSON document on stdout and exits 0
//! * a missing sandbox exits 1 with `error: sandbox 'NAME' not found` on
//!   stderr, except `policy ls NAME`, which answers with the global rules
//!   instead, so nothing here relies on that one to say a sandbox is gone
//! * `exec` passes the remote exit code through and keeps the two streams
//!   apart, and starts the sandbox first when it is stopped
//! * a sandbox stops itself shortly after its last session disconnects
//!   unless it is switched to detached mode with `run -d`
//! * `policy allow` and `policy deny` have no JSON output, and say which rule
//!   they made as `Rule added to policy local (scope: sandbox:NAME): ID (...)`,
//!   or which one already covers it as `Already covered ... (by rule "ID")`
//! * a deny naming exactly what an allow names is refused as a conflict, so
//!   the allow has to go first
//!
//! And again against v0.50.1, after v0.48.0 reworked the CLI's flags and
//! output. Both are read, because a server is upgraded when it is upgraded:
//!
//! * `create` lost `--quiet`, and `run` lost `--detached`; nothing reads what
//!   `create` prints, so it goes without, and `run -d` is both versions' spelling
//! * `ls` and `template ls` print a bare array instead of an object around one
//! * `policy log` names its halves `blocked` and `allowed`, and a row's
//!   `first_seen`, `count` and `sandbox_id`
//! * a new rule is `Added rule ID to policy local (...)`, and a secret
//!   `Saved custom secret PH for target ...`
//! * a missing sandbox exits 125, though it says so in the same words
//! * `policy log` no longer names the method and path of a refused request,
//!   only `HTTP request (query redacted)`; `policy approval ls` does, one
//!   approval per request (see [`Approval`])
//! * a host is read request by request only once an allow narrowed to paths
//!   names it; a deny narrowed to paths does not do it, so until then every
//!   connection to it is refused before anything is said
//!
//! And against v0.54.0, which every call here still works on:
//!
//! * `ports` is deprecated for `port ls`, `port publish` and `port unpublish`,
//!   which print what it printed and which v0.50.1 refuses as `unknown
//!   command: sbx port`, so the new spelling goes first and the old one is
//!   the fallback (see `CliClient::port`)
//! * a sandbox's `policy ls` lists the runtime's fallback for what no rule
//!   decides as a global deny of `**`, which before v0.51 only the unscoped
//!   listing did (see [`Rule::is_fallback`])
//! * `template ls` prints an image id whole, `sha256:` and all
//! * a published port is bound to `127.0.0.1` with no device; v0.50.1 bound it
//!   to `lo`, which is the reason for the fallback in `hurad`'s forwards
//! * deprecation and update notices go to stderr, so stdout is still only the
//!   answer
//! * a call prints its answer at once, then waits on the CLI's analytics
//!   queue before it exits. Fast while the queue is empty, but hura's own
//!   calls filled it, and then each one took about 14 s, which is why every
//!   call says [`NO_TELEMETRY`]

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong running the CLI.
///
/// Displayed to people, all the way out to the desktop and the phone, so the
/// words are about Docker Sandboxes rather than about the command line that
/// was run: `` `sbx exec -it hura-x -- git status` failed (exit 125) `` is a
/// debugging aid, and it is still here, in the fields, for `{:?}` and the log.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", spawn_reason(bin, source))]
    Spawn {
        bin: String,
        #[source]
        source: std::io::Error,
    },

    #[error("the sandbox `{0}` no longer exists")]
    NotFound(String),

    #[error("{}", cli_reason(*code, stderr))]
    Cli {
        args: String,
        code: i32,
        stderr: String,
    },

    #[error("Docker Sandboxes answered in a form this version of hura cannot read")]
    Parse {
        args: String,
        #[source]
        source: serde_json::Error,
    },

    /// The CLI succeeded and said something this build cannot read, such as a
    /// rule id missing from the line that should carry one.
    #[error("Docker Sandboxes answered in a form this version of hura cannot read")]
    Unexpected { args: String, said: String },
}

fn spawn_reason(bin: &str, source: &std::io::Error) -> String {
    match source.kind() {
        std::io::ErrorKind::NotFound => {
            format!("Docker Sandboxes is not installed on the server (no `{bin}` to run)")
        }
        std::io::ErrorKind::PermissionDenied => {
            format!("the server is not allowed to run Docker Sandboxes (`{bin}`)")
        }
        _ => format!("could not start Docker Sandboxes: {source}"),
    }
}

/// The CLI's own refusal, which is already a sentence -- `refusal` has taken
/// the `error:` off it -- or, when it said nothing, that much.
fn cli_reason(code: i32, stderr: &str) -> String {
    if stderr.is_empty() {
        format!("Docker Sandboxes failed without saying why (exit {code})")
    } else {
        stderr.to_string()
    }
}

/// Where a sandbox is in its life, as `sbx ls` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Running,
    Stopped,
    /// Anything this build does not name. Kept rather than refused, so a new
    /// status in a newer `sbx` shows up as itself instead of failing a listing.
    Other(String),
}

impl From<&str> for Status {
    fn from(s: &str) -> Self {
        match s {
            "running" => Status::Running,
            "stopped" => Status::Stopped,
            other => Status::Other(other.to_string()),
        }
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Status::Running => f.write_str("running"),
            Status::Stopped => f.write_str("stopped"),
            Status::Other(s) => f.write_str(s),
        }
    }
}

/// One sandbox, from `sbx ls --json`.
#[derive(Debug, Clone)]
pub struct Sandbox {
    pub name: String,
    pub id: String,
    pub status: Status,
    pub created_at: Option<String>,
}

#[derive(Deserialize)]
struct RawSandbox {
    name: String,
    #[serde(default)]
    id: String,
    status: String,
    #[serde(default)]
    created_at: Option<String>,
}

/// A listing printed as a bare array since v0.48.0, and as an object with the
/// array under `key` before it.
fn listing<T: serde::de::DeserializeOwned>(said: &str, key: &str) -> serde_json::Result<Vec<T>> {
    match serde_json::from_str::<serde_json::Value>(said)? {
        serde_json::Value::Object(mut o) => match o.remove(key) {
            Some(v) => serde_json::from_value(v),
            None => Ok(Vec::new()),
        },
        serde_json::Value::Null => Ok(Vec::new()),
        v => serde_json::from_value(v),
    }
}

impl From<RawSandbox> for Sandbox {
    fn from(r: RawSandbox) -> Self {
        Sandbox {
            status: Status::from(r.status.as_str()),
            name: r.name,
            id: r.id,
            created_at: r.created_at,
        }
    }
}

/// What a command run inside a sandbox left behind.
#[derive(Debug, Clone, Default)]
pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

impl ExecOutput {
    pub fn ok(&self) -> bool {
        self.exit_code == 0
    }
}

/// How to make a sandbox.
#[derive(Debug, Clone, Default)]
pub struct CreateOpts {
    pub name: String,
    /// The image, by the tag it was loaded into the sandbox runtime under.
    pub template: String,
    /// Whole CPUs. `None` leaves the CLI's default, which is every host CPU.
    pub cpus: Option<u32>,
    /// In the CLI's own units, such as `8g`. `None` leaves its default, which
    /// is half the host's memory.
    pub memory: Option<String>,
    /// Variables every process in the sandbox gets, `exec` included.
    pub env: Vec<(String, String)>,
}

impl CreateOpts {
    fn args(&self) -> Vec<String> {
        // `shell` is the agent that starts nothing of its own, which is what a
        // sandbox hura runs its own agent in wants. `--skills off` keeps the
        // runtime's shared skills store away from the agent's skills
        // directory, which hura fills itself. `--pull never` because the
        // template is one hura loaded, and a registry has never heard of it.
        let mut out: Vec<String> = [
            "create",
            "shell",
            "--name",
            &self.name,
            "--template",
            &self.template,
            "--pull",
            "never",
            "--skills",
            "off",
        ]
        .map(String::from)
        .to_vec();
        if let Some(c) = self.cpus {
            out.push("--cpus".into());
            out.push(c.to_string());
        }
        if let Some(m) = &self.memory {
            out.push("--memory".into());
            out.push(m.clone());
        }
        for (k, v) in &self.env {
            out.push("--env".into());
            out.push(format!("{k}={v}"));
        }
        out
    }
}

/// Allow or deny.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    Deny,
}

impl Decision {
    fn verb(self) -> &'static str {
        match self {
            Decision::Allow => "allow",
            Decision::Deny => "deny",
        }
    }
}

/// A network rule to add to one sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSpec {
    pub decision: Decision,
    /// Hosts, globs, IPs or CIDRs, each with an optional `:port`, as the CLI
    /// takes them. Several share one rule.
    pub resources: Vec<String>,
    /// HTTP methods, for a rule that inspects requests. Empty for a rule about
    /// the connection alone.
    pub methods: Vec<String>,
    /// The path glob an HTTP rule is narrowed to. `None` is every path.
    pub path: Option<String>,
    /// Query parameters an HTTP rule requires, as `name` and a value pattern.
    pub query: Vec<(String, String)>,
}

impl RuleSpec {
    fn args(&self, sandbox: &str) -> Vec<String> {
        let mut out: Vec<String> = [
            "policy",
            self.decision.verb(),
            "network",
            "--sandbox",
            sandbox,
        ]
        .map(String::from)
        .to_vec();
        if !self.methods.is_empty() {
            out.push("--method".into());
            out.push(self.methods.join(","));
        }
        if let Some(p) = &self.path {
            out.push("--path".into());
            out.push(p.clone());
        }
        for (name, value) in &self.query {
            out.push("--query".into());
            out.push(format!("{name}={value}"));
        }
        out.push(self.resources.join(","));
        out
    }
}

/// One rule, from `sbx policy ls NAME --wide --json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub id: String,
    /// `global`, or `sandbox:NAME` for a rule that is about one sandbox.
    #[serde(default)]
    pub scope: String,
    /// `network`, `http`, `filesystem:read` and so on.
    #[serde(default)]
    pub resource_type: String,
    pub decision: Decision,
    #[serde(default)]
    pub resources: Vec<String>,
    /// `local` for a rule on this machine, `scoped` for one made for a single
    /// sandbox, `org` or `kit` for the other two sources.
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub editable: bool,
    #[serde(default)]
    pub methods: Vec<String>,
    #[serde(default)]
    pub http_targets: Vec<HttpTarget>,
}

impl Rule {
    /// A rule made for one sandbox, as opposed to one every sandbox has.
    pub fn is_scoped(&self) -> bool {
        self.scope.starts_with("sandbox:")
    }

    pub fn is_network(&self) -> bool {
        self.resource_type == "network" || self.resource_type == "http"
    }

    /// The runtime's answer for what no rule decides, rather than a rule
    /// anybody made.
    ///
    /// Listed as a global deny of `**`, but it does not act like one: an
    /// allow overrides it, where a real deny outranks every allow. Read as a
    /// deny it would say every host is refused. Since v0.51 a sandbox's own
    /// listing has it too, with `editable` false and the reason "Implicit
    /// fallback when no applicable policy decides the request."
    pub fn is_fallback(&self) -> bool {
        self.id == "default-deny-all"
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct HttpTarget {
    pub host: String,
    pub path: String,
    #[serde(default)]
    pub query: Vec<QueryMatch>,
}

/// A query parameter an HTTP rule requires.
#[derive(Debug, Clone, Deserialize)]
pub struct QueryMatch {
    pub name: String,
    #[serde(default)]
    pub value_pattern: String,
}

/// One of `sbx policy approval ls --json`: something the proxy refused for
/// want of a rule, waiting to be allowed or dismissed.
///
/// The only place v0.50 names the request it refused. Its log counts by host,
/// so `GET example.com:443/a` and `POST example.com:443/b` are one row there;
/// here each method and path is one approval, titled
/// `GET example.com:443/a`, with the query left off. A connection refused
/// before any request was made is titled `example.com:443`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Approval {
    pub id: String,
    #[serde(default)]
    pub sandbox_name: String,
    pub title: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Deserialize)]
struct RuleListing {
    #[serde(default)]
    rules: Vec<Rule>,
}

/// One line of `sbx policy log NAME --json`: every decision about one host
/// under one rule since the daemon started, counted rather than listed.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct LogEntry {
    pub host: String,
    #[serde(default, alias = "sandbox_id")]
    pub vm_name: String,
    /// `forward` for a client that used the proxy, `transparent` for one that
    /// did not, `network` for a DNS lookup.
    #[serde(default)]
    pub proxy_type: String,
    /// The rule that decided, or for a refusal the operation nobody allowed,
    /// which for an HTTP request names its method and path.
    #[serde(default)]
    pub rule: String,
    #[serde(default, alias = "first_seen")]
    pub since: String,
    #[serde(default)]
    pub last_seen: String,
    #[serde(default, alias = "count")]
    pub count_since: u64,
    #[serde(default)]
    pub reason: Option<String>,
}

/// The two halves of `sbx policy log NAME --json`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PolicyLog {
    #[serde(default, alias = "blocked")]
    pub blocked_hosts: Vec<LogEntry>,
    #[serde(default, alias = "allowed")]
    pub allowed_hosts: Vec<LogEntry>,
}

/// A published port, from `sbx port ls NAME --json`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Port {
    pub host_ip: String,
    pub host_port: u16,
    pub sandbox_port: u16,
    pub protocol: String,
}

/// A custom secret, from `sbx secret ls --json`. The value is masked.
#[derive(Debug, Clone, Deserialize)]
pub struct CustomSecret {
    /// `global`, or the name of the one sandbox it is for.
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub env: String,
    pub placeholder: String,
}

#[derive(Deserialize)]
struct SecretListing {
    #[serde(default)]
    custom_secrets: Vec<CustomSecret>,
}

/// Where a secret's value comes from. Never the value itself: the runtime
/// resolves either of these on the host, so hura never holds a credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretSource {
    /// A host command whose stdout is the value.
    Command(String),
    /// A 1Password `op://` reference or an AWS Secrets Manager ARN.
    Ref(String),
}

/// A custom secret for one sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretSpec {
    pub sandbox: String,
    /// The hosts whose request headers get the value in place of the
    /// placeholder.
    pub hosts: Vec<String>,
    /// The variable the placeholder is put in, for sandboxes made after it.
    pub env: String,
    pub source: SecretSource,
    /// The placeholder's shape, with `{rand}` for its random part. `None`
    /// leaves the runtime's own, `sbx-cs-` and twenty characters.
    pub placeholder: Option<String>,
    /// How long the runtime keeps a resolved value before running the source
    /// again, as a duration it reads (`30m`). `None` leaves its default,
    /// `on-demand`. A value that expires on its own, like an Entra access
    /// token, needs one shorter than its lifetime.
    pub refresh: Option<String>,
}

impl SecretSpec {
    fn args(&self) -> Vec<String> {
        let mut out: Vec<String> = [
            "secret",
            "set-custom",
            "--sandbox",
            &self.sandbox,
            "--env",
            &self.env,
        ]
        .map(String::from)
        .to_vec();
        for h in &self.hosts {
            out.push("--host".into());
            out.push(h.clone());
        }
        match &self.source {
            SecretSource::Command(c) => {
                out.push("--command".into());
                out.push(c.clone());
            }
            SecretSource::Ref(r) => {
                out.push("--ref".into());
                out.push(r.clone());
            }
        }
        if let Some(p) = &self.placeholder {
            out.push("--placeholder".into());
            out.push(p.clone());
        }
        if let Some(r) = &self.refresh {
            out.push("--refresh".into());
            out.push(r.clone());
        }
        out
    }
}

/// An image in the sandbox runtime's own store, from `sbx template ls --json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Template {
    /// The image id: shortened to twelve characters, the prefix of the id
    /// Docker reports for the same image, up to v0.50, and since then whole,
    /// `sha256:` and all.
    pub id: String,
    pub repository: String,
    pub tag: String,
    #[serde(default)]
    pub flavor: Option<String>,
}

/// `sbx version --json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Version {
    pub client: ClientVersion,
    #[serde(default)]
    pub server: Option<ServerVersion>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClientVersion {
    pub version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerVersion {
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub version: String,
}

/// Everything hura asks of Docker Sandboxes.
pub trait Sbx {
    fn version(&self) -> Result<Version>;

    /// Make a sandbox. It is running when this returns.
    fn create(&self, opts: &CreateOpts) -> Result<()>;

    /// Keep a sandbox running after its sessions end, permanently.
    ///
    /// Without this a sandbox stops itself thirty seconds after the last
    /// `exec` disconnects, which takes an agent running in tmux with it.
    fn detach(&self, name: &str) -> Result<()>;

    fn list(&self) -> Result<Vec<Sandbox>>;

    /// Run a command with no stdin. Starts the sandbox if it is stopped.
    fn exec(&self, name: &str, argv: &[&str]) -> Result<ExecOutput>;

    /// Run a command with `input` on its stdin, for payloads too big for an
    /// argument.
    fn exec_stdin(&self, name: &str, argv: &[&str], input: &[u8]) -> Result<ExecOutput>;

    /// The argv for an interactive exec that owns a terminal. Built, not run,
    /// so whoever runs it sets [`NO_TELEMETRY`].
    fn interactive_argv(&self, name: &str, argv: &[&str]) -> Vec<String>;

    fn remove(&self, name: &str) -> Result<()>;

    /// Stop a sandbox, keeping it: its disk is there when [`Sbx::detach`]
    /// starts it again. An `exec` would start it too, but not detached, so it
    /// would stop itself again thirty seconds after.
    fn stop(&self, name: &str) -> Result<()>;

    /// Every rule that applies to the sandbox, global ones included.
    fn rules(&self, name: &str) -> Result<Vec<Rule>>;

    /// Add a rule to one sandbox, returning its id.
    fn add_rule(&self, sandbox: &str, rule: &RuleSpec) -> Result<String>;

    fn remove_rule(&self, sandbox: &str, id: &str) -> Result<()>;

    fn log(&self, name: &str) -> Result<PolicyLog>;

    /// The approvals waiting on one sandbox. None from a runtime that has no
    /// such thing, which before v0.50 is every one.
    fn approvals(&self, _name: &str) -> Result<Vec<Approval>> {
        Ok(Vec::new())
    }

    fn ports(&self, name: &str) -> Result<Vec<Port>>;

    /// Publish a port inside the sandbox on an ephemeral loopback port here.
    fn publish(&self, name: &str, sandbox_port: u16) -> Result<Port>;

    fn unpublish(&self, name: &str, port: &Port) -> Result<()>;

    fn secrets(&self) -> Result<Vec<CustomSecret>>;

    /// Make a sandbox-scoped secret, returning its placeholder.
    fn add_secret(&self, spec: &SecretSpec) -> Result<String>;

    /// Remove a custom secret. `sandbox` is required for a sandbox-scoped one:
    /// without it the CLI reports success and leaves the secret in place.
    fn remove_secret(&self, sandbox: Option<&str>, placeholder: &str) -> Result<()>;

    fn templates(&self) -> Result<Vec<Template>>;

    /// Load a `docker save` archive into the runtime's image store.
    fn load_template(&self, archive: &Path) -> Result<()>;

    /// Remove an image from the runtime's image store, by tag.
    fn remove_template(&self, tag: &str) -> Result<()>;
}

/// [`Sbx`] backed by the CLI.
#[derive(Debug, Clone)]
pub struct CliClient {
    bin: PathBuf,
}

impl Default for CliClient {
    fn default() -> Self {
        CliClient { bin: locate() }
    }
}

/// Where the CLI is when nobody has said.
///
/// `PATH` first, then where its own installer puts it. The second matters more
/// than it looks: a systemd user service starts with a `PATH` of
/// `/usr/local/bin:/usr/bin`, and the tarball installs to `~/.docker/sbx/bin`.
/// On Windows the per-user MSI installs to
/// `%LOCALAPPDATA%\DockerSandboxes\bin` and the machine-wide one to
/// `%ProgramFiles%\DockerSandboxes\bin`; a scheduled task's `PATH` may have
/// neither, since the installer adds them to a `PATH` read at logon.
pub fn locate() -> PathBuf {
    let exe = format!("sbx{}", std::env::consts::EXE_SUFFIX);
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(&exe);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    for candidate in installed_at(&|name| std::env::var_os(name)) {
        if candidate.join(&exe).is_file() {
            return candidate.join(&exe);
        }
    }
    PathBuf::from(exe)
}

/// The directories the runtime's own installers put the CLI in, for this
/// platform.
fn installed_at(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Vec<PathBuf> {
    let dir = |var: &str, rel: &[&str]| {
        env(var)
            .filter(|v| !v.is_empty())
            .map(|v| rel.iter().fold(PathBuf::from(v), |p, r| p.join(r)))
    };
    if cfg!(windows) {
        [
            dir("LOCALAPPDATA", &["DockerSandboxes", "bin"]),
            dir("ProgramFiles", &["DockerSandboxes", "bin"]),
        ]
        .into_iter()
        .flatten()
        .collect()
    } else {
        dir("HOME", &[".docker", "sbx", "bin"])
            .into_iter()
            .collect()
    }
}

/// The variables the CLI reads its state directories from.
///
/// Unset on every call, so the CLI always finds the user's own store and
/// daemon. An `hurad` run with these pointed somewhere private, which is how a
/// development server is kept apart from the real one, would otherwise start a
/// second daemon with an empty store and no sign-in.
const STATE_VARS: [&str; 4] = [
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
];

/// Set on every call, and on every interactive exec hura spawns from
/// [`Sbx::interactive_argv`].
///
/// From v0.54 the CLI prints its answer and then waits on its analytics queue
/// before it exits. Every call adds to that queue, and a server runs the CLI
/// several times a second, so on one machine it held about 2,500 events and
/// each call took about 14 s to return: `ls` answered in 0.07 s and exited at
/// 14.2 s. That was every poll, every exec and every forward, and a chat's
/// forward gave up at its 20 s limit. With this set the same `ls` returned in
/// 0.07 s, and once nothing more was added the queue drained.
pub const NO_TELEMETRY: (&str, &str) = ("SBX_NO_TELEMETRY", "1");

impl CliClient {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_bin(mut self, bin: impl Into<PathBuf>) -> Self {
        self.bin = bin.into();
        self
    }

    pub fn bin(&self) -> &Path {
        &self.bin
    }

    fn command<I, S>(&self, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = Command::new(&self.bin);
        for var in STATE_VARS {
            cmd.env_remove(var);
        }
        cmd.env(NO_TELEMETRY.0, NO_TELEMETRY.1);
        cmd.args(args);
        // No console window per call on Windows, which a server with no console
        // of its own would otherwise flash up for every `sbx` it runs.
        // `CREATE_NO_WINDOW`; the crate stands alone, so the flag is spelled
        // out rather than shared with `hura_core::host`.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            cmd.creation_flags(0x0800_0000);
        }
        cmd
    }

    /// Run the CLI and capture both streams without judging the exit code,
    /// because `exec` legitimately returns non-zero.
    fn run<I, S>(&self, args: I, input: Option<&[u8]>) -> Result<ExecOutput>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = self.command(args);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        // Never the caller's stdin: an `exec` left holding a terminal or a pipe
        // waits on it, and a background caller then never sees it return.
        cmd.stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        let spawn = |source| Error::Spawn {
            bin: self.bin.display().to_string(),
            source,
        };
        let mut child = cmd.spawn().map_err(spawn)?;
        if let Some(bytes) = input {
            let mut stdin = child.stdin.take().expect("stdin was piped");
            // A command that exits without reading its input closes the pipe,
            // and what it printed is the answer worth returning, so a broken
            // pipe here is not an error.
            let _ = stdin.write_all(bytes);
        }
        let out = child.wait_with_output().map_err(spawn)?;
        Ok(ExecOutput {
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            // A signalled process reports no code; -1 keeps this infallible
            // and is never a real exit status.
            exit_code: out.status.code().unwrap_or(-1),
        })
    }

    /// Run the CLI and require success.
    ///
    /// `subject` is the sandbox the call is about, so a refusal that says it
    /// is missing becomes [`Error::NotFound`] rather than a generic failure.
    fn run_checked(&self, args: &[String], subject: Option<&str>) -> Result<ExecOutput> {
        let out = self.run(args, None)?;
        if out.ok() {
            return Ok(out);
        }
        Err(refusal(args, subject, &out))
    }

    fn json<T: serde::de::DeserializeOwned>(
        &self,
        args: &[String],
        subject: Option<&str>,
    ) -> Result<T> {
        let out = self.run_checked(args, subject)?;
        serde_json::from_str(&out.stdout).map_err(|source| Error::Parse {
            args: args.join(" "),
            source,
        })
    }

    /// `sbx port SUB NAME [SPEC]`, or where there is no `port`, before
    /// v0.54.0, `sbx ports NAME` with the same request as a flag. `ls` has
    /// none, and `publish` and `unpublish` are spelt as their own flags.
    fn port(&self, sub: &str, name: &str, spec: Option<&str>) -> Result<ExecOutput> {
        let mut args = strings(&["port", sub, name]);
        args.extend(spec.map(str::to_string));
        if sub == "ls" {
            args.push("--json".into());
        }
        let out = self.run(&args, None)?;
        if out.ok() {
            return Ok(out);
        }
        if !legacy_ports(&out) {
            return Err(refusal(&args, Some(name), &out));
        }
        let mut legacy = strings(&["ports", name]);
        match spec {
            Some(spec) => legacy.extend([format!("--{sub}"), spec.to_string()]),
            None => legacy.push("--json".into()),
        }
        self.run_checked(&legacy, Some(name))
    }

    /// `sbx port publish NAME SPEC`, and the port it says it published.
    fn publish_spec(&self, name: &str, sandbox_port: u16, spec: &str) -> Result<Port> {
        let out = self.port("publish", name, Some(spec))?;
        published(&out.stdout, sandbox_port).ok_or_else(|| Error::Unexpected {
            args: format!("port publish {name} {spec}"),
            said: out.stdout.trim().to_string(),
        })
    }

    /// A listing, in either version's shape; see [`listing`].
    fn list_of<T: serde::de::DeserializeOwned>(
        &self,
        args: &[String],
        key: &str,
    ) -> Result<Vec<T>> {
        let out = self.run_checked(args, None)?;
        listing(&out.stdout, key).map_err(|source| Error::Parse {
            args: args.join(" "),
            source,
        })
    }
}

/// What a failed call means, from what it said.
fn refusal(args: &[String], subject: Option<&str>, out: &ExecOutput) -> Error {
    let said = out
        .stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("try:"))
        .map(|l| l.strip_prefix("error: ").unwrap_or(l))
        .collect::<Vec<_>>()
        .join(" ");
    // Matched on the sandbox's own name in the message, not on `not found`
    // alone, which is also what the CLI says about a template or a secret. A
    // missing template read as a missing sandbox would report a failed create
    // as a sandbox already gone.
    if let Some(name) = subject
        && said.contains(&format!("sandbox '{name}' not found"))
    {
        return Error::NotFound(name.to_string());
    }
    Error::Cli {
        args: args.join(" "),
        code: out.exit_code,
        stderr: said,
    }
}

/// Whether a CLI refused `port` for not knowing it, which is what one older
/// than v0.54.0 says: `error: sbx: unknown command: sbx port` from v0.50.1.
fn legacy_ports(out: &ExecOutput) -> bool {
    !out.ok() && out.stdout.is_empty() && out.stderr.contains("unknown command")
}

/// One line of `sbx diagnose --json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Diagnosis {
    pub name: String,
    /// `pass`, `warn`, `fail` or `skip`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Deserialize)]
struct Diagnoses {
    #[serde(default)]
    checks: Vec<Diagnosis>,
}

impl CliClient {
    /// The runtime's own health checks: its daemon, sign-in, virtualization
    /// and storage. A few seconds, so only for `hurad doctor`.
    pub fn diagnose(&self) -> Result<Vec<Diagnosis>> {
        let args = strings(&["diagnose", "--json"]);
        // Exits non-zero when a check fails, which is an answer, not an error.
        let out = self.run(&args, None)?;
        let parsed: Diagnoses =
            serde_json::from_str(&out.stdout).map_err(|source| Error::Parse {
                args: args.join(" "),
                source,
            })?;
        Ok(parsed.checks)
    }

    /// Every rule the runtime has, the global ones and every sandbox's.
    pub fn all_rules(&self) -> Result<Vec<Rule>> {
        let listing: RuleListing =
            self.json(&strings(&["policy", "ls", "--wide", "--json"]), None)?;
        Ok(listing.rules)
    }
}

/// The id out of `Rule added to policy local (scope: sandbox:NAME): ID (...)`,
/// `Added rule ID to policy local (...)` since v0.48.0, or, for a rule an
/// existing one already covers, out of
/// `Already covered in policy local (...): HOST [tcp] (by rule "ID")`, which is
/// the CLI's answer to adding it again, with exit status 0.
fn rule_id(said: &str) -> Option<String> {
    if let Some(line) = said.lines().find(|l| l.starts_with("Rule added")) {
        let (_, rest) = line.split_once("): ")?;
        let id = rest.split_whitespace().next()?;
        return Some(id.to_string());
    }
    if let Some(line) = said.lines().find(|l| l.starts_with("Added rule ")) {
        let id = line.split_whitespace().nth(2)?;
        return Some(id.to_string());
    }
    let line = said.lines().find(|l| l.starts_with("Already covered"))?;
    let quoted = line.split("by rule \"").nth(1)?;
    Some(quoted.split('"').next()?.to_string())
}

/// The placeholder out of `Saved custom secret placeholder "PH" for ...`, or
/// `Saved custom secret PH for ...` since v0.48.0.
fn placeholder(said: &str) -> Option<String> {
    if let Some(line) = said
        .lines()
        .find(|l| l.starts_with("Saved custom secret placeholder"))
    {
        let start = line.find('"')? + 1;
        let len = line[start..].find('"')?;
        return Some(line[start..start + len].to_string());
    }
    let line = said
        .lines()
        .find(|l| l.starts_with("Saved custom secret "))?;
    Some(line.split_whitespace().nth(3)?.to_string())
}

/// The host port out of `Published 127.0.0.1:44620 -> 8080/tcp4`.
fn published(said: &str, sandbox_port: u16) -> Option<Port> {
    let line = said.lines().find(|l| l.starts_with("Published "))?;
    let mut words = line.split_whitespace().skip(1);
    let (ip, host_port) = words.next()?.rsplit_once(':')?;
    words.next()?;
    let (inside, protocol) = words.next()?.split_once('/')?;
    if inside.parse::<u16>().ok()? != sandbox_port {
        return None;
    }
    Some(Port {
        host_ip: ip.trim_matches(['[', ']']).to_string(),
        host_port: host_port.parse().ok()?,
        sandbox_port,
        protocol: protocol.to_string(),
    })
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_string()).collect()
}

impl Sbx for CliClient {
    fn version(&self) -> Result<Version> {
        self.json(&strings(&["version", "--json"]), None)
    }

    fn create(&self, opts: &CreateOpts) -> Result<()> {
        self.run_checked(&opts.args(), None)?;
        Ok(())
    }

    fn detach(&self, name: &str) -> Result<()> {
        self.run_checked(&strings(&["run", "-d", "--name", name]), Some(name))?;
        Ok(())
    }

    fn list(&self) -> Result<Vec<Sandbox>> {
        let all: Vec<RawSandbox> = self.list_of(&strings(&["ls", "--json"]), "sandboxes")?;
        Ok(all.into_iter().map(Sandbox::from).collect())
    }

    fn exec(&self, name: &str, argv: &[&str]) -> Result<ExecOutput> {
        let mut args = strings(&["exec", name]);
        args.extend(argv.iter().map(|a| (*a).to_string()));
        let out = self.run(&args, None)?;
        // The command's own failures come back as its exit code; only the
        // CLI's refusal to run it at all is an error here.
        if !out.ok()
            && out.stdout.is_empty()
            && out.stderr.contains(&format!("sandbox '{name}' not found"))
        {
            return Err(Error::NotFound(name.to_string()));
        }
        Ok(out)
    }

    fn exec_stdin(&self, name: &str, argv: &[&str], input: &[u8]) -> Result<ExecOutput> {
        let mut args = strings(&["exec", "--interactive", name]);
        args.extend(argv.iter().map(|a| (*a).to_string()));
        let out = self.run(&args, Some(input))?;
        if !out.ok()
            && out.stdout.is_empty()
            && out.stderr.contains(&format!("sandbox '{name}' not found"))
        {
            return Err(Error::NotFound(name.to_string()));
        }
        Ok(out)
    }

    fn interactive_argv(&self, name: &str, argv: &[&str]) -> Vec<String> {
        let mut out = vec![self.bin.display().to_string()];
        out.extend(["exec", "--interactive", "--tty", name].map(String::from));
        out.extend(argv.iter().map(|a| (*a).to_string()));
        out
    }

    fn remove(&self, name: &str) -> Result<()> {
        self.run_checked(&strings(&["rm", "--force", name]), Some(name))?;
        Ok(())
    }

    fn stop(&self, name: &str) -> Result<()> {
        self.run_checked(&strings(&["stop", name]), Some(name))?;
        Ok(())
    }

    fn rules(&self, name: &str) -> Result<Vec<Rule>> {
        let listing: RuleListing = self.json(
            &strings(&["policy", "ls", name, "--wide", "--json"]),
            Some(name),
        )?;
        Ok(listing.rules)
    }

    fn add_rule(&self, sandbox: &str, rule: &RuleSpec) -> Result<String> {
        let args = rule.args(sandbox);
        let out = self.run_checked(&args, Some(sandbox))?;
        rule_id(&out.stdout).ok_or_else(|| Error::Unexpected {
            args: args.join(" "),
            said: out.stdout.trim().to_string(),
        })
    }

    fn remove_rule(&self, sandbox: &str, id: &str) -> Result<()> {
        self.run_checked(
            &strings(&[
                "policy",
                "rm",
                "network",
                "--sandbox",
                sandbox,
                "--id",
                id,
                "--force",
            ]),
            Some(sandbox),
        )?;
        Ok(())
    }

    fn log(&self, name: &str) -> Result<PolicyLog> {
        self.json(&strings(&["policy", "log", name, "--json"]), Some(name))
    }

    fn approvals(&self, name: &str) -> Result<Vec<Approval>> {
        // Every sandbox's at once; there is no asking for one.
        let all: Vec<Approval> = self.list_of(
            &strings(&["policy", "approval", "ls", "--json"]),
            "approvals",
        )?;
        Ok(all.into_iter().filter(|a| a.sandbox_name == name).collect())
    }

    fn ports(&self, name: &str) -> Result<Vec<Port>> {
        let out = self.port("ls", name, None)?;
        serde_json::from_str(&out.stdout).map_err(|source| Error::Parse {
            args: format!("port ls {name} --json"),
            source,
        })
    }

    /// Publish on a host port the runtime picks, or, where it cannot pick one,
    /// on one this machine does.
    ///
    /// On Windows (v0.54.0) the runtime refuses every port it would choose
    /// with "could not allocate a host port", while publishing on a port it is
    /// told succeeds. Measured. A port the system hands out on loopback is
    /// then given to it outright: free when asked, which is as much as the
    /// runtime's own pick could promise.
    fn publish(&self, name: &str, sandbox_port: u16) -> Result<Port> {
        match self.publish_spec(name, sandbox_port, &sandbox_port.to_string()) {
            Err(e) if e.to_string().contains("could not allocate a host port") => {
                let free = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                    .and_then(|l| l.local_addr())
                    .map_err(|source| Error::Spawn {
                        bin: "a free loopback port".to_string(),
                        source,
                    })?
                    .port();
                self.publish_spec(
                    name,
                    sandbox_port,
                    &format!("127.0.0.1:{free}:{sandbox_port}"),
                )
            }
            other => other,
        }
    }

    fn unpublish(&self, name: &str, port: &Port) -> Result<()> {
        let spec = format!(
            "{}:{}:{}/{}",
            port.host_ip, port.host_port, port.sandbox_port, port.protocol
        );
        self.port("unpublish", name, Some(&spec))?;
        Ok(())
    }

    fn secrets(&self) -> Result<Vec<CustomSecret>> {
        let listing: SecretListing = self.json(&strings(&["secret", "ls", "--json"]), None)?;
        Ok(listing.custom_secrets)
    }

    fn add_secret(&self, spec: &SecretSpec) -> Result<String> {
        let args = spec.args();
        let out = self.run_checked(&args, Some(&spec.sandbox))?;
        placeholder(&out.stdout).ok_or_else(|| Error::Unexpected {
            args: args.join(" "),
            said: out.stdout.trim().to_string(),
        })
    }

    fn remove_secret(&self, sandbox: Option<&str>, placeholder: &str) -> Result<()> {
        let mut args = strings(&["secret", "rm", "--placeholder", placeholder, "--force"]);
        if let Some(sb) = sandbox {
            args.extend(strings(&["--sandbox", sb]));
        }
        self.run_checked(&args, sandbox)?;
        Ok(())
    }

    fn templates(&self) -> Result<Vec<Template>> {
        self.list_of(&strings(&["template", "ls", "--json"]), "images")
    }

    fn load_template(&self, archive: &Path) -> Result<()> {
        let path = archive.display().to_string();
        self.run_checked(&strings(&["template", "load", &path]), None)?;
        Ok(())
    }

    fn remove_template(&self, tag: &str) -> Result<()> {
        // `--force`: without a terminal to confirm on, it refuses otherwise.
        self.run_checked(&strings(&["template", "rm", "--force", tag]), None)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installers_directories_are_where_the_cli_is_looked_for() {
        let env = |name: &str| {
            [
                ("HOME", "/home/u"),
                ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
                ("ProgramFiles", r"C:\Program Files"),
            ]
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| std::ffi::OsString::from(v))
        };
        let dirs = installed_at(&env);
        if cfg!(windows) {
            assert_eq!(
                dirs,
                [
                    PathBuf::from(r"C:\Users\u\AppData\Local")
                        .join("DockerSandboxes")
                        .join("bin"),
                    PathBuf::from(r"C:\Program Files")
                        .join("DockerSandboxes")
                        .join("bin"),
                ]
            );
        } else {
            assert_eq!(dirs, [PathBuf::from("/home/u/.docker/sbx/bin")]);
        }
    }

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    #[test]
    fn reads_the_sandbox_listing() {
        for (file, n) in [("ls.json", 2), ("v0.50/ls.json", 1), ("v0.54/ls.json", 2)] {
            let all: Vec<RawSandbox> = listing(&fixture(file), "sandboxes").unwrap();
            let all: Vec<Sandbox> = all.into_iter().map(Sandbox::from).collect();
            assert_eq!(all.len(), n, "{file}");
            assert!(all.iter().all(|s| s.name.starts_with("hura-")));
            assert!(all.iter().all(|s| !s.id.is_empty()));
        }
    }

    #[test]
    fn statuses_it_does_not_know_are_kept_as_themselves() {
        assert_eq!(Status::from("running"), Status::Running);
        assert_eq!(Status::from("stopped"), Status::Stopped);
        assert_eq!(
            Status::from("hibernating"),
            Status::Other("hibernating".into())
        );
        assert_eq!(Status::from("hibernating").to_string(), "hibernating");
    }

    #[test]
    fn reads_rules_of_both_kinds() {
        let listing: RuleListing = serde_json::from_str(&fixture("policy-ls.json")).unwrap();
        let http = listing
            .rules
            .iter()
            .find(|r| r.resource_type == "http" && r.decision == Decision::Deny)
            .expect("the path-level deny");
        assert_eq!(http.methods, ["POST"]);
        assert_eq!(http.http_targets[0].path, "/**/git-receive-pack");
        assert!(http.is_scoped() && http.is_network());

        // A sandbox's listing carries the global filesystem rules but not the
        // global network fallback (`default-deny-all`), which only the
        // unscoped `policy ls` shows.
        let global = listing
            .rules
            .iter()
            .find(|r| r.id == "default-fs-read-allow-all")
            .expect("a global rule");
        assert!(!global.is_scoped() && !global.is_network());
        assert!(!listing.rules.iter().any(|r| r.id == "default-deny-all"));

        // Since v0.51 the fallback is in a sandbox's listing too, as a global
        // deny of everything that is not one.
        let listing: RuleListing = serde_json::from_str(&fixture("v0.54/policy-ls.json")).unwrap();
        let fallback: Vec<&Rule> = listing.rules.iter().filter(|r| r.is_fallback()).collect();
        assert_eq!(fallback.len(), 1);
        assert!(!fallback[0].is_scoped() && fallback[0].is_network());
        assert_eq!(fallback[0].decision, Decision::Deny);
        assert_eq!(fallback[0].resources, ["**"]);
        let watch = listing
            .rules
            .iter()
            .find(|r| r.resource_type == "http")
            .expect("the watch");
        assert!(watch.is_scoped() && !watch.is_fallback());
        assert_eq!(watch.http_targets[0].query[0].name, "hura-watch");
        assert!(
            listing
                .rules
                .iter()
                .filter(|r| r.is_scoped())
                .all(|r| r.decision == Decision::Allow)
        );
    }

    #[test]
    fn reads_the_decision_log() {
        let log: PolicyLog = serde_json::from_str(&fixture("policy-log.json")).unwrap();
        assert!(!log.blocked_hosts.is_empty() && !log.allowed_hosts.is_empty());
        let refused = log
            .blocked_hosts
            .iter()
            .find(|e| e.host == "example.com:443")
            .unwrap();
        assert_eq!(refused.proxy_type, "forward");
        assert!(refused.count_since >= 1);
        assert!(refused.reason.as_deref().unwrap().contains("default deny"));

        let log: PolicyLog = serde_json::from_str(&fixture("v0.50/policy-log.json")).unwrap();
        let refused = log
            .blocked_hosts
            .iter()
            .find(|e| e.host == "github.com:443")
            .unwrap();
        assert_eq!(refused.vm_name, "hura-probe");
        assert_eq!(refused.count_since, 1);
        assert!(refused.since.starts_with("2026-"));
        assert!(refused.reason.as_deref().unwrap().contains("default deny"));
        assert!(
            log.allowed_hosts
                .iter()
                .any(|e| e.host == "example.com:443")
        );

        // v0.54 calls an allowed connection `forward-bypass`.
        let log: PolicyLog = serde_json::from_str(&fixture("v0.54/policy-log.json")).unwrap();
        let refused = log
            .blocked_hosts
            .iter()
            .find(|e| e.host == "github.com:443")
            .unwrap();
        assert_eq!(refused.vm_name, "hura-probe54");
        assert_eq!(refused.count_since, 1);
        assert!(refused.reason.as_deref().unwrap().contains("default deny"));
        let allowed = log
            .allowed_hosts
            .iter()
            .find(|e| e.host == "example.com:443")
            .unwrap();
        assert_eq!(allowed.proxy_type, "forward-bypass");
    }

    #[test]
    fn an_approval_names_the_request_it_waits_on() {
        let all: Vec<Approval> = listing(&fixture("v0.50/approvals.json"), "approvals").unwrap();
        let titles: Vec<&str> = all.iter().map(|a| a.title.as_str()).collect();
        assert!(titles.contains(&"GET example.edu:443/same"), "{titles:?}");
        assert!(titles.contains(&"cli.github.com:443"), "{titles:?}");
        assert!(all.iter().all(|a| a.sandbox_name == "hura-pathprobe"));
        assert!(all.iter().all(|a| a.created_at.starts_with("2026-")));
        let all: Vec<Approval> = listing(&fixture("v0.54/approvals.json"), "approvals").unwrap();
        let titles: Vec<&str> = all.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "github.com:443",
                "GET example.edu:443/same",
                "POST example.edu:443/other"
            ]
        );
        assert!(all.iter().all(|a| a.sandbox_name == "hura-probe54"));
        let none: Vec<Approval> = listing("null", "approvals").unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn reads_ports_secrets_templates_and_the_version() {
        let ports: Vec<Port> = serde_json::from_str(&fixture("ports.json")).unwrap();
        assert!(ports.iter().all(|p| p.host_ip == "127.0.0.1"));

        let secrets: SecretListing = serde_json::from_str(&fixture("secret-ls.json")).unwrap();
        assert!(secrets.custom_secrets[0].placeholder.starts_with("sbx-cs-"));

        let templates: Vec<Template> = listing(&fixture("template-ls.json"), "images").unwrap();
        assert!(templates.iter().any(|t| t.tag == "shell-docker"));
        assert!(templates.iter().all(|t| t.id.len() == 12));
        let templates: Vec<Template> =
            listing(&fixture("v0.50/template-ls.json"), "images").unwrap();
        assert!(templates.iter().any(|t| t.tag == "latest"));
        assert!(templates.iter().all(|t| t.id.len() == 12));

        let version: Version = serde_json::from_str(&fixture("version.json")).unwrap();
        assert_eq!(version.client.version, "v0.47.0");
        assert_eq!(version.server.unwrap().state, "running");
        let version: Version = serde_json::from_str(&fixture("v0.50/version.json")).unwrap();
        assert_eq!(version.client.version, "v0.50.1");

        let ports: Vec<Port> = serde_json::from_str(&fixture("v0.54/port-ls.json")).unwrap();
        assert_eq!(
            ports,
            [Port {
                host_ip: "127.0.0.1".into(),
                host_port: 54175,
                sandbox_port: 8080,
                protocol: "tcp4".into(),
            }]
        );
        let templates: Vec<Template> =
            listing(&fixture("v0.54/template-ls.json"), "images").unwrap();
        assert!(templates.iter().any(|t| t.tag == "node-rust"));
        assert!(templates.iter().all(|t| t.id.starts_with("sha256:")));
        let version: Version = serde_json::from_str(&fixture("v0.54/version.json")).unwrap();
        assert_eq!(version.client.version, "v0.54.0");
        assert_eq!(version.server.unwrap().version, "v0.54.0");
    }

    /// `port` is tried first and `ports` only after a CLI that has no `port`
    /// says so; anything else it says about a port is its answer.
    #[test]
    fn only_a_cli_without_port_is_asked_with_ports() {
        let old = ExecOutput {
            stdout: String::new(),
            stderr: "error: sbx: unknown command: sbx port\n  try: sbx --help\n".into(),
            exit_code: 1,
        };
        assert!(legacy_ports(&old));
        let gone = ExecOutput {
            stderr: "error: sandbox 'hura-nope' not found\n  try: sbx ls\n".into(),
            ..old.clone()
        };
        assert!(!legacy_ports(&gone));
        let fine = ExecOutput {
            stdout: "Published 127.0.0.1:54177 -> 9090/tcp4\n".into(),
            stderr: String::new(),
            exit_code: 0,
        };
        assert!(!legacy_ports(&fine));
    }

    #[test]
    fn a_missing_sandbox_is_told_apart_from_a_missing_anything_else() {
        let gone = ExecOutput {
            stdout: String::new(),
            stderr: "error: sandbox 'hura-nope' not found\n  try: sbx ls\n".into(),
            exit_code: 1,
        };
        let args = strings(&["rm", "--force", "hura-nope"]);
        assert!(matches!(
            refusal(&args, Some("hura-nope"), &gone),
            Error::NotFound(n) if n == "hura-nope"
        ));

        let no_image = ExecOutput {
            stderr: "error: template 'hura-sandbox:x' not found\n".into(),
            ..gone.clone()
        };
        match refusal(&args, Some("hura-nope"), &no_image) {
            Error::Cli { stderr, .. } => assert_eq!(stderr, "template 'hura-sandbox:x' not found"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_ids_and_ports_the_cli_prints_are_read_back() {
        assert_eq!(
            rule_id(
                "Rule added to policy local (scope: sandbox:hura-spike-a): \
                 fda93cfc-bbad-44bc-8e45-f29978e9a5a5 (github.com [tcp])\n"
            )
            .as_deref(),
            Some("fda93cfc-bbad-44bc-8e45-f29978e9a5a5")
        );
        assert_eq!(rule_id("nothing useful"), None);
        assert_eq!(
            rule_id(
                "Already covered in policy local (scope: sandbox:hura-e2e-claude): \
                 api.github.com:443 [tcp] (by rule \"1a7788f6-913b-4458-8943-166d7a81575f\")\n"
            )
            .as_deref(),
            Some("1a7788f6-913b-4458-8943-166d7a81575f")
        );
        assert_eq!(
            rule_id(
                "Added rule c774f1f4-20dd-4a30-a806-0d67b4baa1fc to policy local \
                 (scope: sandbox:hura-probe): example.com [tcp]\n"
            )
            .as_deref(),
            Some("c774f1f4-20dd-4a30-a806-0d67b4baa1fc")
        );

        assert_eq!(
            placeholder(
                "Saved custom secret placeholder \"sbx-cs-TCmF6pXIfgZAPSQP\" for target \
                 \"httpbin.org\" env \"HURA_TEST_TOKEN\" in scope \"hura-spike-a\"\n\
                 Generated placeholder: sbx-cs-TCmF6pXIfgZAPSQP\n"
            )
            .as_deref(),
            Some("sbx-cs-TCmF6pXIfgZAPSQP")
        );
        assert_eq!(
            placeholder(
                "Applied secret updates to sandbox hura-probe\n\
                 Saved custom secret hura-cs-Igz6mplfW5dTRoZK for target httpbin.org env \
                 HURA_PROBE (hura-probe)\n"
            )
            .as_deref(),
            Some("hura-cs-Igz6mplfW5dTRoZK")
        );

        assert_eq!(
            published("Published 127.0.0.1:44620 -> 8080/tcp4\n", 8080),
            Some(Port {
                host_ip: "127.0.0.1".into(),
                host_port: 44620,
                sandbox_port: 8080,
                protocol: "tcp4".into(),
            })
        );
        assert_eq!(
            published("Published 127.0.0.1:44620 -> 8081/tcp4\n", 8080),
            None
        );
    }

    #[test]
    fn the_commands_it_builds() {
        let create = CreateOpts {
            name: "hura-a".into(),
            template: "hura-sandbox:latest".into(),
            cpus: Some(4),
            memory: Some("8g".into()),
            env: vec![("GITHUB_TOKEN".into(), "hura-cs-x".into())],
        };
        assert_eq!(
            create.args().join(" "),
            "create shell --name hura-a --template hura-sandbox:latest --pull never \
             --skills off --cpus 4 --memory 8g --env GITHUB_TOKEN=hura-cs-x"
        );

        let rule = RuleSpec {
            decision: Decision::Allow,
            resources: vec!["github.com".into()],
            methods: vec!["GET".into(), "POST".into()],
            path: Some("/**/info/refs*".into()),
            query: Vec::new(),
        };
        assert_eq!(
            rule.args("hura-a").join(" "),
            "policy allow network --sandbox hura-a --method GET,POST --path /**/info/refs* github.com"
        );

        let watch = RuleSpec {
            decision: Decision::Allow,
            resources: vec!["example.com:443".into()],
            methods: vec!["HEAD".into()],
            path: Some("/".into()),
            query: vec![("hura-watch".into(), "abc".into())],
        };
        assert_eq!(
            watch.args("hura-a").join(" "),
            "policy allow network --sandbox hura-a --method HEAD --path / \
             --query hura-watch=abc example.com:443"
        );

        let secret = SecretSpec {
            sandbox: "hura-a".into(),
            hosts: vec!["api.anthropic.com".into(), "platform.claude.com".into()],
            env: "CLAUDE_CODE_OAUTH_TOKEN".into(),
            source: SecretSource::Command("cat /home/u/.config/hura/tokens/claude".into()),
            placeholder: Some("sk-ant-oat01-{rand}".into()),
            refresh: None,
        };
        assert_eq!(
            secret.args().join(" "),
            "secret set-custom --sandbox hura-a --env CLAUDE_CODE_OAUTH_TOKEN \
             --host api.anthropic.com --host platform.claude.com \
             --command cat /home/u/.config/hura/tokens/claude --placeholder sk-ant-oat01-{rand}"
        );
        let refreshed = SecretSpec {
            refresh: Some("30m".into()),
            ..secret
        };
        assert!(
            refreshed.args().join(" ").ends_with("--refresh 30m"),
            "{:?}",
            refreshed.args()
        );

        let client = CliClient::new().with_bin("/opt/sbx");
        assert_eq!(
            client
                .interactive_argv("hura-a", &["tmux", "attach"])
                .join(" "),
            "/opt/sbx exec --interactive --tty hura-a tmux attach"
        );
    }

    /// The CLI's analytics wait cost every call about 14 s on v0.54 once the
    /// queue had filled, so a call without this is one that times out
    /// somewhere else (see [`NO_TELEMETRY`]).
    #[test]
    fn every_call_turns_the_clis_analytics_off() {
        let cmd = CliClient::new().with_bin("/opt/sbx").command(["ls"]);
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(
            envs.contains(&(OsStr::new("SBX_NO_TELEMETRY"), Some(OsStr::new("1")))),
            "{envs:?}"
        );
        // Still removed alongside it, not replaced by it.
        assert!(
            envs.contains(&(OsStr::new("XDG_STATE_HOME"), None)),
            "{envs:?}"
        );
    }
}
