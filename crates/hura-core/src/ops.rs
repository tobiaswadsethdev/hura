//! Operations shared by the CLI, the TUI and the server.
//!
//! Everything here takes a [`Backend`], the place a session runs, rather than a
//! runtime client, so the scripts ask it where an exec goes and where
//! the files are instead of naming `/sandbox/repo` and the image's tmux.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use crate::backend::{Backend, Backends, Torn};
use crate::comments;
use crate::effort;
use crate::endpoints;
use crate::events;
use crate::forge;
use crate::mcp;
use crate::naming;
use crate::policy;
use crate::removed;
use crate::seed;
use crate::session::{self, Session, State};
use crate::skills;
use crate::status;
use crate::store::{self, Store};
use crate::toolchain::{self, Toolchain};

/// How much of the agent's pane to capture.
///
/// Was forty, when this was only feeding marker detection and every marker sits
/// in the last few lines. The agent view draws the same capture, and forty lines
/// of a fifty-row pane cut the top off the transcript -- the banner and the first
/// exchange -- so it is now more than a window's worth. Still bounded: a pane
/// left tall by an attach from a big terminal cannot turn a poll into a flood.
const PANE_LINES: usize = 120;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Refreshed {
    pub sessions: Vec<Session>,
    /// Sessions recovered from a sandbox the cache did not know about.
    pub adopted: Vec<String>,
    /// Sessions whose sandbox has just disappeared.
    pub dead: Vec<String>,
    /// Non-fatal problems, e.g. a sandbox that could not be adopted.
    pub warnings: Vec<String>,
}

/// Reconcile the cache against the sandbox runtime, adopt orphans, and persist.
/// [`refresh`], optionally repairing records left mid-lifecycle.
///
/// `repair` re-reads the metadata of any session whose record still says
/// `creating` or `seeding` and takes the sandbox's word for it. Two things leave a
/// record there: a create that died -- the thread is detached, so quitting the TUI
/// mid-clone is enough -- and, before the cache was locked, a refresh writing an
/// older state back over a finished one. Either way the sandbox knows what
/// happened and the record does not.
///
/// One exec per such session, so it is asked for once when a tool starts rather
/// than on every refresh: a create legitimately in flight has no metadata to read
/// yet, which is exactly how a still-cloning session is told apart from an
/// abandoned one, and asking it every second would spend an exec a second on the
/// difference.
pub fn refresh_with(
    backends: &Backends,
    repair: bool,
) -> Result<Refreshed, Box<dyn std::error::Error>> {
    // Asked before the lock is taken: the runtime call is the slow part, and
    // holding a lock across it would stall a create for no reason.
    //
    // So what is read here can be overtaken before it is written back: a
    // create walking a session through `seeding` to `ready` finishes inside
    // that window often enough to matter. [`Store::merge`] writes back only
    // the records nobody has changed since this read.
    let read: Vec<Session> = Store::load()?.list().into_iter().cloned().collect();
    let mut out = Refreshed::default();
    // Each backend judges its own sessions: a worktree session has no
    // sandbox, and the runtime's list would call every one of them dead.
    let (worktrees, sandboxes): (Vec<Session>, Vec<Session>) = read
        .iter()
        .cloned()
        .partition(|s| s.backend == session::Kind::Worktree);
    let mut rec = backends.of_kind(session::Kind::Sandbox).live(sandboxes)?;
    let local = backends.of_kind(session::Kind::Worktree).live(worktrees)?;
    let orphans: Vec<(String, session::Kind)> = rec
        .orphans
        .drain(..)
        .map(|o| (o, session::Kind::Sandbox))
        .chain(
            local
                .orphans
                .into_iter()
                .map(|o| (o, session::Kind::Worktree)),
        )
        .collect();
    rec.sessions.extend(local.sessions);
    rec.dead.extend(local.dead);
    rec.lingering.extend(local.lingering);

    // Tombstones outlive the removal that wrote them only for as long as the
    // thing they name does: anything tombstoned and no longer reported by the
    // runtime has finally gone, and the tombstone can go with it.
    removed::keep_only(&rec.lingering.iter().cloned().collect::<BTreeSet<_>>());
    let reconciled = rec.sessions.clone();
    out.sessions = store::update(|store| store.merge(&read, reconciled))?;
    // Only what was written as dead is reported as dead. A record that changed
    // meanwhile kept its change, and the next refresh judges it afresh.
    out.dead.extend(
        rec.dead
            .iter()
            .filter(|name| {
                out.sessions
                    .iter()
                    .any(|s| &s.name == *name && s.state == State::Dead)
            })
            .cloned(),
    );

    for (orphan, kind) in &orphans {
        // Outside the lock, because reading a record is an exec; the adopted
        // record is written on its own once it is known.
        match backends.of_kind(*kind).read_meta(orphan) {
            // Only into a name nobody holds: a create that wrote its record
            // after this refresh read the cache knows more than the sandbox's
            // metadata does.
            Ok(s) => {
                let record = s.clone();
                if store::update(|store| store.insert_new(record))? {
                    out.adopted.push(s.name.clone());
                    out.sessions.push(s);
                }
            }
            // Phrased as the session's state rather than as a failure of
            // this code, since the usual cause is a create in flight in
            // another process and the next refresh adopts it.
            Err(e) => out.warnings.push(format!("{orphan} {e}")),
        }
    }

    if repair {
        // Only where there is something there to be asked: a record whose
        // sandbox has gone was just marked `dead` above, and asking
        // it how its seeding went would be one failed exec per refresh.
        let stuck: Vec<Session> = out
            .sessions
            .iter()
            .filter(|s| matches!(s.state, State::Creating | State::Seeding))
            .filter(|s| s.state != State::Dead && !out.dead.contains(&s.name))
            .cloned()
            .collect();

        for s in stuck {
            // The seeder's own report, which is the only thing that knows: it runs
            // detached inside the sandbox, so "still cloning" and "gave up" look
            // identical from out here.
            //
            // The third part is the reason a failure goes on the record with:
            // the create that launched the seeder has gone, so nobody heard it
            // stop and this is the first anyone will.
            let backend = backends.for_session(&s);
            let (state, note, failure) = match seed::seed_state(backend, &s) {
                seed::SeedState::Done => (State::Ready, "seeding finished".to_string(), None),
                seed::SeedState::Failed(why) => {
                    let why = seed::failure_message(&s.name, &why);
                    (State::Failed, why.clone(), Some(why))
                }
                seed::SeedState::Running { step, alive: false } => {
                    let why = format!("seeding stopped during `{step}`");
                    (State::Failed, why.clone(), Some(why))
                }
                // Genuinely still going, in the sandbox, whatever happened to the
                // tool that started it. Leave it alone.
                seed::SeedState::Running { .. } => continue,
                // Nothing to read: a sandbox seeded by an older hura, before the
                // seeder reported anything. Fall back to the metadata, which is
                // written once seeding is done.
                seed::SeedState::Unknown => match backend.read_meta(&s.name) {
                    Ok(m) if m.state != s.state => {
                        (m.state, "sandbox metadata".to_string(), m.failure)
                    }
                    _ => continue,
                },
            };

            if state == s.state {
                continue;
            }
            out.warnings
                .push(format!("{}: {} -> {state} ({note})", s.name, s.state));
            let mut fixed = s.clone();
            fixed.state = state;
            fixed.failure = failure;
            let record = fixed.clone();
            store::update(|store| store.upsert(record))?;
            if let Some(slot) = out.sessions.iter_mut().find(|x| x.name == fixed.name) {
                *slot = fixed;
            }
        }
    }

    out.sessions.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// One entry in a create form's policy chooser.
///
/// A [`policy::Template`] flattened, plus the one case a template cannot cover:
/// a config file may name a YAML path instead, and that has to be offered or a
/// client would quietly create sessions under a different policy from
/// `hura new`.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PolicyChoice {
    /// What goes into the draft: a template name, or a path.
    pub spec: String,
    pub summary: String,
}

/// A model a new session's agent can start on.
///
/// Claude Code's aliases rather than ids: an alias follows the newest model
/// of its family, so the list stays right as models come out, and both the
/// command line's `--model` and the Agent SDK take one.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModelChoice {
    /// What goes into the draft.
    pub model: String,
    pub label: String,
    pub summary: String,
}

/// The models a form offers when it knows nothing about the account, best
/// first: the aliases Claude Code offers every account (measured, 2.1.308,
/// with no account at all). A signed-in account's own list, which can have
/// more, is [`crate::agent_auth::account_models_in`]'s.
pub fn model_choices() -> Vec<ModelChoice> {
    [
        ("fable", "Fable", "the most capable, for the hardest work"),
        ("opus", "Opus", "for complex, everyday work"),
        ("sonnet", "Sonnet", "fast and capable"),
        ("haiku", "Haiku", "the fastest"),
    ]
    .into_iter()
    .map(|(model, label, summary)| ModelChoice {
        model: model.to_string(),
        label: label.to_string(),
        summary: summary.to_string(),
    })
    .collect()
}

/// A model as a client sent it: trimmed, and `None` for nothing. It reaches
/// a shell, quoted, and a command line, so it is held to what a model id or
/// alias is made of -- `claude-opus-5-5`, `opus[1m]` -- rather than trusted.
pub fn clean_model(model: Option<String>) -> Result<Option<String>, String> {
    let Some(model) = model
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
    else {
        return Ok(None);
    };
    let ok = model.len() <= 100
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '[' | ']'));
    if ok {
        Ok(Some(model))
    } else {
        Err(format!("`{model}` is not a model"))
    }
}

/// One toolchain a session's image can carry.
///
/// Sent by name rather than as a [`Toolchain`], which holds a Dockerfile
/// fragment and a registry list that no form has any use for.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ToolchainChoice {
    pub name: String,
    pub summary: String,
}

/// One credential a new session may be given, from the config file.
///
/// A name and a kind and nothing more: the value is the sandbox runtime's to
/// resolve, and never travels.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderChoice {
    pub name: String,
    /// The profile type, which is what says what a provider is *for*. Names are
    /// chosen by whoever created them and several may share a type.
    pub kind: String,
    /// The signed-in account a session gets when it is given none of its
    /// agent's credentials. See [`crate::agent_auth`].
    #[serde(default)]
    pub default: bool,
    /// The git host a GitHub credential is for, `github.com` or a GitHub
    /// Enterprise Cloud host such as `octo.ghe.com`: what picks between two
    /// of them for a repository. `None` for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub host: Option<String>,
}

/// Everything a create form needs that is not about a repository.
///
/// One request rather than four, because a form cannot be drawn until it has all
/// of them and four round trips to a server that may be a continent away is four
/// chances to show a half-built form.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NewOptions {
    pub policies: Vec<PolicyChoice>,
    /// Every toolchain, not only the ones a checkout points at. The list is
    /// three lines long, and one that hid `dotnet` because there is no `.csproj`
    /// yet would be a form you cannot use to start writing one.
    pub toolchains: Vec<ToolchainChoice>,
    pub providers: Vec<ProviderChoice>,
    /// Why the provider list is empty, when it is. A failure to list them is a
    /// fact about the server worth showing beside the field rather than a list
    /// that is simply blank.
    pub providers_error: Option<String>,
    /// The policy `hura new` would use here, so a client can preselect what the
    /// command line would have chosen.
    pub default_policy: String,
    /// From the config file. Replaces a client's own guesswork rather than
    /// adding to it, for the reason [`Draft::providers`] gives.
    pub default_providers: Vec<String>,
    /// Only consulted for a checkout on a detached HEAD: the branch a repository
    /// is sitting on is evidence about *that* repository, and a config entry is
    /// a guess about all of them.
    pub default_base: Option<String>,
    /// Named, not chosen. Skills and MCP servers are one decision about what
    /// your agents can reach, made in the config file; a form shows them so a
    /// session's tools are not a surprise, and has nothing to offer about them.
    pub skills: Vec<String>,
    pub mcp: Vec<String>,
    /// Whether a session started here gets a chat or a terminal, when the form
    /// does not say otherwise: the config file's answer.
    pub default_interface: crate::chat::Interface,
    /// Whether a session may be a plain worktree on the server instead of a
    /// sandbox: `worktrees = true` in its config file. Defaults to no for a
    /// server from before it could say.
    #[serde(default)]
    pub worktrees: bool,
    /// The models a session can be started on. Empty from a server from
    /// before it could start one on a model, which a form takes as there
    /// being nothing to choose rather than offering a choice that would be
    /// dropped.
    #[serde(default)]
    pub models: Vec<ModelChoice>,
    /// The models each signed-in account offers, by the credential it is
    /// (`claude:work`, `codex:personal`): its agent's own list for it, which
    /// can have models [`Self::models`] or [`Self::codex_models`] does not,
    /// like one only some accounts have. A session on an account not in here,
    /// or on none, is offered those.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "Record<string, Array<ModelChoice>>"))]
    pub account_models: std::collections::BTreeMap<String, Vec<ModelChoice>>,
    /// Whether files can be sent with the task. No from a server from before
    /// they could, which would start the session without them.
    #[serde(default)]
    pub task_files: bool,
    /// The agents a session can run, Claude Code first: one of them goes in
    /// [`NewSession::agent`]. Empty from a server from before there was a
    /// choice, which a form takes as there being none to offer.
    #[serde(default)]
    pub agents: Vec<String>,
    /// The models a Codex session can be started on, as the server's own
    /// `codex` lists them signed out: what a form offers for an account no
    /// chat has yet said its own for (see [`Self::account_models`]). Empty
    /// until it has been asked, or with no `codex` on the server, which leaves
    /// a form offering Codex's default alone.
    #[serde(default)]
    pub codex_models: Vec<ModelChoice>,
    /// Whether a worktree session can run Codex: the server has `codex` of
    /// its own, which is the one a worktree runs. No from a server from
    /// before it could, which ran Codex in a sandbox only.
    #[serde(default)]
    pub codex_worktrees: bool,
}

/// The templates, with a configured YAML path in front of them when there is
/// one.
///
/// In front rather than instead: a config file naming a path is saying what a
/// session should get by default, and a form that then offered only the
/// built-in templates would quietly create sessions under a different policy
/// from `hura new`.
pub fn policy_choices(configured: &str) -> Vec<PolicyChoice> {
    policy_choices_with(configured, &policy::user_templates())
}

/// [`policy_choices`], with your own templates given rather than read, and
/// offered after the shipped ones.
fn policy_choices_with(configured: &str, user: &[policy::UserTemplate]) -> Vec<PolicyChoice> {
    let mut out = Vec::new();
    if policy::find(configured).is_none() && !user.iter().any(|t| t.name == configured) {
        out.push(PolicyChoice {
            spec: configured.to_string(),
            summary: "from your config file".to_string(),
        });
    }
    out.extend(policy::TEMPLATES.iter().map(|t| PolicyChoice {
        spec: t.name.to_string(),
        summary: t.summary.to_string(),
    }));
    out.extend(user.iter().map(|t| PolicyChoice {
        spec: t.name.clone(),
        summary: t.summary.clone(),
    }));
    out
}

/// Every toolchain there is: the shipped ones and the server's own.
pub fn toolchain_choices() -> Vec<ToolchainChoice> {
    toolchain::catalog()
        .toolchains
        .into_iter()
        .map(|t| ToolchainChoice {
            name: t.name,
            summary: t.summary,
        })
        .collect()
}

/// Build [`NewOptions`] from the config file and the backend.
///
/// The provider list is the only part that can fail, and it fails softly: a
/// list that cannot be read leaves the field empty with a reason attached,
/// rather than refusing to open a form whose other five fields are fine.
pub fn new_options(backends: &Backends, cfg: &crate::config::Config) -> NewOptions {
    let configured = cfg.policy();
    let (providers, providers_error) = match backends.sandboxed().providers() {
        Ok(list) => (list, None),
        Err(e) => (Vec::new(), Some(e.to_string())),
    };

    NewOptions {
        policies: policy_choices(configured),
        toolchains: toolchain_choices(),
        providers,
        providers_error,
        default_policy: configured.to_string(),
        default_providers: cfg.providers().to_vec(),
        default_base: cfg.base.clone(),
        skills: cfg.skills().iter().map(|s| s.name.clone()).collect(),
        mcp: cfg.mcp().iter().map(|e| e.name().to_string()).collect(),
        default_interface: cfg.interface(),
        worktrees: cfg.worktrees,
        models: model_choices(),
        account_models: crate::agent_auth::account_models_in(&crate::agent_auth::dir()),
        task_files: true,
        agents: session::AGENTS.map(String::from).to_vec(),
        codex_models: crate::codex::models(),
        codex_worktrees: cfg.worktrees && crate::agent_auth::codex().is_some(),
    }
}

