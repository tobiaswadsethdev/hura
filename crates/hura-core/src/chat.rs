//! A chat session: the agent driven through the Agent SDK instead of a terminal.
//!
//! **The SDK runs inside the sandbox.** `hurad/images/hura-base/hura-agent.mjs` is a
//! host process the image carries, and it is what owns the agent: one or more
//! conversations, each a `query()` running the image's own `claude`. Putting the
//! SDK on the server instead would have meant a Claude Code outside the policy,
//! which is the one arrangement this tool exists to prevent.
//!
//! **The host is `hurad`'s, the SDK is the image's.** A sandbox chat runs the
//! copy of the host this `hurad` was built with, written into the sandbox when
//! the session is made ([`place_host`]), as a worktree's runs the one written
//! beside it. The image's own copy is only what an older sandbox falls back to.
//! An image is replaced on its own schedule, and its host used to be whatever
//! it was built with: a session asked for on a model went to a host that did
//! not know the option, which ignored it, and the agent ran on the default.
//!
//! What this module owns is the edge of that process as the rest of hura sees
//! it. The seeder starts it under tmux, as it starts a terminal agent, so it
//! outlives every connection. A client reaches it on [`PORT`], a loopback port
//! in the sandbox, through the forward a preview already uses; `hurad` speaks
//! for the client there, and the frames are the types below. Everything that
//! only needs an answer (which conversations exist, open one, close one, say
//! something to the agent) is an exec of `hura-agent` itself, like the shells.
//!
//! **The SDK's messages are carried, not modelled.** They are Claude Code's, and
//! they grow with every release; the transcript keeps them whole, and this side
//! types only the envelope around them. The same reasoning [`crate::usage`]
//! gives for the status line payload.
//!
//! The status poll needs nothing from here. The host writes `status.json` and
//! `usage.json` in the shapes the hooks and the status line write for a
//! terminal agent, so a chat session reads like any other in the list.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::backend::Backend;
use crate::seed::sh_quote;
use crate::session::Session;

/// The loopback port `hura-agent` listens on inside the sandbox. Kept in step
/// with `PORT` in `hura-agent.mjs`; a test reads that file to check.
pub const PORT: u16 = 47_681;

/// The conversation the seeder starts with the task: the agent, in the way the
/// terminal agent's tmux session is. Closed like any other, after which the
/// host does not start it again.
pub const AGENT: &str = "agent";

/// The prefix of every other conversation's name, which the host chooses.
pub const PREFIX: &str = "chat-";

/// The host as this `hurad` was built with it, which every chat session it
/// makes in a sandbox runs. See [`place_host`].
const HOST_SCRIPT: &str = include_str!("../../../hurad/images/hura-base/hura-agent.mjs");
/// Where a sandbox keeps the host `hurad` gave it, beside a link to the
/// image's Agent SDK, which an ES module finds in a `node_modules` next to it.
const SANDBOX_HOST_DIR: &str = "/sandbox/.hura/host";
/// The image's own copy of the host, for a sandbox made before `hurad` brought
/// one, and the SDK both of them run on. Where the Dockerfile installs them.
const IMAGE_HOST: &str = "/usr/local/bin/hura-agent";
const IMAGE_SDK: &str = "/usr/local/lib/hura-agent/node_modules";

/// How a sandbox runs `hura-agent`: the copy [`place_host`] wrote when there
/// is one, the image's otherwise. Chosen each time it runs, by the shell, so a
/// session made before hosts were placed still starts after its sandbox does.
pub fn sandbox_host_command() -> String {
    let placed = format!("{SANDBOX_HOST_DIR}/hura-agent.mjs");
    format!(
        "node --disable-warning=UNDICI-EHPA \"$(if [ -f {placed} ]; then echo {placed}; else echo {IMAGE_HOST}; fi)\""
    )
}

/// Write this `hurad`'s host into the sandbox, before the seeder starts it.
///
/// On stdin, since an argument is capped at 128 KiB. Written beside itself and
/// moved over, so a host starting again never reads half a file; the link to
/// the SDK is made each time, and refused when the image has no SDK to link
/// to, which would leave a host that fails on its first message.
pub fn place_host(backend: &dyn Backend, session: &Session) -> Result<(), String> {
    let out = backend
        .exec_stdin(
            session,
            &["sh", "-c", &place_host_script()],
            HOST_SCRIPT.as_bytes(),
        )
        .map_err(|e| e.to_string())?;
    if out.ok() {
        Ok(())
    } else {
        Err(format!(
            "could not give the sandbox this hurad's chat host: {}",
            out.stderr.trim()
        ))
    }
}

fn place_host_script() -> String {
    format!(
        r#"set -e
[ -d {sdk} ] || {{ echo "the image has no Agent SDK at {sdk}" >&2; exit 1; }}
mkdir -p {dir}
cat > {dir}/hura-agent.mjs.new
ln -sfn {sdk} {dir}/node_modules
mv -f {dir}/hura-agent.mjs.new {dir}/hura-agent.mjs
"#,
        dir = SANDBOX_HOST_DIR,
        sdk = IMAGE_SDK,
    )
}

/// What a session's agent is.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Interface {
    /// Claude Code's own terminal interface, in tmux. What every session was
    /// before chat sessions, and so what a record without the field is.
    #[default]
    Terminal,
    /// The Agent SDK behind `hura-agent`, drawn by the window.
    Chat,
}

impl Interface {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "terminal" => Some(Interface::Terminal),
            "chat" => Some(Interface::Chat),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Interface::Terminal => "terminal",
            Interface::Chat => "chat",
        }
    }
}

/// What `hurad` sends first on a connection to the host: which conversation it
/// is watching, and the last entry it already has. A reconnect asks for what
/// it missed rather than the whole transcript again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Attach {
    pub op: &'static str,
    pub conv: String,
    pub since: u64,
    /// The client asks for a picture's bytes when it draws it, with
    /// [`ChatCommand::Picture`], so the replay leaves them out. Left off the
    /// line when it is not, which is what every host before it was sent.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fetch_pictures: bool,
}

impl Attach {
    pub fn new(conv: &str, since: u64, fetch_pictures: bool) -> Self {
        Attach {
            op: "attach",
            conv: conv.to_string(),
            since,
            fetch_pictures,
        }
    }
}

/// Something a person does in a conversation.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum ChatCommand {
    /// A message. Queued behind the current turn when there is one, which is
    /// what the SDK does with a message that arrives mid-turn.
    Send {
        text: String,
        /// Files sent with it: a screenshot dropped on the composer, say.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<ChatUpload>>"))]
        files: Vec<ChatUpload>,
    },
    /// Stop the turn in progress.
    Interrupt,
    /// Answer a permission request, a question or a plan.
    Answer { id: String, decision: ChatDecision },
    /// The permission mode, by Claude Code's own name for it.
    Mode { mode: String },
    /// The model, or `None` for Claude Code's default.
    Model { model: Option<String> },
    /// The reasoning effort, `low` to `max`, or `None` for the model's
    /// default.
    Effort { effort: Option<String> },
    /// A command for the sandbox's shell, typed after a `!` as in Claude
    /// Code's terminal. The host runs it in the working copy, keeps what it
    /// printed, and hands both to Claude with the next message, without
    /// starting a turn of its own. Sent only to a host whose
    /// [`ChatState::shell`] says it takes one.
    Shell { command: String },
    /// A picture's bytes, which the replay left out because the client said
    /// it would ask: the `index`th picture in the entry `seq`, as the marker
    /// in its place says. Answered with [`ChatFrame::Picture`], to this
    /// client alone.
    Picture {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        seq: u64,
        index: u32,
    },
}

