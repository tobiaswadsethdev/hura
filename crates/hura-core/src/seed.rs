//! Preparing a fresh sandbox: clone the repo, cut the work branch, write the
//! metadata record that makes the sandbox self-describing, and start the agent.
//!
//! **All of it runs inside the sandbox, detached from the command that asks for
//! it.** It used to run as one long `exec`, which meant the clone was a child of
//! the host process: quitting the TUI mid-clone -- and the create thread is
//! detached, so quitting is enough -- killed it and left a sandbox holding 69MB
//! of a 238MB repository, no `HEAD`, and a record that still said `seeding`.
//! Nothing in the policy log, because nothing failed; the client simply went
//! away.
//!
//! Now the host writes a script into the sandbox, starts it with `setsid`, and
//! watches [`SEED_STATE_PATH`]. The seeder finishes whatever happens to the tool
//! that started it, which is the same principle as the agent's own tmux session,
//! and the record is caught up either by the watcher or by the repair pass in
//! [`crate::ops::refresh_with`] the next time anything runs.

use crate::backend::{Backend, Paths};
use crate::forge;
use crate::session::{META_PATH, Session};

/// Quote a value for safe interpolation into a `sh -c` script.
///
/// Everything interpolated below is attacker-influenced in the general case (a
/// repo URL or task string can contain anything), so nothing is pasted raw.
pub fn sh_quote(s: &str) -> String {
    // Close the quote, emit an escaped quote, reopen: the standard POSIX trick,
    // since single quotes cannot be escaped inside single quotes.
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Git identity for commits made inside the sandbox, taken from the host so
/// commits are attributed to the person running hura rather than to a robot.
fn host_git_identity() -> (String, String) {
    let get = |key: &str| -> Option<String> {
        let out = crate::host::command("git")
            .args(["config", "--get", key])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!v.is_empty()).then_some(v)
    };
    (
        get("user.name").unwrap_or_else(|| "hura".to_string()),
        get("user.email").unwrap_or_else(|| "hura@localhost".to_string()),
    )
}

/// How many times the clone is attempted before the seeding gives up.
///
/// Three because the failure this was made for was a race over in
/// milliseconds, which a second attempt had already missed; the third is for
/// the ordinary flaky network the first two were not.
const CLONE_ATTEMPTS: u32 = 3;
/// How long to wait between attempts. Long enough for a fresh sandbox's network
/// to have settled, short enough not to be felt.
const CLONE_RETRY_SECS: u32 = 2;

/// A partial clone: every commit and tree, but file contents only for the
/// checkout, with older ones fetched the first time something reads them.
///
/// A full clone was most of a seeding's wall time. A 228MB pack from Azure
/// DevOps at about 1.6MB/s is two and a half minutes, and when the server
/// dropped the connection two minutes in, the retry started again from
/// nothing. Without old file contents the same repository is about a third of
/// that. History is all still there, so merge bases, rebases and pushes behave
/// as in a full clone; only `log -p` or `blame` deep in history waits on the
/// network. Not a shallow clone, which cuts off history and breaks exactly
/// those.
///
/// A server that does not support filters ignores it with a warning and sends
/// everything, so this never fails a clone that would have worked. The fetches
/// later on use the credential header the clone persists below.
const CLONE_FILTER: &str = "--filter=blob:none";

/// The clone-and-branch half of seeding, without a shebang or a `set`.
///
/// Idempotent: re-seeding an already-seeded sandbox re-uses the clone and
/// switches to the existing branch instead of failing. Kept separate from
/// [`detached_script`] so the tricky parts -- the credential prelude, the
/// quoting -- have one home.
///
/// The clone is retried, which nothing else in the seeder is, because it is the
/// one step that runs while the sandbox is still brand new, and OpenShell
/// 0.0.110 could deny that first connection for a reason that had nothing to do
/// with the policy:
///
/// ```text
/// DENY NET:OPEN /usr/lib/git-core/git-remote-http(202) -> github.com:443
///   ancestor integrity check failed for /usr/bin/dash:
///   Failed to stat /usr/bin/dash: No such file or directory (os error 2)
/// ```
///
/// Its network rules were granted to a binary *and its ancestry*, and it
/// re-read each ancestor's executable before it allowed the connection. `dash`
/// was in that ancestry, as the `/bin/sh` that [`launch`] starts the seeder
/// with, and the launching shell exits about a tenth of a second after the
/// clone begins, which is roughly when git opens its first connection. Losing
/// that race meant the ancestor's executable could not be read, the connection
/// was denied, and git reported the refused CONNECT as `response 403`. It was
/// transient: the same clone, run again a second later, was allowed. The
/// sandbox runtime's rules are per sandbox, with no ancestry to check, but a
/// race nobody can see should never cost the whole session, so the retry stays.
pub(crate) fn clone_and_branch(session: &Session, paths: &Paths) -> String {
    let (name, email) = host_git_identity();
    if session.is_chat_only() {
        return empty_repository(session, paths, &name, &email);
    }

    let base_branch_arg = match &session.base_branch {
        Some(b) => format!("--branch {} ", sh_quote(b)),
        None => String::new(),
    };

    // A recognised forge contributes two things: the URL with any userinfo
    // stripped, and a credential header. An unrecognised host is not an error
    // -- a public repository on any host still clones -- so both fall back to
    // the URL exactly as given and no header at all.
    let remote = forge::Remote::parse(&session.repo).ok();
    let url = remote
        .as_ref()
        .map_or(session.repo.clone(), |r| r.clone_url.clone());
    let prelude = remote.as_ref().map_or_else(
        // Still has to define everything the script below references, or
        // `set -eu` aborts on the first unset variable.
        || String::from("git_auth=''\nauth_header=''\ngitc() { git \"$@\"; }\n"),
        |r| forge::git_auth_prelude(r.forge),
    );

    format!(
        r#"{prelude}if [ ! -d {repo}/.git ]; then
  attempt=1
  while :; do
    if gitc clone --quiet {filter} {base}-- {url} {repo}; then break; fi
    if [ "$attempt" -ge {tries} ]; then exit 1; fi
    # Whatever the failed attempt left behind is debris -- there was no
    # repository here when this branch was entered -- and git refuses to clone
    # into a directory that is not empty.
    rm -rf {repo}
    echo "clone attempt $attempt failed; retrying in {delay}s" >&2
    attempt=$((attempt + 1))
    sleep {delay}
  done
fi
cd {repo}
git config user.name {gname}
git config user.email {gemail}
# Persist the credential header in the clone, so a later push or fetch needs no
# special casing. Safe: the value is the runtime's placeholder, not the secret,
# and it is meaningless outside this sandbox.
if [ -n "$git_auth" ]; then
  git config "http.extraHeader" "$auth_header"
fi
{switch}
"#,
        prelude = prelude,
        repo = sh_quote(&paths.repo),
        base = base_branch_arg,
        url = sh_quote(&url),
        gname = sh_quote(&name),
        gemail = sh_quote(&email),
        switch = switch_script(session),
        filter = CLONE_FILTER,
        tries = CLONE_ATTEMPTS,
        delay = CLONE_RETRY_SECS,
    )
}

