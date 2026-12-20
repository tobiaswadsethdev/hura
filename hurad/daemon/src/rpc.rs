//! One [`Request`] in, one [`Outcome`] out.
//!
//! The whole of what the server *does*, and deliberately thin: every arm is a
//! call into [`hura_core::ops`], which is the same function the CLI calls. A
//! behaviour that exists here and not there would be one the terminal cannot
//! do, which is how two front ends start disagreeing about what a session is.
//!
//! Nothing here is async. The core talks to the sandbox runtime by running a
//! subprocess, so every one of these blocks for a few hundred milliseconds;
//! [`crate::serve`] is what keeps that off the runtime's threads.

use std::path::Path;

use hura_core::backend::{Backend, Backends};
use hura_core::session::Session;
use hura_core::store::Store;
use hura_core::{
    chat, comments, config, files, git, image, ops, projects, queue, repos, secrets, skills,
    triage, update,
};
use hura_proto::{Failure, GitOp, McpOp, Outcome, Reply, Request, UpdateView};

/// Answer one request.
///
/// Every arm that is about one session asks [`Backends::for_session`] for its
/// backend and hands it to the matching op.
pub fn dispatch(backends: &Backends, request: Request) -> Outcome {
    match request {
        Request::Ls => ls(backends),
        Request::Poll { name } => {
            with_session(&name, |s| Ok(ops::poll(backends.for_session(s), s).into()))
        }
        Request::Diff { name } => with_session(&name, |s| {
            Ok(Reply::Diff {
                body: ops::repo_diff(backends.for_session(s), s),
            })
        }),
        Request::Policy { name } => with_session(&name, |s| policy(backends.for_session(s), s)),
        Request::Events { name } => with_session(&name, |s| events(backends.for_session(s), s)),
        Request::Allow {
            name,
            endpoint,
            everywhere,
        } => with_session(&name, |s| {
            ops::allow(backends.for_session(s), s, &endpoint, &[], everywhere)
                .map(Reply::Policy)
                .map_err(Failure::failed)
        }),
        Request::AllowPaths {
            name,
            endpoint,
            routes,
            everywhere,
        } => with_session(&name, |s| {
            // Never an allow of the whole host: that is `Allow`, and an empty
            // list here is a client that lost the paths on the way.
            if routes.is_empty() {
                return Err(Failure::failed(format!(
                    "no paths named to allow on {endpoint}"
                )));
            }
            ops::allow(backends.for_session(s), s, &endpoint, &routes, everywhere)
                .map(Reply::Policy)
                .map_err(Failure::failed)
        }),
        Request::Block {
            name,
            endpoint,
            everywhere,
        } => with_session(&name, |s| {
            ops::block(backends.for_session(s), s, &endpoint, everywhere)
                .map(Reply::Policy)
                .map_err(Failure::failed)
        }),
        Request::Watch { name, endpoint } => with_session(&name, |s| {
            ops::watch(backends.for_session(s), s, &endpoint)
                .map(Reply::Policy)
                .map_err(Failure::failed)
        }),
        Request::RemoveRule { name, id } => with_session(&name, |s| {
            ops::remove_rule(backends.for_session(s), s, &id)
                .map(Reply::Policy)
                .map_err(Failure::failed)
        }),
        Request::Unlist { name, endpoint } => with_session(&name, |s| {
            ops::unlist(&endpoint).map_err(Failure::failed)?;
            policy(backends.for_session(s), s)
        }),
        Request::GitStatus { name } => with_session(&name, |s| {
            git::status(backends.for_session(s), s)
                .map(|status| Reply::Git {
                    said: String::new(),
                    status,
                })
                .map_err(Failure::failed)
        }),
        Request::GitDiff {
            name,
            path,
            against,
        } => with_session(&name, |s| {
            git::file_diff(backends.for_session(s), s, &path, against)
                .map(Reply::GitDiff)
                .map_err(Failure::failed)
        }),
        Request::Git { name, action } => with_session(&name, |s| {
            let said = match action {
                GitOp::Stage { path } => {
                    git::stage(backends.for_session(s), s, &path).map(|_| String::new())
                }
                GitOp::Unstage { path } => {
                    git::unstage(backends.for_session(s), s, &path).map(|_| String::new())
                }
                GitOp::Discard { path } => {
                    git::discard(backends.for_session(s), s, &path).map(|_| String::new())
                }
                GitOp::Commit { message } => git::commit(backends.for_session(s), s, &message),
                GitOp::Push => git::push(backends.for_session(s), s),
                GitOp::Pull => git::pull(backends.for_session(s), s),
                GitOp::Fetch => git::fetch(backends.for_session(s), s),
            }
            .map_err(Failure::failed)?;
            // Re-read rather than assume: the agent is editing while this runs,
            // so the status after a stage is not the status before it plus one
            // entry.
            let status = git::status(backends.for_session(s), s).map_err(Failure::failed)?;
            Ok(Reply::Git { said, status })
        }),
        Request::Files { name, path } => with_session(&name, |s| {
            files::list(backends.for_session(s), s, &path)
                .map(Reply::Files)
                .map_err(Failure::failed)
        }),
        Request::FindFiles { name, query, limit } => with_session(&name, |s| {
            files::find(backends.for_session(s), s, &query, limit as usize)
                .map(Reply::Found)
                .map_err(Failure::failed)
        }),
        Request::TailFile { name, path, bytes } => with_session(&name, |s| {
            files::tail(backends.for_session(s), s, &path, u64::from(bytes))
                .map(Reply::Tail)
                .map_err(Failure::failed)
        }),
        Request::File { name, path } => with_session(&name, |s| {
            files::read(backends.for_session(s), s, &path)
                .map(Reply::File)
                .map_err(Failure::failed)
        }),
        Request::Download { name, path } => with_session(&name, |s| {
            files::fetch(backends.for_session(s), s, &path)
                .map(Reply::Download)
                .map_err(Failure::failed)
        }),
        Request::Picture { name, path } => with_session(&name, |s| {
            files::picture(backends.for_session(s), s, &path)
                .map(Reply::Picture)
                .map_err(Failure::failed)
        }),
        Request::Shells { name } => with_session(&name, |s| {
            // A sleeping session's agent is not gone, only stopped, and
            // opening its terminal brings it back; asking tmux would start
            // the sandbox to say otherwise, and a client would offer a new
            // agent in place of the one it has.
            if hura_core::store::is_hibernated(&s.name) {
                return Ok(Reply::Shells {
                    shells: Vec::new(),
                    agent: true,
                });
            }
            shells(backends.for_session(s), s)
        }),
        Request::NewShell { name, run } => with_session(&name, |s| {
            ops::new_shell(backends.for_session(s), s, run.as_deref()).map_err(Failure::failed)?;
            shells(backends.for_session(s), s)
        }),
        Request::Ports { name } => with_session(&name, |s| ports(backends.for_session(s), s)),
        Request::StopForward { name, port } => with_session(&name, |s| {
            crate::forward::stop_now(&s.sandbox, port);
            crate::share::stop(&s.sandbox, port);
            ports(backends.for_session(s), s)
        }),
        // The forward goes too: it would only ever answer with a refusal now.
        Request::KillPort { name, port } => with_session(&name, |s| {
            let backend = backends.for_session(s);
            ops::kill_port(backend, s, port).map_err(Failure::failed)?;
            crate::forward::stop_now(&s.sandbox, port);
            crate::share::stop(&s.sandbox, port);
            ports(backend, s)
        }),
        // Started on the runtime this blocking call came from: a share is a
        // listener that goes on serving after the answer.
        Request::SharePreview { name, port, host } => with_session(&name, |s| {
            tokio::runtime::Handle::current()
                .block_on(crate::share::share(s, port, host))
                .map(Reply::Shared)
                .map_err(Failure::failed)
        }),
        Request::KillProcess { name, pid } => with_session(&name, |s| {
            let backend = backends.for_session(s);
            ops::kill_process(backend, s, pid).map_err(Failure::failed)?;
            ports(backend, s)
        }),
        Request::KillShell { name, tmux } => with_session(&name, |s| {
            ops::kill_shell(backends.for_session(s), s, &tmux).map_err(Failure::failed)?;
            shells(backends.for_session(s), s)
        }),
        Request::NewAgent { name } => with_session(&name, |s| {
            ops::new_agent(backends.for_session(s), s).map_err(Failure::failed)?;
            shells(backends.for_session(s), s)
        }),
        Request::Chats { name } => with_session(&name, |s| {
            chat::list(backends.for_session(s), s)
                .map(|chats| Reply::Chats {
                    chats,
                    opened: None,
                })
                .map_err(Failure::gateway)
        }),
        Request::NewChat { name, fork, at } => with_session(&name, |s| {
            let backend = backends.for_session(s);
            let opened =
                chat::open(backend, s, fork.as_deref(), at.as_deref()).map_err(Failure::failed)?;
            chat::list(backend, s)
                .map(|chats| Reply::Chats {
                    chats,
                    opened: Some(opened),
                })
                .map_err(Failure::gateway)
        }),
        Request::CloseChat { name, conv } => with_session(&name, |s| {
            let backend = backends.for_session(s);
            chat::close(backend, s, &conv).map_err(Failure::failed)?;
            chat::list(backend, s)
                .map(|chats| Reply::Chats {
                    chats,
                    opened: None,
                })
                .map_err(Failure::gateway)
        }),
        Request::Comments { name } => with_session(&name, |s| Ok(review(comments::list(&s.name)))),
        Request::Comment { name, comment } => with_session(&name, |s| {
            comments::add(&s.name, comment)
                .map(review)
                .map_err(Failure::failed)
        }),
        Request::Uncomment { name, id } => with_session(&name, |s| {
            comments::remove(&s.name, id)
                .map(review)
                .map_err(Failure::failed)
        }),
        Request::SendComments { name } => with_session(&name, |s| {
            ops::send_comments(backends.for_session(s), s)
                .map(|message| Reply::Told { message })
                .map_err(Failure::failed)
        }),
        Request::SendPullComments { name, key, remarks } => with_session(&name, |s| {
            ops::send_pull_comments(backends.for_session(s), s, &key, remarks)
                .map(|message| Reply::Told { message })
                .map_err(Failure::failed)
        }),
        Request::Review { name } => with_session(&name, |s| {
            chat::review(backends.for_session(s), s)
                .map(|review| Reply::Review { review })
                .map_err(Failure::gateway)
        }),
        Request::ChangeReview { name, change } => with_session(&name, |s| {
            chat::change_review(backends.for_session(s), s, &change)
                .map(|draft| Reply::ReviewDraft { draft })
                .map_err(Failure::failed)
        }),
        Request::Answer { name, id, decision } => with_session(&name, |s| {
            if s.interface != chat::Interface::Chat {
                return Err(Failure::failed(format!(
                    "`{name}` is a terminal session; its prompts are answered in its terminal"
                )));
            }
            chat::answer(backends.for_session(s), s, &id, &decision)
                .map(|()| Reply::Told {
                    message: if decision.allow {
                        "allowed"
                    } else {
                        "declined"
                    }
                    .into(),
                })
                .map_err(Failure::failed)
        }),
        Request::Projects => Reply::Projects {
            projects: projects::list(),
        }
        .into(),
        Request::NewProject(new) => match projects::add(new) {
            Ok(projects) => Reply::Projects { projects }.into(),
            Err(e) => Failure::failed(e).into(),
        },
        Request::ForgetProject { name } => match projects::remove(&name) {
            Ok(projects) => Reply::Projects { projects }.into(),
            Err(e) => Failure::failed(e).into(),
        },
        Request::ReorderProjects { names } => match projects::reorder(&names) {
            Ok(projects) => Reply::Projects { projects }.into(),
            Err(e) => Failure::failed(e).into(),
        },
        Request::SetProjectDefaults { name, defaults } => {
            match projects::set_defaults(&name, defaults) {
                Ok(projects) => Reply::Projects { projects }.into(),
                Err(e) => Failure::failed(e).into(),
            }
        }
        Request::Group { project, change } => match projects::change_group(&project, &change) {
            Ok(projects) => Reply::Projects { projects }.into(),
            Err(e) => Failure::failed(e).into(),
        },
        Request::Repos => repo_list(),
        Request::Inspect { path, branch } => inspect(backends, &path, branch.as_deref()),
        Request::NewOptions => match config::Config::load() {
            // What is known now, and anything out of date learnt for the next
            // form: asking `claude` is a second, and a form is not held for it.
            Ok(cfg) => {
                crate::signin::learn_stale_models();
                Reply::NewOptions(ops::new_options(backends, &cfg)).into()
            }
            Err(e) => Failure::failed(format!("could not read the config file: {e}")).into(),
        },
        Request::Create(new) | Request::CreateFromPull(new) => create(*new),
        Request::Queue => queue_view(),
        Request::Enqueue { new, at, repeat } => {
            let cfg = match config::Config::load() {
                Ok(c) => c,
                Err(e) => {
                    return Failure::failed(format!("could not read the config file: {e}")).into();
                }
            };
            match queue::add(*new, at, repeat, &cfg) {
                Ok(_) => queue_view(),
                Err(e) => Failure::failed(e).into(),
            }
        }
        Request::Unqueue { id } => queue_change(
            |q| q.remove(id),
            "it has already started, or was never queued",
        ),
        Request::StartQueued { id } => queue_change(
            |q| q.start_now(id, queue::now()),
            "it has already started, or was never queued",
        ),
        Request::QueueMessage {
            name,
            text,
            at,
            repeat,
        } => match queue::say(&name, &text, at, repeat) {
            Ok(_) => queue_view(),
            Err(e) => Failure::failed(e).into(),
        },

        // The list, and not an acknowledgement: `destroy` answers whether it
        // deleted a sandbox or only a record, and neither is what a client
        // needs -- what it needs is the row gone. Reconciliation runs inside
        // `ls`, so anything else that changed underneath comes back too.
        Request::Destroy { name } => match ops::destroy(backends, &name) {
            Ok(_) => ls(backends),
            Err(e) => Failure::failed(e).into(),
        },
        Request::Retitle { name, title } => match ops::retitle(&name, &title) {
            Ok(_) => ls(backends),
            Err(e) => Failure::failed(e).into(),
        },
        Request::ReorderSessions { names } => match ops::reorder(&names) {
            Ok(()) => ls(backends),
            Err(e) => Failure::failed(e).into(),
        },
        Request::Triage { name, change } => match triage::change(&name, &change) {
            Ok(session) => {
                // Starting a sandbox takes seconds, and the list answers
                // now: it says the session is still asleep until it is not.
                // The sweep wakes it if this does not.
                if session.hibernated.is_some() && session.triage.settled.is_none() {
                    crate::hibernate::wake_soon(name);
                }
                ls(backends)
            }
            Err(e) => Failure::failed(e).into(),
        },
        Request::SetGroup { names, group } => match triage::set_group(&names, group.as_deref()) {
            Ok(()) => ls(backends),
            Err(e) => Failure::failed(e).into(),
        },

        // The integrations screen. Every one of these answers with the whole
        // view rather than an acknowledgement, for the reason the git view does
        // the same: they explain each other, and a client adjusting the list it
        // had would be inventing an answer.
        Request::Integrations => integrations(),
        Request::Mcp { name, action } => match mcp_action(&name, action) {
            Ok(()) => integrations(),
            Err(e) => Failure::failed(e).into(),
        },
        Request::Secret { name, value } => {
            let done = match value {
                Some(v) => secrets::set(&name, &v),
                None => secrets::forget(&name),
            };
            match done {
                Ok(()) => integrations(),
                Err(e) => Failure::failed(e).into(),
            }
        }
        Request::UploadSkills { skills } => upload_skills(skills),
        Request::ForgetSkill { name } => match skills::forget(&skills::library_dir(), &name) {
            Ok(()) => integrations(),
            Err(e) => Failure::failed(e).into(),
        },
        // The config file's editable defaults. Read and written here rather
        // than through `ops`, because there is no session in it: this is the
        // machine's own answer to what a *new* session starts with, which is
        // exactly what `hurad config` prints.
        Request::Settings => settings(),
        Request::SetSettings(wanted) => {
            match hura_core::settings::save(&config::Config::default_path(), &wanted) {
                // The reply is built from the config that came back out of the
                // file rather than from `wanted`, so a client is shown what was
                // saved and not what it asked for.
                Ok(cfg) => Reply::Settings(view(&cfg)).into(),
                Err(e) => Failure::failed(e.to_string()).into(),
            }
        }
        Request::AgentAuth { agent, action } => {
            use hura_core::agent_auth::{self, AgentAuthOp};
            let done = match action {
                AgentAuthOp::Begin { label } => crate::signin::begin(&agent, &label),
                AgentAuthOp::Finish { code } => crate::signin::finish(&agent, &code),
                AgentAuthOp::Cancel => {
                    crate::signin::cancel();
                    Ok(())
                }
                AgentAuthOp::Token { label, token } => {
                    crate::signin::cancel();
                    agent_auth::store(&agent, &label, &token).map(|()| {
                        crate::signin::learn_models(&agent, &label, true);
                    })
                }
                AgentAuthOp::SignOut { label } => agent_auth::forget(&agent, &label),
                AgentAuthOp::MakeDefault { label } => agent_auth::make_default(&agent, &label),
            };
            match done {
                Ok(()) => settings(),
                Err(e) => Failure::failed(e).into(),
            }
        }
        // A route belongs to the token a request came with, which only the
        // listener knows: it answers these itself, in `push::handle`, and one
        // arriving here came some other way.
        Request::PushConfigure(_)
        | Request::PushStatus
        | Request::PushRemove
        | Request::PushTest => {
            Failure::failed("push settings belong to a paired connection").into()
        }
        Request::UpdateStatus => update_view(None),
        // A download that failed is still answered with the view, carrying
        // why: the versions are worth showing either way.
        Request::Update => update_view(update::stage().err()),
        Request::Restart => {
            let version = update::staged().unwrap_or_else(|| update::current().to_string());
            crate::restart::request();
            Reply::Restarting { version }.into()
        }
    }
}