/// What is known about the repository a client has picked.
///
/// The git facts, and the credentials to tick. Both are answers about *this*
/// repository and both cost something to work out (subprocesses for one, the
/// config and the session cache for the other), so they are asked for
/// together, once, about the repository actually picked.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Picked {
    pub facts: crate::repos::Facts,
    /// The branch the checkout is on, or `None` for a detached HEAD. Carried so
    /// a form started from a *project* can offer it as the base: a project
    /// stores a path, and the branch is a fact about the checkout that only the
    /// server can read.
    pub branch: Option<String>,
    /// Provider names a new session here should start with ticked. Empty when
    /// the config file names providers, since an explicit list replaces this
    /// rather than adding to it.
    pub providers: Vec<String>,
}

/// Provider names the most recent session for this remote's host and
/// organisation was given.
///
/// A record of what worked, not a guess: it can only be wrong where the person
/// was wrong.
pub fn providers_used_for(origin: &str, sessions: &[Session]) -> Vec<String> {
    let key = |url: &str| {
        crate::forge::Remote::parse(url)
            .ok()
            .map(|r| (r.host, r.org))
    };
    let Some(wanted) = key(origin) else {
        return Vec::new();
    };
    sessions
        .iter()
        .filter(|s| key(&s.repo).is_some_and(|k| k == wanted))
        .filter(|s| !s.providers.is_empty())
        // Newest first: the last thing that worked is the best evidence.
        .max_by_key(|s| s.created_at)
        .map(|s| s.providers.clone())
        .unwrap_or_default()
}

/// Which credentials a new session for this repository should start with.
///
/// Two rules, in order. A provider is the obvious choice when it is the only
/// one of the type that is wanted -- the agent's, and the repository host's --
/// since a session without the agent's credential comes up to a login prompt
/// and one without the host's cannot clone a private repository.
///
/// When there are several of a type, the type alone cannot say which: two Azure
/// PATs are two organisations, and the wrong one fails three steps later. That
/// used to mean nothing was ticked, which is just as wrong for the common case
/// -- the answer is almost always the one used last time. So `used_before`
/// breaks the tie.
///
/// And when neither rule ticks one of the agent's, its default signed-in
/// account is ticked, which is what the session would get anyway: said in the
/// form rather than left for the server to add unseen.
///
/// A credential for one host is only ever a candidate for a repository on that
/// host: a github.com token and one for a GHE.com host are both `github`, and
/// each is the obvious choice on its own host and no choice at all on the
/// other's.
///
/// Here rather than in either front end because both need it and neither may
/// answer it differently: a session created from the window and one created
/// from the terminal have to arrive with the same credentials.
pub fn preselect_providers(
    providers: &[ProviderChoice],
    origin: Option<&str>,
    used_before: &[String],
) -> Vec<String> {
    let agent = session::agent_provider_type("claude");
    let remote = origin.and_then(|url| crate::forge::Remote::parse(url).ok());
    let forge = remote.as_ref().map(|r| r.forge.provider_profile());
    // A credential for a host other than the repository's is not one of its
    // candidates at all, so it neither counts against another's being the
    // only one nor is ticked for having been used.
    let fits = |p: &ProviderChoice| {
        p.host
            .as_deref()
            .is_none_or(|h| remote.as_ref().is_some_and(|r| r.host == h))
    };
    let candidates: Vec<&ProviderChoice> = providers
        .iter()
        .filter(|p| {
            [agent, forge]
                .into_iter()
                .flatten()
                .any(|kind| kind == p.kind)
                && fits(p)
        })
        .collect();

    let unique = |kind: &str| candidates.iter().filter(|p| p.kind == kind).count() == 1;

    let mut picked: Vec<&ProviderChoice> = candidates
        .iter()
        .copied()
        .filter(|p| unique(&p.kind) || used_before.contains(&p.name))
        .collect();
    if !picked.iter().any(|p| Some(p.kind.as_str()) == agent)
        && let Some(default) = providers
            .iter()
            .find(|p| p.default && Some(p.kind.as_str()) == agent)
    {
        picked.push(default);
    }
    picked.into_iter().map(|p| p.name.clone()).collect()
}

/// A session a client is asking for.
///
/// The wire twin of [`Draft`], and deliberately not [`Draft`] itself: a draft
/// carries resolved [`Toolchain`]s and the config file's skills and MCP
/// servers, and none of those are a client's to send. Skills and MCP in
/// particular are read from the *server's* config when this is turned into a
/// draft, so a client cannot attach a tool by asking for one.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NewSession {
    /// The project to start it in. `None` from the command line, which has no
    /// projects, and from a client that is not working inside one.
    pub project: Option<String>,
    /// `None` to have one derived from the task, which is what `hura new`
    /// without `--name` does. Derived here rather than in a client, because a
    /// second implementation of the slug rule is a second answer to what a
    /// session is called.
    ///
    /// Either a slug, kept as it is, or words -- "Fix the login test" -- which
    /// become the session's title, with a slug made from them. A form has one
    /// field for a name and a person types a name into it, not a slug.
    pub name: Option<String>,
    /// The title to show for it, when the client has one in mind beside a
    /// slug it chose: a ticket's key and summary, say. See [`Session::title`].
    #[serde(default)]
    pub title: Option<String>,
    pub repo: String,
    pub task: String,
    pub base: Option<String>,
    /// The work branch. `None` means `<branch_prefix>/<name>`, which is what
    /// every session had before the inbox existed.
    ///
    /// Sent rather than derived because a session started from a ticket wants
    /// the branch its tracker's hooks and its reviewers look for; validated on
    /// the server, since it reaches a shell inside the sandbox and a remote.
    #[serde(default)]
    pub branch: Option<String>,
    pub policy: String,
    pub providers: Vec<String>,
    /// Toolchain names. Resolved against the server's own list, so an unknown
    /// one fails here rather than as a docker tag nothing has ever built.
    pub toolchains: Vec<String>,
    pub start: bool,
    /// The ticket this is being started from, if it came from the inbox.
    ///
    /// Trusted from the client, unlike the skills and the MCP servers next to
    /// it, and the difference is what each *is*: those are grants, and this is
    /// a note about where the work came from. What it can cost is a comment
    /// posted on the wrong ticket in a tracker the config file already names.
    #[serde(default)]
    pub ticket: Option<crate::tracker::Ticket>,
    /// The pull request this is being started from, if it came from one. Its
    /// branch is `branch`, and `base` is the branch it merges into.
    ///
    /// Sent as `hura_proto::Request::CreateFromPull` rather than `Create`
    /// whenever it is set, so a server from before this field answers that it
    /// does not know the request instead of ignoring the field and making a
    /// new branch with the pull request's name.
    #[serde(default)]
    pub pull: Option<crate::tracker::PullOrigin>,
    /// A terminal or a chat. `None` is the config file's answer, so a client
    /// that has never heard of the choice gets the one this server makes.
    #[serde(default)]
    pub interface: Option<crate::chat::Interface>,
    /// A plain worktree on the server rather than a sandbox. Refused unless
    /// the server's config file allows it; see [`NewOptions::worktrees`].
    #[serde(default)]
    pub worktree: bool,
    /// The model the agent starts on: an alias from [`NewOptions::models`]
    /// or a model id. `None` is the agent's own default.
    #[serde(default)]
    pub model: Option<String>,
    /// The agent the session runs, one of [`session::AGENTS`]. `None` is
    /// Claude Code, which is what a client that has never heard of the choice
    /// gets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agent: Option<String>,
    /// Files sent with the task, as a chat message's are. A chat's host sends
    /// them with the first message, pictures as pictures; a terminal agent is
    /// told where they were saved.
    #[serde(default)]
    pub files: Vec<crate::chat::ChatUpload>,
}

/// The most a new session's files may come to, decoded: a chat message's
/// limit, `UPLOAD_BYTES` in `hura-agent.mjs`, since a chat's are sent as one.
pub const TASK_FILES_BYTES: usize = 10 << 20;

/// A file's name, reduced to one that can only name a file in the directory
/// it is written to, as `uploadName` in `hura-agent.mjs` reduces it.
fn upload_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let base: String = base.chars().filter(|c| !c.is_control()).collect();
    let base: String = base
        .trim_start_matches('.')
        .trim()
        .chars()
        .take(200)
        .collect();
    if base.is_empty() {
        "file".to_string()
    } else {
        base
    }
}

/// Files sent with a task, checked: base64 that decodes, and no more of it
/// than a message may carry.
fn check_files(files: &[crate::chat::ChatUpload]) -> Result<(), String> {
    use base64::Engine as _;
    let mut total = 0;
    for f in files {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(f.data.as_bytes())
            .map_err(|_| {
                format!(
                    "{} did not arrive whole; attach it again",
                    upload_name(&f.name)
                )
            })?;
        total += bytes.len();
    }
    if total > TASK_FILES_BYTES {
        return Err(format!(
            "the files come to {} MiB; a task takes {} MiB",
            total.div_ceil(1 << 20),
            TASK_FILES_BYTES >> 20
        ));
    }
    Ok(())
}

/// Put a new session's files where its agent will find them, before the
/// seeder starts it. A chat's host is handed them as they came, and sends
/// them with the task the way a message's are sent; a terminal agent has no
/// such thing, so they are saved for it and the task says where.
fn place_files(
    backend: &dyn Backend,
    s: &mut Session,
    files: &[crate::chat::ChatUpload],
) -> Result<(), String> {
    use base64::Engine as _;
    if files.is_empty() {
        return Ok(());
    }
    let paths = backend.paths(s);
    // On stdin, since an argument is capped at 128 KiB.
    let write = |s: &Session, path: &str, bytes: &[u8]| -> Result<(), String> {
        let script = r#"mkdir -p "$(dirname "$1")" && cat > "$1""#;
        let out = backend
            .exec_stdin(s, &["sh", "-c", script, "sh", path], bytes)
            .map_err(|e| e.to_string())?;
        if out.ok() {
            Ok(())
        } else {
            Err(format!(
                "could not save the task's files: {}",
                out.stderr.trim()
            ))
        }
    };
    if s.interface == crate::chat::Interface::Chat {
        let json = serde_json::to_vec(files).map_err(|e| e.to_string())?;
        return write(s, &paths.task_files(), &json);
    }
    let mut taken = BTreeSet::new();
    let mut listed = Vec::new();
    for f in files {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(f.data.as_bytes())
            .map_err(|e| e.to_string())?;
        // Two files with one name are two files.
        let first = upload_name(&f.name);
        let mut name = first.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = match first.rsplit_once('.') {
                Some((stem, ext)) if !stem.is_empty() => format!("{stem}-{n}.{ext}"),
                _ => format!("{first}-{n}"),
            };
            n += 1;
        }
        let path = format!("{}/{name}", paths.task_uploads());
        write(s, &path, &bytes)?;
        listed.push(format!("- {path} ({})", f.mime));
        taken.insert(name);
    }
    s.task = task_with_files(&s.task, &listed);
    Ok(())
}

/// A terminal agent's task, with where its files were saved after it.
fn task_with_files(task: &str, listed: &[String]) -> String {
    let note = format!(
        "Files sent with this task, saved at:\n{}",
        listed.join("\n")
    );
    [task.trim(), &note]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl NewSession {
    /// Turn a request into something [`create`] will accept.
    ///
    /// The only place a client's message becomes a draft, which is why the
    /// fields it may not set are filled from `cfg` here rather than trusted.
    ///
    /// `taken` is the names already in use. A derived name steps around them,
    /// because the sandbox a name owns is one per machine, not one per project:
    /// the same task started in two projects derives the same name, and the
    /// second used to be refused by the runtime for a clash nobody typed. A
    /// name the client sent is left as it is -- it is theirs to be wrong about,
    /// and [`create`] says so.
    pub fn into_draft(
        self,
        cfg: &crate::config::Config,
        taken: &[String],
    ) -> Result<Draft, String> {
        let typed = self
            .name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty());
        let asked_title = self.title.as_deref().and_then(session::clean_title);
        let (name, title) = match typed {
            Some(n) if session::validate_name(&n).is_ok() => (n, asked_title),
            // Words rather than a slug: they are the title, and the slug is
            // made from them -- every word kept, since they were chosen. A
            // counter like a derived name's, because nobody typed this slug.
            Some(n) => {
                let slug =
                    session::kebab(&n).ok_or("a name needs a letter or a digit in it somewhere")?;
                (
                    session::unique_name(&slug, taken),
                    asked_title.or_else(|| session::clean_title(&n)),
                )
            }
            // A chat with nothing typed yet has no task and no repository to
            // be named after, and is a chat.
            None if session::is_chat_only(&self.repo) && self.task.trim().is_empty() => {
                (session::unique_name("chat", taken), asked_title)
            }
            None => {
                // As the account the session will run on, which its
                // credentials say: see `agent_auth::login_for`.
                let login = crate::agent_auth::login_for(&self.providers, cfg.credentials());
                let named =
                    naming::name(&self.task, &self.repo, cfg.naming(), taken, login.as_ref())
                        .ok_or("could not work out a name for this session; give it one")?;
                (named.name, asked_title.or(named.title))
            }
        };
        session::validate_name(&name).map_err(|e| e.to_string())?;
        let branch = match self
            .branch
            .map(|b| b.trim().to_string())
            .filter(|b| !b.is_empty())
        {
            Some(b) => b,
            // The configured prefix, applied here so it applies to every
            // session rather than only to the ones started from a ticket --
            // and so `Session::new`'s own default stays what it has always
            // been for anything constructing one directly.
            None => format!("{}/{name}", cfg.branch_prefix()),
        };
        session::validate_branch(&branch).map_err(|e| e.to_string())?;
        let chat_only = session::is_chat_only(&self.repo);
        if chat_only && (self.worktree || self.pull.is_some()) {
            return Err(
                "a session with no repository runs in a sandbox, and has no pull request"
                    .to_string(),
            );
        }
        let agent = session::agent_named(self.agent.as_deref())?;
        if session::is_codex(&agent) && self.worktree && crate::agent_auth::codex().is_none() {
            return Err(crate::codex::NOT_ON_SERVER.to_string());
        }
        let interface = self.interface.unwrap_or_else(|| cfg.interface());
        if session::is_codex(&agent)
            && interface == crate::chat::Interface::Chat
            && self.pull.as_ref().is_some_and(|p| p.review)
        {
            return Err("a pull request is reviewed by Claude Code, not Codex".to_string());
        }
        if self.worktree && !cfg.worktrees {
            return Err("this server does not make worktree sessions;                         `worktrees = true` in its config file turns them on"
                .to_string());
        }
        Ok(Draft {
            name,
            title,
            project: self.project,
            // A chat's repository is made empty in the sandbox, on a branch
            // of its own: no remote's default or configured base applies.
            base: if chat_only {
                Some(session::CHAT_ONLY_BASE.to_string())
            } else {
                self.base.or_else(|| cfg.base.clone())
            },
            repo: if chat_only { String::new() } else { self.repo },
            task: self.task,
            branch: Some(branch),
            ticket: self.ticket,
            pull: self.pull,
            policy: self.policy,
            providers: self.providers,
            mcp: cfg.mcp_servers(),
            // The server's configured paths, then whatever a client has
            // uploaded into the library that those do not already name. Config
            // first because it is the explicit local decision: a path in the
            // file names a specific directory on this machine, and an upload
            // that happens to share its name is the same skill from further
            // away.
            skills: with_library(cfg.skills()),
            toolchains: toolchain::resolve(&self.toolchains).map_err(|e| e.to_string())?,
            image: None,
            start: self.start,
            interface,
            worktree: self.worktree,
            model: clean_model(self.model)?,
            agent,
            files: {
                check_files(&self.files)?;
                self.files
            },
        })
    }
}

/// The configured skills, plus the uploaded ones they do not already name.
///
/// Both are global, for the reason the configured ones always were: this is what
/// an agent of yours knows how to do, not a per-session choice. Which means a
/// client uploading a skill changes what the *next* session gets and nothing
/// about the ones already running, whose records say what they were handed.
fn with_library(configured: &[skills::Skill]) -> Vec<skills::Skill> {
    let mut out = configured.to_vec();
    for skill in skills::library_skills() {
        if !out.iter().any(|s| s.name == skill.name) {
            out.push(skill);
        }
    }
    out
}

