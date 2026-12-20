//! The desktop application's Rust half.
//!
//! Thin on purpose. Every command here is a paired server's [`Remote::call`]
//! and a `?`; the reasoning about what a session *is* stays in `hura-core`, and
//! the wire stays in `hura-proto`. A behaviour that existed only here would be
//! one the CLI cannot do, which is the drift the whole split exists to avoid.
//!
//! **The connection is made on this side, and it has to be.** The certificate
//! is pinned by fingerprint, and a webview cannot do that -- `fetch` has no say
//! in which certificate it will accept, and asking a user to click through a
//! warning is how a self-signed server becomes an unauthenticated one. So the
//! webview never speaks to `hurad` at all: it calls these, and `hura-client` --
//! the same client the CLI uses -- makes the connection.
//!
//! ## Every command is `(async)`, and it has to be
//!
//! **Tauri runs a synchronous command on the main thread**, the one pumping
//! the window's messages, and every command in this file is blocking I/O: a
//! TLS round trip to `hurad`, which may itself shell out to the sandbox
//! runtime's CLI. The session list is re-read every three seconds and each
//! read is an `sbx ls` on the other end, so the window spent a large part of
//! every second not pumping anything.
//!
//! Windows says so out loud: the title bar gains *(not responding)* and the
//! window stops repainting. WebKitGTK on Linux has no such watchdog, which is
//! the only reason this survived being built and run there for six increments.
//!
//! `#[tauri::command(async)]` on a synchronous function is Tauri's way of
//! saying "run this on a worker thread": nothing here touches the window
//! handle, and the frontend contract is unchanged -- `invoke` returns a promise
//! either way.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod previews;

use hura_client::history::{Found, History};
use hura_client::{Incoming, Remote, Remotes, Sink};
use hura_core::agent_auth::AgentAuthOp;
use hura_core::chat::{ChatCommand, ChatEntry, ChatFrame, Review, ReviewChange, ReviewDraft};
use hura_core::cloud::{Account as CloudAccount, Device as CloudDevice, Status as CloudStatus};
use hura_core::comments::{Comment, NewComment};
use hura_core::endpoints::Route;
use hura_core::events::FeedEvent;
use hura_core::files::{Dir, FileText, FoundPaths, Picture, TailText};
use hura_core::git::{Against, FileDiff, Status as GitStatus};
use hura_core::integrations::View as IntegrationsView;
use hura_core::ops::{NewOptions, NewSession, Picked, Poll};
use hura_core::policy::View as PolicyView;
use hura_core::projects::{NewProject, Project};
use hura_core::queue::Queue;
use hura_core::repos::Listing;
use hura_core::session::Session;
use hura_core::settings::{Settings, SettingsView};
use hura_core::tracker::{Configured, Inbox, Source as TrackerSource};
use hura_proto::stream::{Channel, ChannelId, ClientFrame, ServerFrame};
use hura_proto::{FailureKind, GitOp, McpOp, Reply, Request, UpdateView};
use serde::Serialize;
use serde_json::json;
use tauri::{Emitter as _, Manager as _};

/// What a failed command looks like in the webview.
///
/// It was a bare string, on the grounds that every one of these is shown to a
/// person rather than branched on, and that when something did need to branch
/// this would grow a field rather than have the UI parse English.
///
/// The `message` is still the server's own words. What the kind decides is how
/// they are drawn.
#[derive(Debug, Clone, Serialize)]
struct Failed {
    kind: FailureKind,
    message: String,
}

fn to_message(e: hura_client::Error) -> Failed {
    let message = e.to_string();
    Failed {
        // A transport error and a reply that was not a reply are both failures
        // of this request; only the server's own `Failure` carries a kind.
        kind: match e {
            hura_client::Error::Failed(f) => f.kind,
            _ => FailureKind::Failed,
        },
        message,
    }
}

/// The same shape for a failure this side produced: no pairing, no such server.
fn failed(message: impl std::fmt::Display) -> Failed {
    Failed {
        kind: FailureKind::Failed,
        message: message.to_string(),
    }
}

/// The list of paired servers would not read or write: the file's own
/// problem, said without the errno.
fn remotes_failed(e: std::io::Error) -> Failed {
    failed(format!(
        "could not read the list of paired servers: {}",
        hura_core::plain::io(&e)
    ))
}

/// An answer from hura cloud in a shape this build does not know, which is a
/// version gap: serde's `invalid type: null, expected a string at line 1` is
/// the detail, and updating is the remedy.
fn unreadable(_: serde_json::Error) -> Failed {
    failed("hura cloud answered in a form this version cannot read; it may need updating")
}

/// A paired server, as the picker shows it. No token: it is a credential, and
/// the webview has no use for one it can never present.
#[derive(Debug, Clone, Serialize)]
struct ServerSummary {
    name: String,
    address: String,
}

#[tauri::command(async)]
fn servers() -> Result<Vec<ServerSummary>, Failed> {
    let remotes = Remotes::load().map_err(remotes_failed)?;
    Ok(remotes
        .list()
        .iter()
        .map(|r| ServerSummary {
            name: r.name.clone(),
            address: r.address(),
        })
        .collect())
}

/// What pairing produced: the server just added, the list it is now in, and
/// the version of the `hurad` that answered.
///
/// The version is in here because it is the proof: a pairing string is a claim
/// about an address, and a version that came back over the pinned connection is
/// that claim answered. Hand-written like [`ServerSummary`], being the bridge's
/// own shape rather than a message on the wire.
#[derive(Debug, Clone, Serialize)]
struct Paired {
    server: ServerSummary,
    servers: Vec<ServerSummary>,
    version: String,
}

/// Pair with a server from the window, rather than from a terminal.
///
/// The whole of the checking is `hura_client::pair`, which is what `hura connect`
/// calls -- so a string this window accepts is one the CLI would accept, and a
/// server it refuses is refused for the same stated reason. This command exists
/// because the alternative on Windows is installing a CLI whose other half
/// cannot run there at all.
#[tauri::command(async)]
fn connect(pairing: String, name: Option<String>) -> Result<Paired, Failed> {
    let (remote, hello) = hura_client::pair(&pairing, name.as_deref()).map_err(failed)?;
    Ok(Paired {
        server: ServerSummary {
            name: remote.name.clone(),
            address: remote.address(),
        },
        servers: servers()?,
        version: hello.version,
    })
}

/// Forget one, which is `hura remotes --forget`.
///
/// It drops a token this machine holds and nothing on the server: the server
/// stops accepting one when `hurad revoke` says so, which is the half that
/// matters if the token has been somewhere it should not.
#[tauri::command(async)]
fn forget(name: String) -> Result<Vec<ServerSummary>, Failed> {
    let mut remotes = Remotes::load().map_err(remotes_failed)?;
    if !remotes.remove(&name) {
        return Err(failed(format!("no server named `{name}`")));
    }
    remotes.save().map_err(remotes_failed)?;
    servers()
}

/// What the about screen says: this window's version, and the server's.
///
/// The two release on their own and their numbers are not expected to match;
/// what has to match is the protocol each speaks, so that is what the screen
/// warns about.
///
/// The server half is asked fresh rather than remembered from pairing, because
/// `hurad` updates itself and the version it paired at is a fact about last
/// month. Unauthenticated -- it is `GET /version` -- so a revoked token still
/// gets an answer here, which is the moment somebody wants one.
#[derive(Debug, Clone, Serialize)]
struct About {
    desktop: String,
    /// Whether this build can replace itself. The plugin is compiled in on
    /// Windows and the Mac only; see `Update.tsx`.
    updater: bool,
    /// The protocol this window speaks, `hura_proto::VERSION`.
    protocol: u32,
    server_version: Option<String>,
    server_protocol: Option<u32>,
    server_error: Option<String>,
}

#[tauri::command(async)]
fn about(server: Option<String>) -> About {
    let hello = server.map(|name| remote(&name).and_then(|r| r.hello().map_err(to_message)));
    let (server_version, server_protocol, server_error) = match hello {
        Some(Ok(h)) => (Some(h.version), Some(h.protocol), None),
        Some(Err(e)) => (None, None, Some(e.message)),
        None => (None, None, None),
    };
    About {
        desktop: env!("CARGO_PKG_VERSION").into(),
        updater: cfg!(any(windows, target_os = "macos")),
        protocol: hura_proto::VERSION,
        server_version,
        server_protocol,
        server_error,
    }
}

fn remote(name: &str) -> Result<Remote, Failed> {
    let remotes = Remotes::load().map_err(remotes_failed)?;
    remotes.select(Some(name)).cloned().map_err(failed)
}

/// The reply a request was supposed to produce, or a message saying it was not.
///
/// A server answering a `Diff` with a `Policy` is a bug rather than a state to
/// handle, but it has to fail as something the window can show rather than as a
/// panic that takes the process with it.
macro_rules! expect_reply {
    ($reply:expr, $pattern:pat => $value:expr, $what:literal) => {
        match $reply {
            $pattern => Ok($value),
            _ => Err(crate::failed(format!(
                "the server answered something other than {}",
                $what
            ))),
        }
    };
}

/// The server's version against the newest release, and anything already
/// downloaded. Asks github, so it is the about screen's *Check* rather than
/// something done on a timer.
#[tauri::command(async)]
fn server_update_status(server: String) -> Result<UpdateView, Failed> {
    let reply = remote(&server)?
        .call(Request::UpdateStatus)
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Update(view) => view, "the server's update status")
}