/// What is running against what is published, and what is waiting.
fn update_view(failed: Option<String>) -> Outcome {
    let latest = update::latest().map(|r| r.version);
    let error = failed.or_else(|| {
        latest
            .is_none()
            .then(|| "could not read the release list from github".to_string())
    });
    Reply::Update(UpdateView {
        running: update::current().to_string(),
        newer: latest
            .as_deref()
            .is_some_and(|l| image::is_older(update::current(), l)),
        latest,
        staged: update::staged(),
        error,
    })
    .into()
}

/// The config file as a settings screen should draw it.
///
/// A file that will not parse is a failure here rather than a screen full of
/// defaults: every command except `hura doctor` already refuses to run against
/// one, and a settings screen that showed the built-ins would invite somebody
/// to save over a file whose real contents it never managed to read.
fn settings() -> Outcome {
    match config::Config::load() {
        Ok(cfg) => Reply::Settings(view(&cfg)).into(),
        Err(e) => Failure::failed(format!("could not read the config file: {e}")).into(),
    }
}

/// The settings view, with the sign-in under way, which only this process
/// knows about.
fn view(cfg: &config::Config) -> hura_core::settings::SettingsView {
    let mut view = hura_core::settings::view(cfg);
    for agent in &mut view.agents {
        agent.pending = crate::signin::pending(&agent.agent);
    }
    view
}