/// Everything needed to start a session, however it was asked for.
///
/// The one description of a new session shared by `hura new` and the TUI's
/// create form. Both build this and hand it to [`create`], so the two cannot
/// drift into producing subtly different sessions.
#[derive(Debug, Clone, Default)]
pub struct Draft {
    pub name: String,
    /// What the session is called where it is shown. See [`Session::title`].
    pub title: Option<String>,
    /// The work branch, already validated. `None` means the convention.
    pub branch: Option<String>,
    /// The ticket this session is for, if any. Recorded on the session as a
    /// note of where the work came from.
    pub ticket: Option<crate::tracker::Ticket>,
    /// The pull request this session is for, if any. See [`Session::pull`].
    pub pull: Option<crate::tracker::PullOrigin>,
    /// The project this worktree is being started in, if it was started from
    /// one. See [`Session::project`].
    pub project: Option<String>,
    /// Clone URL. A local checkout is only ever a way of *naming* one: see
    /// [`crate::repos`].
    pub repo: String,
    pub task: String,
    /// Branch to clone from; `None` means the remote's default.
    pub base: Option<String>,
    /// Policy template name, or a path to a YAML file.
    pub policy: String,
    pub providers: Vec<String>,
    /// Skills copied into the sandbox, resolved from the config file. Same
    /// reasoning as `mcp`: global, and on the draft so both front ends describe
    /// a session the same way.
    pub skills: Vec<skills::Skill>,
    /// MCP servers the agent is given, from the config file rather than from a
    /// per-session choice. Carried on the draft anyway, so both front ends hand
    /// [`create`] one complete description of the session and neither can
    /// create one this module then quietly changes.
    pub mcp: Vec<mcp::Server>,
    /// Toolchains the sandbox image carries, already resolved.
    ///
    /// Per-session, unlike `mcp` and `skills`: which toolchain a task needs is a
    /// fact about the repository, and a session that does not need the .NET SDK
    /// should not be carrying it. Resolved before it reaches here, so an unknown
    /// name fails against a command line rather than against docker.
    pub toolchains: Vec<Toolchain>,
    /// The image the sandbox is made from: what [`create`]'s `prepare`
    /// answers, which is the first moment it is known, since a variant's tag
    /// digests the base it is built on and the pins its checkout has. `None`
    /// before then, and for a worktree, which has no image.
    pub image: Option<String>,
    /// Whether to start the agent once the clone is done.
    pub start: bool,
    /// Whether that agent is a terminal or a chat.
    pub interface: crate::chat::Interface,
    /// A plain worktree on the server rather than a sandbox. Already checked
    /// against the config file by whoever built this.
    pub worktree: bool,
    /// The model the agent starts on; `None` for its default. See
    /// [`Session::model`].
    pub model: Option<String>,
    /// The agent it runs, one of [`session::AGENTS`]; empty is Claude Code.
    pub agent: String,
    /// Files sent with the task. Not on the session's record: they are the
    /// first message's, and are kept where its agent was told they are.
    pub files: Vec<crate::chat::ChatUpload>,
}

/// A stage of creating a session, reported as it begins.
///
/// Creating takes tens of seconds and each stage can fail differently, so the
/// caller is told what is happening rather than being left with one long wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Making the sandbox the session runs in.
    Place,
    Clone,
    Agent,
}

impl Step {
    /// What to say while this step is happening.
    pub fn label(self) -> &'static str {
        match self {
            Step::Place => "creating the sandbox",
            Step::Clone => "cloning the repository",
            Step::Agent => "starting the agent",
        }
    }

    /// The step a seeder's own report corresponds to.
    ///
    /// The seeder names its steps (`clone`, `branch`, `meta`, `skills`,
    /// `effort`, `mcp`, `agent`) and this maps them onto what the interface
    /// already shows.
    /// Everything between the clone and the agent is part of cloning as far as
    /// anyone watching is
    /// concerned: each is a fraction of a second, and a stage that flashes past
    /// is noise rather than progress.
    pub fn for_seed(step: &str) -> Option<Step> {
        match step {
            "clone" | "branch" | "meta" | "skills" | "effort" | "mcp" => Some(Step::Clone),
            "agent" => Some(Step::Agent),
            _ => None,
        }
    }

    /// The session state this stage corresponds to, so a list showing a
    /// half-created session says the same thing as the progress message.
    pub fn state(self) -> State {
        match self {
            Step::Place => State::Creating,
            Step::Clone => State::Seeding,
            Step::Agent => State::Ready,
        }
    }
}

/// A created session, plus anything that went wrong without stopping it.
#[derive(Debug, Clone)]
pub struct Created {
    pub session: Session,
    /// Non-fatal problems: an unrecognised host, an agent that did not come up.
    /// The session exists and is usable in every one of these cases.
    pub warnings: Vec<String>,
}

/// Make the place the session runs, put the repository in it, cut the work
/// branch, start the agent.
///
/// The order matters and is the reason this is one function rather than steps a
/// caller sequences: everything that can be checked without side effects is
/// checked first, so a bad name or an unknown policy fails while nothing exists
/// yet, and every failure afterwards leaves a record saying what happened.
///
/// [`Backend::place`] makes the sandbox, [`Backend::configure`] imposes the
/// rules every session starts with, and the seeder's first step is
/// [`Backend::fetch_script`].
///
/// The sandbox image is deliberately *not* built by this module. `image::build`
/// streams docker's output to the terminal, which would tear a TUI apart, so
/// the caller does it, with [`crate::image::ensure_session`], in `prepare`.
/// That runs once the record is written and before the runtime is asked for
/// anything, so the session is listed, `creating`, for however long the build
/// takes; an error from it fails the session as any later step would. The
/// command line, which shows the build in its terminal and would rather not
/// leave a record to remove when it fails, builds before calling this instead
/// and hands in only the tag it built. Either way `prepare` answers the image
/// the sandbox is made from. See the doc comment on [`crate::image::ensure`].
pub fn create(
    backends: &Backends,
    draft: &Draft,
    prepare: &mut dyn FnMut() -> Result<String, String>,
    progress: &mut dyn FnMut(Step),
) -> Result<Created, String> {
    let mut warnings = Vec::new();
    let backend = backends.of_kind(if draft.worktree {
        session::Kind::Worktree
    } else {
        session::Kind::Sandbox
    });

    session::validate_name(&draft.name).map_err(|e| e.to_string())?;

    // An unusable remote fails before a sandbox exists. An unknown *host* is
    // only a warning: a public repository on any host still clones, and only
    // the credential the seeder hands git depends on knowing the forge.
    //
    // Not for a worktree, which never clones: it is added to a checkout that
    // already has its remote, whatever form that takes.
    //
    // Nor for a chat, which has no repository to clone.
    match forge::Remote::parse(&draft.repo) {
        _ if draft.worktree || session::is_chat_only(&draft.repo) => {}
        Ok(_) => {}
        Err(e @ (forge::Error::Ssh(_) | forge::Error::Incomplete { .. })) => {
            return Err(e.to_string());
        }
        Err(e) => warnings.push(format!("{e}; git will run without a credential for it")),
    }

    // What would make the clone of a repository on GitHub fail, said before
    // it is tried, and again in the reason it failed if it does: a server
    // keeps only that, and the seeder runs detached, so a refused clone
    // otherwise reads as a credential problem several steps from the cause.
    let clone_notes = if draft.worktree || session::is_chat_only(&draft.repo) {
        Vec::new()
    } else {
        github_notes_for(backend, draft)
    };
    warnings.extend(clone_notes.iter().cloned());

    // A first look for a name clash, so an obvious mistake fails before a
    // sandbox exists. Not a lock: the runtime refuses a duplicate sandbox name
    // anyway, which is the check that actually holds.
    match Store::load().map_err(|e| e.to_string())?.get(&draft.name) {
        // The wreckage of a create that failed, which owns the name until
        // someone takes it away. Deliberately left behind, since it is the only
        // trace of a sandbox that may exist in the runtime but was never
        // seeded, and without it `hurad rm` has nothing to name. So it is not
        // dropped here either: taking the name silently would strand whatever
        // it still owns.
        //
        // But "already exists" on its own sent the reader looking for a session
        // they are using, when what they have is the failure they just watched,
        // and nothing said the way out. So this one says what the record is and
        // what to do about it. The alternative -- letting a `Failed` record be
        // overwritten -- is how the orphan above gets made.
        Some(s) if s.state == State::Failed => {
            return Err(format!(
                "session `{0}` already exists, left by a create that failed; \
                 remove it with `hurad rm {0}` and try again",
                draft.name
            ));
        }
        Some(_) => return Err(format!("session `{}` already exists", draft.name)),
        None => {}
    }

    // Someone claiming the name again, which is what a tombstone is waiting to
    // hear. Dropped here rather than left to expire: from this point the name
    // belongs to the record written below, so there is nothing for the tombstone
    // to protect, and a stale one would stop a *later* refresh adopting this
    // session if its own record were ever lost.
    removed::forget(&draft.name);

    let mut s = record(draft);

    // Written before the runtime is asked for anything, because until there is
    // a record there is nothing for a client to show: creating a sandbox is
    // seconds of runtime, and a window that stays empty for those seconds looks
    // like the request was lost rather than like work in progress. The record
    // says `creating`, which is exactly what it is, and
    // [`crate::store::reconcile`] knows not to read the missing sandbox behind
    // a young `creating` record as a dead one.
    save(s.clone(), &mut warnings);

    // What the caller makes ready on this machine first: the image, and the
    // managed MCP containers. After the record, because the first time a set of
    // toolchains is used this is the longest step of the lot (minutes to build
    // its image, and more to load the result into the runtime), and a session
    // missing from the list for all of it looked like a request that had been
    // lost.
    let draft = &match prepare() {
        Ok(image) => Draft {
            image: Some(image),
            ..draft.clone()
        },
        Err(e) => return Err(fail(s, e, &mut warnings)),
    };

    progress(Step::Place);
    // Each failure is recorded, reason and all, before being returned. A
    // `Failed` record is the only trace of a sandbox that may exist in the
    // runtime but was never seeded, and without it that sandbox is invisible to
    // `hura rm`.
    if let Err(e) = backend.place(&mut s, draft) {
        return Err(fail(s, e.to_string(), &mut warnings));
    }

    // The record is written the moment the sandbox exists, and before the policy
    // calls below, because between those two points the sandbox is an *orphan*:
    // labelled `hura.managed`, with no record and no `meta.json` yet. A refresh
    // landing in that window -- the TUI runs one a second, and a `hura new` in
    // another terminal is the normal case -- tries to adopt it, and reports
    // `could not adopt hura-x: cat: /sandbox/.hura/meta.json: No such file or
    // directory` about a session that is being created perfectly well.
    //
    // The window was always here and used to be microseconds; imposing MCP
    // endpoints made it a runtime call per rule, which is far longer. Saving here
    // closes it: a record in `creating` is one the repair pass knows to leave
    // alone until the seeder has something to say. This is an update rather than
    // the first write -- the record went in above -- and what it adds is what
    // `place` filled in.
    save(s.clone(), &mut warnings);

    if let Err(e) = backend.configure(&s, draft, &mut warnings) {
        return Err(fail(s, e.to_string(), &mut warnings));
    }

    // The seeder packs the skills itself; this is the same pack, thrown away,
    // for its warnings. A skill that cannot be read is worth saying out loud
    // here -- the seeder runs detached and has nowhere to say it, and a session
    // silently missing a skill looks like the agent forgetting how to do
    // something it used to know.
    warnings.extend(skills::pack(&s.skills).1);

    // The server user's own default effort, read now so a later `/effort` on
    // the host is the next session's. Only for a sandbox: a worktree's agent
    // runs as that user and reads the same file itself. A file that cannot be
    // read is a warning and the model's default, not a failed session.
    let effort = match s.backend {
        session::Kind::Sandbox => effort::host().unwrap_or_else(|e| {
            warnings.push(e);
            effort::Effort::default()
        }),
        session::Kind::Worktree => effort::Effort::default(),
    };

    if let Err(e) = place_files(backend, &mut s, &draft.files) {
        return Err(fail(s, e, &mut warnings));
    }
    if let Err(e) = crate::chat::place_review(backend, &s) {
        return Err(fail(s, e, &mut warnings));
    }

    // This hurad's chat host, so the session runs the one that knows what
    // this hurad asks of it. A warning rather than a failure: without it the
    // sandbox runs the image's own, which chats, and may not know everything.
    if s.backend == session::Kind::Sandbox
        && s.interface == crate::chat::Interface::Chat
        && let Err(e) = crate::chat::place_host(backend, &s)
    {
        warnings.push(e);
    }

    s.state = State::Seeding;
    save(s.clone(), &mut warnings);

    progress(Step::Clone);
    let noted = |why: String| {
        if clone_notes.is_empty() {
            why
        } else {
            format!("{why}; {}", clone_notes.join("; "))
        }
    };
    if let Err(e) = seed::launch(backend, &s, draft.start, &effort) {
        return Err(fail(s, noted(e.to_string()), &mut warnings));
    }

    // From here the sandbox is doing the work and this is only watching. Quitting
    // now costs the report, not the session: the seeder finishes on its own and
    // the next `refresh_with(.., true)` catches the record up.
    match watch_seed(backend, &s, progress) {
        Watched::Done => {
            s.state = State::Ready;
            save(s.clone(), &mut warnings);
        }
        Watched::Failed(why) => return Err(fail(s, noted(why), &mut warnings)),
        Watched::StillGoing => {
            warnings.push(format!(
                "{} is still being prepared; it will be picked up on the next refresh",
                s.name
            ));
        }
    }

    Ok(Created {
        session: s,
        warnings,
    })
}

/// [`github_notes`] for a draft: the policy it will be created with, beside
/// the global lists every sandbox has, and the github credential it is given.
/// Nothing when the policy does not resolve, which `place` refuses anyway.
fn github_notes_for(backend: &dyn Backend, draft: &Draft) -> Vec<String> {
    let on_github =
        forge::Remote::parse(&draft.repo).is_ok_and(|r| r.forge == forge::Forge::GitHub);
    if !on_github {
        return Vec::new();
    }
    let Ok(resolved) = policy::resolve(&draft.policy) else {
        return Vec::new();
    };
    let mut rules = resolved.rules;
    rules.extend(
        endpoints::Lists::load()
            .map(|l| l.rules())
            .unwrap_or_default(),
    );
    let choices = backend.providers().unwrap_or_default();
    let credential = choices
        .iter()
        .filter(|p| draft.providers.contains(&p.name))
        .find_map(|p| Some((p.name.as_str(), p.host.as_deref()?)));
    github_notes(&draft.repo, &resolved.label, &rules, credential)
}

/// What is worth saying at create about a repository on GitHub, given the
/// rules the session has and its github credential, as (name, host).
///
/// A credential for another host than the repository's is sent nowhere the
/// repository is. And a GHE.com host is opened by no shipped template, so a
/// policy that does not open it is said by name, rather than left for the
/// clone to be refused. github.com is the shipped templates' and is not
/// checked: what they open of it is tested with them.
fn github_notes(
    repo: &str,
    policy: &str,
    rules: &[sbx_client::RuleSpec],
    credential: Option<(&str, &str)>,
) -> Vec<String> {
    let Ok(remote) = crate::forge::Remote::parse(repo) else {
        return Vec::new();
    };
    if remote.forge != crate::forge::Forge::GitHub {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some((name, host)) = credential
        && host != remote.host
    {
        out.push(format!(
            "`{name}` is a github credential for {host}, and the repository is on {}, so \
             git and gh get no token from it there",
            remote.host
        ));
    }
    if remote.host == crate::forge::GITHUB_HOST {
        return out;
    }
    let host = &remote.host;
    let api = crate::forge::github_api_host(host);
    let reach = policy::github_reach(rules, host, &remote.org, &remote.repo);
    match (reach.git, reach.api) {
        (true, true) => {}
        (false, false) => out.push(format!(
            "the `{policy}` policy opens neither git on {host} nor {api}, so the clone will \
             be refused and gh cannot reach the repository; use a policy of your own that \
             opens both"
        )),
        (false, true) => out.push(format!(
            "the `{policy}` policy does not open git on {host}, so the clone will be refused"
        )),
        (true, false) => out.push(format!(
            "the `{policy}` policy does not open {api}, so gh cannot reach the repository"
        )),
    }
    out
}

/// How long to watch a seeder before leaving it to finish on its own.
///
/// Generous, because a large repository really does take minutes to clone, and
/// running out of patience here costs nothing: the seeder is detached, so the
/// only thing lost is the progress report.
const SEED_WATCH_LIMIT: Duration = Duration::from_secs(15 * 60);
/// How often to ask. One exec each, ~50ms, against a step that changes rarely --
/// often enough that the create feels attended, cheap enough not to matter.
const SEED_WATCH_EVERY: Duration = Duration::from_millis(400);

enum Watched {
    Done,
    Failed(String),
    StillGoing,
}

/// Follow a detached seeder, reporting each step as it starts.
fn watch_seed(backend: &dyn Backend, session: &Session, progress: &mut dyn FnMut(Step)) -> Watched {
    let start = Instant::now();
    let mut reported = String::new();

    while start.elapsed() < SEED_WATCH_LIMIT {
        match seed::seed_state(backend, session) {
            seed::SeedState::Done => return Watched::Done,
            seed::SeedState::Failed(why) => {
                return Watched::Failed(seed::failure_message(&session.name, &why));
            }
            seed::SeedState::Running { step, alive } => {
                if !alive && !step.is_empty() {
                    // The seeder is gone and never said `done` or `failed`, which
                    // only happens if the sandbox itself went out from under it.
                    return Watched::Failed(format!("seeding stopped during `{step}`"));
                }
                if step != reported {
                    if let Some(s) = Step::for_seed(&step) {
                        progress(s);
                    }
                    reported = step;
                }
            }
            // Nothing written yet: the script is starting.
            seed::SeedState::Unknown => {}
        }
        std::thread::sleep(SEED_WATCH_EVERY);
    }
    Watched::StillGoing
}

/// Write one lifecycle change through to the cache.
///
/// Reloaded under the lock and saved per step, rather than held open across the
/// create: a create takes tens of seconds -- minutes on a large repository -- and
/// a TUI refreshing every second writes this file the whole time. Holding a
/// snapshot from the start meant the last write won, and the last write was
/// usually the refresh, putting a `ready` session back to `seeding`.
fn save(session: Session, warnings: &mut Vec<String>) {
    if let Err(e) = store::update(|store| store.upsert(session)) {
        warnings.push(format!("could not update the session cache: {e}"));
    }
}

/// The record a draft becomes, before anything has been made for it.
fn record(draft: &Draft) -> Session {
    let mut s = Session::new(draft.name.clone(), draft.repo.clone(), draft.task.clone());
    s.title = draft.title.clone();
    s.base_branch = draft.base.clone();
    s.ticket = draft.ticket.clone();
    s.pull = draft.pull.clone();
    if let Some(branch) = &draft.branch {
        s.work_branch = branch.clone();
    }
    s.project = draft.project.clone();
    s.providers = draft.providers.clone();
    s.toolchains = toolchain::labels(&draft.toolchains);
    s.mcp = draft.mcp.clone();
    s.skills = draft.skills.clone();
    s.interface = draft.interface;
    s.model = draft.model.clone();
    if !draft.agent.is_empty() {
        s.agent = draft.agent.clone();
    }
    if draft.worktree {
        s.backend = session::Kind::Worktree;
    }
    s
}

/// Mark a session failed, with the reason on its record, and hand the reason
/// back for the caller to return.
fn fail(mut s: Session, why: String, warnings: &mut Vec<String>) -> String {
    s.state = State::Failed;
    s.failure = Some(why.clone());
    save(s, warnings);
    why
}

/// Record a create that stopped before [`create`] wrote anything, so the
/// session it was meant to be still says why.
///
/// For the refusals [`create`] makes before its first write. (The image
/// build used to be one of these, done ahead of it on `hurad`; it is now its
/// `prepare`, after the record.) A window that asked for the session has
/// selected its name and is waiting for it to appear. With no record it never
/// does, the window moves on after a few seconds, and the reason is on the
/// server's terminal.
///
/// Written only if the name is free: "already exists" is one of those
/// refusals, and the record already there is somebody's session. So is the
/// one [`create`] marks failed itself, which already says why.
pub fn record_failure(draft: &Draft, why: &str) -> std::io::Result<()> {
    let mut s = record(draft);
    s.state = State::Failed;
    s.failure = Some(why.to_string());
    store::update(|store| {
        store.insert_new(s);
    })
}

/// Line cap on a fetched diff. Diffs can be arbitrarily large and the pane is
/// scrolled in memory, so the fetch is bounded rather than the render.
const DIFF_LINE_CAP: usize = 2000;

/// Section and notice markers for the diff body. Shared with the policy pane;
/// see [`crate::pane`] for why these sigils and not others.
pub use crate::pane::{NOTICE as DIFF_NOTICE, SECTION as DIFF_SECTION};

/// How much a session's working copy has diverged from its base branch.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DiffStat {
    pub added: u32,
    pub removed: u32,
    /// Untracked entries. Counted as entries rather than lines: whole untracked
    /// directories collapse to one, so the count stays bounded no matter what
    /// the agent left lying around.
    pub untracked: u32,
}

