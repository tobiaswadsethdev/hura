//! The wire between a client and `hurad`.
//!
//! One definition of every message, so that the server, the CLI talking to a
//! remote one, and -- once there is a UI -- the TypeScript generated from these
//! types cannot drift apart. Two hand-maintained copies of a message is the
//! failure that makes a self-hosted client and server miserable, and it is worth
//! a crate to avoid.
//!
//! **The types on the wire are the core's own.** [`hura_core::session::Session`]
//! is what a client is sent, rather than a `SessionDto` beside it that has to be
//! kept in step by hand. That couples the protocol to the core's structs, which
//! is a real cost -- renaming a field is a protocol break -- and [`VERSION`] is
//! what makes the break loud instead of silent. A second definition would only
//! have moved the coupling somewhere a compiler cannot see it.
//!
//! Requests are named for what a *client* wants, not for the function that
//! serves them, which is why there is no `Refresh`: reconciling the cache
//! against the sandbox runtime is how the server answers [`Request::Ls`], and a
//! client has no way to want one without the other.

use serde::{Deserialize, Serialize};

pub mod pairing;
pub mod push;
pub mod stream;
pub use pairing::Pairing;
pub use push::{PushRoute, PushView};

use hura_core::chat::ChatDecision;
use hura_core::comments::{Comment, NewComment, PullRemark};
use hura_core::endpoints::Route;
use hura_core::events::Event;
use hura_core::files::{Dir, Fetched, FileText, FoundPaths, Picture, TailText};
use hura_core::git::{Against, FileDiff, Status as GitStatus};
use hura_core::integrations::View as IntegrationsView;
use hura_core::ops::{NewOptions, NewSession, Picked, Poll, Refreshed};
use hura_core::policy::View as PolicyView;
use hura_core::projects::{NewProject, Project};
use hura_core::queue::Queue;
use hura_core::repos::Listing;
use hura_core::session::Session;
use hura_core::settings::{Settings, SettingsView};
use hura_core::skills::Upload as SkillUpload;

/// The protocol this build speaks.
///
/// A shipped desktop application and a server somebody updated separately
/// *will* disagree eventually. [`Hello`] carries this from an endpoint that
/// needs no token, so a client can say "this server speaks 2, I speak 1" rather
/// than failing in the middle of a request with something unhelpful.
///
/// Bump it whenever an existing message changes shape. Adding a [`Request`]
/// variant does not need a bump: an older server answers an unknown request
/// with [`Failure::unsupported`], which is a better error than a version check
/// would have produced anyway.
pub const VERSION: u32 = 4;

/// The port `hurad` listens on unless told otherwise.
///
/// Here rather than in the server because three things need to agree about it:
/// the server that binds it, `hurad pair` which puts it in the string, and
/// `hura doctor`, which tells a Windows user what to dial. Chosen beside
/// OpenShell's gateway on 17670, when sessions ran there, and out of the
/// ephemeral range so it can be bound reliably.
pub const DEFAULT_PORT: u16 = 17671;

/// What `GET /version` answers, to anyone, without a token.
///
/// Unauthenticated on purpose. A client that cannot even tell whether it is
/// talking to an `hurad` has nothing useful to say to the user, and there is
/// nothing here worth withholding: the version of a thing you are already
/// connected to is not a secret, and the alternative is a pairing flow that
/// fails identically for a wrong token and an unsupported server.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// Always `"hurad"`. What distinguishes this from any other server that
    /// happens to answer on the port.
    pub server: String,
    /// [`VERSION`], as the server understands it.
    pub protocol: u32,
    /// The `hurad` release, for a human reading an error message.
    pub version: String,
}