/// Have the server download the newest release and stage it for its next
/// start. Installs nothing; `server_restart` is what applies it.
#[tauri::command(async)]
fn server_update(server: String) -> Result<UpdateView, Failed> {
    let reply = remote(&server)?.call(Request::Update).map_err(to_message)?;
    expect_reply!(reply, Reply::Update(view) => view, "the server's update status")
}

/// Restart the server, and wait for it to answer again. Answers with the
/// version it came back as.
///
/// The old server goes on answering for a moment after it says it is
/// restarting -- long enough to have written that answer -- so the first look
/// waits past that rather than mistaking the old one for the new.
#[tauri::command(async)]
fn server_restart(server: String) -> Result<String, Failed> {
    let remote = remote(&server)?;
    let reply = remote.call(Request::Restart).map_err(to_message)?;
    let expected = expect_reply!(reply, Reply::Restarting { version } => version, "a restart")?;
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        match remote.hello() {
            Ok(hello) => return Ok(hello.version),
            Err(_) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            Err(e) => {
                return Err(failed(format!(
                    "the server said it would come back as {expected}, and has not answered for a minute: {e}"
                )));
            }
        }
    }
}

#[tauri::command(async)]
fn sessions(app: tauri::AppHandle, server: String) -> Result<Vec<Session>, Failed> {
    let reply = remote(&server)?.call(Request::Ls).map_err(to_message)?;
    let sessions = expect_reply!(reply, Reply::Ls { sessions, .. } => sessions, "a session list")?;
    // What each is called, for when the list no longer says: a removed
    // session's conversations are still searched, under its title.
    if let Ok(mut history) = app.state::<Kept>().0.lock() {
        for s in &sessions {
            let _ = history.name(&server, &s.name, s.title.as_deref(), s.project.as_deref());
        }
    }
    Ok(sessions)
}

/// End a session: its sandbox, and its record.
///
/// Answers with the refreshed list, so the window redraws from the server's
/// account rather than dropping the row it had. The confirmation belongs to the
/// window -- see `Tree.tsx` -- because this is not undoable and the agent
/// inside may be part-way through something.
///
/// Its conversations are caught up first, since the sandbox is the only place
/// they are and it is about to go; a session with no host to ask, or none
/// answering, is removed all the same with what was already kept.
#[tauri::command(async)]
fn destroy(app: tauri::AppHandle, server: String, name: String) -> Result<Vec<Session>, Failed> {
    let _ = catch_up(&app, &server, &name, None);
    let reply = remote(&server)?
        .call(Request::Destroy { name: name.clone() })
        .map_err(to_message)?;
    let sessions = expect_reply!(reply, Reply::Ls { sessions, .. } => sessions, "a session list")?;
    if let Ok(mut history) = app.state::<Kept>().0.lock() {
        let _ = history.removed(&server, &name);
    }
    Ok(sessions)
}

/// Rename a session: its title, the one part of its name nothing is keyed
/// by. Answers with the list, as destroying does.
#[tauri::command(async)]
fn retitle(server: String, name: String, title: String) -> Result<Vec<Session>, Failed> {
    let reply = remote(&server)?
        .call(Request::Retitle { name, title })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Ls { sessions, .. } => sessions, "a session list")
}

/// Put the sessions of one project in this order. Answers with the list.
#[tauri::command(async)]
fn reorder_sessions(server: String, names: Vec<String>) -> Result<Vec<Session>, Failed> {
    let reply = remote(&server)?
        .call(Request::ReorderSessions { names })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Ls { sessions, .. } => sessions, "a session list")
}

/// Pin, settle or snooze a session, or undo one of those. Answers with the
/// list, which is where the server's own clock stamped a settle.
#[tauri::command(async)]
fn triage(
    server: String,
    name: String,
    change: hura_core::triage::Change,
) -> Result<Vec<Session>, Failed> {
    let reply = remote(&server)?
        .call(Request::Triage { name, change })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Ls { sessions, .. } => sessions, "a session list")
}

/// Put these sessions in one of their project's groups, or with `None` in
/// none. Answers with the list.
#[tauri::command(async)]
fn set_group(
    server: String,
    names: Vec<String>,
    group: Option<String>,
) -> Result<Vec<Session>, Failed> {
    let reply = remote(&server)?
        .call(Request::SetGroup { names, group })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Ls { sessions, .. } => sessions, "a session list")
}

#[tauri::command(async)]
fn poll(server: String, name: String) -> Result<Poll, Failed> {
    let reply = remote(&server)?
        .call(Request::Poll { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Poll(poll) => poll, "a poll")
}

#[tauri::command(async)]
fn policy(server: String, name: String) -> Result<PolicyView, Failed> {
    let reply = remote(&server)?
        .call(Request::Policy { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Policy(view) => view, "a policy")
}

/// The feed, each event with the endpoint it was about.
///
/// The target is derived here, on this side of the bridge, rather than sent by
/// the server: it is a reading of the subject, and reading it with this build's
/// parser means an older `hurad` still gets the allow and block buttons.
#[tauri::command(async)]
fn events(server: String, name: String) -> Result<Vec<FeedEvent>, Failed> {
    let reply = remote(&server)?
        .call(Request::Events { name })
        .map_err(to_message)?;
    let events = expect_reply!(reply, Reply::Events { events } => events, "an event feed")?;
    Ok(events.into_iter().map(FeedEvent::from).collect())
}

/// Open an endpoint to a session, and to every new one when `everywhere`.
/// Answers with the policy re-read.
#[tauri::command(async)]
fn allow(
    server: String,
    name: String,
    endpoint: String,
    everywhere: bool,
) -> Result<PolicyView, Failed> {
    let reply = remote(&server)?
        .call(Request::Allow {
            name,
            endpoint,
            everywhere,
        })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Policy(view) => view, "a policy")
}

/// Open only some methods and paths of an endpoint to a session, and to every
/// new one when `everywhere`. Answers with the policy re-read.
#[tauri::command(async)]
fn allow_paths(
    server: String,
    name: String,
    endpoint: String,
    routes: Vec<Route>,
    everywhere: bool,
) -> Result<PolicyView, Failed> {
    let reply = remote(&server)?
        .call(Request::AllowPaths {
            name,
            endpoint,
            routes,
            everywhere,
        })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Policy(view) => view, "a policy")
}

/// Close an endpoint to a session, and to every new one when `everywhere`.
#[tauri::command(async)]
fn block(
    server: String,
    name: String,
    endpoint: String,
    everywhere: bool,
) -> Result<PolicyView, Failed> {
    let reply = remote(&server)?
        .call(Request::Block {
            name,
            endpoint,
            everywhere,
        })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Policy(view) => view, "a policy")
}

/// Take an endpoint off the global lists. Answers with this session's policy.
#[tauri::command(async)]
fn unlist(server: String, name: String, endpoint: String) -> Result<PolicyView, Failed> {
    let reply = remote(&server)?
        .call(Request::Unlist { name, endpoint })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Policy(view) => view, "a policy")
}

/// Have the runtime read each request to an endpoint, so a refused one is
/// said by its path. Lets nothing through.
#[tauri::command(async)]
fn watch_requests(server: String, name: String, endpoint: String) -> Result<PolicyView, Failed> {
    let reply = remote(&server)?
        .call(Request::Watch { name, endpoint })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Policy(view) => view, "a policy")
}

/// Remove one of a session's own rules. Answers with its policy re-read.
#[tauri::command(async)]
fn remove_rule(server: String, name: String, id: String) -> Result<PolicyView, Failed> {
    let reply = remote(&server)?
        .call(Request::RemoveRule { name, id })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Policy(view) => view, "a policy")
}

#[tauri::command(async)]
fn diff(server: String, name: String) -> Result<String, Failed> {
    let reply = remote(&server)?
        .call(Request::Diff { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Diff { body } => body, "a diff")
}

/// The working copy as git describes it, and the result of doing something to
/// it. Both answer the same way, so the window has one shape to handle.
#[derive(Serialize)]
struct GitAnswer {
    said: String,
    status: GitStatus,
}

#[tauri::command(async)]
fn git_status(server: String, name: String) -> Result<GitAnswer, Failed> {
    let reply = remote(&server)?
        .call(Request::GitStatus { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Git { said, status } => GitAnswer { said, status }, "a git status")
}

#[tauri::command(async)]
fn git(server: String, name: String, action: GitOp) -> Result<GitAnswer, Failed> {
    let reply = remote(&server)?
        .call(Request::Git { name, action })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Git { said, status } => GitAnswer { said, status }, "a git status")
}

#[tauri::command(async)]
fn git_diff(
    server: String,
    name: String,
    path: String,
    against: Against,
) -> Result<FileDiff, Failed> {
    let reply = remote(&server)?
        .call(Request::GitDiff {
            name,
            path,
            against,
        })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::GitDiff(diff) => diff, "a file diff")
}

/// One directory of a worktree's working copy.
#[tauri::command(async)]
fn files(server: String, name: String, path: String) -> Result<Dir, Failed> {
    let reply = remote(&server)?
        .call(Request::Files { name, path })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Files(dir) => dir, "a directory")
}

/// Paths in a worktree's working copy that match what is typed after `@` in
/// the composer.
#[tauri::command(async)]
fn find_files(server: String, name: String, query: String) -> Result<FoundPaths, Failed> {
    let reply = remote(&server)?
        .call(Request::FindFiles {
            name,
            query,
            limit: 50,
        })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Found(found) => found, "paths")
}

/// The end of a file in a worktree's sandbox: a background command's output.
#[tauri::command(async)]
fn tail_file(server: String, name: String, path: String) -> Result<TailText, Failed> {
    let reply = remote(&server)?
        .call(Request::TailFile {
            name,
            path,
            bytes: 64 * 1024,
        })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Tail(tail) => tail, "the end of a file")
}