/// A file as a client sends it, whole.
///
/// Inline in the command rather than uploaded beside it: the chat channel is
/// the one way into the sandbox a client has, and a second one would need a
/// route of its own through the forward for something a few megabytes long.
/// The host writes it under the session's `.hura/uploads`, outside the working
/// copy so it is never committed by accident, and tells the agent where.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatUpload {
    /// The file's name on the machine it came from. Only the last component is
    /// kept, so a name cannot place the file anywhere else.
    pub name: String,
    pub mime: String,
    /// Base64.
    pub data: String,
}

/// A file sent with a message, as the transcript keeps it.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatFile {
    pub name: String,
    /// Where the host saved it, which is what the agent was told.
    pub path: String,
    pub mime: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    /// The picture, base64, when it went to the model as one, so a window can
    /// draw what was sent. Anything else is a path the agent reads for itself.
    #[serde(default)]
    pub data: Option<String>,
    /// In place of `data`, in a replay to a client that fetches pictures: the
    /// picture's place in its entry, to ask for it by. See
    /// [`ChatCommand::Picture`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub held: Option<u32>,
}

/// The answer to one [`ChatAsk`].
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatDecision {
    pub allow: bool,
    /// Do not ask again for calls like this one, as the SDK suggests the rule.
    #[serde(default)]
    pub always: bool,
    /// Said to the agent with a denial: what to do instead.
    #[serde(default)]
    pub message: Option<String>,
    /// For a question: the label chosen, keyed by the question it answers.
    #[serde(default)]
    pub answers: Option<BTreeMap<String, String>>,
    /// For a plan: the mode to carry on in once it is approved.
    #[serde(default)]
    pub mode: Option<String>,
}

/// What the host says on a watching connection.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
pub enum ChatFrame {
    /// The transcript after the entry asked for, once, on attaching.
    Replay {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        seq: u64,
        entries: Vec<ChatEntry>,
    },
    /// One more entry in the transcript.
    Entry { entry: ChatEntry },
    /// The reply as it is being written: an SDK `stream_event`. Never kept,
    /// since the finished message that follows supersedes it.
    Partial {
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        ev: serde_json::Value,
    },
    /// A tool still running, and for how long: an SDK `tool_progress`.
    Progress {
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        ev: serde_json::Value,
    },
    /// What a subagent or other background task is doing now: an SDK
    /// `task_progress`, with its running totals and a one-line summary.
    /// Never kept; the task's start and end are in the transcript.
    Task {
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        ev: serde_json::Value,
    },
    /// The conversation's state, whenever it changes. Boxed, being by far the
    /// largest frame, so every other frame on a channel is not its size.
    State { state: Box<ChatState> },
    /// A request on this connection could not be done.
    Error { message: String },
    /// Said by `hurad` rather than the host: why there is nothing yet. A
    /// session still cloning has no host to talk to.
    Notice { text: String },
    /// The answer to a [`ChatCommand::Picture`]: the picture, or `None` when
    /// the host has no such entry or no such picture in it.
    Picture {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        seq: u64,
        index: u32,
        picture: Option<crate::files::Picture>,
    },
}

/// One thing that happened in a conversation, as the transcript keeps it.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatEntry {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub seq: u64,
    /// Epoch milliseconds, from the sandbox's clock.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub at: u64,
    pub ev: ChatEvent,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ChatEvent {
    /// A message from the SDK, whole.
    Sdk {
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        msg: serde_json::Value,
    },
    /// What you said, as you said it.
    Prompt {
        text: String,
        uuid: String,
        #[serde(default)]
        files: Vec<ChatFile>,
        /// A [`ChatEvent::Read`] will say when Claude Code takes it into a
        /// turn. A prompt kept before the host said so never gets one, and
        /// a client places it where it was sent instead of waiting for one.
        #[serde(default)]
        receipt: bool,
    },
    /// Claude Code took the prompt with this uuid into a turn: the read
    /// receipt. Later than the prompt by however long it waited behind the
    /// turn before it.
    Read { uuid: String },
    /// How a permission request was answered.
    Answer {
        id: String,
        tool: String,
        allow: bool,
        always: bool,
        message: Option<String>,
        /// A question's choices, by the question they answer. Kept here
        /// because the tool call in the transcript is as the agent made it,
        /// before the answers went into it.
        #[serde(default)]
        answers: Option<BTreeMap<String, String>>,
    },
    /// The conversation failed, in the SDK's words.
    Error { message: String },
    /// A command you ran with `!`, as you typed it after the `!`. Its
    /// [`ChatEvent::Exited`] follows, with the same uuid, once it is done.
    Shell { uuid: String, command: String },
    /// How the [`ChatEvent::Shell`] with this uuid ended, and what it printed.
    Exited {
        uuid: String,
        /// Its output and its errors, together as a terminal shows them, with
        /// colour codes taken out. A long one keeps its start and its end.
        output: String,
        /// `None` when it did not exit by itself: stopped, or out of time.
        code: Option<i32>,
        /// Stopped by you, rather than ending or running out of time.
        #[serde(default)]
        stopped: bool,
        /// Some of the middle of the output was left out.
        #[serde(default)]
        truncated: bool,
    },
    /// A kind a newer host writes that this one has not heard of. Read as
    /// nothing rather than failing the whole transcript.
    #[serde(other)]
    Unknown,
}

/// Where a conversation is, as one value.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatActivity {
    #[default]
    Idle,
    Running,
    /// Something in [`ChatState::pending`] is waiting on you.
    Waiting,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatState {
    pub activity: ChatActivity,
    /// Permission requests, questions and plans not yet answered, oldest first.
    #[serde(default)]
    pub pending: Vec<ChatAsk>,
    /// The permission mode, by Claude Code's name for it.
    pub mode: Option<String>,
    pub model: Option<String>,
    /// The reasoning effort chosen, or the one Claude Code says it runs at.
    /// `None` for the model's default, or a model without one.
    #[serde(default)]
    pub effort: Option<String>,
    /// The models this account can switch to, once Claude Code has said.
    #[serde(default)]
    pub models: Vec<ChatModel>,
    /// Slash commands Claude Code offers, without the slash.
    #[serde(default)]
    pub commands: Vec<String>,
    /// The same commands with what each does and takes, from a host that
    /// says. A client reads [`ChatState::commands`] when this is empty.
    #[serde(default)]
    pub slash_commands: Vec<SlashCommand>,
    /// What Claude Code is doing that is not a turn: `compacting`.
    pub status: Option<String>,
    pub cost_usd: Option<f64>,
    pub context_percentage: Option<f64>,
    /// How big this conversation's context window is, in tokens, so the
    /// percentage has something to be a percentage of. `None` from a host
    /// built before it said.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub context_size: Option<u64>,
    /// Whether Claude Code is running for this conversation. One that has not
    /// been spoken to since the host started is not, until it is.
    #[serde(default)]
    pub started: bool,
    /// Whether the host takes files with a message. One built before it did
    /// drops them without a word, so a client offers them only when this says.
    #[serde(default)]
    pub files: bool,
    /// Whether the host says when a prompt is read. Without it every prompt
    /// would look unread for ever, so a client shows receipts only when this
    /// says.
    #[serde(default)]
    pub receipts: bool,
    /// Whether the host runs a [`ChatCommand::Shell`]. One built before it
    /// did would refuse the op, so a client offers `!` only when this says.
    #[serde(default)]
    pub shell: bool,
}