impl Hello {
    pub fn current() -> Self {
        Self {
            server: "hurad".into(),
            protocol: VERSION,
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }

    /// Whether a client speaking [`VERSION`] can talk to this server.
    pub fn is_hurad(&self) -> bool {
        self.server == "hurad"
    }

    pub fn speaks(&self, version: u32) -> bool {
        self.protocol == version
    }
}

/// Something a client asks the server to do.
///
/// Tagged by `op` rather than positionally, so a message stays readable in a log
/// and an unknown variant is a name rather than an index.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Request {
    /// Every session, reconciled against the sandbox runtime first.
    Ls,
    /// What the agent is doing, and how far the working copy has moved.
    Poll { name: String },
    /// The three diff sections, as a marked-up body.
    Diff { name: String },
    /// The rules on a session's sandbox, and the global lists said against
    /// them.
    Policy { name: String },
    /// The allow/deny feed, newest first.
    Events { name: String },
    /// Open an endpoint to a running session, what the events pane offers
    /// beside a denial. `everywhere` puts it on the global allow list as well,
    /// so every new session starts with it.
    ///
    /// Answers with [`Reply::Policy`], re-read, so the pane says what the
    /// sandbox has rather than what was asked for.
    Allow {
        name: String,
        endpoint: String,
        everywhere: bool,
    },
    /// [`Request::Allow`] narrowed to methods and paths: those on the endpoint
    /// and nothing else on it. Answers with [`Reply::Policy`].
    ///
    /// A request of its own rather than a field on `Allow`, because an older
    /// server would read `Allow` with a field it does not know as an allow of
    /// the whole host. Sent as this, it answers `unsupported` instead.
    AllowPaths {
        name: String,
        endpoint: String,
        routes: Vec<Route>,
        everywhere: bool,
    },
    /// Deny an endpoint to a running session, whatever opens it. `everywhere`
    /// puts it on the global block list as well. Answers with
    /// [`Reply::Policy`].
    Block {
        name: String,
        endpoint: String,
        everywhere: bool,
    },
    /// Have the runtime read each request the session makes to an endpoint,
    /// so a refused one turns up in the feed by its method and path. Lets
    /// nothing through. Answers with [`Reply::Policy`], whose `watching` names
    /// the rule; [`Request::RemoveRule`] with its id stops it.
    Watch { name: String, endpoint: String },
    /// Take an endpoint off the global lists. The session is named only so the
    /// answer can be its [`Reply::Policy`]; its sandbox is not touched.
    Unlist { name: String, endpoint: String },
    /// Remove one of a session's own rules, by the id the policy names it by.
    /// Answers with [`Reply::Policy`].
    RemoveRule { name: String, id: String },
    /// The projects on this server: the repositories someone has said they are
    /// working on, which is what the worktrees are grouped under.
    Projects,
    /// Make one, from a checkout the picker found.
    NewProject(NewProject),
    /// Forget one. The worktrees in it are left alone -- a sandbox is a real
    /// thing with an agent in it, and removing one is `rm`'s job.
    ForgetProject { name: String },
    /// Put the projects in this order, by name. Answers with
    /// [`Reply::Projects`], in it.
    ReorderProjects { names: Vec<String> },
    /// Set what a project's new worktrees start with, over the server's
    /// defaults. Answers with the projects.
    SetProjectDefaults {
        name: String,
        defaults: hura_core::projects::ProjectDefaults,
    },
    /// Make, rename or remove one of a project's groups of worktrees.
    /// Answers with the projects. Which worktrees are in one is
    /// [`Request::SetGroup`].
    Group {
        project: String,
        change: hura_core::projects::GroupChange,
    },
    /// Git repositories on the server's disk, for starting a session from one.
    ///
    /// The server's and not the client's: the checkout is only a way of *naming*
    /// a remote, but which checkouts exist is a fact about the machine that will
    /// do the cloning, and `repo_roots` is configured there.
    Repos,
    /// What is known about one of them: git's account of the drift and the
    /// toolchains it points at, and the credentials a session here should
    /// start with. Costs subprocesses and a runtime call, so it is asked once,
    /// about the repository actually picked, rather than for every row.
    Inspect {
        path: String,
        /// The branch to measure against; `None` means the checkout's own.
        branch: Option<String>,
    },
    /// Everything a create form needs that is not about a repository.
    NewOptions,
    /// The working copy as git describes it: the branch, how far it has
    /// diverged, and what is staged and what is not.
    GitStatus { name: String },
    /// Both sides of one file's diff, for a side-by-side editor.
    GitDiff {
        name: String,
        path: String,
        against: Against,
    },
    /// Move one path into or out of the index, throw its changes away, or one
    /// of the three things that talk to the remote.
    ///
    /// One request with an operation on it rather than six: they answer the
    /// same way -- with git's own words and the status afterwards -- and a
    /// client that has to re-read the status after each is a client that will
    /// forget to after one of them.
    Git { name: String, action: GitOp },
    /// One directory of a worktree's working copy, relative to the repository
    /// root. One at a time, as a tree is expanded: a repository is tens of
    /// thousands of files and every listing is an exec.
    Files { name: String, path: String },
    /// Paths in the working copy whose name or path matches `query`, best
    /// first, for mentioning one with `@` in the composer. Answers with
    /// [`Reply::Found`], at most `limit` of them (and never more than 200).
    FindFiles {
        name: String,
        query: String,
        limit: u32,
    },
    /// The last `bytes` of one file anywhere in the sandbox (absolute, or
    /// relative to the working copy), at most 256 KiB, for following a
    /// background command's output as it is written. Answers with
    /// [`Reply::Tail`].
    TailFile {
        name: String,
        path: String,
        bytes: u32,
    },
    /// One file of it, capped and read-only. The agent owns the working copy.
    File { name: String, path: String },
    /// One file, whole, to save on the client's machine: a screenshot or a
    /// report the agent made, or a folder of them as a zip. Relative to the
    /// repository root, or absolute anywhere in the sandbox, since that is
    /// where such things land.
    Download { name: String, path: String },
    /// An image a reply names, to draw in it. Relative to the repository root,
    /// or absolute anywhere in the sandbox, as a download is: an agent puts a
    /// screenshot in `/tmp`. Refused for anything that is not an image.
    /// Answers with [`Reply::Picture`].
    Picture { name: String, path: String },
    /// The shells open beside a worktree's agent, by tmux session name, and
    /// whether the agent is still running beside them.
    ///
    /// Asked of the sandbox rather than remembered by a client: what shells
    /// exist is a fact about the sandbox, and one that survives the window
    /// closing and a second window opening.
    Shells { name: String },
    /// Open another shell in the same sandbox. Answers with the list, including
    /// the new one, whose name the server chose.
    NewShell {
        name: String,
        /// Typed into it once it is up: a project's script.
        #[serde(default)]
        run: Option<String>,
    },
    /// Close one, killing whatever is running in it. The agent's own tmux
    /// session too, in a terminal session, which then has no agent until
    /// [`Request::NewAgent`]. Answers with the shells.
    KillShell { name: String, tmux: String },
    /// Start an agent in a terminal session whose last one was closed: a new
    /// conversation, without the task. Answers with the shells. A chat
    /// session's agents are its conversations, and it is refused.
    NewAgent { name: String },
    /// A chat session's conversations, the agent's first. Asked of the host in
    /// the sandbox, for the reason the shells are asked of tmux.
    Chats { name: String },
    /// Open another conversation beside the agent's. Answers with the list and
    /// the new one's name, which the host chose.
    NewChat {
        name: String,
        /// Start from this conversation's context: a side chat, or with `at`
        /// an earlier message edited.
        #[serde(default)]
        fork: Option<String>,
        /// Only up to this assistant message of `fork`.
        #[serde(default)]
        at: Option<String>,
    },
    /// End a conversation and forget its transcript, the agent's own
    /// included, which the host then does not start again.
    CloseChat { name: String, conv: String },
    /// What is listening in a session's sandbox, which process holds each
    /// port, and the forwards this server is running into it for previews.
    Ports { name: String },
    /// Stop this server's forward to a port, dropping every connection
    /// through it -- from this client and any other. Answers with the ports.
    StopForward { name: String, port: u16 },
    /// Stop the process listening on a port inside the sandbox, and the
    /// forward to it. Answers with the ports.
    KillPort { name: String, port: u16 },
    /// A port's page at an address any browser can open, rather than through
    /// a client's own loopback: an HTTPS listener of its own on this server,
    /// behind a token, for a phone to hand the page to Safari. Answers with
    /// [`Reply::Shared`]: the same one for the same port while it lasts.
    SharePreview {
        name: String,
        port: u16,
        #[serde(default)]
        host: hura_core::ports::Loopback,
    },
    /// Stop one process in the sandbox, by pid -- for a dev server whose
    /// port cannot be traced to it. Answers with the ports.
    KillProcess { name: String, pid: u32 },
    /// A session's unsent review.
    Comments { name: String },
    /// Add one remark to it. Answers with the review as it now stands, so a
    /// client never has to guess what the server made of what it sent.
    Comment { name: String, comment: NewComment },
    /// Remove one remark by id.
    Uncomment {
        name: String,
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        id: u64,
    },
    /// Send the review to the agent and forget it. One message, once: see
    /// `hura_core::comments`.
    SendComments { name: String },
    /// Send what a pull request's reviewers said to the agent of the session
    /// that owns it, in the format of [`Request::SendComments`], leaving out
    /// what that agent has been sent before. Answers [`Reply::Told`], with an
    /// empty message when there was nothing new.
    ///
    /// The client reads the pull request and the server does the rest: the
    /// trackers are the hura cloud account's, which the server cannot reach,
    /// and what has been sent is the session's, which the client must not be
    /// trusted to remember -- two windows would each tell it once. See
    /// `hura_core::comments::pull_remarks`.
    SendPullComments {
        name: String,
        /// The pull request's own name, `#58` or `!26056`, for the message.
        key: String,
        remarks: Vec<PullRemark>,
    },
    /// A review session's drafts, as its host keeps them. Answers
    /// [`Reply::Review`]; empty for a session that is not a review.
    Review { name: String },
    /// Do something to them: a draft of your own, an edit, a question to the
    /// agent, the agent asked to bring the drafts up to a newer commit, or a
    /// draft marked published. Answers [`Reply::ReviewDraft`], with the draft
    /// when the change was to one.
    ChangeReview {
        name: String,
        change: Box<hura_core::chat::ReviewChange>,
    },
    /// Answer one of a chat session's permission requests by its id, from
    /// outside the conversation: what a notification on a phone sends. The
    /// id is the one the notification carried, so the answer goes to that
    /// request and is refused once it has been answered anywhere.
    Answer {
        name: String,
        id: String,
        decision: ChatDecision,
    },
    /// Start a session, and answer as soon as the record exists rather than when
    /// the agent is running.
    ///
    /// Creating takes tens of seconds, and the states it passes through --
    /// `creating`, `seeding`, `ready` -- are already on the session and already
    /// polled. A request that waited would hold a connection open for a minute
    /// to tell a client something the list was about to tell it anyway.
    ///
    /// Boxed, and only this one: a `NewSession` is three times the size of
    /// every other request put together -- eight fields of `String` and an
    /// optional ticket -- and an unboxed variant would make every `Request`
    /// that big, including the `Poll` that goes out every second.
    Create(Box<NewSession>),
    /// The same, for a session started from a pull request: one whose
    /// [`NewSession::pull`] is set.
    ///
    /// A request of its own rather than a field on `Create`, because the
    /// field changes what the seeder does with the branch. A server from
    /// before it would read `Create`, ignore the field, and make a new branch
    /// with the pull request's name from its base, which a push could only
    /// replace the pull request's branch with. Sent as this, an older server
    /// answers `unsupported`, which says what to do about it.
    CreateFromPull(Box<NewSession>),
    /// What is waiting: sessions queued or scheduled to start, and messages
    /// waiting to be said to a session. See `hura_core::queue`.
    Queue,
    /// Start a session later rather than now: at `at`, in seconds since the
    /// epoch, or with `at` empty once the queue has room. Named here, so the
    /// queue can say what it will be called. Answers with [`Reply::Queue`].
    ///
    /// Kept on the server's disk and started by it, so it happens whether or
    /// not anything is connected, and after the server or its machine has
    /// restarted.
    ///
    /// With `repeat` it comes round again: see `hura_core::queue`. An older
    /// server ignores it and starts the session once, which is why a client
    /// offers it only to a server whose queue says its `utc_offset`.
    Enqueue {
        new: Box<NewSession>,
        #[cfg_attr(feature = "ts", ts(type = "number | null"))]
        at: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repeat: Option<hura_core::queue::Repeat>,
    },
    /// Take a waiting session or message off the queue, by id. Answers with
    /// [`Reply::Queue`].
    Unqueue {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        id: u64,
    },
    /// Start a waiting session at the next look, whatever the limit says.
    /// Answers with [`Reply::Queue`].
    StartQueued {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        id: u64,
    },
    /// Say something to a session's agent once it has finished what it is
    /// doing, after anything already waiting for it -- and with `at`, not
    /// before then, in seconds since the epoch. Answers with [`Reply::Queue`].
    QueueMessage {
        name: String,
        text: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts", ts(type = "number | null"))]
        at: Option<u64>,
        /// Said again and again: see `hura_core::queue`. Offered, as a
        /// repeating worktree is, only by a server whose queue says its clock.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repeat: Option<hura_core::queue::Repeat>,
    },