impl DiffStat {
    pub fn is_empty(&self) -> bool {
        *self == DiffStat::default()
    }

    /// Parse the `<added> <removed> <untracked>` line the stat script prints.
    fn parse(s: &str) -> Option<Self> {
        let mut it = s.split_whitespace();
        let mut next = || it.next()?.parse::<u32>().ok();
        Some(DiffStat {
            added: next()?,
            removed: next()?,
            untracked: next()?,
        })
    }
}

/// Shell that resolves the base ref to diff against, leaving it in `$base`.
///
/// `git clone` sets `refs/remotes/origin/HEAD`, so the remote's default branch
/// is recoverable even when the session did not pin one. `$base` is left empty
/// if it cannot be resolved, which callers must handle: a fresh clone of a
/// repository with an unusual remote layout has no usable base.
///
/// The local branch is the last resort. Tried last rather than first, because a
/// local branch moves -- the agent commits to it -- and the remote-tracking ref
/// is the one that still points at where the work started.
pub(crate) fn resolve_base_script(session: &Session) -> String {
    // A stored base branch names a local branch; the remote-tracking ref is the
    // one that still points at the base after the agent commits.
    let remote_ref = match &session.base_branch {
        Some(b) => format!("origin/{b}"),
        None => String::new(),
    };
    let local_ref = session.base_branch.clone().unwrap_or_default();
    format!(
        r#"base={remote}
if [ -z "$base" ]; then
  base=$(git symbolic-ref --quiet --short refs/remotes/origin/HEAD 2>/dev/null)
fi
if [ -n "$base" ]; then
  git rev-parse --verify --quiet "$base" >/dev/null 2>&1 || base=''
fi
if [ -z "$base" ] && [ -n {local} ]; then
  git rev-parse --verify --quiet {local} >/dev/null 2>&1 && base={local}
fi
"#,
        remote = seed::sh_quote(&remote_ref),
        local = seed::sh_quote(&local_ref),
    )
}

/// The diff between a session's work and the branch it started from.
///
/// One exec, because each is a round trip of about a third of a second, so
/// each pane costs exactly one.
///
/// Three sections, because none of them alone is the answer. `diff base...HEAD`
/// is committed work measured from the merge-base, so commits landing on the
/// base branch afterwards never show up as the agent's. `diff HEAD` is staged
/// and unstaged work together. Untracked files appear in neither, and a new
/// file is the most common thing an agent produces.
pub fn repo_diff(backend: &dyn Backend, session: &Session) -> String {
    let script = format!(
        r#"cd {repo} 2>/dev/null || {{ printf '%s\n' {no_repo}; exit 0; }}
{resolve_base}
emit() {{
  if [ -z "$2" ]; then return 0; fi
  printf '{section}%s\n' "$1"
  total=$(printf '%s\n' "$2" | wc -l)
  if [ "$total" -gt {cap} ]; then
    printf '%s\n' "$2" | head -n {cap}
    printf '{notice}showing {cap} of %s lines; attach to read the rest\n' "$total"
  else
    printf '%s\n' "$2"
  fi
}}

any=''
if [ -n "$base" ]; then
  committed=$(git --no-pager diff --no-color "$base...HEAD" 2>/dev/null)
  if [ -n "$committed" ]; then any=y; fi
  emit "committed, vs $base" "$committed"
else
  printf '{notice}base branch could not be resolved; committed work is not shown\n'
fi

working=$(git --no-pager diff --no-color HEAD 2>/dev/null)
if [ -n "$working" ]; then any=y; fi
emit 'uncommitted' "$working"

untracked=$(git ls-files --others --exclude-standard --directory 2>/dev/null)
if [ -n "$untracked" ]; then any=y; fi
emit 'untracked' "$untracked"

if [ -z "$any" ]; then printf 'no changes yet\n'; fi
"#,
        repo = seed::sh_quote(&backend.paths(session).repo),
        // The pane shows whatever this prints, so the sentence is the same one
        // the tree and the git pane give rather than a path and a shrug.
        no_repo = seed::sh_quote(&crate::files::no_working_copy(session)),
        resolve_base = resolve_base_script(session),
        section = DIFF_SECTION,
        notice = DIFF_NOTICE,
        cap = DIFF_LINE_CAP,
    );

    match backend.exec(session, &["sh", "-c", &script]) {
        Ok(out) if out.ok() => out.trimmed().to_string(),
        Ok(out) => format!("(could not read the diff: {})", out.stderr.trim()),
        Err(e) => format!("({e})"),
    }
}

/// Say something to the agent, as if it had been pasted into its terminal.
///
/// Through tmux's paste buffer rather than `send-keys`, and the difference
/// matters for anything with a newline in it. `send-keys` types a message a key
/// at a time, so a review of six comments arrives as six submissions -- the
/// agent starts on the first line while the rest is still being typed at it.
/// `load-buffer` then `paste-buffer -p` sends the whole thing as one bracketed
/// paste, which is what a terminal agent is built to receive: it treats the
/// bracketed run as text rather than as input, however many newlines are in it.
/// The `Enter` afterwards is the submission, once, on purpose.
///
/// `-d` deletes the buffer after pasting, so a review does not sit in the
/// sandbox's tmux buffer stack after it has been delivered.
///
/// A chat session has no terminal to paste into. Its agent is told through the
/// host, as one message from you, which is what the paste was imitating.
pub fn tell(backend: &dyn Backend, session: &Session, message: &str) -> Result<(), String> {
    if message.trim().is_empty() {
        return Err("nothing to say".into());
    }
    if session.interface == crate::chat::Interface::Chat {
        return crate::chat::tell(backend, session, message)
            .map_err(|e| format!("the agent could not be told: {e}"));
    }
    let script = tell_script(backend.tmux(), &session.tmux);
    match backend.exec_stdin(session, &["sh", "-c", &script], message.as_bytes()) {
        Ok(out) if out.ok() => Ok(()),
        // Closed, and none started since: tmux's own words for that name a
        // session the reader has never heard of.
        Ok(out) if out.stderr.contains("can't find session") => {
            Err("there is no agent running to tell; start one first".into())
        }
        Ok(out) => Err(format!(
            "the agent could not be told: {}",
            out.stderr.trim()
        )),
        Err(e) => Err(e.to_string()),
    }
}

/// The shell that delivers one message, read from its stdin. Separated so its
/// shape can be asserted without a sandbox: what makes this correct is
/// invisible at the call site.
///
/// The message never appears in the script. It is free text of any length, so
/// it travels as data on stdin rather than as a quoted argument, where a
/// review of a few hundred comments would pass the 128 KiB an argument may be.
///
/// The target is matched exactly, and checked before anything is pasted: with
/// the agent closed, tmux would otherwise take its name as the start of a
/// shell's and deliver the review there.
fn tell_script(bin: &str, tmux: &str) -> String {
    format!(
        "{bin} has-session -t {exact} \
         && {bin} load-buffer -b hura-tell - \
         && {bin} paste-buffer -b hura-tell -t {pane} -d -p \
         && {bin} send-keys -t {pane} Enter",
        exact = seed::sh_quote(&format!("={tmux}")),
        pane = seed::sh_quote(&format!("={tmux}:")),
    )
}

/// Send a session's unsent review to its agent, and forget it.
///
/// Cleared only once the paste has landed: a review that failed to arrive is
/// still a review, and losing it to a sandbox that was briefly unreachable
/// would be losing the work rather than the delivery.
pub fn send_comments(backend: &dyn Backend, session: &Session) -> Result<String, String> {
    let review = crate::comments::list(&session.name);
    if review.is_empty() {
        return Err("there are no comments to send".into());
    }
    let message = crate::comments::message(&review);
    tell(backend, session, &message)?;
    crate::comments::clear(&session.name)?;
    Ok(message)
}

/// Send what a pull request's reviewers said to the agent of the session
/// that owns it, leaving out what it has been sent already. Answers with the
/// message, or with nothing when there was nothing new to say, which is not
/// a failure: a timer asks this every few minutes and is usually told so.
///
/// Remembered as sent only once the paste has landed, for the reason
/// [`send_comments`] clears only then.
pub fn send_pull_comments(
    backend: &dyn Backend,
    session: &Session,
    key: &str,
    remarks: Vec<crate::comments::PullRemark>,
) -> Result<String, String> {
    let fresh = crate::comments::unsent(remarks, &crate::comments::sent(&session.name));
    if fresh.is_empty() {
        return Ok(String::new());
    }
    let message = crate::comments::pull_message(key, &fresh);
    tell(backend, session, &message)?;
    crate::comments::mark_sent(&session.name, &fresh)?;
    Ok(message)
}

/// The rules on a session's sandbox, as the policy pane shows them, with the
/// global lists said against them.
pub fn policy(backend: &dyn Backend, session: &Session) -> Result<policy::View, String> {
    let rules = backend
        .rules(session)
        .map_err(|e| format!("could not read the policy: {e}"))?;
    // Unreadable lists only cost the pane its second section.
    let lists = endpoints::Lists::load().unwrap_or_default();
    Ok(policy::View::of(rules, session.policy.as_deref(), &lists))
}

/// A session's recent policy decisions, newest first.
///
/// Newest first because the pane is a feed: the event you want is the one that
/// just happened, and it should be at the top without scrolling.
pub fn events(backend: &dyn Backend, session: &Session) -> Result<Vec<events::Event>, String> {
    let fresh = backend
        .events(session)
        .map_err(|e| format!("could not read the log: {e}"))?;
    // Merged into what this session has already shown rather than replacing it:
    // the runtime's log starts again whenever its daemon does, and the feed is
    // meant to be a record. Newest first comes back from the merge, so the pane
    // still reads as a feed.
    Ok(events::merge_kept(&session.name, fresh))
}

/// Read every live session's log into its kept feed.
///
/// The runtime's log starts again whenever its daemon does. If the only thing
/// that read it were the events pane, and only while it was the dock's open
/// tab, a denial made while you were in the files, in another worktree, or away
/// from the window could be gone before anything saw it. `hurad serve` calls
/// this on a timer, so the record is kept whoever is looking, and the pane
/// draws from it as before.
///
/// Failures are not reported. A sandbox that cannot be read has usually just
/// gone, the next refresh marks it dead, and the pane says why when opened.
pub fn keep_feeds(backends: &Backends) {
    let Ok(store) = Store::load() else {
        return;
    };
    for s in store.list() {
        // No sandbox to ask, or none yet.
        if matches!(s.state, State::Creating | State::Dead) {
            continue;
        }
        let _ = events(backends.for_session(s), s);
    }
}

/// Open the package registries to a running session, for reading.
pub fn widen(backend: &dyn Backend, session: &Session) -> Result<policy::View, String> {
    backend
        .add_rules(session, &policy::REGISTRIES.rules())
        .map_err(|e| format!("could not open the registries: {e}"))?;
    policy(backend, session)
}

/// Close them again: every allow on the session naming one of them goes,
/// whichever rule opened it. Not a deny, so a later widen opens them again.
pub fn tighten(backend: &dyn Backend, session: &Session) -> Result<policy::View, String> {
    for endpoint in policy::REGISTRIES.endpoints {
        backend
            .withdraw(session, endpoint, true)
            .map_err(|e| format!("could not close {endpoint}: {e}"))?;
    }
    policy(backend, session)
}

/// Open an endpoint to a running session, and put it on the global allow list
/// too when `everywhere`.
///
/// The whole host when `routes` is empty, and only those methods and paths
/// when it is not. A deny this session has for the endpoint goes first, since
/// a deny outranks every allow and the allow would otherwise change nothing.
///
/// The live change first, and the list only once it has landed: an entry that
/// promised every new session something this one was just refused would be a
/// list the next create fails on.
pub fn allow(
    backend: &dyn Backend,
    session: &Session,
    endpoint: &str,
    routes: &[endpoints::Route],
    everywhere: bool,
) -> Result<policy::View, String> {
    let endpoint = checked_endpoint(endpoint)?;
    // Checked again on this side, since they arrive from a client.
    let routes = routes
        .iter()
        .map(|r| endpoints::Route::checked(&r.method, &r.path))
        .collect::<Result<Vec<_>, _>>()?;
    backend
        .withdraw(session, &endpoint, false)
        .map_err(|e| format!("could not lift the block on {endpoint}: {e}"))?;
    backend
        .add_rules(session, &endpoints::allow_rules(&endpoint, &routes))
        .map_err(|e| format!("could not allow {endpoint}: {e}"))?;
    // Nothing on a host open to every request is refused, so there is nothing
    // left to watch for, and the watch alone keeps its traffic read.
    if routes.is_empty() {
        let view = policy(backend, session)?;
        for w in view.watching.iter().filter(|w| w.host == endpoint) {
            backend
                .remove_rule(session, &w.id)
                .map_err(|e| format!("could not stop watching {endpoint}: {e}"))?;
        }
    }
    if everywhere {
        edit_lists(|l| {
            if routes.is_empty() {
                l.allow(&endpoint)
            } else {
                l.allow_routes(&endpoint, routes)
            }
        })?;
    }
    policy(backend, session)
}

/// Have the runtime read each request a session makes to an endpoint, so one
/// it refuses is said by its method and path rather than only its host. Lets
/// nothing through; see [`endpoints::watch_rule`]. Removing the rule the view
/// names it by stops it.
pub fn watch(
    backend: &dyn Backend,
    session: &Session,
    endpoint: &str,
) -> Result<policy::View, String> {
    let endpoint = checked_endpoint(endpoint)?;
    if policy(backend, session)?.watching(&endpoint).is_none() {
        backend
            .add_rules(session, &[endpoints::watch_rule(&endpoint)])
            .map_err(|e| format!("could not watch {endpoint}: {e}"))?;
    }
    policy(backend, session)
}