#[tauri::command(async)]
fn file(server: String, name: String, path: String) -> Result<FileText, Failed> {
    let reply = remote(&server)?
        .call(Request::File { name, path })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::File(text) => text, "a file")
}

/// An image a reply names, from anywhere in a worktree's sandbox.
#[tauri::command(async)]
fn picture(server: String, name: String, path: String) -> Result<Picture, Failed> {
    let reply = remote(&server)?
        .call(Request::Picture { name, path })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Picture(picture) => picture, "an image")
}

/// A file out of a worktree's sandbox, saved in the Downloads folder and shown
/// there: where it was saved. Here rather than in the webview so the bytes go
/// straight from the reply to the disk, and never through the bridge twice.
#[tauri::command(async)]
fn download(
    app: tauri::AppHandle,
    server: String,
    name: String,
    path: String,
) -> Result<String, Failed> {
    use tauri::Manager as _;
    use tauri_plugin_opener::OpenerExt as _;
    let reply = remote(&server)?
        .call(Request::Download { name, path })
        .map_err(to_message)?;
    let fetched = expect_reply!(reply, Reply::Download(f) => f, "a file")?;
    let raw = hura_proto::stream::bytes::decode(&fetched.data)
        .ok_or_else(|| failed("the file came back malformed"))?;
    let dir = app
        .path()
        .download_dir()
        .map_err(|_| failed("this computer has no Downloads folder to save it in"))?;
    let saved = unclaimed(&dir, &fetched.name);
    std::fs::write(&saved, raw).map_err(|e| {
        failed(format!(
            "could not save {}: {}",
            saved.display(),
            hura_core::plain::io(&e)
        ))
    })?;
    // Shown rather than opened: a script or a page the agent wrote is not
    // something to run with a double click nobody made.
    app.opener().reveal_item_in_dir(&saved).ok();
    Ok(saved.display().to_string())
}

/// A name in `dir` nothing has yet, the way a browser picks one: `shot.png`,
/// then `shot (1).png`. Never over a file already there.
fn unclaimed(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let name = if name.is_empty() { "download" } else { name };
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut path = dir.join(name);
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    path
}

/// A worktree's shells, and whether its agent is running beside them. The
/// webview's shape for `Reply::Shells`.
#[derive(Serialize)]
struct Shells {
    shells: Vec<String>,
    agent: bool,
}

fn shells_of(reply: Reply) -> Result<Shells, Failed> {
    expect_reply!(reply, Reply::Shells { shells, agent } => Shells { shells, agent }, "a shell list")
}

/// The shells open beside a worktree's agent.
#[tauri::command(async)]
fn shells(server: String, name: String) -> Result<Shells, Failed> {
    shells_of(
        remote(&server)?
            .call(Request::Shells { name })
            .map_err(to_message)?,
    )
}

#[tauri::command(async)]
fn new_shell(server: String, name: String, run: Option<String>) -> Result<Shells, Failed> {
    shells_of(
        remote(&server)?
            .call(Request::NewShell { name, run })
            .map_err(to_message)?,
    )
}

#[tauri::command(async)]
fn kill_shell(server: String, name: String, tmux: String) -> Result<Shells, Failed> {
    shells_of(
        remote(&server)?
            .call(Request::KillShell { name, tmux })
            .map_err(to_message)?,
    )
}

/// Start an agent in a terminal session whose last one was closed.
#[tauri::command(async)]
fn new_agent(server: String, name: String) -> Result<Shells, Failed> {
    shells_of(
        remote(&server)?
            .call(Request::NewAgent { name })
            .map_err(to_message)?,
    )
}

/// A chat session's conversations, and the one just opened when that is what
/// was asked. The webview's shape for `Reply::Chats`.
#[derive(Serialize)]
struct Chats {
    chats: Vec<String>,
    opened: Option<String>,
}

fn chats_of(reply: Reply) -> Result<Chats, Failed> {
    expect_reply!(reply, Reply::Chats { chats, opened } => Chats { chats, opened }, "a conversation list")
}

#[tauri::command(async)]
fn chats(server: String, name: String) -> Result<Chats, Failed> {
    chats_of(
        remote(&server)?
            .call(Request::Chats { name })
            .map_err(to_message)?,
    )
}

#[tauri::command(async)]
fn new_chat(
    server: String,
    name: String,
    fork: Option<String>,
    at: Option<String>,
) -> Result<Chats, Failed> {
    chats_of(
        remote(&server)?
            .call(Request::NewChat { name, fork, at })
            .map_err(to_message)?,
    )
}

/// Ending a conversation forgets its transcript on the host, so it is caught
/// up here first, as a removed session's are.
#[tauri::command(async)]
fn close_chat(
    app: tauri::AppHandle,
    server: String,
    name: String,
    conv: String,
) -> Result<Chats, Failed> {
    let _ = catch_up(&app, &server, &name, Some(&conv));
    let chats = chats_of(
        remote(&server)?
            .call(Request::CloseChat {
                name: name.clone(),
                conv: conv.clone(),
            })
            .map_err(to_message)?,
    )?;
    if let Ok(mut history) = app.state::<Kept>().0.lock() {
        let _ = history.ended(&server, &name, &conv);
    }
    Ok(chats)
}

/// Every conversation this machine has kept, searched. See
/// [`hura_client::history`].
#[tauri::command(async)]
fn history_search(app: tauri::AppHandle, query: String) -> Result<Found, Failed> {
    let kept = app.state::<Kept>();
    let mut history = kept.0.lock().map_err(failed)?;
    history.search(&query).map_err(failed)
}

/// One kept conversation whole, for one that exists nowhere else.
#[tauri::command(async)]
fn history_transcript(
    app: tauri::AppHandle,
    server: String,
    session_key: String,
    conv_key: String,
) -> Result<Vec<ChatEntry>, Failed> {
    let kept = app.state::<Kept>();
    let history = kept.0.lock().map_err(failed)?;
    history
        .transcript(&server, &session_key, &conv_key)
        .map_err(failed)
}

/// Keep what a session's hosts have that this machine has not seen: the
/// conversations no pane has had open.
#[tauri::command(async)]
fn history_catch_up(app: tauri::AppHandle, server: String, name: String) -> Result<(), Failed> {
    catch_up(&app, &server, &name, None)
}

#[tauri::command(async)]
fn comments(server: String, name: String) -> Result<Vec<Comment>, Failed> {
    let reply = remote(&server)?
        .call(Request::Comments { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Comments { comments } => comments, "a review")
}

#[tauri::command(async)]
fn comment(server: String, name: String, comment: NewComment) -> Result<Vec<Comment>, Failed> {
    let reply = remote(&server)?
        .call(Request::Comment { name, comment })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Comments { comments } => comments, "a review")
}

#[tauri::command(async)]
fn uncomment(server: String, name: String, id: u64) -> Result<Vec<Comment>, Failed> {
    let reply = remote(&server)?
        .call(Request::Uncomment { name, id })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Comments { comments } => comments, "a review")
}

/// Send the review to the agent. Answers with the message it sent.
#[tauri::command(async)]
fn send_comments(server: String, name: String) -> Result<String, Failed> {
    let reply = remote(&server)?
        .call(Request::SendComments { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Told { message } => message, "a delivered review")
}

/// Send what a pull request's reviewers said to the agent of the session that
/// owns it. Read here, with the tracker's token, and handed to the session's
/// server, which leaves out what that agent has heard already: see
/// `hura_core::comments`. Answers with the message, empty when there was
/// nothing new, and with nothing asked of the server when nobody has said
/// anything still open.
#[tauri::command(async)]
fn send_pull_comments(
    server: String,
    name: String,
    tracker: String,
    repo: String,
    id: String,
) -> Result<String, Failed> {
    let pull: hura_core::tracker::PullDetail =
        on_tracker("pull", &tracker, json!({ "repo": repo, "id": id }))?;
    let remarks = hura_core::comments::pull_remarks(&pull);
    if remarks.is_empty() {
        return Ok(String::new());
    }
    let reply = remote(&server)?
        .call(Request::SendPullComments {
            name,
            key: pull.key,
            remarks,
        })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Told { message } => message, "a delivered review")
}

/// A review session's drafts, as its host keeps them.
#[tauri::command(async)]
fn review(server: String, name: String) -> Result<Review, Failed> {
    let reply = remote(&server)?
        .call(Request::Review { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Review { review } => review, "a review")
}

/// Do something to a review session's drafts. Answers with the draft.
#[tauri::command(async)]
fn change_review(
    server: String,
    name: String,
    change: ReviewChange,
) -> Result<Option<ReviewDraft>, Failed> {
    let reply = remote(&server)?
        .call(Request::ChangeReview {
            name,
            change: Box::new(change),
        })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::ReviewDraft { draft } => draft, "a draft")
}

/// The projects on the server: what the tree is grouped under.
#[tauri::command(async)]
fn projects(server: String) -> Result<Vec<Project>, Failed> {
    let reply = remote(&server)?
        .call(Request::Projects)
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Projects { projects } => projects, "a project list")
}

#[tauri::command(async)]
fn new_project(server: String, project: NewProject) -> Result<Vec<Project>, Failed> {
    let reply = remote(&server)?
        .call(Request::NewProject(project))
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Projects { projects } => projects, "a project list")
}