    /// Destroy one: its sandbox, and then its record.
    ///
    /// The project it sat in is left alone, which is the mirror of
    /// [`Request::ForgetProject`] leaving the worktrees alone. The two are
    /// deliberately not the same button anywhere: forgetting a project is
    /// bookkeeping and this ends an agent.
    ///
    /// Answered with the refreshed list rather than an acknowledgement, for the
    /// reason the integrations screen gives: a client adjusting the list it
    /// already had would be inventing an answer, and this is the request most
    /// likely to disagree with one -- a sandbox that was already gone still
    /// removes the record, and reconciliation may have more to say besides.
    Destroy { name: String },
    /// Rename a session: its title, which is the part of its name nothing is
    /// keyed by. A blank title takes it away, and the session shows its slug.
    ///
    /// Answered with the list, for the reason [`Request::Destroy`] is.
    Retitle { name: String, title: String },
    /// Put these sessions in this order, by name: every session in the one
    /// project something was moved within. Each keeps its place as its
    /// `rank`, so every client draws the same order.
    ///
    /// Answered with the list, for the reason [`Request::Destroy`] is.
    ReorderSessions { names: Vec<String> },
    /// Pin, settle or snooze a session, or undo one of those. Unsettling one
    /// that was hibernating wakes it. Kept on the record, so every client
    /// draws the same list.
    ///
    /// Answered with the list, for the reason [`Request::Destroy`] is.
    Triage {
        name: String,
        change: hura_core::triage::Change,
    },
    /// Put these sessions in a group of their project's, by its id, or with
    /// `null` in none.
    ///
    /// Answered with the list, for the reason [`Request::Destroy`] is.
    SetGroup {
        names: Vec<String>,
        group: Option<String>,
    },