/// A slash command, as Claude Code describes it.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommand {
    /// Without the slash.
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// What it takes after its name, such as `<file>`. Empty for nothing.
    #[serde(default)]
    pub argument_hint: String,
    /// Other names that run it: `/cost` for `/usage`, say.
    #[serde(default)]
    pub aliases: Vec<String>,
}

/// A permission request, a question, or a plan to approve.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatAsk {
    /// The tool call's id, which is also what the answer names.
    pub id: String,
    pub tool: String,
    #[cfg_attr(feature = "ts", ts(type = "Record<string, unknown>"))]
    pub input: serde_json::Value,
    /// Claude Code's own sentence for the request, when it has one.
    pub title: Option<String>,
    pub description: Option<String>,
    pub display_name: Option<String>,
    /// Why it is asking rather than deciding.
    pub reason: Option<String>,
    pub blocked_path: Option<String>,
    /// Whether "don't ask again" is on offer: the SDK suggested a rule, and
    /// the request does not forbid one.
    #[serde(default)]
    pub can_remember: bool,
    /// Open on the refusal: approving this must not be one stray keystroke.
    #[serde(default)]
    pub default_to_no: bool,
    /// The subagent asking, when it is not the main thread.
    pub agent: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatModel {
    pub value: String,
    pub display_name: String,
    pub description: String,
    /// The model id an alias such as `opus` stands for, which is what
    /// [`ChatState::model`] says once Claude Code is running it.
    #[serde(default)]
    pub resolved: Option<String>,
    /// The reasoning efforts it takes, lowest first. Empty for a model that
    /// takes none.
    #[serde(default)]
    pub efforts: Vec<String>,
}

/// The script that starts the host, for the seeder's agent step.
///
/// The same shape as the terminal agent's: a tmux session named for the agent,
/// left alone if it exists, with the command typed into a shell so the pane
/// survives it. What is typed is a loop rather than the host alone. The host
/// keeps everything it needs on disk, so starting it again is the whole of
/// recovering from a crash, and nothing else would.
pub fn start_script(backend: &dyn Backend, session: &Session) -> String {
    let paths = backend.paths(session);
    // The model only says what a fresh host starts its conversation on; a
    // host started again finds the conversation, and whatever model it has
    // been moved to since, in its registry.
    let model = session
        .model
        .as_ref()
        .map(|m| format!(" --model {}", sh_quote(m)))
        .unwrap_or_default();
    let serve = format!(
        "while :; do {agent} serve --port {port} --cwd {repo} --task-file {task} --task-files {files}{model}; \
         echo 'hura-agent stopped; starting it again'; sleep 2; done",
        agent = backend.hura_agent(session),
        port = port(session),
        repo = sh_quote(&paths.repo),
        task = sh_quote(&paths.task()),
        files = sh_quote(&paths.task_files()),
    );
    format!(
        r#"set -eu
{agent_env}
if {tmux_bin} has-session -t {tmux} 2>/dev/null; then
  exit 0
fi
mkdir -p {hura}
printf '%s' {task} > {task_path}
{markers}
{tmux_new} new-session -d -s {tmux} -c {repo}{shell}
{tmux_bin} send-keys -t {tmux} {serve} Enter
"#,
        markers = crate::seed::agent_markers(&paths),
        agent_env = crate::seed::AGENT_ENV,
        tmux_bin = backend.tmux(),
        tmux_new = backend.tmux_new(),
        shell = backend.tmux_shell(),
        tmux = sh_quote(&session.tmux),
        hura = sh_quote(&paths.hura),
        task = sh_quote(&session.task),
        task_path = sh_quote(&paths.task()),
        repo = sh_quote(&paths.repo),
        serve = sh_quote(&serve),
    )
}

/// The port this session's host listens on: its own on the server, where
/// every worktree session's host shares one loopback, and [`PORT`] in a
/// sandbox, which has a loopback of its own.
pub fn port(session: &Session) -> u16 {
    session.agent_port.unwrap_or(PORT)
}

/// `hura-agent` with its arguments, as the session's backend runs it.
fn command(backend: &dyn Backend, session: &Session, args: &str) -> String {
    format!("{} {args}", backend.hura_agent(session))
}

/// Run `hura-agent` in the sandbox, and answer with what it printed.
fn run(backend: &dyn Backend, session: &Session, script: &str) -> Result<String, String> {
    let out = backend
        .exec(session, &["sh", "-c", script])
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        // The host's own words, which say what was wrong; `hura-agent: ` in
        // front of them says who.
        let why = out.stderr.trim();
        return Err(if why.is_empty() {
            format!("hura-agent exited with {}", out.exit_code)
        } else {
            why.to_string()
        });
    }
    Ok(out.trimmed().to_string())
}

/// The conversations a chat session has, the agent's first.
///
/// Asked of the host rather than remembered here, for the reason the shells
/// are asked of tmux: it outlives the window, the server and a second client.
pub fn list(backend: &dyn Backend, session: &Session) -> Result<Vec<String>, String> {
    let text = run(backend, session, &command(backend, session, "list"))?;
    let mut names: Vec<String> =
        serde_json::from_str(&text).map_err(|e| format!("hura-agent answered `{text}`: {e}"))?;
    names.sort_by_key(|a| order(a));
    Ok(names)
}

/// The agent first, then the rest by number, so `chat-10` follows `chat-9`.
fn order(name: &str) -> (bool, u64, String) {
    let n = name
        .strip_prefix(PREFIX)
        .and_then(|n| n.parse().ok())
        .unwrap_or(u64::MAX);
    (name != AGENT, n, name.to_string())
}

/// Open another conversation, and answer with its name. Named by the host, for
/// the reason the shells are named by the server: two windows asking at once
/// would otherwise both pick `chat-2`.
///
/// With `fork`, it starts from that conversation's context rather than from
/// nothing (a side chat), and with `at` as well, only up to that assistant
/// message (an earlier message edited). A host from before forks were a thing
/// ignores both and opens a plain one.
pub fn open(
    backend: &dyn Backend,
    session: &Session,
    fork: Option<&str>,
    at: Option<&str>,
) -> Result<String, String> {
    let mut args = String::from("new");
    if let Some(fork) = fork {
        // Checked before anything reaches a shell, as `close` checks: a name
        // and an id are not trusted because a client sent them.
        if !is_safe_word(fork) {
            return Err(format!("`{fork}` is not a conversation to fork"));
        }
        args.push_str(&format!(" --fork {}", sh_quote(fork)));
        if let Some(at) = at {
            if !is_safe_word(at) {
                return Err("that is not a message to fork at".into());
            }
            args.push_str(&format!(" --at {}", sh_quote(at)));
        }
    }
    run(backend, session, &command(backend, session, &args))
}