/// The MCP catalog, the secret names and the skill library, as the server sees
/// them now.
fn integrations() -> Outcome {
    match config::Config::load() {
        Ok(cfg) => Reply::Integrations(hura_core::integrations::view(&cfg)).into(),
        Err(e) => Failure::failed(format!("could not read the config file: {e}")).into(),
    }
}

/// Start, restart or stop one managed server.
///
/// The catalog is the config file's, so a name a client sends is looked up
/// rather than trusted: `stop` takes a container name, and one derived from an
/// arbitrary string would let a client stop any container on the host whose name
/// begins with the prefix.
fn mcp_action(name: &str, action: McpOp) -> Result<(), String> {
    let cfg = config::Config::load().map_err(|e| format!("could not read the config file: {e}"))?;
    let entry = cfg
        .mcp()
        .iter()
        .find(|e| e.name() == name)
        .ok_or_else(|| format!("no mcp server named `{name}` in the config file"))?;
    if !entry.is_managed() {
        return Err(format!(
            "`{name}` is a url this server does not run, so there is nothing here to {}",
            match action {
                McpOp::Stop => "stop",
                _ => "start",
            }
        ));
    }
    match action {
        McpOp::Start => hura_core::mcp::ensure(std::slice::from_ref(entry))
            .into_iter()
            .next()
            .map_or(Ok(()), Err),
        McpOp::Restart => hura_core::mcp::start(entry),
        McpOp::Stop => hura_core::mcp::stop(entry.name()),
    }
}