#[tauri::command(async)]
fn forget_project(server: String, name: String) -> Result<Vec<Project>, Failed> {
    let reply = remote(&server)?
        .call(Request::ForgetProject { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Projects { projects } => projects, "a project list")
}

/// Make, rename or remove one of a project's groups of worktrees. Answers
/// with the projects, which is where the groups are kept.
#[tauri::command(async)]
fn group(
    server: String,
    project: String,
    change: hura_core::projects::GroupChange,
) -> Result<Vec<Project>, Failed> {
    let reply = remote(&server)?
        .call(Request::Group { project, change })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Projects { projects } => projects, "a project list")
}

#[tauri::command(async)]
fn reorder_projects(server: String, names: Vec<String>) -> Result<Vec<Project>, Failed> {
    let reply = remote(&server)?
        .call(Request::ReorderProjects { names })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Projects { projects } => projects, "a project list")
}

/// What a project's new worktrees start with.
#[tauri::command(async)]
fn set_project_defaults(
    server: String,
    name: String,
    defaults: hura_core::projects::ProjectDefaults,
) -> Result<Vec<Project>, Failed> {
    let reply = remote(&server)?
        .call(Request::SetProjectDefaults { name, defaults })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Projects { projects } => projects, "a project list")
}

/// The repositories the *server* can see, for the picker.
///
/// The server's and not this machine's: a checkout is only a way of naming a
/// remote, but which checkouts exist is a fact about the machine that will do
/// the cloning, and `repo_roots` is configured there.
#[tauri::command(async)]
fn repos(server: String) -> Result<Listing, Failed> {
    let reply = remote(&server)?.call(Request::Repos).map_err(to_message)?;
    expect_reply!(reply, Reply::Repos(listing) => listing, "a repository list")
}

#[tauri::command(async)]
fn inspect(server: String, path: String, branch: Option<String>) -> Result<Picked, Failed> {
    let reply = remote(&server)?
        .call(Request::Inspect { path, branch })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Inspect(picked) => picked, "repository facts")
}

#[tauri::command(async)]
fn new_options(server: String) -> Result<NewOptions, Failed> {
    let reply = remote(&server)?
        .call(Request::NewOptions)
        .map_err(to_message)?;
    expect_reply!(reply, Reply::NewOptions(options) => options, "the create options")
}

/// Ask for a session. Answers as soon as the server has accepted the request,
/// which is before the session exists: it appears in the list a moment later,
/// in `creating`.
#[tauri::command(async)]
fn create(server: String, session: NewSession) -> Result<String, Failed> {
    // A session from a pull request is a request of its own, so a server that
    // predates it refuses it rather than making a new branch with the pull
    // request's name. See `Request::CreateFromPull`.
    let from_pull = session.pull.is_some();
    let request = if from_pull {
        Request::CreateFromPull(Box::new(session))
    } else {
        Request::Create(Box::new(session))
    };
    let reply = remote(&server)?.call(request).map_err(|e| {
        let said = to_message(e);
        if from_pull && said.message.contains("`create-from-pull`") {
            failed(
                "this server is from before sessions could start from a pull request; \
                 `hurad update` on it brings it up to date",
            )
        } else {
            said
        }
    })?;
    expect_reply!(reply, Reply::Created { name } => name, "a created session")
}

/// What is waiting on a server: sessions queued or scheduled to start, and
/// messages waiting to be said.
#[tauri::command(async)]
fn queue(server: String) -> Result<Queue, Failed> {
    queue_call(&server, Request::Queue)
}

/// Start a session later: at `at`, in seconds since the epoch, or once the
/// queue has room when `at` is null; and with `repeat`, again and again.
#[tauri::command(async)]
fn enqueue(
    server: String,
    session: NewSession,
    at: Option<u64>,
    repeat: Option<hura_core::queue::Repeat>,
) -> Result<Queue, Failed> {
    queue_call(
        &server,
        Request::Enqueue {
            new: Box::new(session),
            at,
            repeat,
        },
    )
}

#[tauri::command(async)]
fn unqueue(server: String, id: u64) -> Result<Queue, Failed> {
    queue_call(&server, Request::Unqueue { id })
}

#[tauri::command(async)]
fn start_queued(server: String, id: u64) -> Result<Queue, Failed> {
    queue_call(&server, Request::StartQueued { id })
}

/// Say something to a session's agent once it has finished its turn, and not
/// before `at` when there is one; with `repeat`, again and again.
#[tauri::command(async)]
fn queue_message(
    server: String,
    name: String,
    text: String,
    at: Option<u64>,
    repeat: Option<hura_core::queue::Repeat>,
) -> Result<Queue, Failed> {
    queue_call(
        &server,
        Request::QueueMessage {
            name,
            text,
            at,
            repeat,
        },
    )
}

fn queue_call(server: &str, request: Request) -> Result<Queue, Failed> {
    let reply = remote(server)?.call(request).map_err(to_message)?;
    expect_reply!(reply, Reply::Queue(queue) => queue, "the queue")
}

/// What the server holds on a session's behalf: the MCP catalog and what each
/// managed container is doing, the secret names, and the uploaded skills.
#[tauri::command(async)]
fn integrations(server: String) -> Result<IntegrationsView, Failed> {
    let reply = remote(&server)?
        .call(Request::Integrations)
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Integrations(view) => view, "the integrations view")
}

#[tauri::command(async)]
fn mcp(server: String, name: String, action: McpOp) -> Result<IntegrationsView, Failed> {
    let reply = remote(&server)?
        .call(Request::Mcp { name, action })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Integrations(view) => view, "the integrations view")
}

/// Store a secret on the server, or forget it.
///
/// The value goes one way. There is no command here that reads one back and no
/// reply that carries one, so a token typed into this window is in this
/// process's memory for the length of one request and in the server's store
/// afterwards -- and never in the webview at all.
#[tauri::command(async)]
fn secret(server: String, name: String, value: Option<String>) -> Result<IntegrationsView, Failed> {
    let reply = remote(&server)?
        .call(Request::Secret { name, value })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Integrations(view) => view, "the integrations view")
}

/// The account's trackers, as the window may see them: whether each has a
/// token, never the token.
///
/// **Kept on hura cloud, never on this machine or the hura server's.** The
/// tokens are logins to somebody's tickets: the account keeps them encrypted
/// and reads the trackers there, the same on every device. Signed out, there
/// are none.
#[tauri::command(async)]
fn trackers() -> Result<Vec<Configured>, Failed> {
    if !cloud().signed_in() {
        return Ok(Vec::new());
    }
    cloud().trackers().map_err(cloud_failed)
}

#[tauri::command(async)]
fn add_tracker(tracker: TrackerSource, token: Option<String>) -> Result<Vec<Configured>, Failed> {
    let source = checked_source(&tracker)?;
    let token = token.as_deref().map(str::trim).filter(|t| !t.is_empty());
    signed_in()?
        .add_tracker(&source, token)
        .map_err(cloud_failed)
}

#[tauri::command(async)]
fn set_tracker_token(name: String, token: String) -> Result<Vec<Configured>, Failed> {
    signed_in()?
        .set_token(&name, token.trim())
        .map_err(cloud_failed)
}

/// Change a tracker's filters, or whether it hides what you created. Its
/// token stays where it is and is not sent back for this.
///
/// Checked by the service rather than here: it knows what a tracker
/// connected through its own sign-in needs, and a Jira one, which has no
/// email, would be refused by the check here.
#[tauri::command(async)]
fn edit_tracker(name: String, tracker: TrackerSource) -> Result<Vec<Configured>, Failed> {
    signed_in()?
        .edit_tracker(&name, &tracker)
        .map_err(cloud_failed)
}

#[tauri::command(async)]
fn forget_tracker(name: String) -> Result<Vec<Configured>, Failed> {
    signed_in()?.forget_tracker(&name).map_err(cloud_failed)
}

/// Trimmed, named and able to work, or why not, made here before the service
/// is asked so a typo is answered without a round trip.
fn checked_source(source: &TrackerSource) -> Result<TrackerSource, Failed> {
    let source = source.normalized();
    match source.problem() {
        Some(problem) => Err(failed(problem)),
        None => Ok(source),
    }
}

/// hura cloud, or why a tracker cannot be used without it.
fn signed_in() -> Result<&'static hura_client::cloud::Cloud, Failed> {
    if cloud().signed_in() {
        Ok(cloud())
    } else {
        Err(failed(
            "sign in to hura cloud, in settings, to use trackers",
        ))
    }
}

// hura cloud: signing this machine in, and the account and its devices.
// Signed out, the hura servers and their sessions work as ever; only the
// trackers above need it.

fn cloud() -> &'static hura_client::cloud::Cloud {
    static CLOUD: std::sync::OnceLock<hura_client::cloud::Cloud> = std::sync::OnceLock::new();
    CLOUD.get_or_init(hura_client::cloud::Cloud::new)
}

fn cloud_failed(e: hura_client::cloud::Failure) -> Failed {
    failed(e.message)
}

/// Who this machine is signed in as, or nothing: read from the session file,
/// without asking the service.
#[tauri::command(async)]
fn cloud_status() -> Option<CloudStatus> {
    cloud().session().map(|s| CloudStatus { email: s.email })
}

#[tauri::command(async)]
fn cloud_send_code(email: String) -> Result<(), Failed> {
    cloud().send_code(email.trim()).map_err(cloud_failed)
}

/// Sign this machine in with the emailed code, under its computer name.
#[tauri::command(async)]
fn cloud_verify(email: String, code: String) -> Result<CloudStatus, Failed> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let session = cloud()
        .verify(email.trim(), &code, &computer_name(), std::env::consts::OS)
        .map_err(cloud_failed)?;
    Ok(CloudStatus {
        email: session.email,
    })
}

