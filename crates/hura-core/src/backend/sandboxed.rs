//! The backend this tool exists for: a session inside its own microVM, made by
//! Docker Sandboxes, with the runtime's proxy holding everything that leaves it
//! to the session's rules.
//!
//! What [`crate::ops`] needs of a sandbox, behind the [`Backend`] trait so the
//! scripts above it never name the runtime.

use sbx_client::{CreateOpts, Decision, Error as SbxError, Rule, RuleSpec, Sbx, Status};

use super::{Backend, Error, ExecOutput, Paths, Result, Torn};
use crate::credentials::{Credential, Grant};
use crate::doctor::Check;
use crate::endpoints;
use crate::events::{self, Event};
use crate::mcp;
use crate::ops::{Draft, ProviderChoice};
use crate::policy;
use crate::removed;
use crate::seed;
use crate::session::{self, Session};
use crate::store;
use crate::toolchain;

impl From<SbxError> for Error {
    fn from(e: SbxError) -> Self {
        match e {
            SbxError::NotFound(_) => Error::Missing(e.to_string()),
            other => Error::Refused(other.to_string()),
        }
    }
}

fn exec_output(out: sbx_client::ExecOutput) -> ExecOutput {
    ExecOutput {
        stdout: out.stdout,
        stderr: out.stderr,
        exit_code: out.exit_code,
    }
}

/// What a session's sandbox is made with, from the config file.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub cpus: Option<u32>,
    pub memory: Option<String>,
    pub credentials: Vec<Credential>,
    /// Whether this server makes worktree sessions, and so is of use with no
    /// sandbox runtime installed at all. See [`Sandboxed::live`].
    pub worktrees: bool,
    /// Where the server's agent sign-ins are, for a session not given the
    /// agent's credential by name. `None` gives no session one. See
    /// [`crate::agent_auth`].
    pub agent_auth: Option<std::path::PathBuf>,
}

impl Settings {
    pub fn from_config(cfg: &crate::config::Config) -> Self {
        Settings {
            cpus: cfg.sandbox_cpus,
            memory: cfg.sandbox_memory.clone(),
            credentials: cfg.credentials().to_vec(),
            worktrees: cfg.worktrees,
            agent_auth: Some(crate::agent_auth::dir()),
        }
    }
}

pub struct Sandboxed {
    client: Box<dyn Sbx>,
    settings: Settings,
}

impl Sandboxed {
    pub fn new(client: Box<dyn Sbx>, settings: Settings) -> Self {
        Sandboxed { client, settings }
    }

    /// The credentials a draft asks for, each with what its sandbox will be
    /// given for it.
    ///
    /// Refused rather than skipped when a name is not configured: a session
    /// created without the credential it was asked for comes up to a login
    /// prompt or a failed clone, several steps from the cause.
    ///
    /// A name is the config file's, or a signed-in account's
    /// (`claude:work`, see [`crate::agent_auth`]). A session given none of
    /// Claude's gets the default account, last: a credential named is the
    /// more specific answer, and the two would set one variable.
    fn chosen(&self, draft: &Draft, sandbox: &str) -> Result<Vec<(Credential, Grant)>> {
        let accounts = self.accounts();
        let mut named: Vec<Credential> = Vec::new();
        for name in &draft.providers {
            let c = self
                .settings
                .credentials
                .iter()
                .chain(&accounts)
                .find(|c| &c.name == name)
                .ok_or_else(|| match name.split_once(':') {
                    Some((agent, label)) => Error::Local(format!(
                        "no {agent} account called `{label}` is signed in on this server"
                    )),
                    None => Error::Local(format!(
                        "no credential named `{name}`; add it under [credentials.{name}] \
                         in the config file"
                    )),
                })?;
            named.push(c.clone());
        }
        // The agent's own default account, unless it was given one of its
        // credentials by name: a Claude token for Claude Code, a ChatGPT
        // login or an OpenAI key for Codex.
        let agent = if draft.agent.is_empty() {
            "claude"
        } else {
            draft.agent.as_str()
        };
        let kinds = crate::session::agent_provider_types(agent);
        if !named.iter().any(|c| kinds.contains(&c.kind.name()))
            && let Some(default) = self
                .settings
                .agent_auth
                .as_deref()
                .and_then(|dir| crate::agent_auth::default_in(dir, agent))
        {
            named.push(default);
        }
        let mut out: Vec<(Credential, Grant)> = Vec::new();
        for c in named {
            let name = &c.name;
            let grant = c.grant(sandbox);
            // Two credentials setting one variable would leave the second
            // overwriting the first's placeholder: two of the single-value
            // kinds, two feeds with one key, or one Azure resource twice.
            for (other, theirs) in &out {
                // Docker keeps one login per registry, so the second would
                // replace the first in `DOCKER_AUTH_CONFIG`. Said before the
                // variable they would also share, which names it less plainly.
                if let Some((registry, _)) = grant
                    .registries
                    .iter()
                    .find(|(r, _)| theirs.registries.iter().any(|(t, _)| t == r))
                {
                    return Err(Error::Local(format!(
                        "`{}` and `{name}` both log in to {registry}; a session can have one \
                         of them",
                        other.name
                    )));
                }
                if let Some((var, _)) = grant
                    .env
                    .iter()
                    .find(|(var, _)| theirs.env.iter().any(|(v, _)| v == var))
                {
                    return Err(Error::Local(format!(
                        "`{}` and `{name}` both set {var}; a session can have one of them",
                        other.name
                    )));
                }
            }
            out.push((c, grant));
        }
        Ok(out)
    }