/// Take a client's skills into the library.
///
/// Every one is attempted: a client uploads its whole `~/.claude/skills` before
/// a create, and one skill that has grown a virtualenv should not stop the rest
/// arriving. What went wrong comes back as a failure only when *nothing*
/// landed, since a screen that re-reads the view can see for itself what is
/// there.
fn upload_skills(uploads: Vec<hura_core::skills::Upload>) -> Outcome {
    let dir = skills::library_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return Failure::failed(format!("could not make {}: {e}", dir.display())).into();
    }
    let mut problems = Vec::new();
    let mut installed = 0;
    for upload in &uploads {
        match skills::install(&dir, upload) {
            Ok(_) => installed += 1,
            Err(e) => problems.push(e),
        }
    }
    if installed == 0 && !problems.is_empty() {
        return Failure::failed(problems.join("; ")).into();
    }
    if !problems.is_empty() {
        eprintln!(
            "hurad: some skills were not stored: {}",
            problems.join("; ")
        );
    }
    integrations()
}

fn review(comments: Vec<comments::Comment>) -> Reply {
    Reply::Comments { comments }
}

/// The repositories on this machine, and where it looked for them.
fn repo_list() -> Outcome {
    let cfg = config::Config::load().unwrap_or_default();
    let roots = repos::roots(cfg.repo_roots.as_deref());
    let repos = repos::discover_in(&roots);
    Reply::Repos(repos::Listing {
        roots: roots.iter().map(|r| r.path.display().to_string()).collect(),
        repos,
    })
    .into()
}