/// Deny an endpoint to a running session, whatever opens it, and put it on
/// the global block list too when `everywhere`. The session's own allows of it
/// go with it.
pub fn block(
    backend: &dyn Backend,
    session: &Session,
    endpoint: &str,
    everywhere: bool,
) -> Result<policy::View, String> {
    let endpoint = checked_endpoint(endpoint)?;
    // The runtime refuses a deny naming exactly what an allow names, so the
    // allows go first; the deny then outranks any broader one that is left.
    backend
        .withdraw(session, &endpoint, true)
        .map_err(|e| format!("could not take the allows off {endpoint}: {e}"))?;
    backend
        .add_rules(session, &[endpoints::deny_rule(&endpoint)])
        .map_err(|e| format!("could not block {endpoint}: {e}"))?;
    if everywhere {
        edit_lists(|l| l.block(&endpoint))?;
    }
    policy(backend, session)
}

/// Remove one of a session's own rules, which is how any change made here is
/// taken back.
pub fn remove_rule(
    backend: &dyn Backend,
    session: &Session,
    id: &str,
) -> Result<policy::View, String> {
    backend
        .remove_rule(session, id)
        .map_err(|e| format!("could not remove the rule: {e}"))?;
    policy(backend, session)
}

/// Take an endpoint off the global lists. No sandbox is touched.
pub fn unlist(endpoint: &str) -> Result<(), String> {
    edit_lists(|l| {
        l.forget(endpoint);
    })
}

/// The one shape an endpoint may take on its way into a policy change.
fn checked_endpoint(endpoint: &str) -> Result<String, String> {
    events::endpoint(endpoint).ok_or_else(|| format!("`{endpoint}` is not a host:port"))
}

fn edit_lists(f: impl FnOnce(&mut endpoints::Lists)) -> Result<(), String> {
    let path = endpoints::Lists::default_path();
    endpoints::update_at(&path, path.with_extension("lock"), f)
        .map_err(|e| format!("could not write the endpoint lists: {e}"))
}

/// The shell that attaches to a session's agent, for both `hura attach` and the
/// TUI.
///
/// One definition, because the two paths have to leave the sandbox in the same
/// state. `attach -d` evicts a client left behind by an earlier crash; without it
/// a stale client makes the new attach share a resized, confusing view. Creating
/// the session first when it is missing means attaching always lands somewhere
/// useful even if the agent was never started or has been killed.
///
/// Every target is `=`-prefixed, tmux's exact match. Without it a target that
/// names no session is free to match one it is a prefix of, and the agent's
/// session name is a prefix of every one of its shells'.
///
/// **The session is made to behave like a terminal before anything attaches**,
/// with session options rather than the server's, because on a worktree the
/// server is the server user's own tmux and their other sessions are theirs:
///
/// * `status off`: a tmux status line is a row of somebody else's chrome at the
///   bottom of a pane that is already labelled, and the agent loses the row. The
///   image's own config already says it; the server user's usually does not.
/// * `mouse on`: the wheel scrolls tmux's history rather than being turned into
///   arrow keys, which is what a terminal does with a wheel over a full-screen
///   program and what tmux is to the terminal outside it. The clients keep the
///   rest of the mouse for themselves -- a drag selects in the client, not in
///   tmux -- and send tmux only the wheel.
///
/// The resize afterwards is not cosmetic. tmux sizes a window to its latest
/// client and *keeps* that size after the client leaves, and
/// [`crate::status::scrape_pane`] reads that window -- so attaching from an
/// 80-column terminal would otherwise leave the agent's pane 80 columns wide for
/// the rest of its life, narrow enough to truncate the footer the running marker
/// lives in. `window-size latest` goes straight back, so the next client resizes
/// the window as usual; with nothing attached, tmux has no client size to apply
/// and the wide one stands. Every part of it is best-effort: a session that has
/// just been created by the fallback above is not worth failing an attach over.
pub fn attach_script(backend: &dyn Backend, session: &Session, tmux: &str) -> String {
    let (cols, rows) = session::SCRAPE_SIZE;
    let bin = backend.tmux();
    // Attaching to the agent after its sandbox was stopped and started is
    // attaching to an agent that is not there yet, so it is brought back first,
    // the way the status poll would. See `seed::resume_check`. One that was
    // closed is not brought back by that, and asking for the agent's terminal
    // is then asking for a new agent: without this the fallback below would
    // make its tmux session a bare shell, which the status poll would go on
    // reading as the agent's screen.
    let resume = if tmux != session.tmux {
        String::new()
    } else if session.interface == crate::chat::Interface::Terminal {
        format!(
            "{}\n( sh -c {} ) >/dev/null 2>&1 || true\n",
            seed::resume_check(backend, session),
            seed::sh_quote(&seed::launch_agent_script(backend, session, false)),
        )
    } else {
        format!("{}\n", seed::resume_check(backend, session))
    };
    // The fallback below can be what starts the tmux server, in a session
    // with no agent, so this exec's environment is every pane's.
    format!(
        "{no_proxy}\n{resume}{bin} has-session -t ={tmux} 2>/dev/null \
         || {new} new-session -d -s {tmux} -c {repo}{shell}; \
         {bin} set -t ={tmux}: status off 2>/dev/null; \
         {bin} set -t ={tmux}: mouse on 2>/dev/null; \
         {bin} {attach}; \
         {bin} resize-window -t {tmux} -x {cols} -y {rows} 2>/dev/null; \
         {bin} set -w -t {tmux} window-size latest 2>/dev/null; \
         true",
        no_proxy = seed::LOOPBACK_NO_PROXY,
        new = backend.tmux_new(),
        tmux = seed::sh_quote(tmux),
        repo = seed::sh_quote(&backend.paths(session).repo),
        shell = backend.tmux_shell(),
        attach = backend.tmux_attach(tmux),
    )
}

/// The argv that attaches a terminal to a session, ready to be spawned under a
/// pty.
///
/// One definition for `hura attach` and the desktop's terminal channel. Where
/// the session runs decides what that argv is (an `sbx exec --interactive
/// --tty` for the sandbox), and neither caller has to know which it got.
pub fn attach_argv(
    backend: &dyn Backend,
    session: &Session,
    tmux: &str,
) -> Result<Vec<String>, String> {
    let script = attach_script(backend, session, tmux);
    backend
        .interactive_argv(session, &["sh", "-c", &script])
        .map_err(|e| e.to_string())
}

/// What is listening in a session's sandbox, who holds each port when that
/// can be told, and the processes a person might want to stop.
///
/// On demand rather than on the poll, because it walks `/proc` -- see
/// [`crate::ports::sandbox_script`].
pub fn sandbox_ports(
    backend: &dyn Backend,
    session: &Session,
) -> Result<crate::ports::Found, String> {
    // Not on the server: its `/proc` is every process of the server user's,
    // and offering to stop them from a phone is not what this pane is for.
    if backend.kind() == session::Kind::Worktree {
        return Ok(crate::ports::Found::default());
    }
    let script = crate::ports::sandbox_script();
    let out = backend
        .exec(session, &["sh", "-c", &script])
        .map_err(|e| e.to_string())?;
    Ok(crate::ports::parse_sandbox(&out.stdout))
}

/// Stop whatever is listening on `port` in a session's sandbox.
///
/// The process is looked up here, at the moment of killing, rather than taken
/// from the client: a pid the window saw a minute ago may belong to something
/// else by now, and killing by port is what was actually asked for. Refused
/// when the owner cannot be told -- the sandbox hides it, and no single
/// process names the port -- because a guess between two is not a kill.
pub fn kill_port(backend: &dyn Backend, session: &Session, port: u16) -> Result<(), String> {
    let found = sandbox_ports(backend, session)?;
    let owner = found
        .listening
        .into_iter()
        .find(|l| l.port == port)
        .ok_or_else(|| format!("nothing is listening on {port}"))?
        .owner
        .ok_or_else(|| {
            format!(
                "which process holds {port} cannot be told from here; stop it from the process list"
            )
        })?;
    kill_process(backend, session, owner.pid)
}

/// Stop one process in a session's sandbox, by pid.
///
/// Only one the sandbox lists as stoppable right now: not the agent or its
/// tmux, which is ending the session and has its own button, and not a pid
/// that has gone or was never this user's.
pub fn kill_process(backend: &dyn Backend, session: &Session, pid: u32) -> Result<(), String> {
    let found = sandbox_ports(backend, session)?;
    let process = found
        .processes
        .iter()
        .find(|p| p.pid == pid)
        .ok_or_else(|| format!("no process {pid} that can be stopped from here"))?;
    if process.protected {
        return Err(format!(
            "{pid} is the agent or its terminal; destroy the worktree to end it"
        ));
    }
    let script = crate::ports::kill_script(pid);
    backend
        .exec(session, &["sh", "-c", &script])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The terminals in a session: its shells, and whether its agent is running.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Terminals {
    /// By tmux session name, in order.
    pub shells: Vec<String>,
    /// Whether the agent's own tmux session exists. Absent once it has been
    /// closed, until another is started. For a chat session it is the host,
    /// which is not closed this way, and says nothing about its conversations.
    pub agent: bool,
}

/// The shells beside the agent, by tmux session name, and whether there is
/// still an agent beside them.
///
/// Asked of tmux rather than kept in a list, because what shells exist is a
/// fact about where the session runs and tmux is already the thing that knows
/// it: a shell survives the window closing, the server restarting, and a second
/// window opening -- none of which a list in a client would.
///
/// Filtered by the backend's prefix, so the agent's own tmux session is not
/// offered as a shell.
pub fn terminals(backend: &dyn Backend, session: &Session) -> Result<Terminals, String> {
    let prefix = backend.shell_prefix(session);
    let list = format!("{} list-sessions -F '#{{session_name}}'", backend.tmux());
    let out = backend
        .exec(session, &["sh", "-c", &list])
        .map_err(|e| e.to_string())?;
    // No tmux server at all exits non-zero saying so, which is "no shells"
    // rather than a failure worth showing.
    if !out.ok() {
        return Ok(Terminals::default());
    }
    let listed: Vec<&str> = out.trimmed().lines().map(str::trim).collect();
    let mut shells: Vec<String> = listed
        .iter()
        .filter(|n| n.starts_with(&prefix))
        .map(|n| n.to_string())
        .collect();
    shells.sort();
    Ok(Terminals {
        shells,
        agent: listed.contains(&session.tmux.as_str()),
    })
}

/// Open another shell in the same sandbox, and answer with its name.
///
/// Named by the *server* rather than by the client: two windows adding a shell
/// at once would otherwise both pick `shell-2`, and the second would silently
/// attach to the first's.
///
/// It is the same sandbox under the same policy. A shell is not a way around
/// the isolation -- it is a second prompt inside it, which is the point: you
/// can run the tests while the agent is still working.
///
/// With `run`, that is typed into it once it is up, as if at its prompt: a
/// project's script (a dev server, the tests) in a terminal of its own, which
/// stays open at the prompt when it ends.
pub fn new_shell(
    backend: &dyn Backend,
    session: &Session,
    run: Option<&str>,
) -> Result<String, String> {
    let prefix = backend.shell_prefix(session);
    let taken = terminals(backend, session)?.shells;
    let name = (1..)
        .map(|n| format!("{prefix}{n}"))
        .find(|candidate| !taken.contains(candidate))
        .ok_or("no free shell name")?;

    let script = new_shell_script(backend, session, &name, run);
    let out = backend
        .exec(session, &["sh", "-c", &script])
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!("could not open a shell: {}", out.stderr.trim()));
    }
    Ok(name)
}

/// What [`new_shell`] runs to open the shell called `name`.
///
/// A shell can be what starts the tmux server, when no agent did, so this
/// exec's environment is every pane's. See [`seed::LOOPBACK_NO_PROXY`].
fn new_shell_script(
    backend: &dyn Backend,
    session: &Session,
    name: &str,
    run: Option<&str>,
) -> String {
    let mut script = format!(
        "{no_proxy}\n{bin} new-session -d -s {name} -c {repo}{shell}",
        no_proxy = seed::LOOPBACK_NO_PROXY,
        bin = backend.tmux_new(),
        name = seed::sh_quote(name),
        repo = seed::sh_quote(&backend.paths(session).repo),
        shell = backend.tmux_shell(),
    );
    // Typed as the agent's start is (`seed::launch_agent_script`), and only
    // when there is something to type: a blank line would be a stray prompt.
    if let Some(run) = run.map(str::trim).filter(|r| !r.is_empty()) {
        script.push_str(&format!(
            "\n{bin} send-keys -t {exact}: {run} Enter",
            bin = backend.tmux(),
            exact = seed::sh_quote(&format!("={name}")),
            run = seed::sh_quote(run),
        ));
    }
    script
}

/// Close one, killing whatever is running in it -- the agent's own included,
/// in a terminal session, which then has no agent until another is started.
pub fn kill_shell(backend: &dyn Backend, session: &Session, tmux: &str) -> Result<(), String> {
    // Checked here rather than trusted from the request, which is a client's.
    let agent = tmux == session.tmux;
    if agent && session.interface == crate::chat::Interface::Chat {
        // A chat session's tmux session is the host every conversation runs
        // in. Its agent is a conversation, and is closed as one.
        return Err(format!(
            "`{tmux}` is the chat host; close its conversations instead"
        ));
    }
    if !agent && !tmux.starts_with(&backend.shell_prefix(session)) {
        return Err(format!("`{tmux}` is not a shell"));
    }
    let script = kill_script(backend, session, tmux);
    let out = backend
        .exec(session, &["sh", "-c", &script])
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!("could not close it: {}", out.stderr.trim()));
    }
    Ok(())
}

/// What [`kill_shell`] runs. Closing the agent forgets that it was ever
/// started, so a restart of the sandbox does not bring back what was closed on
/// purpose (see [`seed::resume_check`]), and its last status with it, which
/// would otherwise go on saying what it was doing until it went stale.
fn kill_script(backend: &dyn Backend, session: &Session, tmux: &str) -> String {
    let kill = format!(
        "{bin} kill-session -t {tmux}",
        bin = backend.tmux(),
        tmux = seed::sh_quote(&format!("={tmux}")),
    );
    if tmux != session.tmux {
        return kill;
    }
    let paths = backend.paths(session);
    format!(
        "{kill} && rm -f {started} {status}",
        started = seed::sh_quote(&paths.agent_started()),
        status = seed::sh_quote(&paths.status()),
    )
}

/// Start an agent in a terminal session that has none, because the last was
/// closed. A new conversation rather than the last one continued: what was
/// closed was closed on purpose.
pub fn new_agent(backend: &dyn Backend, session: &Session) -> Result<(), String> {
    if session.interface == crate::chat::Interface::Chat {
        return Err("a chat session's agents are its conversations; open one of those".into());
    }
    if terminals(backend, session)?.agent {
        return Err("there is already an agent running here".into());
    }
    let script = seed::launch_agent_script(backend, session, false);
    let out = backend
        .exec(session, &["sh", "-c", &script])
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!("could not start the agent: {}", out.stderr.trim()));
    }
    Ok(())
}

/// What destroying a session did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Destroyed {
    /// The runtime deleted the sandbox.
    Sandbox,
    /// There was no sandbox left to delete; only the record went.
    RecordOnly,
}

/// Delete a session's sandbox and drop its record.
///
/// Shared by `hura rm` and the TUI, so destroying means one thing wherever it is
/// asked for -- and so the TUI cannot leave behind a record the CLI would then
/// report as a session whose sandbox has died.
///
/// A sandbox the runtime has never heard of is the desired end state rather than
/// a failure: that is the case for a session left behind by a create that died
/// before provisioning, and refusing to remove the record would make it
/// permanent. The name is resolved through the cache with a fall back to the
/// naming convention, so a session the cache has lost is still removable.
///
/// Deletion itself is asynchronous. The sandbox stays listed as `Deleting` for
/// a while afterwards, which `store::reconcile` already reads as dead, so a
/// caller that refreshes immediately sees the row go rather than come back.
///
/// **Everything the name owns goes, not just the record.** A name is the key to
/// four things that outlive the session -- the cache entry, the kept events, the
/// unsent review, and the tombstone below -- and a removal that left any of them
/// behind made the name unusable afterwards. Taking it again is the normal thing
/// to do: the name describes the work, the work is still wanted, and a session
/// gets removed because it went wrong rather than because it finished.
pub fn destroy(backends: &Backends, name: &str) -> Result<Destroyed, String> {
    let record = Store::load()
        .map_err(|e| format!("could not read the session cache: {e}"))?
        .get(name)
        .cloned();

    // Written before any backend is asked, not after: the window this closes
    // opens the moment the runtime starts deleting, and a tombstone written
    // after a delete that takes seconds to be accepted is a tombstone written
    // after the refresh it exists to stop. See [`crate::removed`].
    removed::remember(name);

    // Through the record's own backend. With no record, the naming
    // convention is all there is, and that is a sandbox's.
    let backend = record
        .as_ref()
        .map_or_else(|| backends.sandboxed(), |r| backends.for_session(r));
    let outcome = match backend.tear_down(name, record.as_ref()) {
        Ok(Torn::Removed) => Destroyed::Sandbox,
        Ok(Torn::RecordOnly) => Destroyed::RecordOnly,
        Err(e) => {
            // The session is staying, so the tombstone must not: it would stop
            // the next refresh adopting a sandbox that is still very much there.
            removed::forget(name);
            return Err(format!("could not remove `{name}`: {e}"));
        }
    };

    // Only after the backend has accepted the deletion: dropping the record
    // first would lose the sandbox name on a failure, leaving a sandbox running
    // that nothing knows how to name.
    store::update(|store| store.remove(name))
        .map_err(|e| format!("removed `{name}`, but could not update the cache: {e}"))?;
    // The kept events go with it: they are about a sandbox that no longer exists.
    events::forget_kept(name);
    // So does the unsent review. It is a set of comments on a diff that has gone,
    // and leaving it meant the next session to take the name inherited it --
    // `ops::send_review` would have handed an agent notes on work it never did.
    comments::forget(name);
    Ok(outcome)
}