    /// The signed-in accounts, as credentials. Read when asked rather than
    /// with the config, since signing in does not restart anything.
    fn accounts(&self) -> Vec<Credential> {
        self.settings
            .agent_auth
            .as_deref()
            .map(crate::agent_auth::credentials_in)
            .unwrap_or_default()
    }

    fn add(&self, sandbox: &str, rule: &RuleSpec) -> Result<String> {
        Ok(self.client.add_rule(sandbox, rule)?)
    }

    /// Take an endpoint out of every rule of one decision on this sandbox that
    /// names it, and put back what else those rules named.
    fn withdraw_from(&self, sandbox: &str, endpoint: &str, decision: Decision) -> Result<()> {
        for rule in self
            .client
            .rules(sandbox)?
            .iter()
            .filter(|r| r.is_scoped() && r.is_network() && r.decision == decision)
            .filter(|r| {
                r.resources
                    .iter()
                    .any(|x| policy::host_matches(x, endpoint))
            })
        {
            self.client.remove_rule(sandbox, &rule.id)?;
            let rest: Vec<String> = rule
                .resources
                .iter()
                .filter(|x| !policy::host_matches(x, endpoint))
                .cloned()
                .collect();
            if !rest.is_empty() {
                self.add(
                    sandbox,
                    &RuleSpec {
                        decision: rule.decision,
                        resources: rest,
                        methods: rule.methods.clone(),
                        path: rule.http_targets.first().map(|t| t.path.clone()),
                        query: rule
                            .http_targets
                            .first()
                            .map(|t| {
                                t.query
                                    .iter()
                                    .map(|q| (q.name.clone(), q.value_pattern.clone()))
                                    .collect()
                            })
                            .unwrap_or_default(),
                    },
                )?;
            }
        }
        Ok(())
    }

    /// Apply the global allow and block lists to a sandbox that has just been
    /// made.
    ///
    /// A failed *block* fails the create. The two directions are not symmetric
    /// and pretending they are would be the worst kind of bug this tool can
    /// have: an allow that did not land leaves a session that cannot reach
    /// something, which the events pane will say out loud the moment the agent
    /// tries; a block that did not land leaves a session that *can* reach
    /// something the user asked to be unreachable, and nothing will ever
    /// mention it again. So the first is a warning and the second is fatal.
    fn impose_lists(&self, sandbox: &str, warnings: &mut Vec<String>) -> Result<()> {
        let lists = match endpoints::Lists::load() {
            Ok(l) => l,
            // An unreadable list is not a reason to refuse to create a session,
            // but it is a reason to say so: the session will not have the rules
            // its owner thinks every session has.
            Err(e) => {
                warnings.push(format!(
                    "could not read the global endpoint lists, so none were applied: {e}"
                ));
                return Ok(());
            }
        };
        for rule in &lists.rules() {
            // A deny is refused beside an allow naming exactly the same thing,
            // which is what blocking an endpoint the template opens is, so the
            // template's allows of it go first.
            let landed = match rule.decision {
                Decision::Deny => rule
                    .resources
                    .iter()
                    .try_for_each(|e| self.withdraw_from(sandbox, e, Decision::Allow))
                    .and_then(|()| self.add(sandbox, rule)),
                Decision::Allow => self.add(sandbox, rule),
            };
            let Err(e) = landed else {
                continue;
            };
            let what = rule.resources.join(", ");
            if rule.decision == Decision::Deny {
                return Err(Error::Local(format!(
                    "the global block list could not be applied, so {what} would have been \
                     reachable: {e}"
                )));
            }
            warnings.push(format!(
                "the global allow list could not be applied, so {what} is not reachable: {e}"
            ));
        }
        Ok(())
    }
}

/// The network rules in force on a sandbox, as the policy pane reads them.
///
/// Without the runtime's fallback, which a sandbox's listing has carried since
/// v0.51 as a global deny of `**`: the pane takes a deny of a whole host to
/// outrank every allow, so with it there every host would read as refused.
/// What it stands for, that nothing gets out unless a rule allows it, is what
/// `hurad doctor` checks the runtime for.
fn session_rules(rules: &[Rule]) -> Vec<policy::Rule> {
    rules
        .iter()
        .filter(|r| r.is_network() && !r.is_fallback())
        .filter(|r| r.status.is_empty() || r.status == "active")
        .map(rule_of)
        .collect()
}

/// A runtime rule as the policy pane reads it.
fn rule_of(r: &Rule) -> policy::Rule {
    policy::Rule {
        id: r.id.clone(),
        allow: r.decision == Decision::Allow,
        hosts: r.resources.clone(),
        methods: r.methods.iter().map(|m| m.to_ascii_uppercase()).collect(),
        path: r.http_targets.first().map(|t| t.path.clone()),
        global: !r.is_scoped(),
        watch: r
            .http_targets
            .iter()
            .any(|t| t.query.iter().any(|q| q.name == endpoints::WATCH)),
    }
}

fn live_status(s: &Status) -> store::Status {
    match s {
        Status::Running => store::Status::Running,
        Status::Stopped => store::Status::Stopped,
        Status::Other(o) => store::Status::Other(o.clone()),
    }
}