/// What is known about the repository a client has picked.
///
/// The provider half fails softly, like the list in [`ops::new_options`]: a
/// list that cannot be read leaves nothing ticked, which is a form you
/// can still fill in, rather than an error against a question that was mostly
/// about git.
fn inspect(backends: &Backends, path: &str, branch: Option<&str>) -> Outcome {
    let path = Path::new(path);
    let checkout = repos::read(path);
    // `None` means the checkout's own branch, which is what the request says it
    // means -- and `inspect` cannot work that out for itself, because it is
    // handed a path rather than the record `read` produces. Left unresolved it
    // reports every branch as missing from the remote, and a form built on that
    // silently falls back to the remote's default.
    let branch = branch
        .map(str::to_string)
        .or_else(|| checkout.branch.clone());
    let facts = repos::inspect(path, branch.as_deref());
    let cfg = config::Config::load().unwrap_or_default();

    // An explicit list in the config file replaces this rather than adding to
    // it, so there is nothing to work out when there is one.
    let providers = if !cfg.providers().is_empty() {
        Vec::new()
    } else {
        let origin = checkout.origin.clone();
        let choices: Vec<ops::ProviderChoice> =
            backends.sandboxed().providers().unwrap_or_default();
        let sessions: Result<Vec<Session>, _> =
            Store::load().map(|s| s.list().into_iter().cloned().collect());
        let used = match (&origin, &sessions) {
            (Some(url), Ok(list)) => ops::providers_used_for(url, list),
            _ => Vec::new(),
        };
        ops::preselect_providers(&choices, origin.as_deref(), &used)
    };

    Reply::Inspect(ops::Picked {
        facts,
        branch: checkout.branch,
        providers,
    })
    .into()
}