/// Letters, digits, `-`, `_` and `.`: what a conversation's name and a
/// message's uuid are made of.
fn is_safe_word(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 128
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// End a conversation and forget its transcript.
pub fn close(backend: &dyn Backend, session: &Session, name: &str) -> Result<(), String> {
    // Checked here as well as by the host, and before anything reaches a
    // shell: a name is not trusted because a client sent it.
    if !is_closable(name) {
        return Err(format!("`{name}` is not a conversation that can be closed"));
    }
    run(
        backend,
        session,
        &command(backend, session, &format!("close {}", sh_quote(name))),
    )
    .map(drop)
}

fn is_closable(name: &str) -> bool {
    name == AGENT
        || name
            .strip_prefix(PREFIX)
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Answer one permission request by its id, in whichever conversation holds
/// it: what an answer from a notification is, since it knows the request and
/// not the conversation. Refused by the host once the request has been
/// answered, from here or anywhere else.
pub fn answer(
    backend: &dyn Backend,
    session: &Session,
    id: &str,
    decision: &ChatDecision,
) -> Result<(), String> {
    let decision = serde_json::to_string(decision).map_err(|e| e.to_string())?;
    let out = backend
        .exec_stdin(
            session,
            &[
                "sh",
                "-c",
                &command(backend, session, &format!("answer {}", sh_quote(id))),
            ],
            decision.as_bytes(),
        )
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        let why = out.stderr.trim();
        return Err(if why.is_empty() {
            format!("hura-agent exited with {}", out.exit_code)
        } else {
            why.strip_prefix("hura-agent: ").unwrap_or(why).to_string()
        });
    }
    Ok(())
}

/// Say something to the agent's conversation, as you.
///
/// What [`crate::ops::tell`] is for a chat session: a review goes in as one
/// message, the way a bracketed paste puts it into a terminal. Unnamed, so the
/// host chooses: the agent's while it is there, and once it has been closed the
/// conversation most recently in use, or a new one when there are none.
pub fn tell(backend: &dyn Backend, session: &Session, message: &str) -> Result<(), String> {
    // On stdin rather than in the script, for the reason `ops::tell` gives.
    let out = backend
        .exec_stdin(
            session,
            &["sh", "-c", &command(backend, session, "send")],
            message.as_bytes(),
        )
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        let why = out.stderr.trim();
        return Err(if why.is_empty() {
            format!("hura-agent exited with {}", out.exit_code)
        } else {
            why.to_string()
        });
    }
    Ok(())
}

// ------------------------------------------------------------------ review

/// A pull request's review, as the session's host keeps it: the drafts its
/// agent filed through the review tools, yours beside them, and the summary.
///
/// Kept in the sandbox, by the host, beside the transcript, since the agent
/// writes them and reads back what you did to them; everything here asks the
/// host, as [`list`] does. `pull` is `None` for a session that is not a
/// review, which has no drafts either.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Review {
    #[serde(default)]
    pub pull: Option<crate::tracker::PullOrigin>,
    #[serde(default)]
    pub drafts: Vec<ReviewDraft>,
    #[serde(default)]
    pub summary: Option<ReviewSummary>,
    /// How far its agent goes before it is stopped. `None` from a host that
    /// predates them.
    #[serde(default)]
    pub limits: Option<ReviewLimits>,
    /// Dollars its agent has spent on it, all told; an estimate.
    #[serde(default)]
    pub spent: f64,
    /// The limit its agent last ran into, until it next finishes a turn
    /// without one.
    #[serde(default)]
    pub ended: Option<ReviewEnded>,
    /// A review of the session's own work rather than of a pull request.
    #[serde(default)]
    pub local: Option<LocalReview>,
    /// Its rounds, oldest first; none in a pull request's.
    #[serde(default)]
    pub rounds: Vec<ReviewRound>,
    /// The loop of rounds last started, going on or ended.
    #[serde(default, rename = "loop")]
    pub review_loop: Option<ReviewLoop>,
}

/// Rounds one after another, each once the session's agent has done with
/// the drafts handed over, until one of the ways it ends.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewLoop {
    /// How many rounds it may have.
    pub rounds: u32,
    /// Dollars for all of them.
    pub budget: f64,
    /// A draft this bad or worse keeps it going.
    pub severity: DraftSeverity,
    /// Hands the drafts over by itself, rather than waiting for you to.
    pub auto: bool,
    /// What its reviewer runs on; `None` for the session's model.
    #[serde(default)]
    pub model: Option<String>,
    /// How many rounds there were before it.
    pub from: u32,
    /// What had been spent before it.
    #[serde(default, rename = "spentFrom")]
    pub spent_from: f64,
    /// Who the next round waits on.
    #[serde(default)]
    pub waiting: Option<LoopWait>,
    /// Why it ended; `None` while it goes on.
    #[serde(default)]
    pub stopped: Option<LoopStop>,
    /// Dollars the session's agent spent fixing what it was handed, which
    /// the budget pays for as well.
    #[serde(default)]
    pub work: f64,
    /// Once it has ended: how many rounds it had, and what it spent all
    /// told, the agent's fixing included.
    #[serde(default)]
    pub done: Option<u32>,
    #[serde(default)]
    pub spent: Option<f64>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoopWait {
    /// To keep, throw away and hand over the drafts.
    You,
    /// To finish its turn on what it was handed.
    Agent,
}

/// Why a loop ended.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoopStop {
    /// Nothing left open at its severity.
    Clean,
    /// As many rounds as it was allowed.
    Rounds,
    /// As much as it had to spend.
    Budget,
    /// Nothing changed since the last round.
    Unchanged,
    /// A round raised nothing but what was thrown away.
    Repeating,
    /// A round ran into its own limits.
    Cut,
    /// A round did not finish.
    Interrupted,
    /// You stopped it.
    Stopped,
}

/// What a review of the session's own work is against.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalReview {
    /// The branch it left from; `None` for the remote's default.
    #[serde(default)]
    pub base: Option<String>,
}

/// One round of reviewing the session's own work: what changed from `from`
/// to `snap`, the working copy as a commit when the round began.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewRound {
    pub n: u32,
    pub from: String,
    pub snap: String,
    /// What the reviewer ran on, as it was asked for: an alias or an id.
    #[serde(default)]
    pub model: Option<String>,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub started: u64,
    /// Dollars, an estimate.
    #[serde(default)]
    pub cost: f64,
    #[serde(default)]
    pub turns: Option<u32>,
    /// `None` while it runs.
    #[serde(default)]
    pub ended: Option<RoundEnd>,
}

/// How a round ended.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RoundEnd {
    /// Its reviewer finished.
    Done,
    /// It ran into its turns.
    Turns,
    /// It ran into its budget.
    Budget,
    /// Its query failed, or the host running it went away.
    Interrupted,
}

/// The turns a review's agent may take, and the dollars it may spend, from
/// the start of its run: one stopped by either goes on with as much again
/// when it is next sent a message.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReviewLimits {
    pub turns: u32,
    pub budget: f64,
}

/// A review's agent stopped by one of its limits.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewEnded {
    pub reason: ReviewLimit,
    /// The turns it had taken, as Claude Code counted them.
    #[serde(default)]
    pub turns: Option<u32>,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub at: u64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewLimit {
    Turns,
    Budget,
}

/// One draft: a comment on lines of the pull request's diff, or on the whole.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDraft {
    /// `d1`, `d2`: what a change and a question name it by.
    pub id: String,
    pub origin: DraftOrigin,
    /// The file, from the repository's root. `None` for one on the whole.
    pub path: Option<String>,
    pub line: Option<u32>,
    /// The last line, for one on several; `None` for one line.
    pub end_line: Option<u32>,
    pub side: DraftSide,
    pub severity: DraftSeverity,
    /// Markdown, as it is to read on the pull request.
    pub body: String,
    pub state: DraftState,
    /// Changed by you since the agent wrote it.
    pub edited: bool,
    /// The lines it is on, as they were at `head`: what finds them again once
    /// the pull request has moved.
    pub excerpt: Option<String>,
    pub head: Option<String>,
    /// The round that filed it, in a review of the session's own work.
    #[serde(default)]
    pub round: Option<u32>,
    /// When it went to the session's agent to fix, in milliseconds.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub handed: Option<u64>,
    /// When the reviewer found the work had fixed it.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub resolved: Option<u64>,
    /// Questions asked about it and the agent's answers, oldest first.
    pub thread: Vec<ReviewSaid>,
    /// Milliseconds since the epoch.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub created: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub updated: u64,
    /// What the forge made of it once published, as the publisher said.
    #[cfg_attr(feature = "ts", ts(type = "unknown"))]
    pub published: Option<serde_json::Value>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DraftOrigin {
    Agent,
    You,
}