/// This program, as a path a child process can run.
///
/// On Linux that is `/proc/<pid>/exe` rather than [`std::env::current_exe`].
/// An update renames a new binary over the old one, and a server already
/// running carries on as the old inode, so from then on `current_exe` reads
/// `~/.local/bin/hurad (deleted)`, a path that does not exist. Measured: every
/// forward started after a `hurad update` failed with `sh: line 2:
/// .../hurad (deleted): No such file or directory`, which a chat shows as its
/// forward having stopped, until the server was restarted. The link under
/// `/proc` opens the inode this process is running whether or not anything
/// still names it, so the relay is also the same version as the server that
/// reads what it says. It is this process's pid and not `self`, because the
/// guard shell is the process that resolves it.
///
/// Elsewhere it is [`crate::update::running_binary`], which on Windows follows
/// a binary an update moved aside, for the same reason.
fn this_program() -> std::io::Result<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let link = std::path::PathBuf::from(format!("/proc/{}/exe", std::process::id()));
        if link.exists() {
            return Ok(link);
        }
    }
    crate::update::running_binary()
}

impl Backend for Sandboxed {
    fn kind(&self) -> session::Kind {
        session::Kind::Sandbox
    }

    fn paths(&self, _session: &Session) -> Paths {
        Paths::in_sandbox()
    }

    fn hura_agent(&self, _session: &Session) -> String {
        crate::chat::sandbox_host_command()
    }

    fn exec(&self, session: &Session, argv: &[&str]) -> Result<ExecOutput> {
        Ok(exec_output(self.client.exec(&session.sandbox, argv)?))
    }

    fn exec_stdin(&self, session: &Session, argv: &[&str], input: &[u8]) -> Result<ExecOutput> {
        Ok(exec_output(self.client.exec_stdin(
            &session.sandbox,
            argv,
            input,
        )?))
    }

    fn interactive_argv(&self, session: &Session, argv: &[&str]) -> Result<Vec<String>> {
        Ok(self.client.interactive_argv(&session.sandbox, argv))
    }

    /// A relay run by `hurad` itself: the runtime publishes only ports bound
    /// beyond the sandbox's loopback, and what is worth previewing is usually
    /// bound to it. See `hurad relay`.
    fn forward_argv(
        &self,
        session: &Session,
        port: u16,
        host: crate::ports::Loopback,
    ) -> Result<Vec<String>> {
        let me = this_program()
            .map_err(|e| Error::Local(format!("could not find this program to relay with: {e}")))?;
        Ok(vec![
            me.display().to_string(),
            "relay".to_string(),
            session.sandbox.clone(),
            port.to_string(),
            host.address().to_string(),
        ])
    }