/// Start a session, and answer before it has finished starting.
///
/// Everything that can be judged from the request is judged here, so a name
/// with a slash in it or a toolchain nobody has heard of comes back as an error
/// against the request that caused it. What is left is seconds of sandbox
/// runtime and network, and that runs on a thread: the states it passes through
/// are on the session, and the session is already polled.
fn create(new: hura_core::ops::NewSession) -> Outcome {
    let cfg = match config::Config::load() {
        Ok(c) => c,
        Err(e) => return Failure::failed(format!("could not read the config file: {e}")).into(),
    };

    // Built here and not on the thread: naming, validating and resolving the
    // toolchains are everything that can fail on the client's account, and they
    // belong to the request that caused them.
    // A store that will not load leaves nothing to step around; `ops::create`
    // loads it again and is the one that reports why.
    let taken = Store::load().map(|s| s.names()).unwrap_or_default();
    let draft = match new.into_draft(&cfg, &taken) {
        Ok(d) => d,
        Err(e) => return Failure::failed(e).into(),
    };
    let name = draft.name.clone();

    std::thread::spawn(move || start(&draft, &cfg));

    Reply::Created { name }.into()
}

/// Build what a session needs on this machine and make it, on the calling
/// thread, until it has started or failed. What a create from a client runs on
/// a thread of its own, and what the queue runs for a session whose turn has
/// come: both should start the same way.
pub fn start(draft: &ops::Draft, cfg: &config::Config) {
    let backends = backends();
    // Said on the record as well as here, because the window that asked
    // for this session reads the record and nothing else. `ops::create`
    // records its own failures, so for those this only prints; the ones it
    // cannot record are its refusals before its first write, which would
    // otherwise leave no session at all.
    let failed = |why: String| {
        eprintln!("hurad: {}: {why}", draft.name);
        if let Err(e) = ops::record_failure(draft, &why) {
            eprintln!("hurad: {}: could not record why: {e}", draft.name);
        }
    };
    // The image, and the managed MCP containers before the seeder registers
    // them with the agent. Handed to `ops::create` rather than done first, so
    // they happen with the session already listed as `creating`: the first
    // time a set of toolchains is used that is minutes, and a client watching
    // the list saw nothing at all for them. Not inside `ops` itself because
    // each is a side effect on the host with output of its own.
    let mut prepare = || {
        let image = image::ensure_session(draft, cfg)
            .map_err(|e| format!("could not build the image: {e}"))?;
        // A server that will not start is a warning. The session is still
        // worth having, and the agent will report the tool as unreachable,
        // which the events pane explains.
        for warning in hura_core::mcp::ensure(cfg.mcp()) {
            eprintln!("hurad: {}: {warning}", draft.name);
        }
        Ok(image)
    };
    // Progress is dropped rather than reported: the steps map onto states
    // the record already carries, and a channel per create would be a second
    // way to learn the same thing.
    if let Err(e) = ops::create(&backends, draft, &mut prepare, &mut |_| {}) {
        failed(format!("could not create the session: {e}"));
    }
}