    /// What the server holds on a session's behalf: the MCP catalog and what
    /// each managed container is doing, the secret *names* it has, and the
    /// skills a client has uploaded.
    ///
    /// One request for all three, because they explain each other: a container
    /// that will not start is usually a secret that is not there.
    Integrations,
    /// Start, restart or stop one managed MCP server. Answers with
    /// [`Reply::Integrations`], re-read.
    Mcp { name: String, action: McpOp },
    /// Store a secret under a name, or forget it.
    ///
    /// `value` is `None` to forget. There is no request that *reads* one back:
    /// see [`hura_core::secrets`].
    Secret { name: String, value: Option<String> },
    /// Push skills from a client's own `~/.claude/skills` into the server's
    /// library.
    ///
    /// Sent before a create as well as from the integrations screen, which is
    /// what keeps the pointer-not-copy property across two machines: editing a
    /// skill on the client still means the next session gets the edit.
    UploadSkills { skills: Vec<SkillUpload> },
    /// Drop one uploaded skill. The client's own copy is untouched -- the
    /// library is a cache of a directory on another machine.
    ForgetSkill { name: String },
    /// The editable defaults in the server's config file.
    ///
    /// The *server's*, and that is the point rather than an accident of where
    /// the file lives: `branch_prefix` decides what a work branch is called for
    /// every session on this machine, including the ones `hura new` starts, and
    /// a client keeping its own answer would be a second convention that
    /// disagrees with the first. See [`hura_core::settings`].
    Settings,
    /// Write them back. Answers with [`Reply::Settings`], re-read.
    ///
    /// Not boxed, unlike [`Request::Create`]: five optional fields is the size
    /// of the `Comment` variant already here, and nowhere near the eight
    /// strings that made a `NewSession` worth a pointer.
    SetSettings(Settings),
    /// Sign the server in for an agent, or out. Answers with
    /// [`Reply::Settings`], re-read, whose `agents` says where it got to: a
    /// sign-in begun has the link to open in `pending`.
    ///
    /// The token is made and kept on the server. What a client sends is the
    /// code the sign-in page shows, or a token it was given, and nothing comes
    /// back but whether there is one. See [`hura_core::agent_auth`].
    AgentAuth {
        agent: String,
        action: hura_core::agent_auth::AgentAuthOp,
    },
    /// Send this connection's notifications to a phone, through Radix.
    ///
    /// Belongs to the token the request came with, so it is answered by the
    /// listener rather than by [`Request::session`]'s dispatch: see
    /// [`push`]. Configuring again replaces the route.
    PushConfigure(PushRoute),
    /// This connection's route, if it has one.
    PushStatus,
    /// Stop sending this connection notifications.
    PushRemove,
    /// Send this connection a test notification, through the same queue a
    /// real one takes.
    PushTest,
    /// Which `hurad` is running, the newest release, and any release already
    /// downloaded and waiting for a restart. Answers with [`Reply::Update`].
    ///
    /// Asks github, so it is a request a client makes when somebody looks
    /// rather than on a timer.
    UpdateStatus,
    /// Download the newest release and leave it beside the running binary,
    /// as the server does on its own every six hours -- and does even with
    /// `auto_update` off, because this is somebody asking. Answers with
    /// [`Reply::Update`], whose `staged` is what [`Request::Restart`] will
    /// come back as.
    ///
    /// Installs nothing: a running server is never swapped under itself.
    Update,
    /// Stop serving and start again, applying a staged release if there is
    /// one. Answers with [`Reply::Restarting`] before it goes, so the client
    /// knows to wait for `GET /version` to answer again.
    ///
    /// Sessions are untouched: an agent lives in its sandbox (or its tmux
    /// server), not in this process. What drops is every connection, which
    /// each client makes again.
    Restart,
}