/// Everything one round trip per session is worth spending an exec on.
///
/// Kept together deliberately. Each exec on a sandbox is a round trip of about
/// a third of a second, so two separate polls would double what every poll
/// costs. One script, one round trip, both answers.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
// `PartialEq` so a stream can tell a poll that changed from one that did not,
// which is the difference between a frame and silence. Not `Eq`: the usage
// below carries a cost and a percentage, which the status line reports as
// floats -- and comparing two of them for "has this changed" is exactly what
// `PartialEq` is for.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Poll {
    pub stat: Option<DiffStat>,
    pub status: Option<status::Report>,
    /// The agent's screen as captured, for the pane that shows it.
    ///
    /// Kept rather than dropped after the markers have been read: the capture is
    /// already paid for -- it is what decides the state column -- so showing it
    /// costs nothing beyond the memory. Empty for a sandbox with no agent pane.
    pub pane: Option<String>,
    /// What the session has spent, and the account's rate-limit windows.
    ///
    /// Here rather than in a request of its own because it is another file in
    /// the same directory: the poll already reads one, and a second round trip
    /// per session per second to learn a cost that changes once a turn would be
    /// the most expensive way to display anything. `None` until the agent's
    /// status line has run once -- see [`crate::usage`].
    pub usage: Option<crate::usage::Usage>,
    /// What is listening inside the sandbox that a preview could reach.
    ///
    /// Defaulted so a reply from an older server, which has no such field, is
    /// a session with nothing listening rather than an unreadable poll.
    #[serde(default)]
    pub ports: Vec<crate::ports::Listening>,
    /// The branch the working copy is on now, which is not always the one the
    /// session was made on: an agent asked to may well `git checkout -b`.
    ///
    /// Read here because it costs one more line in a script already running,
    /// and kept on the record by [`poll`] when it differs, so the list, the
    /// pull request a session is matched to and a push all follow it. `None`
    /// for a detached `HEAD` and for a repository not there yet, neither of
    /// which is a branch to follow.
    #[serde(default)]
    pub branch: Option<String>,
}

/// Read a session's diff stat and agent state in a single exec.
///
/// Output is three sections, separated by markers rather than parsed
/// positionally: a pane capture is arbitrary text and can contain anything,
/// including something that looks like a stat line.
pub fn poll(backend: &dyn Backend, session: &Session) -> Poll {
    // Every poll is an exec, and an exec starts a stopped sandbox -- and the
    // script's resume check would then start its agent. A sleeping session
    // has nothing to say until it is woken.
    if store::is_hibernated(&session.name) {
        return Poll::default();
    }
    let script = poll_script(backend, session);

    // A poll is decoration on a column: an unreachable sandbox or a
    // half-seeded repository leaves it blank rather than shouting.
    let Ok(out) = backend.exec(session, &["sh", "-c", &script]) else {
        return Poll::default();
    };
    if !out.ok() {
        return Poll::default();
    }
    // A Codex chat's host writes the file itself, as Claude's does, and
    // has no screen to read; the trust is for Codex's own hooks.
    let hook_waits =
        session::is_codex(&session.agent) && session.interface == crate::chat::Interface::Terminal;
    let poll = parse_poll_for(&out.stdout, session::now_epoch(), hook_waits);
    if let Some(branch) = &poll.branch
        && *branch != session.work_branch
    {
        follow_branch(&session.name, branch);
    }
    poll
}

/// Keep the branch a session's working copy has moved to on its record.
///
/// Compared again under the lock, against the record rather than the copy the
/// poll was handed: a poller holding a session from before the last change
/// would otherwise write the same branch every second. A failure is left for
/// the next poll, which will see the same difference.
fn follow_branch(name: &str, branch: &str) {
    let _ = store::update(|store| {
        if let Some(record) = store.get(name)
            && record.work_branch != branch
        {
            let mut record = record.clone();
            record.work_branch = branch.to_string();
            store.upsert(record);
        }
    });
}

/// Give a session a new title, or take its title away with a blank one.
///
/// The one thing about a session that can be renamed, because it is the one
/// thing nothing else is keyed by: see [`Session::title`]. What comes back is
/// the record as it now is.
pub fn retitle(name: &str, title: &str) -> Result<Session, String> {
    let title = session::clean_title(title);
    store::update(|store| {
        let mut record = store
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no session called `{name}`"))?;
        record.title = title;
        store.upsert(record.clone());
        Ok(record)
    })
    .map_err(|e| format!("could not update the session cache: {e}"))?
}

/// Put sessions in the order given: the first named comes first. Sent by a
/// client for every session in the group something was dragged within, which
/// is the only group whose order changed.
///
/// A name with no record is passed over rather than refused: the list a
/// client dragged in may be a refresh old, and a session destroyed since has
/// no place left to keep.
pub fn reorder(names: &[String]) -> Result<(), String> {
    store::update(|store| {
        for (rank, name) in names.iter().enumerate() {
            if let Some(record) = store.get(name) {
                let mut record = record.clone();
                record.rank = Some(rank as u32);
                store.upsert(record);
            }
        }
    })
    .map_err(|e| format!("could not update the session cache: {e}"))
}

/// Put a session to sleep: everything it runs is stopped, and everything it
/// has is kept. For a settled session whose agent has stopped, so a worktree
/// that is done holds no memory and no processes while it waits to be looked
/// at again or removed. See [`Backend::hibernate`].
///
/// Marked on the record first, so no poll starts again what is being stopped.
/// A backend that refused is unmarked again, and the refusal answered.
pub fn hibernate(backend: &dyn Backend, name: &str) -> Result<(), String> {
    let session = mark_hibernated(name, Some(session::now_epoch()))?;
    if let Err(e) = backend.hibernate(&session) {
        let _ = mark_hibernated(name, None);
        return Err(format!("`{name}` could not be put to sleep: {e}"));
    }
    Ok(())
}

/// Wake a sleeping session: its sandbox started again and kept running, and
/// its agent brought back now rather than at the next poll -- a terminal agent
/// continuing its last conversation, a chat host reloading its own. Nothing
/// to do for a session that is awake.
pub fn wake(backend: &dyn Backend, name: &str) -> Result<(), String> {
    let session = store::Store::load()
        .map_err(|e| format!("could not read the session cache: {e}"))?
        .get(name)
        .cloned()
        .ok_or_else(|| format!("no session called `{name}`"))?;
    if session.hibernated.is_none() {
        return Ok(());
    }
    backend
        .wake(&session)
        .map_err(|e| format!("`{name}` could not be woken: {e}"))?;
    mark_hibernated(name, None)?;
    // Best-effort: the next poll runs the same check.
    let _ = backend.exec(
        &session,
        &["sh", "-c", &seed::resume_check(backend, &session)],
    );
    Ok(())
}

fn mark_hibernated(name: &str, at: Option<u64>) -> Result<Session, String> {
    store::update(|store| {
        let mut record = store
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no session called `{name}`"))?;
        record.hibernated = at;
        store.upsert(record.clone());
        Ok(record)
    })
    .map_err(|e| format!("could not update the session cache: {e}"))?
}

/// The script [`poll`] runs. Separate so its shape can be asserted on.
///
/// The repository work is confined to a subshell: a session whose clone has not
/// finished, or failed, still has an agent worth asking about, and a bare `cd`
/// failure would otherwise take the rest of the script with it.
fn poll_script(backend: &dyn Backend, session: &Session) -> String {
    let paths = backend.paths(session);
    // A chat session's tmux pane is the host's log, not an agent's screen, so
    // there is nothing in it for the scraper to read; the host's own status
    // file says everything. Left empty rather than captured, because a log
    // line that happened to look like a prompt would be read as one.
    let pane = match session.interface {
        crate::chat::Interface::Terminal => format!(
            "{tmux_bin} capture-pane -pe -t {tmux} 2>/dev/null | tail -n {PANE_LINES}",
            tmux_bin = backend.tmux(),
            // Exactly, so a closed agent is no pane rather than a shell's.
            tmux = seed::sh_quote(&format!("={}:", session.tmux)),
        ),
        crate::chat::Interface::Chat => String::new(),
    };
    format!(
        r#"{resume}
( cd {repo} 2>/dev/null || exit 0
{resolve_base}
mb=''
if [ -n "$base" ]; then mb=$(git merge-base "$base" HEAD 2>/dev/null); fi
if [ -z "$mb" ]; then mb=HEAD; fi
tracked=$(git --no-pager diff --numstat "$mb" 2>/dev/null |
  awk '{{a+=$1; d+=$2}} END {{printf "%d %d", a+0, d+0}}')
untracked=$(git ls-files --others --exclude-standard --directory 2>/dev/null | wc -l)
printf '%s %s
' "$tracked" "$untracked"
git symbolic-ref --quiet --short HEAD 2>/dev/null )
printf '%s
' {status_marker}
cat {status_path} 2>/dev/null
printf '
%s
' {usage_marker}
cat {usage_path} 2>/dev/null
printf '
%s
' {ports_marker}
{ports}
printf '
%s
' {pane_marker}
{pane}
"#,
        resume = seed::resume_check(backend, session),
        repo = seed::sh_quote(&paths.repo),
        resolve_base = resolve_base_script(session),
        status_marker = seed::sh_quote(status::STATUS_MARKER),
        status_path = seed::sh_quote(&paths.status()),
        usage_marker = seed::sh_quote(status::USAGE_MARKER),
        usage_path = seed::sh_quote(&paths.usage()),
        pane_marker = seed::sh_quote(status::PANE_MARKER),
        ports_marker = seed::sh_quote(status::PORTS_MARKER),
        // A sandbox's sockets are its own; the server's are everyone's.
        ports = match backend.kind() {
            session::Kind::Sandbox => crate::ports::SCRIPT,
            session::Kind::Worktree => ":",
        },
    )
}

/// Split the poll script's output and interpret each part.
///
/// Separate from [`poll`] so it can be tested against captured output without a
/// sandbox. Claude Code's reading; see [`parse_poll_for`].
#[cfg(test)]
fn parse_poll(stdout: &str, now: u64) -> Poll {
    parse_poll_for(stdout, now, false)
}