/// Which side of the diff its lines are on: the pull request's version, or
/// the lines it removed.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DraftSide {
    New,
    Old,
}

/// How much a finding matters, worst first.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DraftSeverity {
    Blocking,
    Risk,
    Nit,
    Question,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DraftState {
    Draft,
    Dismissed,
    Published,
}

/// One line of a draft's thread.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewSaid {
    pub by: DraftOrigin,
    pub text: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub at: u64,
}

/// The review's overall comment and the verdict the agent suggests.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewSummary {
    pub body: String,
    pub verdict: ReviewVerdict,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub at: u64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewVerdict {
    Approve,
    Comment,
    RequestChanges,
}

/// Something you do to the review.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum ReviewChange {
    /// A draft of your own, on lines or on the whole.
    Add {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        end_line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        side: Option<DraftSide>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        severity: Option<DraftSeverity>,
        body: String,
    },
    /// A draft rewritten, its severity changed, or dismissed or restored
    /// (`state`). Only what is given changes.
    Edit {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        severity: Option<DraftSeverity>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        state: Option<DraftState>,
    },
    /// A question about a draft, to the agent, which answers on it.
    Ask { id: String, text: String },
    /// The pull request has moved on to `to` since the drafts were written
    /// at `from`: the agent is asked to bring them up to it.
    Recheck {
        #[serde(default)]
        from: Option<String>,
        to: String,
    },
    /// A draft is on the forge now, as `reference` says.
    Published {
        id: String,
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        reference: serde_json::Value,
    },
    /// A round of reviewing the session's own work: the first on what the
    /// branch has done since it left its base, each after on what changed
    /// since the last. Makes a session that is not a review one of its own
    /// work; refused in a pull request's.
    Round {
        /// What the reviewer runs on; `None` for what the session's agent
        /// runs on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        model: Option<String>,
    },
    /// The drafts kept, not yet fixed nor handed over, to the session's
    /// agent to fix, as one message. A review of the session's own work only.
    Handover,
    /// A loop of rounds, starting with one now. What is left out is the
    /// host's default, and what is asked for past its caps is the cap.
    Loop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        rounds: Option<u32>,
        /// Whole dollars: a loop's budget is not a matter of cents.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        budget: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        severity: Option<DraftSeverity>,
        #[serde(default)]
        auto: bool,
        /// What the reviewer runs on, every round; `None` for what the
        /// session's agent runs on when each begins.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        model: Option<String>,
    },
    /// Stop the loop, and the round under way.
    Stop,
}

/// Write the pull request a review session is for where its host looks, so
/// its agent is given the review tools. Nothing for any other session, nor
/// for a terminal session, whose agent has no host to give it tools.
pub fn place_review(backend: &dyn Backend, session: &Session) -> Result<(), String> {
    let Some(pull) = session.pull.as_ref().filter(|p| p.review) else {
        return Ok(());
    };
    if session.interface != Interface::Chat {
        return Ok(());
    }
    let paths = backend.paths(session);
    let file = format!("{}/review.json", paths.hura);
    let json = serde_json::to_vec(pull).map_err(|e| e.to_string())?;
    let out = backend
        .exec_stdin(
            session,
            &[
                "sh",
                "-c",
                r#"mkdir -p "$(dirname "$1")" && cat > "$1""#,
                "sh",
                &file,
            ],
            &json,
        )
        .map_err(|e| e.to_string())?;
    if out.ok() {
        Ok(())
    } else {
        Err(format!(
            "could not set up the review: {}",
            out.stderr.trim()
        ))
    }
}

/// The session's review as its host has it.
pub fn review(backend: &dyn Backend, session: &Session) -> Result<Review, String> {
    let text = run(backend, session, &command(backend, session, "review"))?;
    serde_json::from_str(&text).map_err(|e| format!("hura-agent answered `{text}`: {e}"))
}

/// Do something to the review, and answer with the draft as it is now:
/// `None` for a change that is to none in particular.
pub fn change_review(
    backend: &dyn Backend,
    session: &Session,
    change: &ReviewChange,
) -> Result<Option<ReviewDraft>, String> {
    let (op, mut body) = review_request(change);
    if matches!(
        change,
        ReviewChange::Round { .. } | ReviewChange::Loop { .. }
    ) {
        // Where the branch left from is the session's to say.
        body["base"] = serde_json::json!(session.base_branch);
    }
    let out = backend
        .exec_stdin(
            session,
            &[
                "sh",
                "-c",
                &command(backend, session, &format!("review {op}")),
            ],
            body.to_string().as_bytes(),
        )
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        let why = out.stderr.trim();
        return Err(if why.is_empty() {
            format!("hura-agent exited with {}", out.exit_code)
        } else {
            why.strip_prefix("hura-agent: ").unwrap_or(why).to_string()
        });
    }
    let text = out.trimmed();
    serde_json::from_str(text).map_err(|e| format!("hura-agent answered `{text}`: {e}"))
}