    /// The image sets the locale, and the runtime passes the image's
    /// environment through to an exec, but this is still said outright: a tmux
    /// client that does not believe it is on a UTF-8 terminal draws box rules
    /// with the DEC line-drawing set and replaces every character it cannot map
    /// with `_`, which turned Claude Code's banner and its `⏸` and `❯` glyphs
    /// into underscores once already. `-u` says "this terminal is UTF-8"
    /// whatever the environment, and `COLORTERM` is how the agent decides it
    /// may use 24-bit colour.
    fn tmux(&self) -> &'static str {
        "LANG=C.UTF-8 LC_ALL=C.UTF-8 COLORTERM=truecolor tmux -u -f /etc/tmux.conf"
    }

    /// One sandbox, one namespace: `shell-1` here cannot collide with anything,
    /// because nothing else runs in this filesystem.
    fn shell_prefix(&self, _session: &Session) -> String {
        "shell-".to_string()
    }

    fn place(&self, session: &mut Session, draft: &Draft) -> Result<()> {
        // Resolved before anything is created, so a typo in the policy fails
        // before a sandbox exists rather than after.
        let resolved = policy::resolve(&draft.policy).map_err(Error::local)?;
        session.policy = Some(resolved.label);
        let chosen = self.chosen(draft, &session.sandbox)?;
        // The default account, when that is what the session got, said on
        // its record like a credential it was given by name: which account a
        // session runs on is decided now, and worth being able to read later.
        for (c, _) in &chosen {
            if !session.providers.contains(&c.name) {
                session.providers.push(c.name.clone());
            }
        }
        let kinds = crate::session::agent_provider_types(&session.agent);
        session.account = chosen
            .iter()
            .find(|(c, _)| kinds.contains(&c.kind.name()))
            .map(|(c, _)| c.name.clone());

        self.client.create(&CreateOpts {
            name: session.sandbox.clone(),
            // The base image for a session with no toolchain, and the variant
            // carrying exactly the ones asked for otherwise, as `ops::create`
            // was told it by whoever made it ready. Not built here, for the
            // reason the base image is not: see `ops::create` on docker's output.
            template: draft
                .image
                .clone()
                .unwrap_or_else(|| crate::session::IMAGE.to_string()),
            cpus: self.settings.cpus,
            memory: self.settings.memory.clone(),
            env: chosen
                .iter()
                .flat_map(|(_, grant)| grant.env.iter().cloned())
                .chain(crate::credentials::docker_auth_config(
                    chosen.iter().map(|(_, grant)| grant),
                ))
                .collect(),
        })?;
        // Without this the runtime stops the sandbox thirty seconds after the
        // last exec disconnects, and the agent in it with it.
        self.client.detach(&session.sandbox)?;
        for (c, grant) in &chosen {
            for secret in &grant.secrets {
                let refused = |e: String| {
                    Error::Local(format!(
                        "the `{}` credential could not be given to the sandbox: {e}",
                        c.name
                    ))
                };
                let secret = sbx_client::SecretSpec {
                    source: crate::credentials::for_this_host(&secret.source).map_err(refused)?,
                    ..secret.clone()
                };
                self.client
                    .add_secret(&secret)
                    .map_err(|e| refused(e.to_string()))?;
            }
        }
        Ok(())
    }

    fn configure(
        &self,
        session: &Session,
        draft: &Draft,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        // The template first, then everything layered on it. Nothing runs in
        // the sandbox until the seeder, so the window before these land is
        // empty.
        let resolved = policy::resolve(&draft.policy).map_err(Error::local)?;
        for rule in &resolved.rules {
            self.add(&session.sandbox, rule).map_err(|e| {
                Error::Local(format!(
                    "the {} policy could not be applied ({}): {e}",
                    resolved.label,
                    rule.resources.join(", ")
                ))
            })?;
        }
        self.impose_lists(&session.sandbox, warnings)?;
        if crate::session::is_codex(&session.agent)
            && let Some(rule) = crate::codex::model_rule(&resolved.rules)
        {
            self.add(&session.sandbox, &rule)
                .map_err(|e| Error::Local(format!("OpenAI could not be opened for Codex: {e}")))?;
        }
        for rule in mcp::rules(&session.mcp) {
            if let Err(e) = self.add(&session.sandbox, &rule) {
                warnings.push(format!(
                    "the mcp endpoints could not be opened, so the agent will report {} \
                     unreachable: {e}",
                    session
                        .mcp
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        for rule in toolchain::rules(&draft.toolchains) {
            if let Err(e) = self.add(&session.sandbox, &rule) {
                warnings.push(format!(
                    "the toolchain registries could not be opened, so {} is not \
                     reachable and a restore will be denied: {e}",
                    rule.resources.join(", ")
                ));
            }
        }
        Ok(())
    }

    fn fetch_script(&self, session: &Session) -> String {
        seed::clone_and_branch(session, &self.paths(session))
    }

    fn tear_down(&self, name: &str, session: Option<&Session>) -> Result<Torn> {
        // Through the cache with a fall back to the naming convention, so a
        // session the cache has lost is still removable, which is what the
        // convention is for. The sandbox's rules and secrets go with it.
        let sandbox = session
            .map(|s| s.sandbox.clone())
            .unwrap_or_else(|| session::sandbox_name(name));
        match self.client.remove(&sandbox) {
            Ok(()) => Ok(Torn::Removed),
            // The desired end state rather than a failure: that is the case for
            // a session left behind by a create that died before the sandbox
            // existed, and refusing to remove the record would make it
            // permanent.
            Err(SbxError::NotFound(_)) => Ok(Torn::RecordOnly),
            Err(e) => Err(e.into()),
        }
    }

    /// The sandbox is stopped, which ends everything in it and frees its
    /// memory; its disk, and so the work and the agent's transcripts, stays.
    /// The boot marker is on a tmpfs, so the next boot brings the agent back.
    fn hibernate(&self, session: &Session) -> Result<()> {
        match self.client.stop(&session.sandbox) {
            // Gone already holds nothing either.
            Ok(()) | Err(SbxError::NotFound(_)) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Detaching is `run -d`, which starts a stopped sandbox as well as
    /// keeping it running: what a create does, for the same reason.
    fn wake(&self, session: &Session) -> Result<()> {
        self.client.detach(&session.sandbox)?;
        Ok(())
    }

    fn live(&self, cached: Vec<Session>) -> Result<store::Reconciliation> {
        let listed = match self.client.list() {
            Ok(listed) => listed,
            // No runtime installed at all, on a server that makes worktree
            // sessions and has no sandbox ones: there is nothing here to
            // reconcile, and refusing would hide the worktrees with it. A
            // Windows machine without the Windows Hypervisor Platform is one.
            // With sandboxes cached it is still an error, since a runtime gone
            // missing is no proof that they have.
            Err(SbxError::Spawn { ref source, .. })
                if source.kind() == std::io::ErrorKind::NotFound
                    && cached.is_empty()
                    && self.settings.worktrees =>
            {
                Vec::new()
            }
            Err(e) => return Err(e.into()),
        };
        let live: Vec<store::Live> = listed
            .iter()
            .filter_map(|sb| {
                let owner = session::session_of(&sb.name)?;
                Some(store::Live {
                    sandbox: sb.name.clone(),
                    session: Some(owner.to_string()),
                    status: live_status(&sb.status),
                })
            })
            .collect();
        Ok(store::reconcile(cached, &live, &removed::names()))
    }

    fn read_meta(&self, name: &str) -> Result<Session> {
        let out = self
            .client
            .exec(&session::sandbox_name(name), &seed::READ_META)?;
        seed::parse_meta(&exec_output(out)).map_err(|e| Error::Local(e.to_string()))
    }

    fn rules(&self, session: &Session) -> Result<Vec<policy::Rule>> {
        Ok(session_rules(&self.client.rules(&session.sandbox)?))
    }

    fn add_rules(&self, session: &Session, rules: &[RuleSpec]) -> Result<()> {
        for rule in rules {
            self.add(&session.sandbox, rule)?;
        }
        Ok(())
    }

    fn remove_rule(&self, session: &Session, id: &str) -> Result<()> {
        Ok(self.client.remove_rule(&session.sandbox, id)?)
    }

    fn withdraw(&self, session: &Session, endpoint: &str, allow: bool) -> Result<()> {
        let decision = if allow {
            Decision::Allow
        } else {
            Decision::Deny
        };
        self.withdraw_from(&session.sandbox, endpoint, decision)
    }

    fn events(&self, session: &Session) -> Result<Vec<Event>> {
        let log = self.client.log(&session.sandbox)?;
        // Only what names the requests; the log alone is still the feed.
        let approvals = self.client.approvals(&session.sandbox).unwrap_or_default();
        Ok(events::from_sbx(&log, &approvals))
    }

    fn providers(&self) -> Result<Vec<ProviderChoice>> {
        // Each agent's default account: Claude's and Codex's.
        let defaults: Vec<String> = self
            .settings
            .agent_auth
            .as_deref()
            .map(|dir| {
                crate::agent_auth::AGENTS
                    .iter()
                    .filter_map(|agent| crate::agent_auth::default_in(dir, agent))
                    .map(|c| c.name)
                    .collect()
            })
            .unwrap_or_default();
        Ok(self
            .settings
            .credentials
            .iter()
            .chain(&self.accounts())
            .map(|c| ProviderChoice {
                name: c.name.clone(),
                kind: c.kind.name().to_string(),
                default: defaults.contains(&c.name),
                host: c.github_host().map(str::to_string),
            })
            .collect())
    }

    fn health(&self) -> Check {
        match self.client.version() {
            Ok(v) => match v.server {
                Some(server) if server.state == "running" => Check::ok(
                    "sbx",
                    format!("{} (daemon {})", v.client.version, server.version),
                ),
                _ => Check::fail(
                    "sbx",
                    format!(
                        "{} is installed but its daemon is not running",
                        v.client.version
                    ),
                    if cfg!(target_os = "linux") {
                        "systemctl --user enable --now sbx-daemon, or `sbx daemon start -d`"
                    } else {
                        "`sbx daemon start -d`"
                    },
                ),
            },
            Err(SbxError::Spawn { .. }) => Check::fail(
                "sbx",
                "Docker Sandboxes is not installed",
                if cfg!(windows) {
                    "`winget install Docker.sbx` (it needs the Windows Hypervisor Platform \
                     feature), then `sbx login`"
                } else {
                    "install the release tarball from https://github.com/docker/sbx-releases \
                     (its install.sh puts sbx in ~/.docker/sbx/bin), then `sbx login`"
                },
            ),
            Err(e) => Check::fail("sbx", e.to_string(), "sbx diagnose"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A worktree server with no sandbox runtime installed lists its
    /// worktrees rather than failing on the runtime, and only then.
    #[test]
    fn a_worktree_server_with_no_runtime_installed_lists_nothing() {
        let missing = || -> Box<dyn Sbx> {
            Box::new(sbx_client::CliClient::new().with_bin("hura-test-no-such-sbx"))
        };
        let worktrees = Settings {
            worktrees: true,
            ..Settings::default()
        };
        let on = Sandboxed::new(missing(), worktrees.clone());
        assert!(on.live(Vec::new()).unwrap().sessions.is_empty());
        // A server that makes no worktrees still says the runtime is missing,
        assert!(
            Sandboxed::new(missing(), Settings::default())
                .live(Vec::new())
                .is_err()
        );
        // and so does one with sandbox sessions cached, whose sandboxes may
        // well still be there.
        let cached = vec![Session::new("x".into(), "r".into(), "t".into())];
        assert!(on.live(cached).is_err());
    }

    use sbx_client::{
        CustomSecret, HttpTarget, PolicyLog, Port, QueryMatch, Result as SbxResult, Sandbox,
        SecretSpec, Template, Version,
    };

    use super::*;

    /// A runtime that keeps rules in memory and records the rest of what it
    /// is asked, so the translation from the callers' terms can be read back.
    #[derive(Default)]
    struct Fake {
        rules: RefCell<Vec<Rule>>,
        next: RefCell<u32>,
        calls: RefCell<Vec<String>>,
        /// The variables the last sandbox was made with.
        env: RefCell<Vec<(String, String)>>,
    }

    impl Fake {
        fn added(&self) -> Vec<(Vec<String>, Vec<String>, Option<String>)> {
            self.rules
                .borrow()
                .iter()
                .map(|r| {
                    (
                        r.resources.clone(),
                        r.methods.clone(),
                        r.http_targets.first().map(|t| t.path.clone()),
                    )
                })
                .collect()
        }
    }

    /// Shared, so a test can read the fake back after handing it to the
    /// backend.
    struct Shared(Rc<Fake>);

    impl Sbx for Shared {
        fn version(&self) -> SbxResult<Version> {
            unreachable!()
        }
        fn create(&self, opts: &CreateOpts) -> SbxResult<()> {
            self.0
                .calls
                .borrow_mut()
                .push(format!("create {}", opts.name));
            *self.0.env.borrow_mut() = opts.env.clone();
            Ok(())
        }
        fn detach(&self, name: &str) -> SbxResult<()> {
            self.0.calls.borrow_mut().push(format!("detach {name}"));
            Ok(())
        }
        fn list(&self) -> SbxResult<Vec<Sandbox>> {
            unreachable!()
        }
        fn exec(&self, _: &str, _: &[&str]) -> SbxResult<sbx_client::ExecOutput> {
            unreachable!()
        }
        fn exec_stdin(&self, _: &str, _: &[&str], _: &[u8]) -> SbxResult<sbx_client::ExecOutput> {
            unreachable!()
        }
        fn interactive_argv(&self, _: &str, _: &[&str]) -> Vec<String> {
            unreachable!()
        }
        fn remove(&self, _: &str) -> SbxResult<()> {
            unreachable!()
        }
        fn stop(&self, name: &str) -> SbxResult<()> {
            self.0.calls.borrow_mut().push(format!("stop {name}"));
            Ok(())
        }
        fn rules(&self, _: &str) -> SbxResult<Vec<Rule>> {
            Ok(self.0.rules.borrow().clone())
        }
        fn add_rule(&self, sandbox: &str, spec: &RuleSpec) -> SbxResult<String> {
            let mut n = self.0.next.borrow_mut();
            *n += 1;
            let id = format!("r{n}");
            let http = !spec.methods.is_empty();
            self.0.rules.borrow_mut().push(Rule {
                id: id.clone(),
                scope: format!("sandbox:{sandbox}"),
                resource_type: if http { "http" } else { "network" }.into(),
                decision: spec.decision,
                resources: spec.resources.clone(),
                origin: "scoped".into(),
                status: "active".into(),
                editable: true,
                methods: spec.methods.clone(),
                http_targets: spec
                    .path
                    .iter()
                    .map(|p| HttpTarget {
                        host: spec.resources[0].clone(),
                        path: p.clone(),
                        query: spec
                            .query
                            .iter()
                            .map(|(name, value)| QueryMatch {
                                name: name.clone(),
                                value_pattern: value.clone(),
                            })
                            .collect(),
                    })
                    .collect(),
            });
            Ok(id)
        }
        fn remove_rule(&self, _: &str, id: &str) -> SbxResult<()> {
            self.0.rules.borrow_mut().retain(|r| r.id != id);
            Ok(())
        }
        fn log(&self, _: &str) -> SbxResult<PolicyLog> {
            unreachable!()
        }
        fn ports(&self, _: &str) -> SbxResult<Vec<Port>> {
            unreachable!()
        }
        fn publish(&self, _: &str, _: u16) -> SbxResult<Port> {
            unreachable!()
        }
        fn unpublish(&self, _: &str, _: &Port) -> SbxResult<()> {
            unreachable!()
        }
        fn secrets(&self) -> SbxResult<Vec<CustomSecret>> {
            unreachable!()
        }
        fn add_secret(&self, spec: &SecretSpec) -> SbxResult<String> {
            self.0
                .calls
                .borrow_mut()
                .push(format!("secret {} {}", spec.sandbox, spec.env));
            Ok(spec.placeholder.clone().unwrap_or_default())
        }
        fn remove_secret(&self, _: Option<&str>, _: &str) -> SbxResult<()> {
            unreachable!()
        }
        fn templates(&self) -> SbxResult<Vec<Template>> {
            unreachable!()
        }
        fn load_template(&self, _: &std::path::Path) -> SbxResult<()> {
            unreachable!()
        }

        fn remove_template(&self, _: &str) -> SbxResult<()> {
            unreachable!()
        }
    }

    fn backend(settings: Settings) -> (Sandboxed, Rc<Fake>) {
        let fake = Rc::new(Fake::default());
        (
            Sandboxed::new(Box::new(Shared(fake.clone())), settings),
            fake,
        )
    }

    fn draft(providers: &[&str]) -> Draft {
        Draft {
            name: "a".into(),
            title: None,
            branch: None,
            ticket: None,
            pull: None,
            project: None,
            repo: "https://example.com/r.git".into(),
            task: "t".into(),
            base: None,
            policy: "feature-work".into(),
            providers: providers.iter().map(|p| (*p).to_string()).collect(),
            skills: Vec::new(),
            mcp: Vec::new(),
            toolchains: Vec::new(),
            image: None,
            start: false,
            interface: crate::chat::Interface::Terminal,
            worktree: false,
            model: None,
            agent: String::new(),
            files: Vec::new(),
        }
    }

    /// What v0.54 lists for a sandbox, its fallback included, reads as what
    /// the sandbox may reach: the host it allows is open, and the fallback is
    /// not a deny of everything.
    #[test]
    fn the_runtimes_fallback_is_not_read_as_a_deny_of_everything() {
        #[derive(serde::Deserialize)]
        struct Listing {
            rules: Vec<Rule>,
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../sbx-client/tests/fixtures/v0.54/policy-ls.json"
        );
        let listing: Listing =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(listing.rules.iter().any(Rule::is_fallback));

        let rules = session_rules(&listing.rules);
        assert!(rules.iter().all(|r| !r.global), "{rules:?}");
        let view = policy::View::of(rules, None, &endpoints::Lists::default());
        assert!(view.opens("example.com:443"));
        assert!(!view.denies("example.com:443"));
        assert!(!view.opens("github.com:443"));
        assert!(!view.denies("github.com:443"));
        assert_eq!(view.watching.len(), 1);
    }

    /// A withdrawal takes the endpoint out of the rules naming it and keeps
    /// the rest of what they named, and adds no deny: a later widen has to be
    /// able to open the endpoint again.
    #[test]
    fn a_withdrawn_endpoint_leaves_the_rest_of_its_rule() {
        let (b, fake) = backend(Settings::default());
        for rule in policy::resolve("feature-work").unwrap().rules {
            b.add("hura-a", &rule).unwrap();
        }
        b.withdraw_from("hura-a", "platform.claude.com:443", Decision::Allow)
            .unwrap();
        let now = fake.added();
        assert!(now.iter().any(|(r, _, _)| r == &["api.anthropic.com:443"]));
        assert!(
            !now.iter()
                .any(|(r, _, _)| r.iter().any(|h| h.starts_with("platform.")))
        );
        assert!(
            fake.rules
                .borrow()
                .iter()
                .all(|r| r.decision == Decision::Allow)
        );
    }

    /// A watch is an allow that opens nothing, kept apart from the rules the
    /// pane lists, and goes once the whole host is allowed.
    #[test]
    fn a_watched_host_is_read_request_by_request_until_it_is_open() {
        let (b, fake) = backend(Settings::default());
        let s = crate::session::Session::new("a".into(), "r".into(), "t".into());

        let view = crate::ops::watch(&b, &s, "example.com:443").unwrap();
        assert_eq!(view.watching.len(), 1);
        assert_eq!(view.watching[0].host, "example.com:443");
        assert!(
            !view.opens("example.com:443"),
            "a watch lets nothing through"
        );
        assert!(view.rules.is_empty());
        let rule = fake.rules.borrow()[0].clone();
        let query = &rule.http_targets[0].query[0];
        assert_eq!(query.name, endpoints::WATCH);
        assert_eq!(query.value_pattern.len(), 24, "random, so nothing sends it");

        // Asked twice, it is still one.
        crate::ops::watch(&b, &s, "example.com:443").unwrap();
        assert_eq!(fake.rules.borrow().len(), 1);

        // Some paths leave it, since the rest are still refused.
        let routes = [endpoints::Route::checked("GET", "/a/**").unwrap()];
        let view = crate::ops::allow(&b, &s, "example.com:443", &routes, false).unwrap();
        assert_eq!(view.watching.len(), 1);

        let view = crate::ops::allow(&b, &s, "example.com:443", &[], false).unwrap();
        assert!(view.watching.is_empty());
        assert!(view.opens_whole("example.com:443"));
    }

    #[test]
    fn the_pane_reads_the_rules_on_the_sandbox() {
        let (b, fake) = backend(Settings::default());
        for rule in policy::resolve("feature-work").unwrap().rules {
            b.add("hura-a", &rule).unwrap();
        }
        let rules: Vec<policy::Rule> = fake.rules.borrow().iter().map(rule_of).collect();
        let push = rules
            .iter()
            .find(|r| {
                r.path.as_deref() == Some("/**/git-receive-pack") && r.names("github.com:443")
            })
            .expect("the push rule");
        assert_eq!(push.methods, ["POST"]);
        assert!(push.allow && !push.global);
        let api = rules
            .iter()
            .find(|r| r.names("api.anthropic.com:443"))
            .unwrap();
        assert!(api.whole());
    }

    /// Asleep is a stopped sandbox; awake again is one started detached, as
    /// a new one is, or it would stop itself thirty seconds later.
    #[test]
    fn a_sleeping_sandbox_is_stopped_and_woken_detached() {
        let (b, fake) = backend(Settings::default());
        let s = Session::new("a".into(), "https://example.com/r.git".into(), "t".into());
        b.hibernate(&s).unwrap();
        b.wake(&s).unwrap();
        assert_eq!(*fake.calls.borrow(), ["stop hura-a", "detach hura-a"]);
    }

    #[test]
    fn a_session_is_made_detached_with_the_credentials_it_asked_for() {
        let cred = |name: &str, kind| {
            Credential::value(
                name,
                kind,
                crate::credentials::Source::Command("true".into()),
            )
        };
        let settings = Settings {
            credentials: vec![
                cred("claude", crate::credentials::Kind::ClaudeOauth),
                cred("ado", crate::credentials::Kind::AzureDevOpsPat),
            ],
            ..Default::default()
        };
        let (b, fake) = backend(settings);
        let mut s = Session::new("a".into(), "https://example.com/r.git".into(), "t".into());
        b.place(&mut s, &draft(&["claude"])).unwrap();
        assert_eq!(s.policy.as_deref(), Some("feature-work"));
        assert_eq!(
            *fake.calls.borrow(),
            [
                "create hura-a",
                "detach hura-a",
                "secret hura-a CLAUDE_CODE_OAUTH_TOKEN"
            ]
        );
        assert!(
            b.place(&mut s, &draft(&["nope"])).is_err(),
            "an unknown credential is refused"
        );
    }

    /// A signed-in account is a credential like the config file's: offered
    /// in the list, given by name, and refused by name when it is not there.
    /// A session given none of Claude's gets the default account, which its
    /// record then names.
    #[test]
    fn accounts_are_credentials_and_the_default_is_the_fallback() {
        let dir = std::env::temp_dir().join(format!("hura-accounts-{}", std::process::id()));
        for label in ["personal", "work"] {
            crate::state::write_private(
                &dir.join("claude").join(label),
                "sk-ant-oat01-abcdefghijklmnopqrstuvwxyz0123456789",
            )
            .unwrap();
        }
        crate::state::write_private(&dir.join("claude/.default"), "work").unwrap();
        let cmd = |name: &str, kind| {
            Credential::value(
                name,
                kind,
                crate::credentials::Source::Command("true".into()),
            )
        };
        let settings = Settings {
            credentials: vec![
                cmd("claude", crate::credentials::Kind::ClaudeOauth),
                cmd("ado", crate::credentials::Kind::AzureDevOpsPat),
            ],
            agent_auth: Some(dir.clone()),
            ..Default::default()
        };
        let (b, fake) = backend(settings);

        let offered: Vec<(String, bool)> = b
            .providers()
            .unwrap()
            .into_iter()
            .map(|p| (p.name, p.default))
            .collect();
        assert_eq!(
            offered,
            [
                ("claude".into(), false),
                ("ado".into(), false),
                ("claude:personal".into(), false),
                ("claude:work".into(), true),
            ]
        );

        let mut s = Session::new("a".into(), "https://example.com/r.git".into(), "t".into());
        s.providers = vec!["ado".into()];
        let mut d = draft(&["ado"]);
        b.place(&mut s, &d).unwrap();
        assert_eq!(
            *fake.calls.borrow(),
            [
                "create hura-a",
                "detach hura-a",
                "secret hura-a AZURE_DEVOPS_PAT",
                "secret hura-a CLAUDE_CODE_OAUTH_TOKEN",
            ]
        );
        assert_eq!(
            s.providers,
            ["ado", "claude:work"],
            "the default, on the record"
        );

        for picked in ["claude:personal", "claude"] {
            fake.calls.borrow_mut().clear();
            let mut s = Session::new("a".into(), "https://example.com/r.git".into(), "t".into());
            d.providers = vec![picked.into()];
            s.providers = d.providers.clone();
            b.place(&mut s, &d).unwrap();
            assert_eq!(
                fake.calls.borrow().len(),
                3,
                "{picked} alone: {:?}",
                fake.calls.borrow()
            );
            assert_eq!(s.providers, [picked]);
            assert_eq!(s.account.as_deref(), Some(picked));
        }

        let e = b
            .place(&mut s, &draft(&["claude:client"]))
            .unwrap_err()
            .to_string();
        assert!(e.contains("no claude account called `client`"), "{e}");

        std::fs::remove_dir_all(&dir).unwrap();
        fake.calls.borrow_mut().clear();
        b.place(&mut s, &draft(&[])).unwrap();
        assert_eq!(*fake.calls.borrow(), ["create hura-a", "detach hura-a"]);
    }

    /// Every registry login goes in one `DOCKER_AUTH_CONFIG`, beside each
    /// registry's own placeholder; two logins to one registry are refused,
    /// since Docker would keep only one of them.
    #[test]
    fn registry_logins_are_one_variable_and_one_per_registry() {
        use crate::credentials::{Delivery, Kind, Source};
        let registry = |name: &str, registry: &str| Credential {
            name: name.into(),
            kind: Kind::DockerRegistry,
            delivery: Delivery::Registry {
                source: Source::Command("true".into()),
                registry: registry.into(),
                username: "u".into(),
                hosts: vec![registry.into()],
            },
            refresh: None,
        };
        let settings = Settings {
            credentials: vec![
                registry("one", "one.example.io"),
                registry("two", "two.example.io"),
                registry("again", "one.example.io"),
            ],
            ..Default::default()
        };
        let (b, fake) = backend(settings);
        let mut s = Session::new("a".into(), "https://example.com/r.git".into(), "t".into());
        b.place(&mut s, &draft(&["one", "two"])).unwrap();
        let env = fake.env.borrow().clone();
        let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            names,
            [
                "HURA_DOCKER_REGISTRY_ONE_EXAMPLE_IO",
                "HURA_DOCKER_REGISTRY_TWO_EXAMPLE_IO",
                "DOCKER_AUTH_CONFIG",
            ]
        );
        let json: serde_json::Value = serde_json::from_str(&env[2].1).unwrap();
        assert_eq!(json["auths"]["one.example.io"]["auth"], env[0].1.as_str());
        assert_eq!(json["auths"]["two.example.io"]["auth"], env[1].1.as_str());

        let e = b
            .place(&mut s, &draft(&["one", "again"]))
            .unwrap_err()
            .to_string();
        assert!(e.contains("both log in to one.example.io"), "{e}");
    }

    /// A forward is this program run again, by a server that has usually been
    /// up for days, and an update renames a new binary over it in that time.
    /// So this runs a copy of the test binary that deletes its own file and
    /// then runs what [`this_program`] names through `sh`, as the forward's
    /// guard does. With `current_exe` that was `.../hurad (deleted)`, and `sh`
    /// could not find it.
    #[test]
    #[cfg(target_os = "linux")]
    fn this_program_still_runs_after_its_file_is_replaced() {
        const COPY: &str = "HURA_TEST_REPLACED_COPY";
        if std::env::var_os(COPY).is_some() {
            std::fs::remove_file(std::env::current_exe().unwrap()).unwrap();
            let me = this_program().unwrap();
            let out = crate::host::sh()
                .args(["-c", r#""$@" --list"#, "sh"])
                .arg(&me)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{} would not run: {}",
                me.display(),
                String::from_utf8_lossy(&out.stderr)
            );
            return;
        }

        let dir = std::env::temp_dir().join(format!("hura-replaced-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("hurad");
        std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
        let name = concat!(
            module_path!(),
            "::this_program_still_runs_after_its_file_is_replaced"
        );
        let name = name.split_once("::").unwrap().1;
        // Just written, so another test's fork can still hold it open for
        // writing for a moment: ETXTBSY, as `update::version_of` waits out.
        let mut busy = 0;
        let out = loop {
            match std::process::Command::new(&copy)
                .args(["--exact", name, "--nocapture"])
                .env(COPY, "1")
                .output()
            {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && busy < 50 => {
                    busy += 1;
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                other => break other.unwrap(),
            }
        };
        let _ = std::fs::remove_dir_all(&dir);

        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{said}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // A filter that matches nothing passes too.
        assert!(said.contains("1 passed"), "the copy ran no test: {said}");
    }
}