/// Sign this machine in with Apple, in the system's browser, under its
/// computer name. Waits until the browser comes back, ten minutes pass, or
/// another sign-in with Apple starts or is cancelled.
#[tauri::command(async)]
fn cloud_sign_in_with_apple(app: tauri::AppHandle) -> Result<CloudStatus, Failed> {
    use std::sync::atomic::Ordering;
    use tauri_plugin_opener::OpenerExt as _;
    let mine = APPLE_SIGN_IN.fetch_add(1, Ordering::SeqCst) + 1;
    let open = |url: &str| {
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|e| e.to_string())
    };
    let stop = || APPLE_SIGN_IN.load(Ordering::SeqCst) != mine;
    let session = cloud()
        .sign_in_with_apple(&computer_name(), std::env::consts::OS, &open, &stop)
        .map_err(cloud_failed)?;
    Ok(CloudStatus {
        email: session.email,
    })
}

/// Stops waiting for the browser.
#[tauri::command(async)]
fn cloud_cancel_apple() {
    APPLE_SIGN_IN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

/// Which sign-in with Apple is the one being waited for: each start, and
/// each cancel, moves it on, and one that is not current gives up.
static APPLE_SIGN_IN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[tauri::command(async)]
fn cloud_sign_out() {
    cloud().sign_out();
}

#[tauri::command(async)]
fn cloud_account() -> Result<CloudAccount, Failed> {
    cloud().account().map_err(cloud_failed)
}

/// Everything hura cloud keeps about the account, saved as JSON in the
/// Downloads folder: where it was saved.
#[tauri::command(async)]
fn cloud_export(app: tauri::AppHandle) -> Result<String, Failed> {
    use tauri::Manager as _;
    let export = cloud().export().map_err(cloud_failed)?;
    let dir = app
        .path()
        .download_dir()
        .map_err(|_| failed("this computer has no Downloads folder to save it in"))?;
    let day = export["exported_at"]
        .as_str()
        .and_then(|t| t.get(..10))
        .unwrap_or("export")
        .to_string();
    let path = dir.join(format!("hura-account-{day}.json"));
    let text = serde_json::to_string_pretty(&export).map_err(|e| failed(e.to_string()))?;
    std::fs::write(&path, text).map_err(|e| {
        failed(format!(
            "could not save {}: {}",
            path.display(),
            hura_core::plain::io(&e)
        ))
    })?;
    Ok(path.display().to_string())
}

/// Opens the browser at Stripe to subscribe, or, `manage`, to change or
/// cancel the subscription.
#[tauri::command(async)]
fn cloud_billing(app: tauri::AppHandle, manage: bool) -> Result<(), Failed> {
    use tauri_plugin_opener::OpenerExt as _;
    let url = cloud().billing_url(manage).map_err(cloud_failed)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| failed(format!("could not open the browser: {e}")))
}

/// Deletes the account, on every device, and signs this machine out.
#[tauri::command(async)]
fn cloud_delete_account() -> Result<(), Failed> {
    cloud().delete_account().map_err(cloud_failed)
}

#[tauri::command(async)]
fn cloud_devices() -> Result<Vec<CloudDevice>, Failed> {
    cloud().devices().map_err(cloud_failed)
}

#[tauri::command(async)]
fn cloud_sign_out_device(id: String) -> Result<Vec<CloudDevice>, Failed> {
    cloud().sign_out_device(&id).map_err(cloud_failed)?;
    cloud().devices().map_err(cloud_failed)
}

/// The inbox was just looked at in this window, with these waiting
/// (`tracker/id`): signed in, the account's phones clear their badge and the
/// tracker notifications they showed. Signed out, nothing to tell.
#[tauri::command(async)]
fn cloud_set_seen(items: Vec<String>) -> Result<(), Failed> {
    if !cloud().signed_in() {
        return Ok(());
    }
    cloud().set_seen(&items).map_err(cloud_failed)
}

/// The trackers hura cloud can connect through their own sign-in.
#[tauri::command(async)]
fn cloud_connectable() -> Vec<String> {
    if !cloud().signed_in() {
        return Vec::new();
    }
    cloud().connectable().unwrap_or_default()
}

/// Where to send the browser to connect `provider` to the account.
#[tauri::command(async)]
fn cloud_connect(provider: String) -> Result<String, Failed> {
    cloud().connect_url(&provider).map_err(cloud_failed)
}

/// What the window is sent for each batch of changes hura cloud finds.
const TRACKER_CHANGES: &str = "tracker-changes";

/// Keeps hura cloud's stream of the account's tracker changes open while
/// this computer is signed in, for as long as the app runs, and hands each
/// batch to the window. A stream that drops is opened again, sooner while
/// they last and later while they fail.
fn listen(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut wait = std::time::Duration::from_secs(5);
        loop {
            if !cloud().signed_in() {
                std::thread::sleep(std::time::Duration::from_secs(5));
                continue;
            }
            let started = std::time::Instant::now();
            let ended = cloud().events(&mut || {}, &mut |changes| {
                let _ = app.emit(TRACKER_CHANGES, changes);
            });
            // A stream that stayed up a while was a good one: start over.
            if started.elapsed() > std::time::Duration::from_secs(120) {
                wait = std::time::Duration::from_secs(5);
            }
            if let Err(e) = ended {
                eprintln!("hura cloud's stream: {e}");
            }
            std::thread::sleep(wait);
            wait = (wait * 2).min(std::time::Duration::from_secs(120));
        }
    });
}

/// What a device is called in the account's list: the name this computer
/// goes by.
fn computer_name() -> String {
    let ask = |program: &str, args: &[&str]| {
        std::process::Command::new(program)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
    };
    if cfg!(target_os = "macos")
        && let Some(name) = ask("scutil", &["--get", "ComputerName"])
    {
        return name;
    }
    ask("hostname", &[]).unwrap_or_else(|| "computer".into())
}

/// Push this machine's own skills to the server.
///
/// **The reading and the packing happen on this side of the bridge**, which is
/// the whole reason this is a Tauri command and not something the webview does:
/// `~/.claude/skills` is on *this* machine, a webview cannot read it, and the
/// packing is `hura_core::skills::payload` -- the same tar the seeder carries, so
/// there is one definition of what a packed skill is.
///
/// Every skill the agent would load, not a selection: a list to maintain here
/// would be a list that goes stale the first time you add a skill and forget.
#[tauri::command(async)]
fn upload_skills(server: String) -> Result<IntegrationsView, Failed> {
    let mine = hura_core::skills::local();
    if mine.is_empty() {
        return Err(failed(format!(
            "no skills in {} to upload",
            hura_core::skills::host_skills_dir().display()
        )));
    }
    let mut uploads = Vec::new();
    let mut problems = Vec::new();
    for skill in &mine {
        match hura_core::skills::payload(&skill.source) {
            Ok(tar) => uploads.push(hura_core::skills::Upload {
                name: skill.name.clone(),
                origin: skill.source.display().to_string(),
                tar,
            }),
            // One skill that has grown a virtualenv should not stop the rest.
            Err(e) => problems.push(format!("{}: {e}", skill.name)),
        }
    }
    if uploads.is_empty() {
        return Err(failed(format!(
            "none of the skills could be packed: {}",
            problems.join("; ")
        )));
    }
    let reply = remote(&server)?
        .call(Request::UploadSkills { skills: uploads })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Integrations(view) => view, "the integrations view")
}

#[tauri::command(async)]
fn forget_skill(server: String, name: String) -> Result<IntegrationsView, Failed> {
    let reply = remote(&server)?
        .call(Request::ForgetSkill { name })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Integrations(view) => view, "the integrations view")
}

/// What this machine has to upload, for a screen that wants to say so before
/// anything is sent.
#[tauri::command(async)]
fn my_skills() -> Vec<String> {
    hura_core::skills::local()
        .into_iter()
        .map(|s| s.name)
        .collect()
}

/// What is yours on every tracker: the tickets assigned to you or created by
/// you, and the pull requests you opened or that wait on you, as hura cloud
/// reads them.
///
/// The server is asked one thing, and only for the branch names: its
/// `branch_prefix`, so a ticket suggests the branch a session started from it
/// will actually get. A server that cannot be reached costs that and nothing
/// else -- the tickets are still read, under the built-in prefix, and the
/// warning says so.
#[tauri::command(async)]
fn tickets(server: Option<String>) -> Result<Inbox, Failed> {
    let (prefix, warning) = branch_prefix(server.as_deref());
    // Signed out there are no trackers, so nothing is yours on them.
    if !cloud().signed_in() {
        return Ok(Inbox::default());
    }
    let answer = cloud()
        .tracker(&serde_json::json!({ "op": "inbox", "prefix": prefix }))
        .map_err(cloud_failed)?;
    let mut inbox: Inbox = serde_json::from_value(answer).map_err(unreadable)?;
    inbox.warnings.extend(warning);
    Ok(inbox)
}

/// The server's `branch_prefix`, or the built-in one and why.
fn branch_prefix(server: Option<&str>) -> (String, Option<String>) {
    match server.map(|s| remote(s).and_then(|r| r.call(Request::Settings).map_err(to_message))) {
        Some(Ok(Reply::Settings(view))) => (
            view.settings
                .branch_prefix
                .unwrap_or(view.default_branch_prefix),
            None,
        ),
        Some(Err(e)) => (
            hura_core::session::DEFAULT_BRANCH_PREFIX.to_string(),
            Some(format!(
                "branch names use the default prefix: the server did not answer ({})",
                e.message
            )),
        ),
        _ => (hura_core::session::DEFAULT_BRANCH_PREFIX.to_string(), None),
    }
}