/// A chat's working copy: nothing to clone, so an empty repository instead,
/// with one empty commit on its base and the work branch cut from it.
///
/// A repository rather than a bare directory because everything that looks at
/// a session's working copy -- the diff, the files, the git pane -- reads it
/// through git, and an agent asked to write something down has somewhere to
/// keep it that those all show. Idempotent, as the clone is: a re-seed finds
/// the repository and only switches.
fn empty_repository(session: &Session, paths: &Paths, name: &str, email: &str) -> String {
    let base = session
        .base_branch
        .as_deref()
        .unwrap_or(crate::session::CHAT_ONLY_BASE);
    format!(
        r#"if [ ! -d {repo}/.git ]; then
  mkdir -p {repo}
  git -C {repo} init --quiet
  git -C {repo} symbolic-ref HEAD refs/heads/{base}
  git -C {repo} -c user.name={gname} -c user.email={gemail} commit --quiet --allow-empty -m 'Start'
fi
cd {repo}
git config user.name {gname}
git config user.email {gemail}
{switch}
"#,
        repo = sh_quote(&paths.repo),
        base = sh_quote(base),
        gname = sh_quote(name),
        gemail = sh_quote(email),
        switch = switch_script(session),
    )
}

/// Onto the work branch: a new one from the base, or, for a session started
/// from a pull request, the pull request's own from the remote.
///
/// A pull request's branch is never made here. `git switch <name>` with no
/// local branch of that name checks out the remote's and tracks it, which is
/// what pushing back onto the pull request needs; making a new branch of the
/// same name from the base instead would be a different branch that a push
/// could only replace the pull request's with. So when the remote has no such
/// branch (merged and deleted since, say) the seeding fails and says why.
fn switch_script(session: &Session) -> String {
    let branch = sh_quote(&session.work_branch);
    if session.pull.is_some() {
        format!(
            "git switch --quiet {branch} || {{ printf 'the branch %s is not on the remote; the pull request may have been merged or its branch deleted\\n' {branch} >&2; exit 1; }}"
        )
    } else {
        format!("git switch --quiet -c {branch} 2>/dev/null || git switch --quiet {branch}")
    }
}

/// Shell command that writes the metadata record.
fn meta_write_command(meta_json: &str, paths: &Paths) -> String {
    format!(
        "mkdir -p {dir} && printf '%s' {meta} > {path}",
        dir = sh_quote(&paths.hura),
        meta = sh_quote(meta_json),
        path = sh_quote(&paths.meta()),
    )
}