/// [`parse_poll`] for a session whose agent's hooks say when it waits:
/// Codex's. See [`status::combine_trusting_waits`].
fn parse_poll_for(stdout: &str, now: u64, hook_waits: bool) -> Poll {
    let (stat_part, rest) = match stdout.split_once(status::STATUS_MARKER) {
        Some(split) => split,
        // An older sandbox, or a script that failed before the first marker.
        None => (stdout, ""),
    };
    // The pane comes off first, and it has to: it is arbitrary text and can
    // contain anything, including something that looks like the marker after
    // it. Then the usage file, whose marker is absent from a sandbox built
    // before the image had a status line -- in which case there is no usage
    // part rather than a hook part with the rest of the output in it, which is
    // how this read as an agent with no status at all for one iteration.
    let (head, pane_part) = rest.split_once(status::PANE_MARKER).unwrap_or((rest, ""));
    let (hook_part, rest) = head.split_once(status::USAGE_MARKER).unwrap_or((head, ""));
    let (usage_part, ports_part) = rest.split_once(status::PORTS_MARKER).unwrap_or((rest, ""));

    // The capture carries the colour it was drawn in, which the pane that shows
    // it wants and the marker search must not see: a phrase with a colour change
    // inside it is not findable. One strip, used for the search only.
    let plain = crate::ansi::strip(pane_part);

    // The stat line, then the branch on the line after it -- absent for a
    // detached `HEAD`, which `symbolic-ref` declines to name.
    let mut stat_lines = stat_part.lines().map(str::trim).filter(|l| !l.is_empty());
    let stat_line = stat_lines.next().unwrap_or_default();
    let branch = stat_lines
        .next()
        .filter(|b| session::validate_branch(b).is_ok())
        .map(str::to_string);

    Poll {
        branch,
        stat: DiffStat::parse(stat_line),
        status: if hook_waits {
            status::combine_trusting_waits(
                status::parse_hook(hook_part).as_ref(),
                status::scrape_pane(&plain),
                now,
            )
        } else {
            status::combine(
                status::parse_hook(hook_part).as_ref(),
                status::scrape_pane(&plain),
                now,
            )
        },
        // Kept as captured, escapes and all: the pane redraws it with the colour
        // the agent chose. Emptiness is judged on the stripped copy, because a
        // screen of nothing but colour changes is a blank screen.
        pane: (!plain.trim().is_empty()).then_some(pane_part.trim_end().to_string()),
        usage: crate::usage::parse(usage_part).filter(|u| !u.is_empty()),
        ports: crate::ports::parse(ports_part),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of several Claude credentials, the one this repository was given last
    /// time; failing that the default account, which the session would get
    /// anyway; and the default never on top of a Claude credential ticked.
    #[test]
    fn preselects_the_default_account_when_nothing_else_says_which() {
        let choice = |name: &str, default| ProviderChoice {
            name: name.into(),
            kind: "claude-code-oauth".into(),
            default,
            host: None,
        };
        let choices = [
            choice("claude", false),
            choice("claude:personal", false),
            choice("claude:work", true),
        ];
        assert_eq!(preselect_providers(&choices, None, &[]), ["claude:work"]);
        assert_eq!(
            preselect_providers(&choices, None, &["claude:personal".into()]),
            ["claude:personal"]
        );
        assert_eq!(
            preselect_providers(&choices[..1], None, &[]),
            ["claude"],
            "one Claude credential and no accounts is ticked as before"
        );
    }

    /// Two GitHub credentials, github.com's and a GHE.com host's: each is the
    /// one for a repository on its own host, and the other is not offered,
    /// even when it is the only one there is or was used last time.
    #[test]
    fn preselects_the_github_credential_for_the_repository_s_host() {
        let gh = |name: &str, host: &str| ProviderChoice {
            name: name.into(),
            kind: "github".into(),
            default: false,
            host: Some(host.into()),
        };
        let claude = ProviderChoice {
            name: "claude".into(),
            kind: "claude-code-oauth".into(),
            default: false,
            host: None,
        };
        let ado = ProviderChoice {
            name: "ado".into(),
            kind: "azure-devops-pat".into(),
            default: false,
            host: None,
        };
        let both = [
            claude.clone(),
            gh("personal", "github.com"),
            gh("work", "contoso.ghe.com"),
            ado.clone(),
        ];
        let ghe = Some("https://contoso.ghe.com/contoso/webapp.git");
        let dotcom = Some("https://github.com/octocat/Hello-World");
        assert_eq!(preselect_providers(&both, ghe, &[]), ["claude", "work"]);
        assert_eq!(
            preselect_providers(&both, dotcom, &[]),
            ["claude", "personal"]
        );
        // Used last time is not a reason to tick a credential for another host.
        assert_eq!(
            preselect_providers(&both, ghe, &["personal".into()]),
            ["claude", "work"]
        );

        // github.com's alone, for a GHE.com repository: nothing to tick, since
        // it would be sent nowhere the repository is.
        let one = [claude.clone(), gh("personal", "github.com")];
        assert_eq!(preselect_providers(&one, ghe, &[]), ["claude"]);
        assert_eq!(
            preselect_providers(&one, dotcom, &[]),
            ["claude", "personal"]
        );

        // Two for one host still need last time to say which.
        let two = [
            claude.clone(),
            gh("a", "contoso.ghe.com"),
            gh("b", "contoso.ghe.com"),
        ];
        assert_eq!(preselect_providers(&two, ghe, &[]), ["claude"]);
        assert_eq!(
            preselect_providers(&two, ghe, &["b".into()]),
            ["claude", "b"]
        );

        // Azure DevOps has no host on its choices and is picked as before.
        let azure = Some("https://dev.azure.com/contoso/P/_git/R");
        assert_eq!(preselect_providers(&both, azure, &[]), ["claude", "ado"]);
    }

    /// A GHE.com repository under a policy that does not open it, or with a
    /// credential for another host, is said at create; github.com and Azure
    /// DevOps under the shipped templates say nothing new.
    #[test]
    fn a_github_repository_s_reach_and_credential_are_said_at_create() {
        let ghe = "https://contoso.ghe.com/contoso/webapp.git";
        let feature =
            policy::parse("feature-work", policy::find("feature-work").unwrap().toml).unwrap();
        let said = github_notes(
            ghe,
            "feature-work",
            &feature,
            Some(("work", "contoso.ghe.com")),
        );
        let [one] = said.as_slice() else {
            panic!("{said:?}");
        };
        assert!(
            one.contains("`feature-work` policy opens neither git on contoso.ghe.com"),
            "{one}"
        );
        assert!(one.contains("api.contoso.ghe.com"), "{one}");

        let mut opened = feature.clone();
        opened.extend(
            policy::parse(
                "own",
                r#"
                [[rule]]
                hosts = ["contoso.ghe.com:443"]
                methods = ["GET"]
                path = "/**/info/refs*"

                [[rule]]
                hosts = ["contoso.ghe.com:443"]
                methods = ["POST"]
                path = "/**/git-upload-pack"
                "#,
            )
            .unwrap(),
        );
        let said = github_notes(ghe, "own", &opened, Some(("work", "contoso.ghe.com")));
        assert_eq!(
            said,
            [
                "the `own` policy does not open api.contoso.ghe.com, so gh cannot reach the repository"
            ]
        );
        opened.extend(
            policy::parse("api", "[[rule]]\nhosts = [\"api.contoso.ghe.com:443\"]\n").unwrap(),
        );
        assert!(github_notes(ghe, "own", &opened, Some(("work", "contoso.ghe.com"))).is_empty());

        // github.com's token for a GHE.com repository, and the other way round.
        let said = github_notes(ghe, "own", &opened, Some(("personal", "github.com")));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("`personal` is a github credential for github.com"),
            "{said:?}"
        );
        let dotcom = "https://github.com/octocat/Hello-World";
        let said = github_notes(
            dotcom,
            "feature-work",
            &feature,
            Some(("work", "contoso.ghe.com")),
        );
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("the repository is on github.com"),
            "{said:?}"
        );

        // Nothing new for github.com or Azure DevOps, or for a repository on
        // no forge at all.
        for repo in [
            dotcom,
            "https://dev.azure.com/contoso/P/_git/R",
            "https://gitlab.com/o/r",
        ] {
            assert!(
                github_notes(repo, "feature-work", &feature, None).is_empty(),
                "{repo}"
            );
            assert!(
                github_notes(repo, "readonly-explore", &[], Some(("gh", "github.com"))).is_empty(),
                "{repo}"
            );
        }
    }

    #[test]
    fn parses_the_stat_line() {
        assert_eq!(
            DiffStat::parse("12 3 1"),
            Some(DiffStat {
                added: 12,
                removed: 3,
                untracked: 1
            })
        );
        assert_eq!(DiffStat::parse("0 0 0"), Some(DiffStat::default()));
        // The script prints the awk result and the count with a single space,
        // but a repository with no changes at all makes awk emit "0 0" and the
        // shell add the third field, so tolerate any run of whitespace.
        assert_eq!(
            DiffStat::parse("  6   0  \n"),
            None,
            "a missing field is not a zero"
        );
        assert_eq!(DiffStat::parse(""), None);
        assert_eq!(DiffStat::parse("a b c"), None);
        assert_eq!(DiffStat::parse("-1 0 0"), None, "counts are never negative");
    }

    #[test]
    fn empty_stat_is_distinguishable_from_a_measured_one() {
        assert!(DiffStat::default().is_empty());
        assert!(
            !DiffStat {
                added: 0,
                removed: 0,
                untracked: 1
            }
            .is_empty(),
            "an untracked file is a change even with no line edits"
        );
    }

    /// Closing the agent forgets it was started, so a restart of the sandbox
    /// does not bring it back, and its last status with it. A shell is only
    /// killed. Both by exact name.
    #[test]
    fn closing_the_agent_forgets_it_and_closing_a_shell_only_kills_it() {
        let s = session();
        let backend = crate::backend::testing::sandboxed();
        let agent = kill_script(&backend, &s, &s.tmux);
        assert!(agent.contains("kill-session -t '=agent'"), "{agent}");
        assert!(agent.contains("/sandbox/.hura/agent-started"), "{agent}");
        assert!(agent.contains("/sandbox/.hura/status.json"), "{agent}");
        let shell = kill_script(&backend, &s, "shell-1");
        assert!(shell.ends_with("kill-session -t '=shell-1'"), "{shell}");
    }

    /// A chat session's tmux session is its host, which every conversation
    /// runs in; its agent is closed as a conversation. Refused before anything
    /// reaches the sandbox.
    #[test]
    fn a_chat_host_is_not_closed_as_the_agent() {
        let mut s = session();
        s.interface = crate::chat::Interface::Chat;
        let backend = crate::backend::testing::sandboxed();
        let refused = kill_shell(&backend, &s, &s.tmux.clone()).unwrap_err();
        assert!(refused.contains("chat host"), "{refused}");
        assert!(new_agent(&backend, &s).is_err());
        assert!(kill_shell(&backend, &s, "not-a-shell").is_err());
    }

    /// Asking for a closed agent's terminal starts a new agent rather than
    /// leaving a bare shell under its name.
    #[test]
    fn attaching_to_a_closed_agent_starts_another() {
        let s = session();
        let backend = crate::backend::testing::sandboxed();
        let script = attach_script(&backend, &s, &s.tmux);
        assert!(
            script.find("claude") < script.find("attach -d"),
            "the agent is started before the fallback can make a shell: {script}"
        );
        let shell = attach_script(&backend, &s, "shell-1");
        assert!(!shell.contains("claude"), "{shell}");
    }

    /// Both attach paths run this, and each clause is there for a reason that is
    /// invisible until it is missing.
    #[test]
    fn the_attach_script_attaches_falls_back_and_puts_the_size_back() {
        let s = session();
        let script = attach_script(&crate::backend::testing::sandboxed(), &s, &s.tmux);
        assert!(script.contains("attach -d -t ='agent'"), "{script}");
        // A plain terminal: no status line, and a wheel that scrolls history.
        for option in ["status off", "mouse on"] {
            assert!(
                script.contains(&format!("set -t ='agent': {option}")),
                "the session must be set up before attaching: {script}"
            );
            assert!(
                script.find(option) < script.find("attach -d"),
                "{option} has to be set before the client draws: {script}"
            );
        }
        // Without these the client draws Claude Code's glyphs as underscores.
        assert!(
            script.contains("tmux -u "),
            "the client must be UTF-8: {script}"
        );
        assert!(script.contains("LANG=C.UTF-8"), "{script}");
        assert!(script.contains("new-session"), "a killed agent still opens");
        // The fallback can start the tmux server, and every pane inherits it.
        let no_proxy = script
            .find(seed::LOOPBACK_NO_PROXY)
            .unwrap_or_else(|| panic!("no proxy exception for [::1]: {script}"));
        assert!(
            Some(no_proxy) < script.find("new-session"),
            "it has to be in place before a server starts: {script}"
        );
        let (cols, rows) = session::SCRAPE_SIZE;
        assert!(
            script.contains(&format!("resize-window -t 'agent' -x {cols} -y {rows}")),
            "the window has to go back to a scrapeable width: {script}"
        );
        assert!(
            script.contains("window-size latest"),
            "or the next attach cannot resize it: {script}"
        );
        assert!(
            script.trim_end().ends_with("true"),
            "the tidy-up must not fail the attach: {script}"
        );
    }

    /// A shell can be the first thing in a sandbox to start tmux, so it says
    /// what the agent's start says about the proxy, before the server exists.
    #[test]
    fn a_new_shell_is_not_proxied_to_its_own_loopback() {
        let s = session();
        let script = new_shell_script(&crate::backend::testing::sandboxed(), &s, "shell-1", None);
        let no_proxy = script
            .find(seed::LOOPBACK_NO_PROXY)
            .unwrap_or_else(|| panic!("no proxy exception for [::1]: {script}"));
        assert!(
            Some(no_proxy) < script.find("new-session -d -s 'shell-1'"),
            "{script}"
        );
    }

    /// A shell can also be the first thing to start a worktree session's tmux
    /// server, so under a service it starts in a scope of its own, like the
    /// agent's. See `backend::worktree`.
    #[test]
    fn a_worktree_shell_starts_in_a_scope_under_a_service() {
        let tmp = std::env::temp_dir();
        let wt = crate::backend::Worktree::at(tmp.join("w"), tmp.join("s"), tmp.join("h"))
            .with_scope(true);
        let mut s = session();
        s.backend = session::Kind::Worktree;
        let script = new_shell_script(&wt, &s, "hura-x-shell-1", None);
        assert!(
            script.contains("systemd-run --user --scope --quiet --collect tmux -u new-session"),
            "{script}"
        );
    }

    /// A project's script is typed into its shell once the shell is up, quoted
    /// whole, and nothing is typed without one.
    #[test]
    fn a_script_is_typed_into_its_new_shell() {
        let s = session();
        let backend = crate::backend::testing::sandboxed();
        let script = new_shell_script(
            &backend,
            &s,
            "shell-2",
            Some("npm run dev -- --port '5173'"),
        );
        let typed = script
            .find(r#"send-keys -t '=shell-2': 'npm run dev -- --port '\''5173'\''' Enter"#)
            .unwrap_or_else(|| panic!("not typed: {script}"));
        assert!(
            script.find("new-session -d -s 'shell-2'") < Some(typed),
            "{script}"
        );
        for blank in [None, Some(""), Some("  ")] {
            let script = new_shell_script(&backend, &s, "shell-2", blank);
            assert!(!script.contains("send-keys"), "{script}");
        }
    }

    /// The capture is kept, because the pane that shows the agent is drawn from
    /// it -- and because it is already paid for by the status column.
    #[test]
    fn the_captured_screen_is_kept_for_the_pane() {
        let out = format!(
            "12 3 1\n{}\n{{\"state\":\"running\",\"at\":100,\"detail\":\"Edit\"}}\n{}\n\
             ● Read README.md\n❯ fix the typo\n  esc to interrupt\n\n\n",
            status::STATUS_MARKER,
            status::PANE_MARKER
        );
        let poll = parse_poll(&out, 100);
        let pane = poll.pane.expect("the screen");
        assert!(pane.contains("Read README.md"), "{pane}");
        assert!(
            !pane.ends_with('\n'),
            "the blank tail is trimmed, or it pushes the screen out of view"
        );
        assert_eq!(poll.status.map(|r| r.state), Some(session::State::Running));
    }

    /// A sandbox with no agent pane has no screen to show, which is different
    /// from an empty one.
    #[test]
    fn no_pane_means_none() {
        let out = format!(
            "0 0 0\n{}\n\n{}\n   \n\n",
            status::STATUS_MARKER,
            status::PANE_MARKER
        );
        assert!(parse_poll(&out, 100).pane.is_none());
    }

    fn session() -> Session {
        Session::new(
            "t".into(),
            "https://example.com/r.git".into(),
            "task".into(),
        )
    }

    /// The base ref has to be the *remote-tracking* branch. `origin/main` still
    /// points at the base after the agent commits to the work branch; a local
    /// `main` would be left behind by a `git switch -c`, and diffing against it
    /// would credit the agent with everything on the base branch.
    #[test]
    fn base_resolution_prefers_the_remote_tracking_ref() {
        let mut s = session();
        s.base_branch = Some("develop".into());
        let script = resolve_base_script(&s);
        assert!(script.contains("base='origin/develop'"), "{script}");

        // With no pinned base, the clone's origin/HEAD is the fallback.
        s.base_branch = None;
        let script = resolve_base_script(&s);
        assert!(script.contains("base=''"), "{script}");
        assert!(script.contains("refs/remotes/origin/HEAD"), "{script}");
    }

    #[test]
    fn base_resolution_quotes_a_hostile_branch_name() {
        let mut s = session();
        s.base_branch = Some("a'; rm -rf /; echo '".into());
        let script = resolve_base_script(&s);
        assert!(
            !script.contains("rm -rf /;\n") && script.contains(r"'\''"),
            "the branch name must stay inside one quoted word: {script}"
        );
    }

    /// The pane half of the poll output is arbitrary terminal text. If the
    /// sections were split positionally instead of by marker, a transcript
    /// containing something stat-shaped would be read as the stat.
    #[test]
    fn poll_output_is_split_by_marker_not_by_position() {
        let stdout = format!(
            "12 3 1\n{}\n{{\"state\":\"running\",\"at\":1000,\"detail\":\"Bash\"}}\n{}\n             99 99 99\n  esc to interrupt\n",
            status::STATUS_MARKER,
            status::PANE_MARKER,
        );
        let p = parse_poll(&stdout, 1010);

        assert_eq!(
            p.stat,
            Some(DiffStat {
                added: 12,
                removed: 3,
                untracked: 1
            }),
            "the stat-shaped line inside the pane must not win"
        );
        let status = p.status.expect("a status");
        assert_eq!(status.state, crate::session::State::Running);
        assert_eq!(status.detail.as_deref(), Some("Bash"));
    }

    /// The branch is the line after the stat, and only a branch git would
    /// accept is one: a detached `HEAD` prints nothing there.
    #[test]
    fn the_branch_follows_the_stat_line() {
        let poll = |head: &str| parse_poll(&format!("4 1 0\n{head}{}\n", status::STATUS_MARKER), 0);
        let p = poll("agent/other-idea\n");
        assert_eq!(p.branch.as_deref(), Some("agent/other-idea"));
        assert_eq!(
            p.stat.map(|s| s.added),
            Some(4),
            "the stat is still the first line"
        );
        assert_eq!(poll("").branch, None, "a detached HEAD names no branch");
        assert_eq!(poll("not a branch; rm -rf\n").branch, None);
    }

    /// The ports sit between the usage and the pane, and a listener named in
    /// the pane -- an agent printing `ss` output -- is not one.
    #[test]
    fn the_ports_part_is_read_and_the_pane_cannot_add_to_it() {
        let stdout = format!(
            "1 0 0\n{}\n{{\"state\":\"idle\",\"at\":1000}}\n{}\n{{}}\n{}\n\
             0100007F:1435\n{}\n0100007F:1F40\n",
            status::STATUS_MARKER,
            status::USAGE_MARKER,
            status::PORTS_MARKER,
            status::PANE_MARKER,
        );
        let p = parse_poll(&stdout, 1010);
        assert_eq!(
            p.ports,
            vec![crate::ports::Listening {
                port: 5173,
                host: crate::ports::Loopback::V4,
            }]
        );
        assert!(p.status.is_some());

        // An older image's poll, with no ports section: nothing listening.
        let old = format!(
            "1 0 0\n{}\n{{}}\n{}\npane\n",
            status::STATUS_MARKER,
            status::PANE_MARKER
        );
        assert!(parse_poll(&old, 1010).ports.is_empty());
    }

    /// The parts arrive in one stream and each is optional. Ordered so the pane
    /// comes off first, because it is the one that can contain anything.
    #[test]
    fn the_usage_part_is_optional_and_does_not_swallow_the_others() {
        let with_usage = format!(
            "1 0 0\n{}\n{{\"state\":\"running\",\"at\":1000,\"detail\":\"Bash\"}}\n\
             {}\n{{\"cost\":{{\"total_cost_usd\":0.5}},\"rate_limits\":\
             {{\"five_hour\":{{\"used_percentage\":12}}}}}}\n{}\nesc to interrupt\n",
            status::STATUS_MARKER,
            status::USAGE_MARKER,
            status::PANE_MARKER,
        );
        let p = parse_poll(&with_usage, 1010);
        assert_eq!(p.status.expect("a status").detail.as_deref(), Some("Bash"));
        let usage = p.usage.expect("usage");
        assert_eq!(usage.cost_usd, Some(0.5));
        assert_eq!(usage.windows[0].label, "5h");

        // A sandbox from before the image had a status line: no marker, no
        // usage, and the hook file still read.
        let older = format!(
            "1 0 0\n{}\n{{\"state\":\"idle\",\"at\":1000,\"detail\":\"\"}}\n{}\nbanner\n",
            status::STATUS_MARKER,
            status::PANE_MARKER,
        );
        let p = parse_poll(&older, 1010);
        assert!(p.usage.is_none());
        assert_eq!(
            p.status.expect("a status").state,
            crate::session::State::Idle
        );

        // A pane that contains the marker text must not become the usage.
        let hostile = format!(
            "1 0 0\n{}\n{{\"state\":\"idle\",\"at\":1000,\"detail\":\"\"}}\n{}\n\
             the agent printed {} by itself\n",
            status::STATUS_MARKER,
            status::PANE_MARKER,
            status::USAGE_MARKER,
        );
        let p = parse_poll(&hostile, 1010);
        assert!(p.usage.is_none(), "{:?}", p.usage);
        assert!(p.pane.expect("a pane").contains("printed"));
    }

    #[test]
    fn a_poll_survives_every_part_being_missing() {
        // A sandbox with no repository, no status file and no agent.
        let empty = format!("{}\n\n{}\n", status::STATUS_MARKER, status::PANE_MARKER);
        let p = parse_poll(&empty, 1000);
        assert_eq!(p.stat, None);
        assert!(p.status.is_none());

        // Output that stopped before the first marker, e.g. an older sandbox.
        let p = parse_poll("5 0 0\n", 1000);
        assert_eq!(p.stat.map(|s| s.added), Some(5));
        assert!(p.status.is_none());

        assert_eq!(parse_poll("", 1000).stat, None);
    }

    /// The whole point of increment 6: a permission prompt on screen reports
    /// waiting even though the hook file says the agent is running.
    #[test]
    fn a_prompt_on_screen_reports_waiting() {
        let stdout = format!(
            "1 0 0\n{}\n{{\"state\":\"running\",\"at\":1000,\"detail\":\"Bash\"}}\n{}\n             Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n",
            status::STATUS_MARKER,
            status::PANE_MARKER,
        );
        let status = parse_poll(&stdout, 1005).status.expect("a status");
        assert_eq!(status.state, crate::session::State::Waiting);
        assert_eq!(status.source, status::Source::Pane);
    }

    /// The poll script has to read the status file and the pane even when the
    /// repository is missing, or a half-seeded session never reports anything.
    #[test]
    fn the_poll_script_reads_status_outside_the_repository_subshell() {
        let script_has = |needle: &str| {
            let s = Session::new("t".into(), "url".into(), "task".into());
            // Rebuilt here rather than exposed, since only its shape matters.
            let script = poll_script(&crate::backend::testing::sandboxed(), &s);
            assert!(script.contains(needle), "missing {needle} in:\n{script}");
        };
        script_has(session::STATUS_PATH);
        // With the escapes, because the pane that shows the screen wants the
        // colour, and `-u` so the capture is UTF-8 rather than mangled into
        // underscores.
        script_has("capture-pane -pe");
        script_has("tmux -u ");
        script_has(status::STATUS_MARKER);
        script_has(status::PANE_MARKER);
        // `cd` failing must not skip the status read, so it is confined to a
        // subshell rather than exiting the script.
        let s = Session::new("t".into(), "url".into(), "task".into());
        let script = poll_script(&crate::backend::testing::sandboxed(), &s);
        let cd_line = script.lines().find(|l| l.contains("cd ")).unwrap();
        assert!(
            cd_line.trim_start().starts_with('('),
            "the cd must be inside a subshell: {cd_line}"
        );
    }

    /// The section and notice sigils are a contract between the fetch script
    /// and the renderer, which strips them. If they drift the pane shows raw
    /// markers.
    #[test]
    fn the_diff_script_emits_the_markers_the_renderer_strips() {
        assert_eq!(DIFF_SECTION, "### ");
        assert_eq!(DIFF_NOTICE, "!!! ");
    }

    /// A blank name is the normal case from a form, and the rule that fills it
    /// has to be the same one `hura new` uses -- which is why it lives here and
    /// not in a client.
    /// A model is an alias or an id; anything that is not one is refused
    /// rather than handed to a shell, and nothing is the default.
    #[test]
    fn a_model_is_held_to_what_a_model_is_made_of() {
        assert_eq!(clean_model(None), Ok(None));
        assert_eq!(clean_model(Some("  ".into())), Ok(None));
        assert_eq!(clean_model(Some(" opus ".into())), Ok(Some("opus".into())));
        assert_eq!(
            clean_model(Some("claude-opus-5-5[1m]".into())),
            Ok(Some("claude-opus-5-5[1m]".into()))
        );
        assert!(clean_model(Some("opus; rm -rf /".into())).is_err());
        let draft = NewSession {
            name: Some("a".into()),
            repo: "https://github.com/o/thing.git".into(),
            model: Some("haiku".into()),
            ..Default::default()
        }
        .into_draft(&crate::config::Config::default(), &[])
        .unwrap();
        assert_eq!(draft.model.as_deref(), Some("haiku"));
    }

    /// A task's files are held to a message's limit and to base64 that
    /// decodes, and a name cannot reach outside the directory it is saved in.
    #[test]
    fn a_tasks_files_are_checked_and_named_where_they_land() {
        use base64::Engine as _;
        let file = |bytes: usize| crate::chat::ChatUpload {
            name: "a.txt".into(),
            mime: "text/plain".into(),
            data: base64::engine::general_purpose::STANDARD.encode(vec![b'x'; bytes]),
        };
        assert_eq!(check_files(&[file(3), file(5)]), Ok(()));
        assert!(check_files(&[file(TASK_FILES_BYTES), file(1)]).is_err());
        let torn = crate::chat::ChatUpload {
            data: "not base64!".into(),
            ..file(1)
        };
        assert!(check_files(&[torn]).is_err());

        assert_eq!(upload_name("../../etc/passwd"), "passwd");
        assert_eq!(upload_name("C:\\Users\\me\\.env"), "env");
        assert_eq!(upload_name(".."), "file");
        assert_eq!(
            task_with_files("Fix it", &["- /x/a.txt (text/plain)".into()]),
            "Fix it\n\nFiles sent with this task, saved at:\n- /x/a.txt (text/plain)"
        );
        assert_eq!(
            task_with_files("  ", &["- /x/a.txt (text/plain)".into()]),
            "Files sent with this task, saved at:\n- /x/a.txt (text/plain)"
        );
    }

    #[test]
    fn a_new_session_with_no_name_is_named_from_its_task() {
        let cfg = crate::config::Config::default();
        let draft = NewSession {
            name: None,
            repo: "https://github.com/o/thing.git".into(),
            task: "Fix the flaky login test".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .expect("a name should have been derived");
        assert_eq!(
            draft.name,
            session::derive_name("Fix the flaky login test", "").unwrap()
        );
    }

    /// The same task in a second project derives the same name, and a sandbox
    /// name is one per machine. The second gets a counter rather than a clash
    /// in the runtime, but a name the client typed is theirs and is kept.
    #[test]
    fn a_derived_name_that_is_taken_gets_a_counter_and_a_typed_one_does_not() {
        let cfg = crate::config::Config::default();
        let base = session::derive_name("Fix the flaky login test", "").unwrap();
        let taken = vec![base.clone()];
        let derived = NewSession {
            name: None,
            repo: "https://github.com/o/other.git".into(),
            task: "Fix the flaky login test".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &taken)
        .unwrap();
        assert_eq!(derived.name, session::unique_name(&base, &taken));
        assert_ne!(derived.name, base);

        let typed = NewSession {
            name: Some(base.clone()),
            repo: "https://github.com/o/other.git".into(),
            task: "Fix the flaky login test".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &taken)
        .unwrap();
        assert_eq!(typed.name, base);
    }

    /// A name of nothing but spaces is not a name. Trimmed to empty and then
    /// derived, rather than accepted and rejected later by `validate_name`.
    #[test]
    fn a_whitespace_name_falls_back_to_the_task() {
        let cfg = crate::config::Config::default();
        let draft = NewSession {
            name: Some("   ".into()),
            repo: "https://github.com/o/thing.git".into(),
            task: "tidy the docs".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .expect("a name should have been derived");
        // Compared against the rule rather than against a slug spelled out
        // here: `derive_name` drops stop words, and a literal would be a second
        // copy of that decision, wrong the next time it changes.
        assert_eq!(
            draft.name,
            session::derive_name("tidy the docs", "").unwrap()
        );
    }

    /// With no task to slug, the repository names the session -- and with
    /// neither, it is a chat with nothing said yet, and called one.
    #[test]
    fn with_no_task_the_repository_names_it_and_with_neither_it_is_a_chat() {
        let cfg = crate::config::Config::default();
        let draft = NewSession {
            name: None,
            repo: "https://github.com/o/thing.git".into(),
            task: String::new(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .expect("the repository should have named it");
        assert_eq!(draft.name, "thing");

        let chat = NewSession::default()
            .into_draft(&cfg, &["chat".into()])
            .unwrap();
        assert_eq!(chat.name, "chat-2");
    }

    /// A session with no repository is a chat: in a sandbox, on an empty
    /// repository of its own, so no configured base, worktree or pull request
    /// can apply to it.
    #[test]
    fn a_session_with_no_repository_is_a_chat_in_a_sandbox() {
        let cfg = crate::config::Config {
            base: Some("develop".into()),
            worktrees: true,
            ..Default::default()
        };
        let draft = NewSession {
            repo: "  ".into(),
            task: "What is a monad?".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(draft.repo, "");
        assert_eq!(draft.base.as_deref(), Some(session::CHAT_ONLY_BASE));
        assert!(!draft.worktree);

        let err = NewSession {
            worktree: true,
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap_err();
        assert!(err.contains("sandbox"), "{err}");
    }

    /// A name that is not a slug is words, and becomes the title -- so a
    /// client cannot get a session *keyed* `../..` past the form by sending
    /// one: the slug is made from it, and only the title keeps the text.
    #[test]
    fn a_name_that_is_not_a_slug_is_a_title() {
        let cfg = crate::config::Config::default();
        let draft = NewSession {
            name: Some("../../etc".into()),
            repo: "https://github.com/o/thing.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(draft.name, "etc");
        assert_eq!(draft.title.as_deref(), Some("../../etc"));

        let draft = NewSession {
            name: Some("Fix the login test".into()),
            repo: "https://github.com/o/thing.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &["fix-the-login-test".into()])
        .unwrap();
        assert_eq!(
            draft.name, "fix-the-login-test-2",
            "every word kept, then a counter"
        );
        assert_eq!(draft.title.as_deref(), Some("Fix the login test"));

        let err = NewSession {
            name: Some("!!!".into()),
            repo: "https://github.com/o/thing.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap_err();
        assert!(err.contains("letter"), "{err}");
    }

    /// A slug is kept as typed, and a title sent beside it is the title.
    #[test]
    fn a_slug_and_a_title_are_both_kept() {
        let cfg = crate::config::Config::default();
        let draft = NewSession {
            name: Some("proj-123-add-the-changelog".into()),
            title: Some("PROJ-123 Add the changelog".into()),
            repo: "https://github.com/o/thing.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(draft.name, "proj-123-add-the-changelog");
        assert_eq!(draft.title.as_deref(), Some("PROJ-123 Add the changelog"));
    }

    /// With nothing typed, the task names it and titles it.
    #[test]
    fn a_derived_name_comes_with_a_title() {
        let cfg = crate::config::Config::default();
        let draft = NewSession {
            repo: "https://github.com/o/thing.git".into(),
            task: "fix the flaky login test. It fails on CI.".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(draft.title.as_deref(), Some("Fix the flaky login test"));
    }

    /// An unknown toolchain fails against the request that named it, rather
    /// than later as a docker tag nothing has ever built.
    #[test]
    fn an_unknown_toolchain_is_refused_by_name() {
        let cfg = crate::config::Config::default();
        let err = NewSession {
            name: Some("x".into()),
            repo: "https://github.com/o/thing.git".into(),
            toolchains: vec!["cobol".into()],
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap_err();
        assert!(err.contains("cobol"), "{err}");
    }

    /// Skills and MCP servers are read from the server's config, never from the
    /// request. A client that could send them could attach a tool -- and an
    /// endpoint the policy then opens -- that nobody configured.
    #[test]
    fn skills_and_mcp_come_from_the_config_and_not_from_the_request() {
        let cfg = crate::config::Config {
            mcp: vec![mcp::Entry::external(mcp::Server {
                name: "jira".into(),
                url: "http://mcp:9000/mcp".into(),
                transport: mcp::Transport::default(),
                endpoint: "mcp:9000".into(),
            })],
            ..Default::default()
        };
        let draft = NewSession {
            name: Some("x".into()),
            repo: "https://github.com/o/thing.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(draft.mcp.len(), 1);
        assert_eq!(draft.mcp[0].name, "jira");
    }

    /// A YAML path from the config file is offered as well as the templates,
    /// and first, because it is what `hura new` would have used.
    #[test]
    fn a_configured_policy_path_is_offered_ahead_of_the_templates() {
        let choices = policy_choices_with("/etc/hura/mine.yaml", &[]);
        assert_eq!(choices[0].spec, "/etc/hura/mine.yaml");
        assert_eq!(choices.len(), policy::TEMPLATES.len() + 1);

        // A configured *template* is already in the list, so it is not repeated.
        let named = policy_choices_with(policy::TEMPLATES[0].name, &[]);
        assert_eq!(named.len(), policy::TEMPLATES.len());
    }

    /// Your own templates are offered by name after the shipped ones, and a
    /// configured one is not repeated as "from your config file".
    #[test]
    fn your_own_templates_are_offered_after_the_shipped_ones() {
        let mine = policy::UserTemplate {
            name: "webapp".into(),
            summary: "feature-work plus a web app".into(),
            path: "/home/me/.config/hura/policies/webapp.toml".into(),
        };
        let choices = policy_choices_with("webapp", std::slice::from_ref(&mine));
        assert_eq!(choices.len(), policy::TEMPLATES.len() + 1);
        let last = choices.last().unwrap();
        assert_eq!(last.spec, "webapp");
        assert_eq!(last.summary, "feature-work plus a web app");
        assert_eq!(choices[0].spec, policy::TEMPLATES[0].name);
    }

    /// Every toolchain is offered, not only the ones a checkout points at: a
    /// form that hid `dotnet` because there is no `.csproj` yet would be one you
    /// cannot use to start writing one.
    #[test]
    fn every_toolchain_is_offered() {
        assert_eq!(
            toolchain_choices().len(),
            toolchain::catalog().toolchains.len()
        );
    }

    /// A review is one paste, not one submission per line. `paste-buffer -p`
    /// brackets it, which is what stops an agent acting on the first comment
    /// while the rest is still arriving; the single `Enter` is the submission.
    #[test]
    fn a_multi_line_message_is_one_bracketed_paste_and_one_enter() {
        let script = tell_script("tmux -u", "agent");
        assert!(script.contains("load-buffer -b hura-tell -"), "{script}");
        assert!(
            script.contains("paste-buffer -b hura-tell -t '=agent:' -d -p"),
            "{script}"
        );
        assert_eq!(script.matches("send-keys").count(), 1, "{script}");
        assert!(script.contains("Enter"), "{script}");
    }

    /// A comment is free text and will contain quotes. It reaches the agent as
    /// data on stdin, so nothing in it is ever shell.
    #[test]
    fn a_message_is_never_part_of_the_script() {
        let script = tell_script("tmux -u", "agent");
        assert!(
            script.starts_with(
                "tmux -u has-session -t '=agent' && tmux -u load-buffer -b hura-tell -"
            ),
            "{script}"
        );
        assert!(!script.contains("printf"), "{script}");
    }

    /// The branch a session works on is the config file's convention, and a
    /// ticket's is its own. Both go through here, and a name git would refuse
    /// is refused against the request that sent it rather than against a push.
    #[test]
    fn a_branch_is_the_convention_unless_the_request_names_one() {
        let cfg = crate::config::Config {
            branch_prefix: Some("tobias".into()),
            ..Default::default()
        };
        let plain = NewSession {
            name: Some("readme-fix".into()),
            repo: "https://github.com/o/thing.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(plain.branch.as_deref(), Some("tobias/readme-fix"));

        let ticket = crate::tracker::Ticket {
            tracker: "contoso-jira".into(),
            kind: crate::tracker::Kind::Jira,
            id: "PROJ-123".into(),
            key: "PROJ-123".into(),
            url: "https://example.atlassian.net/browse/PROJ-123".into(),
            repo: None,
        };
        let from_ticket = NewSession {
            name: Some("proj-123-add-a-changelog".into()),
            branch: Some("  tobias/PROJ-123-add-a-changelog  ".into()),
            ticket: Some(ticket.clone()),
            repo: "https://github.com/o/thing.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(
            from_ticket.branch.as_deref(),
            Some("tobias/PROJ-123-add-a-changelog"),
            "trimmed, and otherwise the client's own"
        );
        // Carried through, unlike the skills and the MCP servers beside it: a
        // ticket is a note about where the work came from rather than a grant.
        assert_eq!(from_ticket.ticket, Some(ticket));

        for bad in ["a branch", "-leading", "double//slash", "dots..", "ends/"] {
            let e = NewSession {
                name: Some("x".into()),
                branch: Some(bad.into()),
                repo: "https://github.com/o/thing.git".into(),
                ..Default::default()
            }
            .into_draft(&cfg, &[])
            .expect_err(bad);
            assert!(!e.is_empty(), "{bad}");
        }
    }

    /// A worktree records the project it was started in, so the tree can group
    /// it. Matching back by clone URL could not: two checkouts of one
    /// repository is a normal thing to have, and the worktree would belong to
    /// both projects.
    #[test]
    fn a_new_session_carries_its_project_into_the_draft() {
        let cfg = crate::config::Config::default();
        let draft = NewSession {
            project: Some("hura".into()),
            name: Some("x".into()),
            repo: "https://github.com/o/hura.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(draft.project.as_deref(), Some("hura"));

        // And `hura new`, which has no projects, leaves it unset rather than
        // inventing one.
        let from_terminal = NewSession {
            name: Some("y".into()),
            repo: "https://github.com/o/hura.git".into(),
            ..Default::default()
        }
        .into_draft(&cfg, &[])
        .unwrap();
        assert_eq!(from_terminal.project, None);
    }
}