/// What is waiting, as every queue request answers.
fn queue_view() -> Outcome {
    let cfg = config::Config::load().unwrap_or_default();
    match queue::view(&cfg) {
        Ok(q) => Reply::Queue(q).into(),
        Err(e) => Failure::failed(format!("could not read the queue: {e}")).into(),
    }
}

/// Change the queue, and answer with it, or with `missing` when the change
/// found nothing to change.
fn queue_change(f: impl FnOnce(&mut queue::Queue) -> bool, missing: &str) -> Outcome {
    match queue::update(f) {
        Ok(true) => queue_view(),
        Ok(false) => Failure::failed(missing).into(),
        Err(e) => Failure::failed(format!("could not change the queue: {e}")).into(),
    }
}

fn ls(backends: &Backends) -> Outcome {
    // `repair` is false: it costs one exec per session left mid-lifecycle, and
    // is the right thing for a tool that starts, prints and exits. A server
    // answering this every second for every connected client would spend an
    // exec a second on a question that only changes when a create dies. The
    // repair happens once, at startup, in `serve`.
    match ops::refresh_with(backends, false) {
        Ok(refreshed) => Reply::from(refreshed).into(),
        Err(e) => Failure::gateway(e.to_string()).into(),
    }
}

/// The policy pane's contents.
fn policy(backend: &dyn Backend, session: &Session) -> Result<Reply, Failure> {
    ops::policy(backend, session)
        .map(Reply::Policy)
        .map_err(Failure::gateway)
}