/// One of hura-core's tracker requests (`hura_core::tracker::request`) on the
/// tracker the screen names, which hura cloud reads with the account's
/// tracker by that name.
fn on_tracker<T: serde::de::DeserializeOwned>(
    op: &str,
    tracker: &str,
    mut args: serde_json::Value,
) -> Result<T, Failed> {
    args["op"] = json!(op);
    args["tracker"] = json!(tracker);
    let answer = signed_in()?.tracker(&args).map_err(cloud_failed)?;
    serde_json::from_value(answer).map_err(unreadable)
}

// Changing a ticket. Each is one button somebody pressed: nothing here runs
// on a timer, and each answers with nothing but whether it worked -- the
// window reads the ticket again to see what it now says.

/// A ticket's edit screen: the fields Jira lets this account change, as the
/// control for each, with their values.
#[tauri::command(async)]
fn edit_form(tracker: String, key: String) -> Result<hura_core::tracker::EditForm, Failed> {
    on_tracker("edit_form", &tracker, json!({ "key": key }))
}

#[tauri::command(async)]
fn save_ticket(
    tracker: String,
    key: String,
    changes: Vec<hura_core::tracker::FieldChange>,
) -> Result<(), Failed> {
    on_tracker("save", &tracker, json!({ "key": key, "changes": changes }))
}

/// Where the ticket can move from its current status.
#[tauri::command(async)]
fn transitions(
    tracker: String,
    key: String,
) -> Result<Vec<hura_core::tracker::Transition>, Failed> {
    on_tracker("transitions", &tracker, json!({ "key": key }))
}

#[tauri::command(async)]
fn transition(tracker: String, key: String, id: String) -> Result<(), Failed> {
    on_tracker("transition", &tracker, json!({ "key": key, "id": id }))
}

/// Pick a ticket's review from a Jira tracker's review queue.
#[tauri::command(async)]
fn review_pick(tracker: String, key: String) -> Result<(), Failed> {
    on_tracker("review_pick", &tracker, json!({ "key": key }))
}

#[tauri::command(async)]
fn add_comment(tracker: String, key: String, markdown: String) -> Result<(), Failed> {
    on_tracker(
        "comment",
        &tracker,
        json!({ "key": key, "markdown": markdown }),
    )
}

#[tauri::command(async)]
fn edit_comment(tracker: String, key: String, id: String, markdown: String) -> Result<(), Failed> {
    on_tracker(
        "edit_comment",
        &tracker,
        json!({ "key": key, "id": id, "markdown": markdown }),
    )
}

#[tauri::command(async)]
fn delete_comment(tracker: String, key: String, id: String) -> Result<(), Failed> {
    on_tracker("delete_comment", &tracker, json!({ "key": key, "id": id }))
}

/// People to put in a person field, by the start of their name.
#[tauri::command(async)]
fn users(
    tracker: String,
    key: String,
    query: String,
    assignable: bool,
) -> Result<Vec<hura_core::tracker::UserChoice>, Failed> {
    on_tracker(
        "users",
        &tracker,
        json!({ "key": key, "query": query, "assignable": assignable }),
    )
}

// A pull request, read in full and reviewed from here. Read and written from
// this machine with the tracker's own token, like the tickets: the server is
// not involved.

/// One pull request: its checks, its reviewers and its conversation.
#[tauri::command(async)]
fn pull(
    tracker: String,
    repo: String,
    id: String,
) -> Result<hura_core::tracker::PullDetail, Failed> {
    on_tracker("pull", &tracker, json!({ "repo": repo, "id": id }))
}

/// A pull request a link opened, as the sidebar's row for it would be.
#[tauri::command(async)]
fn linked_pull(
    tracker: String,
    repo: String,
    id: String,
) -> Result<hura_core::tracker::PullRequest, Failed> {
    let detail: hura_core::tracker::PullDetail =
        on_tracker("pull", &tracker, json!({ "repo": repo, "id": id }))?;
    Ok(detail.summary())
}

/// One of its checks, by the check run behind it, and that run's steps.
#[tauri::command(async)]
fn pull_check(
    tracker: String,
    id: String,
    run: String,
) -> Result<hura_core::tracker::PullCheckRun, Failed> {
    on_tracker("pull_check", &tracker, json!({ "id": id, "run": run }))
}

/// The files it changes, and the two commits it is measured between.
#[tauri::command(async)]
fn pull_files(
    tracker: String,
    repo: String,
    id: String,
) -> Result<hura_core::tracker::PullFiles, Failed> {
    on_tracker("pull_files", &tracker, json!({ "repo": repo, "id": id }))
}

/// The commits on its branch, oldest first, for its Commits tab and its
/// timeline.
#[tauri::command(async)]
fn pull_commits(
    tracker: String,
    repo: String,
    id: String,
) -> Result<Vec<hura_core::tracker::PullCommit>, Failed> {
    on_tracker("pull_commits", &tracker, json!({ "repo": repo, "id": id }))
}

/// What a run of its commits changes, `from` to `to` (the same one for a
/// single commit), from the commit before `from`: the files tab narrowed to
/// those commits. Answered as `pull_files` is.
#[tauri::command(async)]
fn pull_commit_files(
    tracker: String,
    repo: String,
    id: String,
    from: String,
    to: String,
) -> Result<hura_core::tracker::PullFiles, Failed> {
    on_tracker(
        "pull_commit_files",
        &tracker,
        json!({ "repo": repo, "id": id, "from": from, "to": to }),
    )
}

/// Both sides of one of its files, for the diff editor. `repo`, `base` and
/// `head` are what `pull_files` or `pull_commit_files` answered with.
#[tauri::command(async)]
fn pull_file(
    tracker: String,
    repo: String,
    base: String,
    head: String,
    file: hura_core::tracker::PullFile,
) -> Result<hura_core::git::FileDiff, Failed> {
    on_tracker(
        "pull_file",
        &tracker,
        json!({ "repo": repo, "base": base, "head": head, "file": file }),
    )
}

/// A comment on it, or a reply to one of its threads.
#[tauri::command(async)]
fn pull_comment(
    tracker: String,
    repo: String,
    id: String,
    body: String,
    thread: Option<String>,
) -> Result<(), Failed> {
    on_tracker(
        "pull_comment",
        &tracker,
        json!({ "repo": repo, "id": id, "body": body, "thread": thread }),
    )
}

/// A comment that starts a thread on a line of one of its files.
#[tauri::command(async)]
fn pull_line_comment(
    tracker: String,
    repo: String,
    id: String,
    body: String,
    on: hura_core::tracker::PullLine,
) -> Result<(), Failed> {
    on_tracker(
        "pull_line_comment",
        &tracker,
        json!({ "repo": repo, "id": id, "body": body, "on": on }),
    )
}

/// A comment of yours, rewritten. `comment` is its `PullComment::id`.
#[tauri::command(async)]
fn pull_edit_comment(
    tracker: String,
    repo: String,
    id: String,
    comment: String,
    body: String,
) -> Result<(), Failed> {
    on_tracker(
        "pull_edit_comment",
        &tracker,
        json!({ "repo": repo, "id": id, "comment": comment, "body": body }),
    )
}

#[tauri::command(async)]
fn pull_delete_comment(
    tracker: String,
    repo: String,
    id: String,
    comment: String,
) -> Result<(), Failed> {
    on_tracker(
        "pull_delete_comment",
        &tracker,
        json!({ "repo": repo, "id": id, "comment": comment }),
    )
}

/// Resolve a thread, or with `resolved` false, open it again. `thread` is
/// its `PullThread::resolve`.
#[tauri::command(async)]
fn pull_resolve(tracker: String, id: String, thread: String, resolved: bool) -> Result<(), Failed> {
    on_tracker(
        "pull_resolve",
        &tracker,
        json!({ "id": id, "thread": thread, "resolved": resolved }),
    )
}

/// A review: approve, ask for changes, or one of Azure DevOps' votes.
#[tauri::command(async)]
fn pull_vote(
    tracker: String,
    repo: String,
    id: String,
    verdict: hura_core::tracker::PullVerdict,
    body: String,
) -> Result<(), Failed> {
    on_tracker(
        "pull_vote",
        &tracker,
        json!({ "repo": repo, "id": id, "verdict": verdict, "body": body }),
    )
}

/// Publish a review with its comments, in one go.
#[tauri::command(async)]
fn pull_review(
    tracker: String,
    repo: String,
    id: String,
    review: hura_core::tracker::PullSubmission,
) -> Result<hura_core::tracker::PullPublished, Failed> {
    on_tracker(
        "pull_review",
        &tracker,
        json!({ "repo": repo, "id": id, "review": review }),
    )
}

/// Merge it now (Azure DevOps: complete it). `head` is the commit the window
/// showed, so that something pushed since is refused rather than merged.
#[tauri::command(async)]
fn pull_merge(
    tracker: String,
    repo: String,
    id: String,
    how: hura_core::tracker::PullMerge,
    head: Option<String>,
    delete_branch: bool,
) -> Result<(), Failed> {
    on_tracker(
        "pull_merge",
        &tracker,
        json!({ "repo": repo, "id": id, "how": how, "head": head, "delete_branch": delete_branch }),
    )
}

/// Set it to merge itself once it can, or with `how` null, take that back:
/// GitHub's auto-merge, Azure DevOps' auto-complete.
#[tauri::command(async)]
fn pull_auto_merge(
    tracker: String,
    repo: String,
    id: String,
    how: Option<hura_core::tracker::PullMerge>,
    delete_branch: bool,
) -> Result<(), Failed> {
    on_tracker(
        "pull_auto_merge",
        &tracker,
        json!({ "repo": repo, "id": id, "how": how, "delete_branch": delete_branch }),
    )
}