#[derive(Debug, thiserror::Error)]
pub enum SeedError {
    /// Whatever the session's backend said, such as an unreachable runtime.
    #[error(transparent)]
    Backend(#[from] crate::backend::Error),
    #[error("setting up the sandbox failed: {stderr}")]
    Script { code: i32, stderr: String },
    #[error("sandbox metadata at {META_PATH} is not valid JSON: {0}")]
    BadMeta(#[from] serde_json::Error),
    /// No record in the sandbox at all. Its own variant because it is the one
    /// failure with an innocent explanation -- a sandbox created seconds ago,
    /// whose seeder has not reached `step meta` -- and a caller that cannot tell
    /// it apart reports a `cat` error about a session that is fine.
    #[error("has no metadata record yet: it is still being created, or it was not created by hura")]
    NoMeta,
}

/// How far the seeder has got, as it reports itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeedState {
    /// Working, and the named step is what it is doing. `alive` is whether the
    /// process is still there: a seeder that died mid-step -- the sandbox itself
    /// restarting is the only way -- looks identical otherwise.
    Running {
        step: String,
        alive: bool,
    },
    /// Everything done: cloned, branched, metadata written, agent started.
    Done,
    Failed(String),
    /// Nothing has reported yet. The launcher has run but the script has not got
    /// as far as its first write, or this sandbox was seeded by an older hura.
    Unknown,
}

/// The whole of seeding, as a script the sandbox runs on its own.
///
/// Every step announces itself into [`SEED_STATE_PATH`] before doing anything, so
/// a watcher -- this run's, or a later one after the tool was closed -- can say
/// what is happening. The trap turns any failure into `failed` with the last
/// lines of the log attached, because the alternative is a state file that simply
/// stops and a session that looks like it is still working.
///
/// The agent is started from in here rather than by the host for the same reason
/// as everything else: if the host has gone, the session should still come up
/// ready to work.
///
/// The failure handler takes no argument, deliberately. `/bin/sh` in the sandbox
/// is dash, which has no `$LINENO`, and reaching for it under `set -u` makes the
/// handler itself fail -- which is how a clone that could not authenticate came
/// to write no reason at all into the state file, leaving the host to infer
/// "stopped" from a missing process. The last lines of the log say more than a
/// line number would.
pub fn detached_script(
    backend: &dyn Backend,
    session: &Session,
    start_agent: bool,
    effort: &crate::effort::Effort,
) -> String {
    let meta =
        serde_json::to_string_pretty(session).expect("Session is plain data and always serializes");
    let paths = backend.paths(session);

    // Before the agent for the same reason as the MCP step: the agent reads the
    // skills directory when it starts. Warnings are the caller's to report --
    // this function returns a script -- so they are recomputed by
    // `ops::create`, which is the only place that has anywhere to put them.
    let (skills_script, _) = crate::skills::pack(&session.skills);
    let skills = if skills_script.is_empty() {
        String::new()
    } else {
        format!("step skills\n{skills_script}")
    };

    // Before the agent too, which reads its default effort when it starts.
    // Skipped when there is none to carry, like the steps either side.
    let effort = if effort.is_empty() || crate::session::is_codex(&session.agent) {
        String::new()
    } else {
        format!("step effort\n{}", effort.script())
    };

    // Before the agent, because the agent reads its MCP servers at startup:
    // registering them afterwards would leave the first session of every
    // sandbox without tools. Its own step so the state file says which part of
    // the seeding failed, and skipped entirely when none are configured, so an
    // ordinary session's script is exactly what it was.
    // Codex's sign-in, MCP servers and skills, in its own step: see
    // `crate::codex`. Its MCP servers are registered there rather than by
    // the step below, which speaks Claude Code's command. Not for a worktree,
    // whose Codex is the server user's own, signed in and configured as they
    // left it.
    let codex = if crate::session::is_codex(&session.agent)
        && backend.kind() == crate::session::Kind::Sandbox
    {
        format!("step codex\n{}", crate::codex::setup_script(&session.mcp))
    } else {
        String::new()
    };
    let mcp = if session.mcp.is_empty() || !codex.is_empty() {
        String::new()
    } else {
        format!("step mcp\n{}", crate::mcp::register_script(&session.mcp))
    };

    let agent = if start_agent {
        // In a subshell: the agent script exits early when a session is already
        // running, and that must not end the seeder before it reports `done`.
        format!(
            "step agent
(
{}
)
",
            start_agent_script(backend, session).trim_end()
        )
    } else {
        String::new()
    };

    format!(
        r#"set -eu
mkdir -p {hura}
state={state}
say() {{ printf '%s
' "$*" >> "$state"; }}
step() {{ say "step $1"; }}
fail() {{
  say "failed $(tail -n 3 {log} 2>/dev/null | tr '\n' ' ')"
  exit 1
}}
trap fail EXIT INT TERM
: > "$state"
say "pid $$"

step clone
{clone}
step branch
step meta
{write_meta}
{skills}{effort}{codex}{mcp}{agent}trap - EXIT INT TERM
say done
"#,
        hura = sh_quote(&paths.hura),
        state = sh_quote(&paths.seed_state()),
        log = sh_quote(&paths.seed_log()),
        clone = backend.fetch_script(session).trim_end(),
        write_meta = meta_write_command(&meta, &paths),
        skills = skills,
        effort = effort,
        codex = codex,
        mcp = mcp,
        agent = agent,
    )
}

/// Write the seeder into the sandbox and start it, detached.
///
/// Returns as soon as it is running. `setsid` is what makes it outlive this exec:
/// without a session of its own the seeder is torn down with the exec's process
/// group, which is exactly the failure this whole arrangement exists to remove.
/// macOS has no `setsid`, and a worktree session's exec there is a process
/// group of its own already (see [`crate::backend::Worktree`]), so `nohup` is
/// what it gets instead.
/// Its output goes to a file because it has no terminal to write to and because a
/// failure needs something to quote.
pub fn launch(
    backend: &dyn Backend,
    session: &Session,
    start_agent: bool,
    effort: &crate::effort::Effort,
) -> Result<(), SeedError> {
    let paths = backend.paths(session);
    let script = detached_script(backend, session, start_agent, effort);
    // The script arrives on stdin, since it carries the task and every skill
    // and an argument is capped at 128 KiB. It is written before anything is
    // put in the background: a background job in a non-interactive shell has
    // its stdin replaced with /dev/null, so a `cat` there writes nothing.
    let launcher = format!(
        "mkdir -p {dir} && cat > {path} || exit 1\n\
         if command -v setsid >/dev/null 2>&1; then d=setsid; else d=nohup; fi\n\
         $d sh {path} > {log} 2>&1 < /dev/null &\n\
         sleep 0.1",
        dir = sh_quote(&paths.hura),
        path = sh_quote(&paths.seed_script()),
        log = sh_quote(&paths.seed_log()),
    );

    let out = backend.exec_stdin(session, &["sh", "-c", &launcher], script.as_bytes())?;
    if !out.ok() {
        return Err(SeedError::Script {
            code: out.exit_code,
            stderr: out.stderr.trim().to_string(),
        });
    }
    Ok(())
}

/// Ask the sandbox how the seeding is going.
///
/// One exec, cheap enough to do twice a second while watching and once per stuck
/// session when repairing records. The liveness check is `kill -0`, which
/// works wherever the seeder runs, `/proc` or not.
pub fn seed_state(backend: &dyn Backend, session: &Session) -> SeedState {
    let script = format!(
        "cat {state} 2>/dev/null || true;          pid=$(sed -n 's/^pid //p' {state} 2>/dev/null | tail -1);          if [ -n \"$pid\" ] && kill -0 \"$pid\" 2>/dev/null; then echo 'alive'; fi",
        state = sh_quote(&backend.paths(session).seed_state()),
    );
    match backend.exec(session, &["sh", "-c", &script]) {
        Ok(out) if out.ok() => parse_seed_state(&out.stdout),
        // An unreachable sandbox says nothing about the seeding; the caller
        // treats that as "no news" and asks again.
        _ => SeedState::Unknown,
    }
}

/// Read the state file. Pure, so the state machine is testable without a
/// sandbox.
pub fn parse_seed_state(text: &str) -> SeedState {
    let mut step = None;
    let mut alive = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("failed") {
            let why = rest.trim();
            if !why.is_empty() {
                return SeedState::Failed(why.to_string());
            }
            // The log had nothing in it, which is not a broken handler: `set -e`
            // aborting inside a command substitution prints nothing anywhere,
            // and that is exactly the shape of the bug that made this necessary
            // -- a `base=$(git symbolic-ref ...)` in a repository with no
            // remote. The step it died on is the only thing known, so say that
            // rather than "failed:" followed by nothing.
            return SeedState::Failed(match &step {
                Some(step) => format!("`{step}` failed with no output"),
                None => "failed before it could say why".to_string(),
            });
        }
        if line == "done" {
            return SeedState::Done;
        }
        if let Some(rest) = line.strip_prefix("step ") {
            step = Some(rest.trim().to_string());
        }
        if line == "alive" {
            alive = true;
        }
    }
    match step {
        Some(step) => SeedState::Running { step, alive },
        None => SeedState::Unknown,
    }
}

/// What a failed seeding says to whoever asked for the session.
///
/// A denied connection is the one failure that reads as something else
/// entirely. The sandbox's proxy refuses the CONNECT, git reports `response
/// 403`, and a 403 from a git host means an expired token to anyone who has
/// ever seen one, so the reader goes looking for a credential when the answer
/// is a policy rule. The reason the runtime gives exists in exactly one place,
/// the events feed, so say which feed rather than leaving the 403 to be
/// interpreted.
pub fn failure_message(session: &str, why: &str) -> String {
    let mut msg = format!("seeding failed: {why}");
    if why.contains("CONNECT tunnel failed") {
        msg.push_str(&format!(
            ". That 403 is the sandbox's policy denying the connection, not the host refusing it; \
             `hurad events {session}` names the rule and the reason"
        ));
    }
    msg
}

/// The terminal agent's command, on the model the session was started on
/// when one was chosen. A restart is on it too: `--continue` carries the
/// conversation on, not the model it was on.
fn agent_on_model(backend: &dyn Backend, session: &Session) -> String {
    match &session.model {
        Some(model) => format!(
            "{} --model {}",
            backend.agent_command(session),
            sh_quote(model)
        ),
        None => backend.agent_command(session),
    }
}

/// Script that starts the agent inside the sandbox, under tmux.
///
/// Idempotent: if the session already exists the agent is left alone, so
/// re-running this never restarts work in progress.
///
/// The tmux session runs a plain shell and the agent is typed into it, rather
/// than being the session's command. When the agent exits the pane survives,
/// which is what makes it possible to attach afterwards and see what happened.
pub fn start_agent_script(backend: &dyn Backend, session: &Session) -> String {
    // A chat session's agent is the host that runs the SDK. Same tmux session,
    // same idempotence, different command; see `chat::start_script`.
    if session.interface == crate::chat::Interface::Chat {
        return crate::chat::start_script(backend, session);
    }
    let paths = backend.paths(session);
    let agent = agent_on_model(backend, session);
    let launch = if session.task.trim().is_empty() {
        agent
    } else {
        // The task is read from a file at run time so it never has to survive
        // a second round of quoting inside send-keys.
        format!("{agent} \"$(cat {})\"", sh_quote(&paths.task()))
    };

    // This exec is the one that starts the *tmux server*, whose environment
    // every pane inherits, so what the agent should and should not see is
    // settled here. The locale, because an agent with no UTF-8 locale draws its
    // own box rules and glyphs as something tmux cannot map; see
    // `ops::attach_script`. And not the runtime's `ANTHROPIC_API_KEY`: the
    // sandbox runtime puts a sentinel in every exec for its own Anthropic
    // integration, and Claude Code stops on "Detected a custom API key" before
    // it reaches the task, and would then use it over the session's own
    // credential. See `AGENT_ENV`.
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
{tmux_bin} send-keys -t {tmux} {launch} Enter
"#,
        markers = agent_markers(&paths),
        agent_env = AGENT_ENV,
        tmux_bin = backend.tmux(),
        tmux_new = backend.tmux_new(),
        shell = backend.tmux_shell(),
        tmux = sh_quote(&session.tmux),
        hura = sh_quote(&paths.hura),
        task = sh_quote(&session.task),
        task_path = sh_quote(&paths.task()),
        repo = sh_quote(&paths.repo),
        launch = sh_quote(&launch),
    )
}

/// [`LOOPBACK_NO_PROXY`]'s text, as a literal so [`AGENT_ENV`] can be one too.
macro_rules! loopback_no_proxy {
    () => {
        "case \",${NO_PROXY-},\" in ,,|*',[::1],'*) ;; *) export NO_PROXY=\"$NO_PROXY,[::1]\" ;; esac\n\
         case \",${no_proxy-},\" in ,,|*',[::1],'*) ;; *) export no_proxy=\"$no_proxy,[::1]\" ;; esac"
    };
}

/// The environment an agent is started in, as shell: the locale it draws
/// with, none of the sandbox runtime's Anthropic sentinel, which the runtime
/// sets in every exec and Claude Code would otherwise ask about and then
/// prefer to the session's own credential, and [`LOOPBACK_NO_PROXY`].
pub const AGENT_ENV: &str = concat!(
    "export LANG=C.UTF-8 LC_ALL=C.UTF-8 COLORTERM=truecolor\nunset ANTHROPIC_API_KEY\n",
    loopback_no_proxy!(),
);

/// Shell adding the IPv6 loopback in brackets, `[::1]`, to `NO_PROXY` and
/// `no_proxy`, wherever they are set and do not already have it.
///
/// The sandbox runtime lists `::1` there bare, and .NET's `HttpClient` only
/// skips the proxy for `http://[::1]:<port>` when the entry is bracketed.
/// Measured: an ASP.NET app that renders its pages through a node process of
/// its own, listening on `::1`, sent every one of those calls to the proxy,
/// which refused them, so every page was a 500 and the events feed showed
/// `[::1]:<port>` denied. With `[::1]` added the calls reached node. No rule can
/// stand in for this: the proxy would connect to the loopback of the machine
/// it runs on, not the sandbox's.
///
/// Said wherever a tmux server can be started, since every pane inherits the
/// environment of whichever exec started it. Unset or empty stays that way,
/// so a session with no proxy is left alone.
pub const LOOPBACK_NO_PROXY: &str = loopback_no_proxy!();

/// Where a sandbox remembers, for one boot, that its agent has been started.
///
/// On a tmpfs, so it is gone after every start of the sandbox, which is the
/// point: its absence beside an agent that once ran says the sandbox was
/// stopped and started since, and the agent with it. The image's user is UID
/// 1000, and this is its runtime directory.
pub const BOOT_MARKER: &str = "/run/user/1000/hura-agent-up";

/// Shell leaving both markers: the agent has been started, ever and this boot.
pub fn agent_markers(paths: &Paths) -> String {
    format!(
        ": > {started} && : > {boot}",
        started = sh_quote(&paths.agent_started()),
        boot = sh_quote(&paths.boot),
    )
}

/// Shell for the start of the status poll that brings an agent back after its
/// sandbox has been stopped and started: by the runtime's daemon restarting,
/// or the machine.
///
/// Only when all three say so: the session had an agent, this boot has not
/// started one, and tmux has no session for it. An agent closed in the same
/// boot leaves the boot marker behind, so it is not restarted against your
/// wishes; a session created without one never had the first marker. Its
/// output goes nowhere, since the poll's output is the poll's.
///
/// A terminal agent continues its last conversation rather than starting the
/// task again; a chat host reloads its conversations from the transcripts
/// itself.
pub fn resume_check(backend: &dyn Backend, session: &Session) -> String {
    let paths = backend.paths(session);
    let restart = match session.interface {
        crate::chat::Interface::Chat => crate::chat::start_script(backend, session),
        crate::chat::Interface::Terminal => launch_agent_script(backend, session, true),
    };
    format!(
        "if [ -e {started} ] && [ ! -e {boot} ] && ! {tmux_bin} has-session -t {tmux} 2>/dev/null; then\n\
         ( sh -c {restart} ) >/dev/null 2>&1 || true\n\
         fi",
        started = sh_quote(&paths.agent_started()),
        boot = sh_quote(&paths.boot),
        tmux_bin = backend.tmux(),
        // Exactly: a worktree session's shells are named after its agent, and
        // tmux takes a name it cannot find as the start of one it can.
        tmux = sh_quote(&format!("={}", session.tmux)),
        restart = sh_quote(&restart),
    )
}

/// Shell starting a terminal agent in a session that has none: after its
/// sandbox was restarted, continuing its last conversation, or because one was
/// asked for after the last was closed, starting a new one. Without the task:
/// that was the first agent's, and it has been given.
///
/// Leaves an agent that is already running alone, as the seeder's does.
pub fn launch_agent_script(backend: &dyn Backend, session: &Session, resume: bool) -> String {
    let paths = backend.paths(session);
    let agent = agent_on_model(backend, session);
    let launch = match (resume, crate::session::is_codex(&session.agent)) {
        (true, true) => crate::codex::resume(&agent),
        (true, false) => format!("{agent} --continue"),
        (false, _) => agent,
    };
    format!(
        r#"set -eu
{agent_env}
if {tmux_bin} has-session -t {exact} 2>/dev/null; then
  exit 0
fi
{markers}
{tmux_new} new-session -d -s {tmux} -c {repo}{shell}
{tmux_bin} send-keys -t {exact}: {launch} Enter
"#,
        agent_env = AGENT_ENV,
        markers = agent_markers(&paths),
        tmux_bin = backend.tmux(),
        tmux_new = backend.tmux_new(),
        shell = backend.tmux_shell(),
        tmux = sh_quote(&session.tmux),
        exact = sh_quote(&format!("={}", session.tmux)),
        repo = sh_quote(&paths.repo),
        launch = sh_quote(&launch),
    )
}

/// The command that prints a session's own record from inside its sandbox.
pub const READ_META: [&str; 2] = ["cat", META_PATH];

/// A session read back out of its sandbox, for adopting work the local cache
/// does not know about: what [`READ_META`] printed, judged.
pub fn parse_meta(out: &crate::backend::ExecOutput) -> Result<Session, SeedError> {
    if !out.ok() {
        // Matched on the message rather than on the exit code, because `cat`
        // exits 1 for every reason it has.
        if out.stderr.contains("No such file") {
            return Err(SeedError::NoMeta);
        }
        return Err(SeedError::Script {
            code: out.exit_code,
            stderr: out.stderr.trim().to_string(),
        });
    }
    Ok(serde_json::from_str(&out.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testing::sandboxed;
    use crate::effort::Effort;
    use crate::session::Session;
    use std::process::Command;

    /// Ask a real shell what the quoted value expands to. Inspecting the
    /// escaped string by eye is misleading -- a correctly escaped payload still
    /// *contains* the dangerous substring -- so the only meaningful assertion
    /// is that `sh` reproduces the input exactly and runs nothing.
    fn shell_roundtrip(s: &str) -> String {
        let out = crate::host::sh()
            .arg("-c")
            .arg(format!("printf '%s' {}", sh_quote(s)))
            .output()
            .expect("sh");
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn quoting_survives_a_real_shell() {
        for case in [
            "plain",
            "it's",
            "'; rm -rf /; echo '",
            "$(id)",
            "`id`",
            "a b\tc",
            "back\\slash",
            "semi;colon && and || or",
            "new\nline",
        ] {
            assert_eq!(shell_roundtrip(case), case, "mangled: {case:?}");
        }
    }

    /// `NO_PROXY` and `no_proxy` after running `script` under `set -eu` in a
    /// real shell that started with them as given, `None` meaning unset.
    fn proxy_lists_after(
        script: &str,
        upper: Option<&str>,
        lower: Option<&str>,
    ) -> (Option<String>, Option<String>) {
        let mut sh = crate::host::sh();
        sh.arg("-c").arg(format!(
            "set -eu\n{script}\nprintf '%s\\n%s\\n' \"${{NO_PROXY+=$NO_PROXY}}\" \"${{no_proxy+=$no_proxy}}\""
        ));
        sh.env_remove("NO_PROXY").env_remove("no_proxy");
        if let Some(v) = upper {
            sh.env("NO_PROXY", v);
        }
        if let Some(v) = lower {
            sh.env("no_proxy", v);
        }
        let out = sh.output().expect("sh");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut lines = stdout.lines();
        let mut next = || {
            lines
                .next()
                .and_then(|l| l.strip_prefix('='))
                .map(str::to_string)
        };
        (next(), next())
    }

    /// The runtime's own list gains the bracketed loopback, in both spellings
    /// and only once; a list that has it, and one that is not there at all,
    /// are left as they were.
    #[test]
    // Unix only: Windows reads `no_proxy` and `NO_PROXY` as one variable, and
    // the script this checks runs in the Linux sandbox.
    #[cfg(unix)]
    fn the_loopback_is_added_to_the_proxy_exceptions_once() {
        const RUNTIME: &str = "localhost,127.0.0.1,::1,gateway.docker.internal";
        let added = format!("{RUNTIME},[::1]");
        let some = |s: &str| Some(s.to_string());

        assert_eq!(
            proxy_lists_after(LOOPBACK_NO_PROXY, Some(RUNTIME), Some(RUNTIME)),
            (some(&added), some(&added))
        );
        // Twice is still once: a resume runs it again in the same shell.
        let twice = format!("{LOOPBACK_NO_PROXY}\n{LOOPBACK_NO_PROXY}");
        assert_eq!(
            proxy_lists_after(&twice, Some(RUNTIME), None),
            (some(&added), None)
        );
        for already in ["[::1]", "a,[::1],b", "a,[::1]"] {
            assert_eq!(
                proxy_lists_after(LOOPBACK_NO_PROXY, Some(already), Some(already)),
                (some(already), some(already)),
                "{already}"
            );
        }
        // No proxy at all, as on a machine running worktree sessions.
        assert_eq!(
            proxy_lists_after(LOOPBACK_NO_PROXY, None, None),
            (None, None)
        );
        assert_eq!(
            proxy_lists_after(LOOPBACK_NO_PROXY, Some(""), Some("")),
            (some(""), some(""))
        );
    }

    /// Every agent start says it, under the `set -eu` those scripts run with,
    /// whatever the runtime set.
    #[test]
    fn the_agent_env_carries_the_loopback_exception() {
        assert!(AGENT_ENV.contains(LOOPBACK_NO_PROXY), "{AGENT_ENV}");
        assert!(AGENT_ENV.contains("unset ANTHROPIC_API_KEY"), "{AGENT_ENV}");
        assert_eq!(proxy_lists_after(AGENT_ENV, None, None), (None, None));
        assert_eq!(
            proxy_lists_after(AGENT_ENV, Some("::1"), None),
            (Some("::1,[::1]".to_string()), None)
        );
    }

    /// The seeder runs detached, so the state file is the only thing that knows
    /// what happened. Every shape it can be in has to read back correctly.
    #[test]
    fn the_state_file_reads_back() {
        assert_eq!(parse_seed_state(""), SeedState::Unknown);
        assert_eq!(parse_seed_state("pid 41\n"), SeedState::Unknown);

        assert_eq!(
            parse_seed_state("pid 41\nstep clone\nalive\n"),
            SeedState::Running {
                step: "clone".into(),
                alive: true
            }
        );
        // Later steps win: the file is appended to, not rewritten.
        assert_eq!(
            parse_seed_state("pid 41\nstep clone\nstep branch\nstep meta\nalive\n"),
            SeedState::Running {
                step: "meta".into(),
                alive: true
            }
        );
        // No `alive` line means the process is gone -- which, mid-step, is the
        // one case that cannot be told from "still working" any other way.
        assert_eq!(
            parse_seed_state("pid 41\nstep clone\n"),
            SeedState::Running {
                step: "clone".into(),
                alive: false
            }
        );

        assert_eq!(
            parse_seed_state("pid 41\nstep agent\ndone\n"),
            SeedState::Done
        );
        assert_eq!(
            parse_seed_state("pid 41\nstep clone\nfailed 12: fatal: repository not found\n"),
            SeedState::Failed("12: fatal: repository not found".into())
        );
    }

    /// A chat has nothing to clone: its script makes an empty repository on
    /// the base, cuts the work branch from it, and can run again over what it
    /// made. Run for real, since a script is only right if a shell agrees.
    #[test]
    fn a_chat_seeds_an_empty_repository_on_its_work_branch() {
        let mut s = Session::new("talk".into(), String::new(), String::new());
        s.base_branch = Some(crate::session::CHAT_ONLY_BASE.into());
        let dir = std::env::temp_dir().join(format!("hura-chat-seed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = Paths {
            repo: dir.join("repo").display().to_string(),
            hura: String::new(),
            boot: String::new(),
        };
        let script = format!("set -eu\n{}", clone_and_branch(&s, &paths));
        assert!(!script.contains("clone"), "{script}");
        for _ in 0..2 {
            let out = crate::host::sh().arg("-c").arg(&script).output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&paths.repo)
                .args(args)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert_eq!(git(&["branch", "--show-current"]), s.work_branch);
        assert_eq!(git(&["rev-list", "--count", "main"]), "1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the detached script has to do, in the order it has to do it. Each of
    /// these is invisible until a seeder dies halfway and the record has to say
    /// something true about it.
    #[test]
    fn the_detached_script_reports_every_step_and_traps_failure() {
        let s = Session::new("x".into(), "https://github.com/o/r.git".into(), "t".into());
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());

        // Announced before the work, or a watcher shows the wrong step.
        let clone_at = script.find("step clone").expect("a clone step");
        let cloning_at = script.find("gitc clone").expect("the clone itself");
        assert!(clone_at < cloning_at, "{script}");

        for step in ["step clone", "step branch", "step meta", "step agent"] {
            assert!(script.contains(step), "missing `{step}`: {script}");
        }
        // The end, and the only thing that says the session is usable.
        assert!(script.trim_end().ends_with("say done"), "{script}");
        // Anything unexpected has to become `failed`, or the state file simply
        // stops and the session looks like it is still working.
        assert!(script.contains("trap fail EXIT INT TERM"), "{script}");
        // dash has no `$LINENO`, and reaching for it under `set -u` turns the
        // failure handler into a second failure that reports nothing at all.
        assert!(!script.contains("LINENO"), "{script}");
        assert!(
            script.contains("trap - EXIT INT TERM"),
            "the trap is cleared before `done`"
        );
        // The metadata is written inside the sandbox now, because the host may
        // not be there when seeding ends.
        assert!(script.contains(crate::session::META_PATH), "{script}");
    }

    /// Without `--start`, nothing about the agent is in the script at all: the
    /// session is prepared and left alone.
    #[test]
    fn the_agent_is_only_started_when_asked_for() {
        let s = Session::new("x".into(), "https://github.com/o/r.git".into(), "t".into());
        assert!(
            !detached_script(&sandboxed(), &s, false, &Effort::default()).contains("step agent")
        );
        assert!(
            !detached_script(&sandboxed(), &s, false, &Effort::default()).contains("new-session")
        );
        assert!(
            detached_script(&sandboxed(), &s, true, &Effort::default()).contains("new-session")
        );
    }

    /// The server user's effort lands in the agent's settings before the agent
    /// reads them, and a host with none to carry gets the script it always had.
    #[test]
    fn the_effort_step_comes_before_the_agent_and_only_with_an_effort() {
        let s = Session::new("x".into(), "https://github.com/o/r.git".into(), "t".into());
        let effort = Effort {
            level: Some("xhigh".into()),
            models: Default::default(),
        };
        let script = detached_script(&sandboxed(), &s, true, &effort);
        let step = script.find("step effort").expect("an effort step");
        let merge = script
            .find(crate::effort::SANDBOX_SETTINGS)
            .expect("the merge");
        let agent = script.find("step agent").expect("an agent step");
        assert!(step < merge && merge < agent, "{script}");
        assert!(script.contains(r#"{"effortLevel":"xhigh"}"#), "{script}");

        let without = detached_script(&sandboxed(), &s, true, &Effort::default());
        assert!(!without.contains("step effort"), "{without}");
        assert!(
            !without.contains(crate::effort::SANDBOX_SETTINGS),
            "{without}"
        );
    }

    #[test]
    fn seed_script_interpolates_nothing_raw() {
        let mut s = Session::new("x".into(), "https://example.com/a'b.git".into(), "t".into());
        s.base_branch = Some("main".into());
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        // The raw, unquoted URL must never appear.
        assert!(!script.contains("https://example.com/a'b.git"));
        assert!(script.contains(r"a'\''b.git"));
        assert!(script.contains("--branch 'main'"));
        assert!(script.contains("git switch --quiet -c 'hura/x'"));
    }

    /// A directory of its own per test, removed on drop so a failing assertion
    /// does not leave one behind.
    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "hura-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Run the clone half of the seeder for real, against a `git` that fails
    /// its first `fails` clones the way a denied connection does.
    ///
    /// Under `sh -eu`, like the seeder itself: the retry has to survive a failed
    /// attempt without `set -e` ending the script, which is the whole reason
    /// this is run rather than inspected. `sleep` is cut to nothing -- the
    /// waiting is not what is being tested and four seconds of it in a unit test
    /// is four seconds nobody gets back.
    #[cfg(unix)]
    fn run_clone(tag: &str, fails: u32) -> (bool, String, u32) {
        let dir = TempDir::new(tag);
        let bin = dir.0.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let counter = dir.0.join("attempts");

        // Every git call succeeds except the first `fails` clones. A clone that
        // works leaves the `.git` the script tests for.
        std::fs::write(
            bin.join("git"),
            format!(
                r#"#!/bin/sh
if [ "$1" != clone ]; then exit 0; fi
n=$(cat {counter} 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > {counter}
if [ "$n" -le {fails} ]; then
  echo "fatal: unable to access: CONNECT tunnel failed, response 403" >&2
  exit 128
fi
for dest; do :; done
mkdir -p "$dest/.git"
"#,
                counter = sh_quote(counter.to_str().unwrap()),
            ),
        )
        .unwrap();
        std::process::Command::new("chmod")
            .args(["0755"])
            .arg(bin.join("git"))
            .status()
            .unwrap();

        let s = Session::new("x".into(), "https://github.com/o/r.git".into(), "t".into());
        let paths = Paths {
            repo: dir.0.join("repo").to_string_lossy().into_owned(),
            hura: dir.0.join("hura").to_string_lossy().into_owned(),
            boot: dir.0.join("boot").to_string_lossy().into_owned(),
        };
        let script =
            clone_and_branch(&s, &paths).replace(&format!("sleep {CLONE_RETRY_SECS}"), "sleep 0");

        let out = crate::host::sh()
            .arg("-c")
            .arg(format!(
                "set -eu\nexport PATH={bin}:$PATH\n{script}",
                bin = sh_quote(&bin.to_string_lossy()),
            ))
            .output()
            .expect("sh");
        let attempts = std::fs::read_to_string(&counter)
            .unwrap_or_default()
            .trim()
            .parse()
            .unwrap_or(0);
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            attempts,
        )
    }

    /// OpenShell could deny the *first* connection of a brand-new sandbox over a
    /// race in its ancestor check, and that denial was gone a second later. The
    /// clone has to survive one like it: without the retry, a race nobody can
    /// see costs the whole session.
    #[test]
    // Unix only: it fakes `git` with an executable script, which needs a mode
    // bit, and the clone it checks runs in the Linux sandbox.
    #[cfg(unix)]
    fn a_denied_first_clone_is_retried() {
        let (ok, _stderr, attempts) = run_clone("clone-retry", 1);
        assert!(ok, "the second attempt must be allowed to happen");
        assert_eq!(attempts, 2, "one denial, one retry");
    }

    /// Retrying is not the same as never giving up: a repository that genuinely
    /// cannot be cloned has to fail, with git's own last words, rather than
    /// spinning.
    #[test]
    // Unix only, for the reason the test above is.
    #[cfg(unix)]
    fn a_clone_that_never_works_gives_up_and_says_why() {
        let (ok, stderr, attempts) = run_clone("clone-give-up", CLONE_ATTEMPTS + 1);
        assert!(!ok, "must fail rather than loop");
        assert_eq!(attempts, CLONE_ATTEMPTS, "bounded: {stderr}");
        assert!(stderr.contains("CONNECT tunnel failed"), "{stderr}");
    }

    /// A session started from a pull request lands on the pull request's own
    /// branch as the remote has it, tracking it, rather than on a new branch of
    /// the same name made from the base. Run against real git, because "checks
    /// out the remote's branch" is git's behaviour and not this script's text.
    #[test]
    fn a_pull_request_session_checks_out_the_branch_it_already_has() {
        let dir = TempDir::new("pull-branch");
        let git = |cwd: &std::path::Path, args: &[&str]| -> String {
            let out = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .current_dir(cwd)
                .output()
                .expect("git");
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let remote = dir.0.join("remote");
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "-q", "-b", "main"]);
        git(&remote, &["commit", "-q", "--allow-empty", "-m", "base"]);
        git(&remote, &["switch", "-q", "-c", "sam/retry"]);
        git(
            &remote,
            &["commit", "-q", "--allow-empty", "-m", "the pull request"],
        );
        let tip = git(&remote, &["rev-parse", "HEAD"]);
        git(&remote, &["switch", "-q", "main"]);

        let mut s = Session::new(
            "x".into(),
            remote.to_string_lossy().into_owned(),
            "t".into(),
        );
        s.base_branch = Some("main".into());
        s.work_branch = "sam/retry".into();
        s.pull = Some(crate::tracker::PullOrigin {
            tracker: "github".into(),
            kind: crate::tracker::Kind::GitHub,
            id: "61".into(),
            key: "#61".into(),
            url: "https://github.com/o/r/pull/61".into(),
            repo: "o/r".into(),
            review: false,
        });
        let seed = |s: &Session, repo: &str| {
            let paths = Paths {
                repo: dir.0.join(repo).to_string_lossy().into_owned(),
                hura: dir.0.join("hura").to_string_lossy().into_owned(),
                boot: dir.0.join("boot").to_string_lossy().into_owned(),
            };
            crate::host::sh()
                .arg("-c")
                .arg(format!("set -eu\n{}", clone_and_branch(s, &paths)))
                .output()
                .expect("sh")
        };

        let out = seed(&s, "repo");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let repo = dir.0.join("repo");
        assert_eq!(
            git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
            "sam/retry"
        );
        assert_eq!(
            git(&repo, &["rev-parse", "HEAD"]),
            tip,
            "the pull request's commit, not main's"
        );
        assert_eq!(
            git(&repo, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
            "origin/sam/retry",
            "a push goes back onto the pull request"
        );

        // Seeding again, as a restarted sandbox does, finds it where it was.
        assert!(seed(&s, "repo").status.success());

        s.work_branch = "sam/gone".into();
        let out = seed(&s, "repo-gone");
        assert!(
            !out.status.success(),
            "a branch that is not there is not made"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("not on the remote"), "{stderr}");
    }

    /// The 403 a denied connection produces reads as an expired token, and the
    /// only place the actual reason exists is the events feed. Anything else is
    /// left exactly as the seeder said it.
    #[test]
    fn a_denied_seeding_points_at_the_events_feed() {
        let denied = failure_message(
            "add-tests",
            "fatal: unable to access 'https://github.com/o/r.git/': CONNECT tunnel failed, response 403",
        );
        assert!(denied.contains("hurad events add-tests"), "{denied}");
        assert!(denied.starts_with("seeding failed: fatal:"), "{denied}");

        let ordinary = failure_message("add-tests", "fatal: repository not found");
        assert_eq!(ordinary, "seeding failed: fatal: repository not found");
    }

    /// A terminal agent is started on the model chosen for it, and on its
    /// own default when none was.
    #[test]
    fn a_terminal_agent_starts_on_its_model() {
        let mut s = Session::new("x".into(), "url".into(), "t".into());
        assert!(!start_agent_script(&sandboxed(), &s).contains("--model"));
        s.model = Some("sonnet".into());
        let script = start_agent_script(&sandboxed(), &s);
        assert!(script.contains("--model '\\''sonnet'\\''"), "{script}");
    }

    #[test]
    fn seed_script_omits_branch_flag_when_unset() {
        let s = Session::new("x".into(), "url".into(), "t".into());
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        assert!(!script.contains("--branch"));
        assert!(script.contains("gitc clone --quiet --filter=blob:none -- 'url'"));
    }

    /// The clone leaves old file contents on the server, which is most of a
    /// big repository's download, but keeps every commit: a shallow clone
    /// would be smaller still and break merge bases, rebases and pushes.
    #[test]
    fn the_clone_is_partial_not_shallow() {
        let mut s = Session::new("x".into(), "url".into(), "t".into());
        s.base_branch = Some("master".into());
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        let clone_line = script
            .lines()
            .find(|l| l.contains("gitc clone"))
            .expect("a clone");
        assert!(
            clone_line.contains("--filter=blob:none --branch 'master' -- 'url'"),
            "{clone_line}"
        );
        assert!(!script.contains("--depth"), "{script}");
        assert!(!script.contains("--shallow"), "{script}");
    }

    /// A host hura does not recognise is not an error: a public repository on
    /// any host still has to clone. But everything the script references must
    /// be defined anyway, or `set -eu` aborts on the first unset variable.
    #[test]
    fn an_unrecognised_host_still_seeds() {
        let s = Session::new("x".into(), "https://gitlab.com/o/r.git".into(), "t".into());
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        assert!(script.contains("gitc clone"), "{script}");
        assert!(script.contains("git_auth=''"), "must be defined: {script}");
        assert!(
            script.contains("auth_header=''"),
            "must be defined: {script}"
        );
        assert!(
            !script.contains("extraHeader=Authorization"),
            "no credential to send: {script}"
        );
        // The URL is passed through untouched, since nothing is known about it.
        assert!(script.contains("'https://gitlab.com/o/r.git'"), "{script}");
    }

    /// The whole point of the forge work: a private Azure DevOps repo needs a
    /// credential header on the *clone*, not just on the push.
    #[test]
    fn seeding_an_azure_repo_sends_the_credential() {
        let s = Session::new(
            "x".into(),
            "https://contoso@dev.azure.com/contoso/proj/_git/repo".into(),
            "t".into(),
        );
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        assert!(script.contains("AZURE_DEVOPS_PAT"), "{script}");
        assert!(
            script.contains("Basic"),
            "PAT is basic, not bearer: {script}"
        );
        // Userinfo stripped from the *clone*, or git demands a password before
        // it sends anything. The metadata record below keeps the URL exactly as
        // the user gave it, userinfo and all, so this is checked on the one
        // line that matters rather than on the whole script.
        let clone_line = script
            .lines()
            .find(|l| l.contains("gitc clone"))
            .expect("a clone");
        assert_eq!(
            clone_line.trim(),
            "if gitc clone --quiet --filter=blob:none -- \
             'https://dev.azure.com/contoso/proj/_git/repo' \
             '/sandbox/repo'; then break; fi"
        );
        assert!(!clone_line.contains('@'), "{clone_line}");
        // And the header is persisted so a later push needs no special casing.
        assert!(
            script.contains(r#"git config "http.extraHeader""#),
            "{script}"
        );
    }

    /// GitHub's git endpoints answer a bearer token with a 401, which git
    /// turns into "could not read Username" and a failed clone even of a
    /// public repository. So the clone sends the Basic placeholder, and only
    /// when the session has one; `GITHUB_TOKEN` is the API's.
    #[test]
    fn seeding_a_github_repo_sends_basic_not_bearer() {
        let s = Session::new(
            "x".into(),
            "https://github.com/octocat/Hello-World.git".into(),
            "t".into(),
        );
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        assert!(script.contains("${HURA_GITHUB_BASIC:-}"), "{script}");
        assert!(
            script.contains("Authorization: Basic $HURA_GITHUB_BASIC"),
            "{script}"
        );
        assert!(!script.contains("Bearer"), "git refuses a bearer: {script}");
        assert!(
            !script.contains("base64"),
            "encoded on the host, not here: {script}"
        );
    }

    /// A repository on a GHE.com host is GitHub's, so its clone sends the same
    /// Basic placeholder, which the credential for that host stands behind,
    /// to the host as the secret names it.
    #[test]
    fn seeding_a_ghe_com_repo_sends_the_github_basic_header() {
        let s = Session::new(
            "x".into(),
            "https://Contoso.ghe.com/contoso/webapp.git".into(),
            "t".into(),
        );
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        assert!(
            script.contains("Authorization: Basic $HURA_GITHUB_BASIC"),
            "{script}"
        );
        assert!(
            script.contains("'https://contoso.ghe.com/contoso/webapp.git'"),
            "{script}"
        );
    }

    #[test]
    fn meta_write_command_is_idempotent_and_quoted() {
        let cmd = meta_write_command(r#"{"a":"it's"}"#, &Paths::in_sandbox());
        // Quoted because the directory is the backend's rather than a
        // literal.
        assert!(cmd.starts_with("mkdir -p '/sandbox/.hura' &&"), "{cmd}");
        assert!(cmd.contains(r"it'\''s"), "JSON must be shell-quoted: {cmd}");
    }

    /// The agent reads its MCP servers when it starts, so registering them
    /// after it is up would leave the first session of every sandbox without
    /// tools.
    #[test]
    fn mcp_servers_are_registered_before_the_agent_starts() {
        let mut s = Session::new("x".into(), "url".into(), "t".into());
        s.mcp = vec![
            crate::mcp::Server::parse("jira", "http://mcp-jira:9000/mcp", Default::default())
                .unwrap(),
        ];
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        let mcp = script.find("step mcp").expect("an mcp step");
        let agent = script.find("step agent").expect("an agent step");
        assert!(mcp < agent, "{script}");
        assert!(script.contains("claude mcp add --transport http --scope user 'jira'"));
    }

    /// Nothing configured leaves the script exactly as it was, rather than
    /// carrying an empty step that the state file would then have to explain.
    #[test]
    fn no_mcp_servers_is_no_mcp_step() {
        let s = Session::new("x".into(), "url".into(), "t".into());
        assert!(!detached_script(&sandboxed(), &s, true, &Effort::default()).contains("step mcp"));
    }

    #[test]
    fn agent_start_is_idempotent() {
        let s = Session::new("x".into(), "url".into(), "do the thing".into());
        let script = start_agent_script(&sandboxed(), &s);
        // Re-running must not restart an agent that is already working.
        assert!(script.contains("has-session -t 'agent'"));
        assert!(script.contains("exit 0"));
    }

    #[test]
    fn agent_command_reads_the_task_from_a_file() {
        // A task containing quotes must not need escaping twice, once for the
        // outer sh -c and again inside tmux send-keys.
        let s = Session::new(
            "x".into(),
            "url".into(),
            r#"add a "greeting" & quit"#.into(),
        );
        let script = start_agent_script(&sandboxed(), &s);
        assert!(script.contains("/sandbox/.hura/task.txt"));
        assert!(!script.contains(r#"send-keys -t 'agent' 'claude "add a "greeting""#));
    }

    #[test]
    fn agent_starts_bare_when_there_is_no_task() {
        let s = Session::new("x".into(), "url".into(), "   ".into());
        let script = start_agent_script(&sandboxed(), &s);
        assert!(script.contains("send-keys -t 'agent' 'claude' Enter"));
    }

    #[test]
    fn seed_script_embeds_recoverable_metadata() {
        let s = Session::new("x".into(), "url".into(), "do the thing".into());
        let script = detached_script(&sandboxed(), &s, true, &Effort::default());
        assert!(script.contains("/sandbox/.hura/meta.json"));
        assert!(
            script.contains("do the thing"),
            "task must survive into the sandbox"
        );
    }

    /// After a stop and a start, the poll brings the agent back, and only then:
    /// it checks for an agent ever started, none started this boot, and no
    /// tmux session, and a terminal agent continues rather than starting the
    /// task over.
    #[test]
    fn a_restarted_sandbox_gets_its_agent_back_and_only_then() {
        let s = Session::new(
            "a".into(),
            "https://example.com/r.git".into(),
            "the task".into(),
        );
        let check = resume_check(&sandboxed(), &s);
        assert!(
            check.contains("[ -e '/sandbox/.hura/agent-started' ]"),
            "{check}"
        );
        assert!(
            check.contains(&format!("[ ! -e '{BOOT_MARKER}' ]")),
            "{check}"
        );
        assert!(check.contains("has-session -t '=agent'"), "{check}");
        assert!(check.contains("claude --continue"), "{check}");
        assert!(
            !check.contains("the task"),
            "a resume must not send the task again"
        );

        // Every start leaves both markers, so a resumed agent is not resumed
        // again on the next poll.
        let start = start_agent_script(&sandboxed(), &s);
        assert!(
            start.contains(&agent_markers(&sandboxed().paths(&s))),
            "{start}"
        );
        assert!(start.contains("unset ANTHROPIC_API_KEY"), "{start}");
    }

    /// An agent asked for after the last was closed is a new conversation,
    /// without the task, and only where there is none: matched exactly, since
    /// a worktree session's shells are named after its agent.
    #[test]
    fn a_new_agent_starts_fresh_and_only_where_there_is_none() {
        let s = Session::new("a".into(), "url".into(), "the task".into());
        let fresh = launch_agent_script(&sandboxed(), &s, false);
        assert!(fresh.contains("has-session -t '=agent'"), "{fresh}");
        assert!(
            fresh.contains("send-keys -t '=agent': 'claude' Enter"),
            "{fresh}"
        );
        assert!(!fresh.contains("--continue"), "{fresh}");
        assert!(
            !fresh.contains("task"),
            "the task was the first agent's: {fresh}"
        );
        assert!(
            fresh.contains(&agent_markers(&sandboxed().paths(&s))),
            "{fresh}"
        );
        assert!(fresh.contains("unset ANTHROPIC_API_KEY"), "{fresh}");
        assert!(launch_agent_script(&sandboxed(), &s, true).contains("claude --continue"));
    }
}