/// What to do to a managed MCP container.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpOp {
    /// Start it if it is not running. Leaves a running one alone, because
    /// restarting it would drop the agent connections of every live session
    /// using it.
    Start,
    /// Recreate it from the catalog entry, running or not. What to press after
    /// changing a secret.
    Restart,
    Stop,
}

impl Request {
    /// The session this is about, when it is about one. What the server logs
    /// and what an authorisation check would key on.
    pub fn session(&self) -> Option<&str> {
        match self {
            Request::Ls
            | Request::Repos
            | Request::Inspect { .. }
            | Request::NewOptions
            | Request::Projects
            | Request::NewProject(_)
            | Request::ForgetProject { .. }
            | Request::ReorderProjects { .. }
            | Request::SetProjectDefaults { .. }
            | Request::ReorderSessions { .. }
            | Request::Group { .. }
            | Request::SetGroup { .. }
            | Request::Integrations
            | Request::Mcp { .. }
            | Request::Secret { .. }
            | Request::UploadSkills { .. }
            | Request::ForgetSkill { .. }
            | Request::Settings
            | Request::SetSettings(_)
            | Request::AgentAuth { .. }
            | Request::PushConfigure(_)
            | Request::PushStatus
            | Request::PushRemove
            | Request::PushTest
            | Request::UpdateStatus
            | Request::Update
            | Request::Restart
            | Request::Queue
            | Request::Unqueue { .. }
            | Request::StartQueued { .. } => None,
            Request::Poll { name }
            | Request::Diff { name }
            | Request::Policy { name }
            | Request::Events { name }
            | Request::Allow { name, .. }
            | Request::AllowPaths { name, .. }
            | Request::Block { name, .. }
            | Request::Unlist { name, .. }
            | Request::Watch { name, .. }
            | Request::RemoveRule { name, .. }
            | Request::GitStatus { name }
            | Request::GitDiff { name, .. }
            | Request::Git { name, .. }
            | Request::Files { name, .. }
            | Request::FindFiles { name, .. }
            | Request::TailFile { name, .. }
            | Request::File { name, .. }
            | Request::Download { name, .. }
            | Request::Picture { name, .. }
            | Request::Shells { name }
            | Request::NewShell { name, .. }
            | Request::KillShell { name, .. }
            | Request::NewAgent { name }
            | Request::Chats { name }
            | Request::NewChat { name, .. }
            | Request::CloseChat { name, .. }
            | Request::Ports { name }
            | Request::StopForward { name, .. }
            | Request::KillPort { name, .. }
            | Request::SharePreview { name, .. }
            | Request::KillProcess { name, .. }
            | Request::Comments { name }
            | Request::Comment { name, .. }
            | Request::Uncomment { name, .. }
            | Request::SendComments { name }
            | Request::SendPullComments { name, .. }
            | Request::Review { name }
            | Request::ChangeReview { name, .. }
            | Request::Answer { name, .. } => Some(name),
            Request::Create(new) | Request::CreateFromPull(new) => new.name.as_deref(),
            Request::Enqueue { new, .. } => new.name.as_deref(),
            Request::QueueMessage { name, .. } => Some(name),
            Request::Destroy { name }
            | Request::Retitle { name, .. }
            | Request::Triage { name, .. } => Some(name),
        }
    }
}

/// What `Reply::Shells::agent` is when a server does not say.
fn running() -> bool {
    true
}

/// One thing to do to the working copy or the remote.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum GitOp {
    Stage {
        path: String,
    },
    Unstage {
        path: String,
    },
    /// Destructive, and it races the agent by definition -- it may be part-way
    /// through writing the file this restores. The client asks first.
    Discard {
        path: String,
    },
    Commit {
        message: String,
    },
    Push,
    Pull,
    Fetch,
}