/// What a link in the window may open beside the sidebar: a ticket or a pull
/// request, as each of `trackers` that may read it, the likeliest first, or
/// none, and the browser has it. The window's own list of trackers, so a
/// click asks nothing over the network.
#[tauri::command]
fn tracker_links(
    url: String,
    trackers: Vec<TrackerSource>,
) -> Vec<hura_core::tracker::link::Target> {
    hura_core::tracker::link::resolve_all(&trackers, &url)
}

/// One ticket in full (description, comments, the people on it), read from
/// this machine with the tracker's stored token, like the sidebar.
#[tauri::command(async)]
fn ticket(tracker: String, key: String) -> Result<hura_core::tracker::Issue, Failed> {
    on_tracker("issue", &tracker, json!({ "key": key }))
}

/// A ticket a link opened, as the sidebar's row for it would be: read in
/// full, and named under the server's branch prefix like the rows are, so
/// starting work on it fills in the same as from the sidebar.
#[tauri::command(async)]
fn linked_ticket(
    server: Option<String>,
    tracker: String,
    key: String,
) -> Result<hura_core::tracker::Task, Failed> {
    let issue: hura_core::tracker::Issue = on_tracker("issue", &tracker, json!({ "key": key }))?;
    // A card's id is `{account}/{number}`; a link's key has `#` between them.
    let id = match issue.kind {
        hura_core::tracker::Kind::Fizzy => key.replacen('#', "/", 1),
        _ => issue.key.clone(),
    };
    let (prefix, _) = branch_prefix(server.as_deref());
    Ok(issue.task(&id, &prefix))
}

/// One of a ticket's images, by the attachment id its document carries. The
/// bytes come through here because Jira wants the token for them and the
/// window loads nothing from the network.
#[tauri::command(async)]
fn ticket_image(tracker: String, id: String) -> Result<hura_core::tracker::IssueImage, Failed> {
    on_tracker("attachment", &tracker, json!({ "id": id }))
}

/// An image in a pull request's text, by the URL it names: fetched through
/// the tracker, and only from the forge's own image hosts.
#[tauri::command(async)]
fn pull_image(tracker: String, url: String) -> Result<hura_core::tracker::IssueImage, Failed> {
    on_tracker("pull_image", &tracker, json!({ "url": url }))
}

/// A person's picture, by the address their `avatar` names, read by hura
/// cloud from where the tracker keeps them: the window loads nothing from the
/// network itself.
#[tauri::command(async)]
fn avatar(tracker: String, url: String) -> Result<hura_core::tracker::IssueImage, Failed> {
    on_tracker("avatar", &tracker, json!({ "url": url }))
}

/// The editable defaults in the server's config file.
///
/// The server's own file, not a preference of this window's, and the split is
/// deliberate: `branch_prefix` names the work branch of every session on that
/// machine including the ones started from a terminal, so a window holding its
/// own copy would be a second convention that disagrees with the first. What
/// *is* this window's -- how wide the sidebars are, how often the list is
/// re-read -- never leaves it. See `prefs.ts`.
#[tauri::command(async)]
fn settings(server: String) -> Result<SettingsView, Failed> {
    let reply = remote(&server)?
        .call(Request::Settings)
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Settings(view) => view, "the settings view")
}

/// Write them back, and answer with the file as it now reads.
///
/// Re-read rather than echoed, for the reason the integrations screen gives:
/// a cleared field comes back out as an absent key and an absent key reads as
/// the built-in default, so what was saved is not what was sent.
#[tauri::command(async)]
fn set_settings(server: String, settings: Settings) -> Result<SettingsView, Failed> {
    let reply = remote(&server)?
        .call(Request::SetSettings(settings))
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Settings(view) => view, "the settings view")
}

/// Sign the server in for an agent, or out, and answer with the settings as
/// they now are: a sign-in begun has the link to open in `agents[].pending`.
///
/// What crosses here is a code from the sign-in page or a pasted token, one
/// way. The token the server ends up with never comes back.
#[tauri::command(async)]
fn agent_auth(server: String, agent: String, action: AgentAuthOp) -> Result<SettingsView, Failed> {
    let reply = remote(&server)?
        .call(Request::AgentAuth { agent, action })
        .map_err(to_message)?;
    expect_reply!(reply, Reply::Settings(view) => view, "the settings view")
}

/// The one streaming connection, and which server it is to.
///
/// One per window rather than one per pane: the protocol multiplexes, so four
/// terminals and four feeds share a socket, a token check and a reconnect. See
/// [`hura_proto::stream`].
#[derive(Default)]
struct Streaming {
    open: Mutex<Option<Open>>,
    /// The chat channels open on it, by id, and which conversation each is:
    /// what passes on them is kept, see [`Kept`].
    chats: Mutex<HashMap<ChannelId, Conversation>>,
}

/// A conversation, as the history files it, and the entry its channel asked
/// from: a replay ending before that is a host whose transcript started again.
#[derive(Clone)]
struct Conversation {
    server: String,
    session: String,
    conv: String,
    since: u64,
}

/// Every conversation this machine has seen, kept as it passes. See
/// [`hura_client::history`].
///
/// Fed here rather than by the panes: every chat frame the window draws comes
/// through this side first, so keeping it here keeps exactly what the window's
/// chat cache has, without the webview handing back what it was just given.
struct Kept(Mutex<History>);

/// Keep a chat frame's entries, if it carries any.
fn keep(app: &tauri::AppHandle, c: &Conversation, frame: &ChatFrame) {
    let kept = app.state::<Kept>();
    let Ok(mut history) = kept.0.lock() else {
        return;
    };
    // A failure to write is not the window's: the conversation goes on, and
    // the next frame, or a catch-up, writes what this one did not.
    let (server, session, conv) = (c.server.as_str(), c.session.as_str(), c.conv.as_str());
    let _ = match frame {
        ChatFrame::Replay { seq, entries } => {
            history.replay((server, session, conv), c.since, *seq, entries)
        }
        ChatFrame::Entry { entry } => {
            history.keep(server, session, conv, std::slice::from_ref(entry))
        }
        _ => Ok(()),
    };
}

/// How long a catch-up waits for a session's hosts, all of them together.
/// Bounded because a removal waits for it, and a host that is not answering
/// should not keep a sandbox from going.
const CATCH_UP: Duration = Duration::from_secs(20);

/// Ask a session's hosts for what this machine has not kept, on a connection
/// of its own: the window's is one server's, and the channels on it are the
/// panes'. Every conversation at once, since the protocol multiplexes; each is
/// done when its state arrives, which the host sends after the last of its
/// replay, or when it says it has no host yet. `only` is one conversation.
fn catch_up(
    app: &tauri::AppHandle,
    server: &str,
    name: &str,
    only: Option<&str>,
) -> Result<(), Failed> {
    let remote = remote(server)?;
    let convs: Vec<String> = match only {
        Some(conv) => vec![conv.to_string()],
        None => {
            chats_of(
                remote
                    .call(Request::Chats {
                        name: name.to_string(),
                    })
                    .map_err(to_message)?,
            )?
            .chats
        }
    };
    if convs.is_empty() {
        return Ok(());
    }
    let (sink, frames) = remote.stream().map_err(to_message)?.split();
    let mut waiting: HashMap<ChannelId, Conversation> = HashMap::new();
    for (i, conv) in convs.into_iter().enumerate() {
        let id = i as ChannelId + 1;
        let since = app
            .state::<Kept>()
            .0
            .lock()
            .map_err(failed)?
            .last(server, name, &conv);
        // Without pictures: what is kept here goes without them anyway.
        let channel = Channel::Chat {
            session: name.to_string(),
            conv: conv.clone(),
            since,
            fetch_pictures: true,
        };
        if sink.send(ClientFrame::Open { id, channel }) {
            let c = Conversation {
                server: server.to_string(),
                session: name.to_string(),
                conv,
                since,
            };
            waiting.insert(id, c);
        }
    }
    let deadline = Instant::now() + CATCH_UP;
    while !waiting.is_empty() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match frames.recv_timeout(left) {
            Ok(Incoming::Frame(frame)) => match *frame {
                ServerFrame::Chat { id, frame } => {
                    let Some(conv) = waiting.get(&id) else {
                        continue;
                    };
                    keep(app, conv, &frame);
                    if matches!(
                        frame,
                        ChatFrame::State { .. }
                            | ChatFrame::Notice { .. }
                            | ChatFrame::Error { .. }
                    ) {
                        waiting.remove(&id);
                    }
                }
                ServerFrame::Closed { id, .. } => {
                    waiting.remove(&id);
                }
                _ => {}
            },
            Ok(Incoming::Ended(_)) | Err(_) => break,
        }
    }
    // Dropping the sink ends the connection, and every channel on it.
    drop(sink);
    Ok(())
}

struct Open {
    server: String,
    sink: Sink,
    /// Cleared by the reader when the connection ends.
    alive: Arc<AtomicBool>,
}

/// Every frame the server sends, as a window event.
///
/// One event name for all of them rather than one per channel: the frame
/// already carries its channel id, and a listener per channel would mean the
/// frontend unsubscribing correctly every time a pane closes -- which it would
/// eventually not.
const FRAME: &str = "hura://frame";