/// A change as the host's request: which of its review ops, and the fields.
fn review_request(change: &ReviewChange) -> (&'static str, serde_json::Value) {
    match change {
        ReviewChange::Add {
            path,
            line,
            end_line,
            side,
            severity,
            body,
        } => (
            "add",
            serde_json::json!({ "draft": {
                "path": path, "line": line, "end_line": end_line,
                "side": side.unwrap_or(DraftSide::New), "severity": severity, "body": body,
            }}),
        ),
        ReviewChange::Edit {
            id,
            body,
            severity,
            state,
        } => {
            let mut patch = serde_json::Map::new();
            if let Some(b) = body {
                patch.insert("body".into(), serde_json::json!(b));
            }
            if let Some(s) = severity {
                patch.insert("severity".into(), serde_json::json!(s));
            }
            if let Some(s) = state {
                patch.insert("state".into(), serde_json::json!(s));
            }
            ("edit", serde_json::json!({ "id": id, "patch": patch }))
        }
        ReviewChange::Ask { id, text } => ("ask", serde_json::json!({ "id": id, "text": text })),
        ReviewChange::Recheck { from, to } => {
            ("recheck", serde_json::json!({ "from": from, "to": to }))
        }
        ReviewChange::Published { id, reference } => (
            "published",
            serde_json::json!({ "id": id, "ref": reference }),
        ),
        ReviewChange::Round { model } => ("round", serde_json::json!({ "model": model })),
        ReviewChange::Handover => ("handover", serde_json::json!({})),
        ReviewChange::Loop {
            rounds,
            budget,
            severity,
            auto,
            model,
        } => (
            "loop",
            serde_json::json!({
                "rounds": rounds, "budget": budget, "severity": severity, "auto": auto, "model": model,
            }),
        ),
        ReviewChange::Stop => ("stop", serde_json::json!({})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a fork is named by reaches a shell, so only a name's or a uuid's
    /// characters get there.
    #[test]
    fn a_fork_is_named_by_a_plain_word() {
        assert!(is_safe_word("agent"));
        assert!(is_safe_word("chat-2"));
        assert!(is_safe_word("4b8f0c2e-91a7-4d1e-b3f5-7e2a9c6d0f11"));
        assert!(!is_safe_word(""));
        assert!(!is_safe_word("chat-2; rm -rf /"));
        assert!(!is_safe_word("$(id)"));
        assert!(!is_safe_word(&"a".repeat(129)));
    }
    use crate::backend::testing::sandboxed;

    const HOST: &str = include_str!("../../../hurad/images/hura-base/hura-agent.mjs");

    /// The port and the agent's name are said twice, once on each side of the
    /// forward. A mismatch is a window that waits for ever on a host listening
    /// somewhere else.
    #[test]
    fn the_host_agrees_about_the_port_and_the_agent() {
        assert!(
            HOST.contains(&format!("export const PORT = {PORT};")),
            "hura-agent.mjs listens somewhere else"
        );
        assert!(HOST.contains(&format!("export const AGENT = \"{AGENT}\";")));
        assert!(HOST.contains(&format!("`{PREFIX}${{n}}`")));
    }

    /// A sandbox runs the host this `hurad` placed, and one made before
    /// hosts were placed runs the image's: both on the image's SDK.
    #[test]
    fn a_sandbox_runs_the_placed_host_and_falls_back_to_the_images() {
        let run = sandbox_host_command();
        assert!(
            run.contains("[ -f /sandbox/.hura/host/hura-agent.mjs ]"),
            "{run}"
        );
        assert!(
            run.contains("else echo /usr/local/bin/hura-agent;"),
            "{run}"
        );
        let place = place_host_script();
        assert!(place.contains("cat > /sandbox/.hura/host/hura-agent.mjs.new"));
        assert!(place.contains(
            "ln -sfn /usr/local/lib/hura-agent/node_modules /sandbox/.hura/host/node_modules"
        ));
        assert!(place.contains("mv -f /sandbox/.hura/host/hura-agent.mjs.new"));
        assert_eq!(HOST_SCRIPT, HOST, "the host placed is the one in the tree");
    }

    /// Where the Dockerfile puts the image's host and its SDK, which a placed
    /// host links to. Moved there without moving here, every placed host would
    /// fail on its first message.
    #[test]
    fn the_image_installs_the_host_and_its_sdk_where_a_placed_host_looks() {
        const DOCKERFILE: &str = include_str!("../../../hurad/images/hura-base/Dockerfile");
        let lib = IMAGE_SDK.strip_suffix("/node_modules").unwrap();
        assert!(DOCKERFILE.contains(&format!("cd {lib};")), "{lib}");
        assert!(DOCKERFILE.contains(&format!("ln -s {lib}/hura-agent.mjs {IMAGE_HOST}")));
    }

    #[test]
    fn a_record_without_an_interface_is_a_terminal_session() {
        assert_eq!(Interface::default(), Interface::Terminal);
        for i in [Interface::Terminal, Interface::Chat] {
            assert_eq!(Interface::parse(i.as_str()), Some(i));
        }
        assert_eq!(Interface::parse("tui"), None);
    }

    /// The host runs in the agent's tmux session, so everything that waits for
    /// the agent waits for it, and it restarts itself rather than leaving a
    /// session with no agent after a crash.
    #[test]
    fn the_start_script_runs_the_host_in_a_loop_in_the_agents_session() {
        let mut s = Session::new("s".into(), "https://github.com/o/r".into(), "fix it".into());
        s.interface = Interface::Chat;
        let script = start_script(&sandboxed(), &s);
        assert!(script.contains("has-session -t 'agent'"), "{script}");
        assert!(script.contains("new-session -d -s 'agent'"), "{script}");
        assert!(
            script.contains("while :; do node --disable-warning=UNDICI-EHPA"),
            "{script}"
        );
        assert!(script.contains(" serve --port 47681"), "{script}");
        assert!(
            script.contains("--task-file '\\''/sandbox/.hura/task.txt'\\''"),
            "{script}"
        );
        assert!(script.contains("printf '%s' 'fix it' > '/sandbox/.hura/task.txt'"));
        assert!(
            script.contains("--task-files '\\''/sandbox/.hura/task-files.json'\\''"),
            "{script}"
        );
    }

    /// A model chosen at the start reaches the host, which starts the first
    /// conversation on it; none chosen says nothing, and the default stands.
    #[test]
    fn the_start_script_hands_the_host_the_model_it_was_started_on() {
        let mut s = Session::new("s".into(), "https://github.com/o/r".into(), "fix it".into());
        s.interface = Interface::Chat;
        assert!(!start_script(&sandboxed(), &s).contains("--model"));
        s.model = Some("opus".into());
        let script = start_script(&sandboxed(), &s);
        assert!(script.contains("--model '\\''opus'\\''"), "{script}");
    }

    #[test]
    fn only_the_agent_or_a_numbered_conversation_can_be_closed() {
        assert!(is_closable("chat-1"));
        assert!(is_closable("chat-12"));
        assert!(is_closable(AGENT));
        assert!(!is_closable("chat-"));
        assert!(!is_closable("chat-1; rm -rf /"));
        assert!(!is_closable("shell-1"));
    }

    #[test]
    fn the_agent_comes_first_and_the_rest_by_number() {
        let mut names = vec!["chat-10", "chat-2", "agent", "chat-9"];
        names.sort_by_key(|a| order(a));
        assert_eq!(names, ["agent", "chat-2", "chat-9", "chat-10"]);
    }

    /// Captured from the host, so the two sides cannot drift on a field name
    /// without a test saying so.
    #[test]
    fn frames_from_the_host_read() {
        let replay = r#"{"t":"replay","seq":3,"entries":[
            {"seq":1,"at":1790000000000,"ev":{"kind":"prompt","text":"hi","uuid":"u1"}},
            {"seq":2,"at":1790000000100,"ev":{"kind":"sdk","msg":{"type":"assistant","message":{}}}},
            {"seq":3,"at":1790000000200,"ev":{"kind":"answer","id":"t1","tool":"Bash","allow":true,"always":false,"message":null}},
            {"seq":4,"at":1790000000300,"ev":{"kind":"from-the-future","x":1}}
        ]}"#;
        let ChatFrame::Replay { seq, entries } = serde_json::from_str(replay).unwrap() else {
            panic!("not a replay");
        };
        assert_eq!(seq, 3);
        assert_eq!(entries.len(), 4);
        assert!(matches!(entries[0].ev, ChatEvent::Prompt { ref text, .. } if text == "hi"));
        assert!(matches!(entries[3].ev, ChatEvent::Unknown));

        let state = r#"{"t":"state","state":{"activity":"waiting","pending":[{"id":"t1","tool":"Bash",
            "input":{"command":"ls"},"title":null,"description":null,"display_name":null,"reason":null,
            "blocked_path":null,"can_remember":true,"default_to_no":false,"agent":null}],
            "mode":"auto","model":"claude-opus-5-5","models":[],"commands":["compact"],"status":null,
            "cost_usd":0.1,"context_percentage":4,"started":true}}"#;
        let ChatFrame::State { state } = serde_json::from_str(state).unwrap() else {
            panic!("not a state");
        };
        assert_eq!(state.activity, ChatActivity::Waiting);
        assert_eq!(state.pending[0].tool, "Bash");
        assert!(state.pending[0].can_remember);
    }

    /// A held picture's marker, and the answer to asking for it, as the host
    /// writes them.
    #[test]
    fn a_held_picture_reads_and_so_does_its_answer() {
        let prompt = r#"{"seq":1,"at":1,"ev":{"kind":"prompt","text":"look","uuid":"u1",
            "files":[{"name":"a.png","path":"/u/a.png","mime":"image/png","size":3,"held":0}]}}"#;
        let entry: ChatEntry = serde_json::from_str(prompt).unwrap();
        let ChatEvent::Prompt { files, .. } = &entry.ev else {
            panic!("not a prompt");
        };
        assert_eq!((files[0].data.as_deref(), files[0].held), (None, Some(0)));
        // And it goes on to the client with its marker.
        assert_eq!(
            serde_json::to_value(&entry).unwrap()["ev"]["files"][0]["held"],
            0
        );

        let found =
            r#"{"t":"picture","seq":1,"index":0,"picture":{"mime":"image/png","data":"AAAA"}}"#;
        let ChatFrame::Picture {
            seq,
            index,
            picture,
        } = serde_json::from_str(found).unwrap()
        else {
            panic!("not a picture");
        };
        assert_eq!(
            (seq, index, picture.unwrap().data),
            (1, 0, "AAAA".to_string())
        );
        let gone: ChatFrame =
            serde_json::from_str(r#"{"t":"picture","seq":9,"index":0,"picture":null}"#).unwrap();
        assert!(matches!(gone, ChatFrame::Picture { picture: None, .. }));
    }

    #[test]
    fn a_tasks_progress_comes_through_whole() {
        let frame = r#"{"t":"task","ev":{"type":"system","subtype":"task_progress","task_id":"a1",
            "description":"Read the docs","usage":{"total_tokens":10,"tool_uses":2,"duration_ms":900},
            "summary":"Reading policy.md"}}"#;
        let ChatFrame::Task { ev } = serde_json::from_str(frame).unwrap() else {
            panic!("not a task");
        };
        assert_eq!(ev["summary"], "Reading policy.md");
        assert_eq!(
            serde_json::to_value(ChatFrame::Task { ev }).unwrap()["t"],
            "task"
        );
    }

    #[test]
    fn commands_go_to_the_host_in_its_own_words() {
        let answer = ChatCommand::Answer {
            id: "t1".into(),
            decision: ChatDecision {
                allow: false,
                message: Some("run the tests first".into()),
                ..ChatDecision::default()
            },
        };
        let v = serde_json::to_value(&answer).unwrap();
        assert_eq!(v["op"], "answer");
        assert_eq!(v["decision"]["allow"], false);
        assert_eq!(v["decision"]["message"], "run the tests first");
        assert_eq!(
            serde_json::to_value(ChatCommand::Interrupt).unwrap()["op"],
            "interrupt"
        );
        assert_eq!(
            serde_json::to_value(Attach::new("chat-1", 7, false)).unwrap(),
            serde_json::json!({"op": "attach", "conv": "chat-1", "since": 7})
        );
        assert_eq!(
            serde_json::to_value(Attach::new("chat-1", 0, true)).unwrap(),
            serde_json::json!({"op": "attach", "conv": "chat-1", "since": 0, "fetch_pictures": true})
        );
        assert_eq!(
            serde_json::to_value(ChatCommand::Picture { seq: 12, index: 1 }).unwrap(),
            serde_json::json!({"op": "picture", "seq": 12, "index": 1})
        );
        assert_eq!(
            serde_json::to_value(ChatCommand::Effort {
                effort: Some("xhigh".into())
            })
            .unwrap(),
            serde_json::json!({"op": "effort", "effort": "xhigh"})
        );
        let back: ChatCommand = serde_json::from_str(r#"{"op":"effort","effort":null}"#).unwrap();
        assert_eq!(back, ChatCommand::Effort { effort: None });
        assert_eq!(
            serde_json::to_value(ChatCommand::Shell {
                command: "git status".into()
            })
            .unwrap(),
            serde_json::json!({"op": "shell", "command": "git status"})
        );
    }

    /// A `!` command is two entries, its start and its end, tied by a uuid.
    /// A host that described its commands says so beside the bare names,
    /// and one that did not still reads.
    #[test]
    fn a_shell_command_and_the_described_commands_come_through() {
        let started: ChatEntry = serde_json::from_str(
            r#"{"seq":1,"at":0,"ev":{"kind":"shell","uuid":"s1","command":"ls"}}"#,
        )
        .unwrap();
        assert!(
            matches!(started.ev, ChatEvent::Shell { ref uuid, ref command } if uuid == "s1" && command == "ls")
        );
        let ended: ChatEntry = serde_json::from_str(
            r#"{"seq":2,"at":9,"ev":{"kind":"exited","uuid":"s1","output":"README.md\n","code":0}}"#,
        )
        .unwrap();
        let ChatEvent::Exited {
            output,
            code,
            stopped,
            truncated,
            ..
        } = ended.ev
        else {
            panic!("not an exit");
        };
        assert_eq!(output, "README.md\n");
        assert_eq!(code, Some(0));
        assert!(!stopped && !truncated);

        let state: ChatState = serde_json::from_str(
            r#"{"activity":"idle","mode":null,"model":null,"commands":["review"],
            "slash_commands":[{"name":"review","description":"Review a pull request",
            "argument_hint":"<pr>","aliases":["rv"]},{"name":"compact"}],
            "status":null,"cost_usd":null,"context_percentage":null,"shell":true}"#,
        )
        .unwrap();
        assert!(state.shell);
        assert_eq!(state.slash_commands[0].argument_hint, "<pr>");
        assert_eq!(state.slash_commands[0].aliases, ["rv"]);
        assert_eq!(state.slash_commands[1].description, "");
        let v = serde_json::to_value(&state).unwrap();
        assert_eq!(v["slash_commands"][0]["name"], "review");
        assert_eq!(v["shell"], true);

        let old: ChatState = serde_json::from_str(
            r#"{"activity":"idle","mode":null,"model":null,"commands":["compact"],
            "status":null,"cost_usd":null,"context_percentage":null}"#,
        )
        .unwrap();
        assert!(old.slash_commands.is_empty());
        assert!(
            !old.shell,
            "a host that does not say runs no shell commands"
        );
    }

    /// Files ride on the message they were sent with. A message without any
    /// is the shape it always was, so an older host reads it unchanged.
    #[test]
    fn a_message_carries_its_files_and_one_without_any_is_unchanged() {
        let plain = ChatCommand::Send {
            text: "go".into(),
            files: vec![],
        };
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            serde_json::json!({"op": "send", "text": "go"})
        );
        let back: ChatCommand = serde_json::from_str(r#"{"op":"send","text":"go"}"#).unwrap();
        assert_eq!(back, plain);

        let with = r#"{"op":"send","text":"","files":[{"name":"shot.png","mime":"image/png","data":"iVBORw=="}]}"#;
        let ChatCommand::Send { files, .. } = serde_json::from_str(with).unwrap() else {
            panic!("not a send");
        };
        assert_eq!(files[0].name, "shot.png");
        assert_eq!(files[0].data, "iVBORw==");
    }

    /// The prompt says where each file went, and an older transcript, whose
    /// prompts have no files, still reads.
    #[test]
    fn a_prompt_keeps_where_its_files_went() {
        let entry = r#"{"seq":1,"at":0,"ev":{"kind":"prompt","text":"look","uuid":"u",
            "files":[{"name":"a.png","path":"/sandbox/.hura/uploads/u/a.png","mime":"image/png","size":3,"data":"AAA="},
                     {"name":"b.csv","path":"/sandbox/.hura/uploads/u/b.csv","mime":"text/csv","size":9,"data":null}]}}"#;
        let entry: ChatEntry = serde_json::from_str(entry).unwrap();
        let ChatEvent::Prompt { files, .. } = entry.ev else {
            panic!("not a prompt");
        };
        assert_eq!(files[0].data.as_deref(), Some("AAA="));
        assert_eq!(files[1].path, "/sandbox/.hura/uploads/u/b.csv");
        assert_eq!(files[1].data, None);

        let old: ChatEvent =
            serde_json::from_str(r#"{"kind":"prompt","text":"hi","uuid":"u"}"#).unwrap();
        assert!(
            matches!(old, ChatEvent::Prompt { ref files, receipt, .. } if files.is_empty() && !receipt)
        );
        let state: ChatState = serde_json::from_str(
            r#"{"activity":"idle","mode":null,"model":null,
            "status":null,"cost_usd":null,"context_percentage":null}"#,
        )
        .unwrap();
        assert!(!state.files, "a host that does not say takes no files");
        assert!(!state.receipts, "nor says when a prompt is read");

        let read: ChatEntry =
            serde_json::from_str(r#"{"seq":2,"at":5,"ev":{"kind":"read","uuid":"u"}}"#).unwrap();
        assert!(matches!(read.ev, ChatEvent::Read { ref uuid } if uuid == "u"));
    }

    #[test]
    fn the_effort_and_each_models_efforts_come_through() {
        let state = r#"{"activity":"idle","mode":null,"model":"opus","effort":"high",
            "models":[{"value":"opus","display_name":"Opus","description":"","efforts":["low","high","max"]},
                      {"value":"haiku","display_name":"Haiku","description":""}],
            "commands":[],"status":null,"cost_usd":null,"context_percentage":null}"#;
        let state: ChatState = serde_json::from_str(state).unwrap();
        assert_eq!(state.effort.as_deref(), Some("high"));
        assert_eq!(state.models[0].efforts, ["low", "high", "max"]);
        assert!(
            state.models[1].efforts.is_empty(),
            "an older host says nothing"
        );
        let v = serde_json::to_value(&state).unwrap();
        assert_eq!(v["effort"], "high");
        assert_eq!(v["models"][0]["efforts"][2], "max");
    }

    /// What the host's `review` answers with, as `Review` in the host writes
    /// it (`hura-agent.test.mjs` covers that side).
    #[test]
    fn a_review_reads_as_the_host_writes_it() {
        let text = r#"{"pull":{"tracker":"ado","kind":"azure-dev-ops","id":"7","key":"!7","url":"u","repo":"web","review":true},
          "drafts":[{"id":"d1","origin":"agent","path":"src/a.rs","line":4,"end_line":6,"side":"new","severity":"blocking",
            "body":"Off by one.","state":"draft","edited":false,"excerpt":"let x = 1;","head":"abc1234",
            "thread":[{"by":"you","text":"Sure?","at":1001}],"created":1000,"updated":1001,"published":null},
            {"id":"d2","origin":"you","path":null,"line":null,"end_line":null,"side":"new","severity":"question",
            "body":"Tests?","state":"dismissed","edited":true,"excerpt":null,"head":null,"thread":[],
            "created":1002,"updated":1003,"published":null}],
          "summary":{"body":"Two problems.","verdict":"request-changes","at":1004}}"#;
        let r: Review = serde_json::from_str(text).unwrap();
        assert!(r.pull.as_ref().unwrap().review);
        assert_eq!(r.drafts[0].severity, DraftSeverity::Blocking);
        assert_eq!(r.drafts[0].thread[0].by, DraftOrigin::You);
        assert_eq!(r.drafts[1].state, DraftState::Dismissed);
        assert_eq!(r.summary.unwrap().verdict, ReviewVerdict::RequestChanges);
        assert_eq!(
            (r.limits, r.spent, r.ended),
            (None, 0.0, None),
            "from a host before limits"
        );

        let stopped: Review = serde_json::from_str(
            r#"{"pull":null,"drafts":[],"summary":null,"limits":{"turns":60,"budget":2},
              "spent":1.25,"ended":{"reason":"budget","turns":31,"at":1005}}"#,
        )
        .unwrap();
        assert_eq!(
            stopped.limits,
            Some(ReviewLimits {
                turns: 60,
                budget: 2.0
            })
        );
        assert_eq!(stopped.spent, 1.25);
        assert_eq!(stopped.ended.unwrap().reason, ReviewLimit::Budget);

        let own: Review = serde_json::from_str(
            r#"{"pull":null,"drafts":[],"summary":null,"local":{"base":"main"},
              "rounds":[{"n":1,"from":"aaa","snap":"bbb","tree":"ttt","started":1,"cost":0.4,"turns":12,"ended":"done"},
                        {"n":2,"from":"bbb","snap":"ccc","tree":"uuu","started":2,"cost":0,"turns":null,"ended":null}]}"#,
        )
        .unwrap();
        assert_eq!(own.local.unwrap().base.as_deref(), Some("main"));
        assert_eq!(own.rounds[0].ended, Some(RoundEnd::Done));
        assert_eq!(own.rounds[1].ended, None, "still going");

        let looped: Review = serde_json::from_str(
            r#"{"pull":null,"drafts":[],"summary":null,"loop":{"rounds":3,"budget":5,"severity":"risk",
              "auto":false,"from":0,"spentFrom":0,"started":1,"waiting":"you","stopped":null}}"#,
        )
        .unwrap();
        let l = looped.review_loop.unwrap();
        assert_eq!((l.waiting, l.stopped), (Some(LoopWait::You), None));

        let none: Review =
            serde_json::from_str(r#"{"pull":null,"drafts":[],"summary":null}"#).unwrap();
        assert_eq!(none, Review::default());
    }

    /// Each change as the host's request reads it: `Client` in hura-agent.
    #[test]
    fn a_review_change_is_the_hosts_request() {
        let (op, body) = review_request(&ReviewChange::Edit {
            id: "d1".into(),
            body: None,
            severity: Some(DraftSeverity::Nit),
            state: Some(DraftState::Dismissed),
        });
        assert_eq!(op, "edit");
        assert_eq!(
            body,
            serde_json::json!({ "id": "d1", "patch": { "severity": "nit", "state": "dismissed" } })
        );
        let (op, body) = review_request(&ReviewChange::Add {
            path: Some("a.rs".into()),
            line: Some(3),
            end_line: None,
            side: None,
            severity: None,
            body: "Mine.".into(),
        });
        assert_eq!(op, "add");
        assert_eq!(body["draft"]["side"], "new");
        assert_eq!(body["draft"]["line"], 3);
        assert!(body["draft"]["severity"].is_null(), "the host's default");
        let (op, body) = review_request(&ReviewChange::Published {
            id: "d1".into(),
            reference: serde_json::json!({ "thread": 9 }),
        });
        assert_eq!((op, body["ref"]["thread"].as_i64()), ("published", Some(9)));
        let change: ReviewChange =
            serde_json::from_str(r#"{"do":"ask","id":"d1","text":"Why?"}"#).unwrap();
        assert_eq!(review_request(&change).0, "ask");
        let round: ReviewChange = serde_json::from_str(r#"{"do":"round"}"#).unwrap();
        let (op, body) = review_request(&round);
        assert_eq!(op, "round");
        assert!(body["model"].is_null(), "the session's model");
        let chosen: ReviewChange =
            serde_json::from_str(r#"{"do":"round","model":"haiku"}"#).unwrap();
        assert_eq!(review_request(&chosen).1["model"], "haiku");
        let handover: ReviewChange = serde_json::from_str(r#"{"do":"handover"}"#).unwrap();
        assert_eq!(review_request(&handover).0, "handover");
        let looped: ReviewChange =
            serde_json::from_str(r#"{"do":"loop","rounds":2,"auto":true}"#).unwrap();
        let (op, body) = review_request(&looped);
        assert_eq!(op, "loop");
        assert_eq!(body["rounds"], 2);
        assert_eq!(body["auto"], true);
        assert!(body["budget"].is_null(), "the host's default");
    }
}