/// What the server sends back when it worked.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "kebab-case")]
pub enum Reply {
    Ls {
        sessions: Vec<Session>,
        /// Sessions recovered from a sandbox the cache did not know about, and
        /// ones whose sandbox has just gone. Carried because reconciliation is
        /// the server's to do and the client would otherwise see sessions
        /// appear and vanish with no account of why.
        adopted: Vec<String>,
        dead: Vec<String>,
        warnings: Vec<String>,
    },
    /// Carried whole rather than restated field by field, which is the
    /// point of putting the core's types on the wire: `Poll` gaining a field
    /// is then one change, not two that have to be noticed.
    Poll(Poll),
    Diff {
        body: String,
    },
    /// The policy as facts, not as a rendering.
    ///
    /// hura's own view rather than the sandbox runtime's rules as it lists
    /// them, so a change in the runtime's output is not a protocol change. The
    /// view also carries what the runtime does not know: the template the
    /// session was created from, and the global lists.
    Policy(PolicyView),
    Events {
        events: Vec<Event>,
    },
    Comments {
        comments: Vec<Comment>,
    },
    Review {
        review: hura_core::chat::Review,
    },
    ReviewDraft {
        draft: Option<hura_core::chat::ReviewDraft>,
    },
    Shells {
        shells: Vec<String>,
        /// Whether the agent's own tmux session is running. True from a server
        /// that predates closing it, which never had one that was not.
        #[serde(default = "running")]
        agent: bool,
    },
    Chats {
        chats: Vec<String>,
        /// The conversation just opened, when that is what was asked for.
        opened: Option<String>,
    },
    Ports(hura_core::ports::PortsView),
    Shared(SharedPreview),
    Files(Dir),
    Found(FoundPaths),
    Tail(TailText),
    File(FileText),
    Download(Fetched),
    Picture(Picture),
    /// The status after whatever was asked for, and what git said while doing
    /// it. Both, because a push that succeeded still has output worth reading
    /// and a status alone would not say the push had happened at all.
    Git {
        said: String,
        status: GitStatus,
    },
    GitDiff(FileDiff),
    /// What was actually said to the agent, so a client can show the message it
    /// sent rather than a claim that it sent one.
    Told {
        message: String,
    },
    Projects {
        projects: Vec<Project>,
    },
    Repos(Listing),
    Inspect(Picked),
    NewOptions(NewOptions),
    /// The session's name, which the client already sent -- echoed because it is
    /// what every later request about the session is keyed on, and because a
    /// server that derived one would otherwise leave the client guessing.
    Created {
        name: String,
    },
    /// The whole integrations view, which is what every action on it answers
    /// with rather than an acknowledgement: starting a container or storing a
    /// secret changes what the rest of the screen says.
    Integrations(IntegrationsView),
    /// The config file's editable defaults, and where the file is.
    ///
    /// What a write answers with as well as a read, for the reason the
    /// integrations screen gives: what the file now says is not what was sent
    /// -- a cleared field came out as an absent key, and an absent key reads
    /// as the built-in default -- so a client patching the copy it had would
    /// be inventing the answer.
    Settings(SettingsView),
    /// This connection's push route, which is what every push request answers
    /// with.
    Push(PushView),
    /// Everything waiting, which is what every queue request answers with.
    Queue(Queue),
    /// What [`Request::UpdateStatus`] and [`Request::Update`] answer.
    Update(UpdateView),
    /// The server is about to restart, and will come back as `version`: the
    /// staged release's, or the one running now when there is none.
    Restarting {
        version: String,
    },
}

/// The server's own version against the published ones.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateView {
    /// The `hurad` serving this request.
    pub running: String,
    /// The newest published release. `None` when github could not be asked,
    /// which is never "up to date": `error` says why.
    pub latest: Option<String>,
    /// Whether `latest` is newer than `running`. Said by the server, so no
    /// client has to compare versions: a build from a checkout is ahead of
    /// every release, and is not offered one.
    pub newer: bool,
    /// A newer release downloaded and waiting beside the running binary,
    /// applied by the next start.
    pub staged: Option<String>,
    /// Why `latest` is missing, or why a download failed.
    pub error: Option<String>,
}

impl From<Refreshed> for Reply {
    fn from(r: Refreshed) -> Self {
        Reply::Ls {
            sessions: r.sessions,
            adopted: r.adopted,
            dead: r.dead,
            warnings: r.warnings,
        }
    }
}

impl From<Poll> for Reply {
    fn from(p: Poll) -> Self {
        Reply::Poll(p)
    }
}

/// Where a shared preview is: a port on this server, at the address the
/// client reached it by, and the token that opens it. The link is
/// `https://<that address>:<port>/?hura_preview=<token>`; the server swaps the
/// token for a cookie on the first request, and refuses one with neither.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedPreview {
    pub port: u16,
    pub token: String,
}

/// What the server sends back when it did not work.
///
/// A message and a kind, rather than only a message: a client showing a
/// stale-session error wants to drop it from the list, and one showing a
/// runtime error wants to keep it and say the runtime is unreachable. Matching
/// on rendered English to tell those apart is how a client ends up wrong.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub kind: FailureKind,
    /// Written for a person. The client shows it rather than composing its own.
    pub message: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailureKind {
    /// No session by that name, on the server or where sessions run.
    NoSuchSession,
    /// Where sessions run refused, or could not be reached at all. Named for
    /// the OpenShell gateway sessions used to run on; the name is on the wire,
    /// so it stays.
    Gateway,
    /// A request this server does not have, which is what an older server says
    /// to a newer client rather than failing to parse it.
    Unsupported,
    /// Anything else the server could not do.
    Failed,
}