/// Connect if the window is not already connected to this server.
///
/// Switching servers replaces the connection, which also ends every channel on
/// it -- correct, since the channels named sessions on the old one.
fn connected(app: &tauri::AppHandle, server: &str) -> Result<(), Failed> {
    let state = app.state::<Streaming>();
    let mut open = state.open.lock().map_err(failed)?;

    // A connection that has ended is dialled again rather than kept: its sink
    // refuses every frame, so keeping it would fail every pane's reconnect
    // with "the connection has ended" until the window restarted.
    if open
        .as_ref()
        .is_some_and(|o| o.server == server && o.alive.load(Ordering::Relaxed))
    {
        return Ok(());
    }

    let (sink, frames) = remote(server)?.stream().map_err(to_message)?.split();
    let alive = Arc::new(AtomicBool::new(true));
    // Previews of another server's sessions would go down this connection to
    // the wrong machine.
    app.state::<previews::Previews>().keep_only(server);
    // And the old connection's chat channels went with it.
    state.chats.lock().map_err(failed)?.clear();

    let handle = app.clone();
    let reader_alive = alive.clone();
    std::thread::spawn(move || {
        for message in frames {
            match message {
                // A preview's connections are this side's to carry, not the
                // window's: they are bytes for a socket, not something to draw.
                Incoming::Frame(frame) if handle.state::<previews::Previews>().route(&frame) => {}
                Incoming::Frame(frame) => {
                    let streaming = handle.state::<Streaming>();
                    match &*frame {
                        ServerFrame::Chat { id, frame } => {
                            let conv = streaming.chats.lock().ok().and_then(|c| c.get(id).cloned());
                            if let Some(conv) = conv {
                                keep(&handle, &conv, frame);
                            }
                        }
                        ServerFrame::Closed { id, .. } => {
                            if let Ok(mut chats) = streaming.chats.lock() {
                                chats.remove(id);
                            }
                        }
                        _ => {}
                    }
                    let _ = handle.emit(FRAME, *frame);
                }
                // The connection has gone. Every open channel is closed by it,
                // so each is told rather than left waiting for output that will
                // not come.
                Incoming::Ended(reason) => {
                    reader_alive.store(false, Ordering::Relaxed);
                    handle.state::<previews::Previews>().connection_ended();
                    if let Ok(mut chats) = handle.state::<Streaming>().chats.lock() {
                        chats.clear();
                    }
                    let _ = handle.emit(
                        FRAME,
                        ServerFrame::Closed {
                            id: ALL_CHANNELS,
                            reason: reason.or_else(|| Some("the connection ended".into())),
                        },
                    );
                    break;
                }
            }
        }
    });

    *open = Some(Open {
        server: server.to_string(),
        sink,
        alive,
    });
    Ok(())
}

/// The id a `Closed` carries when it is about the whole connection rather than
/// one channel. Not a real channel id: no client allocates it.
const ALL_CHANNELS: ChannelId = ChannelId::MAX;

fn send(app: &tauri::AppHandle, frame: ClientFrame) -> Result<(), Failed> {
    let state = app.state::<Streaming>();
    let open = state.open.lock().map_err(failed)?;
    let Some(open) = open.as_ref() else {
        return Err(failed("not connected"));
    };
    open.sink
        .send(frame)
        .then_some(())
        .ok_or_else(|| failed("the connection has ended"))
}

#[tauri::command(async)]
fn watch(
    app: tauri::AppHandle,
    server: String,
    id: ChannelId,
    channel: Channel,
) -> Result<(), Failed> {
    connected(&app, &server)?;
    if let Channel::Chat {
        session,
        conv,
        since,
        ..
    } = &channel
    {
        let c = Conversation {
            server: server.clone(),
            session: session.clone(),
            conv: conv.clone(),
            since: *since,
        };
        app.state::<Streaming>()
            .chats
            .lock()
            .map_err(failed)?
            .insert(id, c);
    }
    send(&app, ClientFrame::Open { id, channel })
}

#[tauri::command(async)]
fn unwatch(app: tauri::AppHandle, id: ChannelId) -> Result<(), Failed> {
    if let Ok(mut chats) = app.state::<Streaming>().chats.lock() {
        chats.remove(&id);
    }
    send(&app, ClientFrame::Close { id })
}

#[tauri::command(async)]
fn terminal_input(app: tauri::AppHandle, id: ChannelId, data: String) -> Result<(), Failed> {
    send(&app, ClientFrame::Input { id, data })
}

/// Something done in a conversation, on its chat channel.
#[tauri::command(async)]
fn chat_command(app: tauri::AppHandle, id: ChannelId, command: ChatCommand) -> Result<(), Failed> {
    send(&app, ClientFrame::Chat { id, command })
}

#[tauri::command(async)]
fn terminal_resize(
    app: tauri::AppHandle,
    id: ChannelId,
    cols: u16,
    rows: u16,
) -> Result<(), Failed> {
    send(&app, ClientFrame::Resize { id, cols, rows })
}

fn main() {
    // Wayland is left alone: WSLg is a Wayland compositor and the window is a
    // Wayland client there. `GDK_BACKEND=x11` is a way to make X11 screenshot
    // tooling see the surface, not a way to run.
    let builder = tauri::Builder::default()
        .manage(Streaming::default())
        .manage(Kept(Mutex::new(History::open())))
        .manage(previews::Previews::default())
        // An OS notification when a session starts waiting on a permission
        // prompt is the single largest quality-of-life gain this window has
        // over the terminal: watching four agents is exactly the case where a
        // terminal loses, and a `waiting` badge in a list you are not looking
        // at is a badge nobody sees. The window decides *when* -- see
        // `App.tsx` -- because it is the thing that knows which states it has
        // already seen.
        .plugin(tauri_plugin_notification::init())
        // Links. A webview's `target="_blank"` goes nowhere in a Tauri window:
        // there is no browser behind it to hand a new tab to. This is what
        // gives one to the system's -- see `src/open.ts`, and the capability,
        // which lets it open web and mail addresses and nothing else.
        .plugin(tauri_plugin_opener::init())
        // The terminal's copy and paste. A webview's own clipboard API wants a
        // user gesture, and a copy made in tmux arrives as OSC 52 a round trip
        // after the mouse let go -- too late to count as one. Reading is for
        // Ctrl+Shift+V, which no webview treats as a paste.
        .plugin(tauri_plugin_clipboard_manager::init());

    // Replacing itself, on the platforms a release has the window for: the
    // installer on Windows, the app bundle on a Mac. Checking and asking are
    // the window's job -- see `src/Update.tsx`; these two only make it
    // possible. `capabilities/updater.json` is scoped to the same platforms,
    // because a permission naming a plugin that was not compiled in fails the
    // build rather than being ignored.
    //
    // Rebound rather than chained, because the two arms of a `cfg` inside a
    // builder chain have different types and inference has nothing to go on.
    #[cfg(any(windows, target_os = "macos"))]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());

    builder
        .setup(|app| {
            listen(app.handle().clone());
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                if let Ok(mut history) = handle.state::<Kept>().0.lock() {
                    history.warm();
                }
            });
            // Debug builds open the inspector. There is no other way to see a
            // console message from inside this window.
            #[cfg(debug_assertions)]
            {
                use tauri::Manager as _;
                if let Some(window) = app.get_webview_window("main") {
                    window.open_devtools();
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            servers,
            queue,
            enqueue,
            unqueue,
            start_queued,
            queue_message,
            about,
            server_update_status,
            server_update,
            server_restart,
            previews::previews,
            previews::preview_open,
            previews::preview_stop,
            previews::kill_port,
            previews::kill_process,
            previews::ports,
            connect,
            forget,
            sessions,
            destroy,
            retitle,
            reorder_sessions,
            triage,
            set_group,
            poll,
            policy,
            events,
            allow,
            allow_paths,
            block,
            unlist,
            watch_requests,
            remove_rule,
            diff,
            git_status,
            git,
            git_diff,
            files,
            find_files,
            tail_file,
            picture,
            file,
            download,
            shells,
            new_shell,
            new_agent,
            kill_shell,
            chats,
            new_chat,
            close_chat,
            history_search,
            history_transcript,
            history_catch_up,
            chat_command,
            comments,
            comment,
            uncomment,
            send_comments,
            send_pull_comments,
            review,
            change_review,
            projects,
            new_project,
            forget_project,
            reorder_projects,
            group,
            set_project_defaults,
            repos,
            inspect,
            new_options,
            create,
            integrations,
            mcp,
            secret,
            trackers,
            add_tracker,
            set_tracker_token,
            edit_tracker,
            forget_tracker,
            upload_skills,
            forget_skill,
            my_skills,
            tickets,
            cloud_status,
            cloud_send_code,
            cloud_verify,
            cloud_sign_in_with_apple,
            cloud_export,
            cloud_billing,
            cloud_delete_account,
            cloud_cancel_apple,
            cloud_sign_out,
            cloud_account,
            cloud_devices,
            cloud_sign_out_device,
            cloud_connectable,
            cloud_set_seen,
            cloud_connect,
            ticket,
            ticket_image,
            tracker_links,
            linked_ticket,
            linked_pull,
            pull_image,
            avatar,
            pull,
            pull_check,
            pull_files,
            pull_commits,
            pull_commit_files,
            pull_file,
            pull_comment,
            pull_line_comment,
            pull_edit_comment,
            pull_delete_comment,
            pull_resolve,
            pull_vote,
            pull_review,
            pull_merge,
            pull_auto_merge,
            edit_form,
            save_ticket,
            transitions,
            transition,
            review_pick,
            add_comment,
            edit_comment,
            delete_comment,
            users,
            settings,
            set_settings,
            agent_auth,
            watch,
            unwatch,
            terminal_input,
            terminal_resize
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be created");
}