fn events(backend: &dyn Backend, session: &Session) -> Result<Reply, Failure> {
    let events = ops::events(backend, session).map_err(Failure::gateway)?;
    Ok(Reply::Events { events })
}

/// The backend, as this server holds it.
///
/// Built per use rather than kept in a `static`: a client is a path, and
/// building one costs a config read. What that buys is an `hurad` that picks up
/// an edited `config.toml` without a restart, which is the same promise every
/// other read here makes.
pub fn backends() -> Backends {
    Backends::from_config(&config::Config::load().unwrap_or_default())
}

/// Look a session up by name, and answer for it.
///
/// The lookup is against the cache rather than the runtime, which is what
/// `require_session` in the CLI does too: the cache is reconciled by `Ls`, and
/// a name that is not in it is a client asking about something that has gone.
fn with_session(name: &str, f: impl FnOnce(&Session) -> Result<Reply, Failure>) -> Outcome {
    let store = match Store::load() {
        Ok(s) => s,
        Err(e) => return Failure::failed(format!("could not read the session cache: {e}")).into(),
    };
    let Some(session) = store.get(name) else {
        return Failure::no_such_session(name).into();
    };
    match f(session) {
        Ok(reply) => reply.into(),
        Err(failure) => failure.into(),
    }
}

/// A session's shells, and whether its agent is running beside them: what
/// every shell request answers with, so a window learns an agent was closed
/// from another along with anything else.
fn shells(backend: &dyn Backend, s: &Session) -> Result<Reply, Failure> {
    ops::terminals(backend, s)
        .map(|t| Reply::Shells {
            shells: t.shells,
            agent: t.agent,
        })
        .map_err(Failure::gateway)
}

/// A sandbox's ports: what is listening and who holds it, from the sandbox;
/// what is being forwarded into it, from this process.
fn ports(backend: &dyn Backend, s: &Session) -> Result<Reply, Failure> {
    let found = ops::sandbox_ports(backend, s).map_err(Failure::failed)?;
    Ok(Reply::Ports(hura_core::ports::PortsView {
        listening: found.listening,
        processes: found.processes,
        forwards: crate::forward::list(&s.sandbox),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cache is a real file in a real home directory, so the only arm that
    /// can be exercised without one is the miss -- which is also the one a
    /// client hits most, since a session it knew about can go at any time.
    #[test]
    fn a_request_for_a_session_that_is_not_there_says_so_by_kind() {
        let out = with_session("definitely-not-a-session-4f2a", |_| {
            panic!("should not have been called")
        });
        let err = out.into_result().unwrap_err();
        assert_eq!(err.kind, hura_proto::FailureKind::NoSuchSession);
        assert!(err.message.contains("definitely-not-a-session-4f2a"));
    }

    /// Every request names the op it failed on, so a client can tell an
    /// unsupported request from a broken one.
    #[test]
    fn an_unsupported_op_names_itself_and_the_protocol() {
        let f = Failure::unsupported("attach");
        assert_eq!(f.kind, hura_proto::FailureKind::Unsupported);
        assert!(f.message.contains("attach"), "{}", f.message);
        assert!(
            f.message.contains(&hura_proto::VERSION.to_string()),
            "{}",
            f.message
        );
    }
}