impl Failure {
    pub fn no_such_session(name: &str) -> Self {
        Self {
            kind: FailureKind::NoSuchSession,
            message: format!("no session named `{name}`"),
        }
    }

    pub fn gateway(message: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::Gateway,
            message: message.into(),
        }
    }

    pub fn unsupported(op: &str) -> Self {
        Self {
            kind: FailureKind::Unsupported,
            message: format!("this hurad does not support `{op}`; it speaks protocol {VERSION}"),
        }
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::Failed,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

/// One reply, either way.
///
/// An envelope rather than an HTTP status, because a request that failed for a
/// reason the client should act on is not a transport failure: the round trip
/// worked. Statuses stay for the things that really are transport -- no token,
/// a body that is not a request at all.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// Boxed only to keep the two variants a similar size. `Box<T>` is
    /// transparent to serde, so the bytes on the wire are the same either way.
    Ok(Box<Reply>),
    Error(Failure),
}

impl From<Reply> for Outcome {
    fn from(r: Reply) -> Self {
        Outcome::Ok(Box::new(r))
    }
}

impl From<Failure> for Outcome {
    fn from(f: Failure) -> Self {
        Outcome::Error(f)
    }
}

impl Outcome {
    pub fn into_result(self) -> Result<Reply, Failure> {
        match self {
            Outcome::Ok(r) => Ok(*r),
            Outcome::Error(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_round_trips_by_name() {
        let r = Request::Diff {
            name: "readme-fix".into(),
        };
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(json, r#"{"op":"diff","name":"readme-fix"}"#);
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), r);
    }

    /// The tag is what an older server matches on to answer `unsupported`
    /// rather than failing to parse, so it has to be readable and stable.
    #[test]
    fn requests_are_tagged_with_a_name_not_a_number() {
        for (req, op) in [
            (Request::Ls, "ls"),
            (Request::Poll { name: "a".into() }, "poll"),
            (Request::Diff { name: "a".into() }, "diff"),
            (Request::Policy { name: "a".into() }, "policy"),
            (Request::Events { name: "a".into() }, "events"),
            (
                Request::Allow {
                    name: "a".into(),
                    endpoint: "docs.rs:443".into(),
                    everywhere: false,
                },
                "allow",
            ),
            (
                Request::AllowPaths {
                    name: "a".into(),
                    endpoint: "pkgs.dev.azure.com:443".into(),
                    routes: vec![Route {
                        method: "GET".into(),
                        path: "/feed/**".into(),
                    }],
                    everywhere: false,
                },
                "allow-paths",
            ),
            (
                Request::Block {
                    name: "a".into(),
                    endpoint: "docs.rs:443".into(),
                    everywhere: true,
                },
                "block",
            ),
            (
                Request::RemoveRule {
                    name: "a".into(),
                    id: "fda93cfc".into(),
                },
                "remove-rule",
            ),
            (Request::Ports { name: "a".into() }, "ports"),
            (
                Request::StopForward {
                    name: "a".into(),
                    port: 5173,
                },
                "stop-forward",
            ),
            (
                Request::KillPort {
                    name: "a".into(),
                    port: 5173,
                },
                "kill-port",
            ),
            (
                Request::SharePreview {
                    name: "a".into(),
                    port: 5173,
                    host: hura_core::ports::Loopback::V4,
                },
                "share-preview",
            ),
            (
                Request::KillProcess {
                    name: "a".into(),
                    pid: 71,
                },
                "kill-process",
            ),
            (Request::Integrations, "integrations"),
            (
                Request::Mcp {
                    name: "jira".into(),
                    action: McpOp::Restart,
                },
                "mcp",
            ),
            (
                Request::UploadSkills { skills: Vec::new() },
                "upload-skills",
            ),
            (Request::CreateFromPull(Box::default()), "create-from-pull"),
            (
                Request::SendPullComments {
                    name: "s".into(),
                    key: "#1".into(),
                    remarks: Vec::new(),
                },
                "send-pull-comments",
            ),
        ] {
            let v: serde_json::Value = serde_json::to_value(&req).unwrap();
            assert_eq!(v["op"], op, "{req:?}");
        }
    }

    /// **A secret goes one way.** There is no request that reads one back and
    /// no reply that carries a value, and this is the test that says so: the
    /// integrations view is the whole of what a client learns about them, and it
    /// carries names and whether each is set.
    #[test]
    fn nothing_on_the_wire_carries_a_secret_value_back() {
        let set = Request::Secret {
            name: "SENTRY_TOKEN".into(),
            value: Some("sntrys_abc".into()),
        };
        let json = serde_json::to_string(&set).unwrap();
        assert!(json.contains("sntrys_abc"), "it goes in: {json}");

        // And the reply to it is the view, whose secret rows are a name and a
        // boolean. Asserted on the type's own shape rather than on a string, so
        // a field added to `secrets::Named` has to come past this test.
        let view = IntegrationsView {
            mcp: Vec::new(),
            secrets: vec![hura_core::secrets::Named {
                name: "SENTRY_TOKEN".into(),
                set: true,
                used_by: vec!["sentry".into()],
            }],
            skills: Vec::new(),
            configured_skills: Vec::new(),
        };
        let json = serde_json::to_string(&Reply::Integrations(view)).unwrap();
        assert!(json.contains("SENTRY_TOKEN"), "{json}");
        assert!(
            !json.contains("sntrys"),
            "a value must never be in a reply: {json}"
        );
    }

    #[test]
    fn every_request_but_ls_names_a_session() {
        assert_eq!(Request::Ls.session(), None);
        assert_eq!(
            Request::Events {
                name: "readme-fix".into()
            }
            .session(),
            Some("readme-fix")
        );
    }

    /// A failure has to survive the round trip as a *kind*, because that is what
    /// the client branches on. Losing it to a string would be silent.
    #[test]
    fn a_failure_keeps_its_kind_across_the_wire() {
        let out: Outcome = Failure::no_such_session("gone").into();
        let json = serde_json::to_string(&out).unwrap();
        let back: Outcome = serde_json::from_str(&json).unwrap();
        let err = back.into_result().unwrap_err();
        assert_eq!(err.kind, FailureKind::NoSuchSession);
        assert_eq!(err.message, "no session named `gone`");
    }

    #[test]
    fn an_ok_outcome_is_a_reply() {
        let out: Outcome = Reply::Diff {
            body: "### committed\n".into(),
        }
        .into();
        let json = serde_json::to_string(&out).unwrap();
        let back: Outcome = serde_json::from_str(&json).unwrap();
        match back.into_result().unwrap() {
            Reply::Diff { body } => assert_eq!(body, "### committed\n"),
            other => panic!("{other:?}"),
        }
    }

    /// An internally tagged enum can only hold a variant that serialises as a
    /// map, and serde only says so at runtime. `Poll` is the one variant carried
    /// whole, so this is where that would break.
    #[test]
    fn a_poll_carried_whole_round_trips_under_the_tag() {
        let out: Outcome = Reply::from(Poll {
            stat: Some(hura_core::ops::DiffStat {
                added: 12,
                removed: 3,
                untracked: 1,
            }),
            status: None,
            pane: Some("? for shortcuts".into()),
            usage: None,
            branch: Some("hura/x".into()),
            ports: vec![hura_core::ports::Listening {
                port: 5173,
                host: hura_core::ports::Loopback::V6,
            }],
        })
        .into();

        let json = serde_json::to_string(&out).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["ok"]["reply"], "poll", "the tag sits beside the fields");

        match serde_json::from_str::<Outcome>(&json)
            .unwrap()
            .into_result()
            .unwrap()
        {
            Reply::Poll(p) => {
                assert_eq!(p.stat.unwrap().added, 12);
                assert_eq!(p.pane.as_deref(), Some("? for shortcuts"));
            }
            other => panic!("{other:?}"),
        }
    }

    /// Three things agree about this: the server that binds it, the pairing
    /// string, and the advice `hura doctor` gives a Windows client.
    #[test]
    fn the_default_port_is_not_the_gateways() {
        assert_eq!(DEFAULT_PORT, 17671);
        assert_ne!(DEFAULT_PORT, 17670, "that is the openshell gateway");
    }

    /// The policy reply carries a view, and the view carries what the sandbox
    /// runtime does not know: the template, and the global lists.
    #[test]
    fn a_policy_reply_carries_a_view() {
        let view = PolicyView {
            template: Some("feature-work".into()),
            rules: vec![hura_core::policy::Rule {
                id: "fda93cfc".into(),
                allow: true,
                hosts: vec!["github.com:443".into()],
                methods: vec!["POST".into()],
                path: Some("/**/git-receive-pack".into()),
                global: false,
                watch: false,
            }],
            watching: vec![hura_core::policy::Watching {
                id: "0a1b".into(),
                host: "example.com:443".into(),
            }],
            lists: None,
        };
        let out: Outcome = Reply::Policy(view.clone()).into();

        let json = serde_json::to_string(&out).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["ok"]["reply"], "policy");
        assert_eq!(v["ok"]["template"], "feature-work");
        assert_eq!(v["ok"]["watching"][0]["host"], "example.com:443");

        match serde_json::from_str::<Outcome>(&json)
            .unwrap()
            .into_result()
            .unwrap()
        {
            Reply::Policy(back) => assert_eq!(back, view),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn hello_says_what_it_is_and_what_it_speaks() {
        let h = Hello::current();
        assert!(h.is_hurad());
        assert!(h.speaks(VERSION));
        assert!(!h.speaks(VERSION + 1));

        // Something else answering on the port is the case this exists for.
        let nginx = Hello {
            server: "nginx".into(),
            protocol: 1,
            version: "1.29".into(),
        };
        assert!(!nginx.is_hurad());
    }

    /// The reason `Hello` is its own message and not a bare integer: it has to
    /// survive being parsed by a *newer* client than the server that sent it.
    #[test]
    fn hello_parses_without_the_fields_a_later_version_might_add() {
        let h: Hello =
            serde_json::from_str(r#"{"server":"hurad","protocol":1,"version":"0.2.0"}"#).unwrap();
        assert_eq!(h.protocol, 1);
    }
}
