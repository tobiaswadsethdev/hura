//! Preflight checks.
//!
//! Every failure mode here is one actually hit while bringing this project up
//! on Arch/WSL2, so each check carries the fix rather than just a verdict.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::backend::Backend;

use crate::config::{self, Config};
use crate::mcp;
use crate::skills;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Ok => "  ok  ",
            Level::Warn => " warn ",
            Level::Fail => " FAIL ",
        }
    }
}

pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub detail: String,
    /// Shown only when the check did not pass.
    pub fix: Option<String>,
}

impl Check {
    pub fn ok(name: &'static str, detail: impl Into<String>) -> Self {
        Check {
            name,
            level: Level::Ok,
            detail: detail.into(),
            fix: None,
        }
    }

    pub fn warn(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Check {
            name,
            level: Level::Warn,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }

    pub fn fail(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Check {
            name,
            level: Level::Fail,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
}

/// Run `argv` and return trimmed stdout if it exits zero.
fn probe(argv: &[&str]) -> Option<String> {
    let out = crate::host::command(argv[0])
        .args(&argv[1..])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn check_docker() -> Check {
    match probe(&["docker", "version", "--format", "{{.Server.Version}}"]) {
        Some(v) if !v.is_empty() => Check::ok("docker", format!("server {v}")),
        _ => Check::fail(
            "docker",
            "daemon not reachable",
            "start Docker; it builds the sandbox image, which the sandbox runtime cannot",
        ),
    }
}

fn check_tmux() -> Check {
    match probe(&["tmux", "-V"]) {
        Some(v) => Check::ok("tmux", v),
        None => Check::fail(
            "tmux",
            "not on PATH",
            "install tmux; sessions attach through a host tmux pane",
        ),
    }
}

/// WSL in particular: without lingering the user manager exits with the last
/// shell, taking the sandbox runtime's daemon and every running sandbox with it.
fn check_linger() -> Check {
    let user = std::env::var("USER").unwrap_or_default();
    match probe(&["loginctl", "show-user", &user]) {
        Some(out) if out.contains("Linger=yes") => Check::ok("linger", "enabled"),
        Some(_) => Check::warn(
            "linger",
            "disabled: the sandbox runtime stops when your last shell exits",
            format!("sudo loginctl enable-linger {user}"),
        ),
        None => Check::warn(
            "linger",
            "could not query loginctl",
            "check systemd is running",
        ),
    }
}

/// Whether the tool running this is the newest one published.
///
/// Reported rather than acted on: nothing updates itself here, and a machine
/// that cannot reach github is a machine this stays quiet about -- "could not
/// ask" is not "up to date", but it is also not a problem with the setup, which
/// is what every other check is about.
fn check_version() -> Check {
    match crate::update::check() {
        crate::update::Status::Newer { running, latest } => Check::warn(
            "version",
            format!("hurad {running}; {latest} is out"),
            "hurad update",
        ),
        crate::update::Status::Current(v) => Check::ok("version", format!("hurad {v}, newest")),
        crate::update::Status::Ahead(v) => {
            Check::ok("version", format!("hurad {v}, ahead of the newest release"))
        }
        crate::update::Status::Unknown => Check::ok(
            "version",
            format!(
                "hurad {} (no release list to compare against)",
                crate::update::current()
            ),
        ),
    }
}

/// A built image is the difference between a ~1s and a ~minute session.
/// The sandbox runtime's client, at the binary the config names if it names
/// one.
fn sbx_client(config: &Result<Config, config::Error>) -> sbx_client::CliClient {
    let client = sbx_client::CliClient::new();
    match config.as_ref().ok().and_then(|c| c.sbx.as_ref()) {
        Some(bin) => client.with_bin(bin),
        None => client,
    }
}

/// The runtime's own checks, said only where one is not passing: sign-in,
/// virtualization, storage and its daemon are each something hura cannot
/// work around, and the runtime already knows how to ask about them.
fn check_sbx_diagnose(sbx: &sbx_client::CliClient) -> Vec<Check> {
    let Ok(found) = sbx.diagnose() else {
        // Not installed, or not answering: the `sbx` check above says which.
        return Vec::new();
    };
    let failing: Vec<String> = found
        .iter()
        .filter(|d| d.status == "fail")
        .map(|d| format!("{}: {}", d.name.to_ascii_lowercase(), d.message))
        .collect();
    if failing.is_empty() {
        return vec![Check::ok("sbx checks", format!("{} passed", found.len()))];
    }
    vec![Check::fail(
        "sbx checks",
        failing.join("; "),
        "sbx diagnose",
    )]
}

/// Whether the runtime lets anything out of every sandbox on its own.
///
/// Every session's policy is a list of allows, which only means something on a
/// runtime that refuses what no rule allows: its deny-all preset. The other
/// presets add global allows, every host for `allow-all` and a baseline of
/// model providers, registries and code hosts for `balanced`, which every
/// session then has beyond its own rules. Measured: the deny-all preset is not
/// always listed as a rule of its own, so what is checked is the absence of
/// global allows, not the presence of a deny.
fn check_sbx_policy(sbx: &sbx_client::CliClient) -> Check {
    let Ok(rules) = sbx.all_rules() else {
        return Check::ok("sbx policy", "not checked: the runtime is not answering");
    };
    let global_allows: Vec<&sbx_client::Rule> = rules
        .iter()
        .filter(|r| !r.is_scoped() && r.is_network() && r.decision == sbx_client::Decision::Allow)
        .collect();
    if global_allows.is_empty() {
        return Check::ok(
            "sbx policy",
            "deny-all: only what a session's rules allow gets out",
        );
    }
    let fix = "sbx policy reset, and choose deny-all (it stops running sandboxes)";
    if global_allows
        .iter()
        .any(|r| r.resources.iter().any(|x| x == "**"))
    {
        return Check::fail(
            "sbx policy",
            "the runtime allows every host to every sandbox, so no session's rules decide anything",
            fix,
        );
    }
    let hosts: usize = global_allows.iter().map(|r| r.resources.len()).sum();
    Check::warn(
        "sbx policy",
        format!(
            "the runtime allows {hosts} hosts to every sandbox, beyond each session's own rules"
        ),
        fix,
    )
}

/// Whether the runtime's daemon runs under a unit of its own.
///
/// Started by the first `sbx` call instead, it lives in the cgroup of whatever
/// made that call, and when that was `hurad` under systemd, restarting `hurad`
/// (which `hurad update` asks for) takes the daemon and every sandbox with it.
fn check_sbx_daemon_unit() -> Check {
    match probe(&["systemctl", "--user", "is-active", "sbx-daemon"]) {
        Some(state) if state == "active" => Check::ok("sbx daemon", "sbx-daemon.service"),
        _ => Check::warn(
            "sbx daemon",
            "not running as its own unit, so restarting hurad can stop every sandbox",
            "install docs/sbx-daemon.service to ~/.config/systemd/user, then \
             systemctl --user enable --now sbx-daemon",
        ),
    }
}

/// Whether the runtime holds the image Docker built, for the base and each
/// variant there is. A session is made from the runtime's copy, so one that
/// is missing or older is what a new session runs. Loaded by the next create,
/// so this is a warning about the minute that create will spend.
fn check_template() -> Vec<Check> {
    let tags: Vec<String> = std::iter::once(crate::session::IMAGE.to_string())
        .chain(crate::image::variants())
        .filter(|t| crate::image::exists_tag(t))
        .collect();
    let stale: Vec<&String> = tags.iter().filter(|t| !crate::image::loaded(t)).collect();
    if tags.is_empty() {
        return Vec::new();
    }
    if stale.is_empty() {
        return vec![Check::ok("templates", format!("{} loaded", tags.len()))];
    }
    vec![Check::warn(
        "templates",
        format!(
            "not loaded into the sandbox runtime as built: {}",
            stale
                .iter()
                .map(|t| t.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        "the next session that needs one loads it; or hurad image build",
    )]
}

fn check_image() -> Check {
    if crate::image::exists() {
        // An image from an older hura works, but reports no agent status, and
        // nothing else about it looks wrong.
        if !crate::image::reports_status() {
            return Check::warn(
                "image",
                format!(
                    "{} predates status reporting: the state column will stay `ready`",
                    crate::session::IMAGE
                ),
                "hurad image build",
            );
        }
        // Rebuilt by the first chat session to need it, so this is not a
        // failure; it is the minute that first session would otherwise spend
        // without saying why.
        if !crate::image::supports_chat(crate::session::IMAGE) {
            return Check::warn(
                "image",
                format!(
                    "{} predates chat sessions: the first one will rebuild it",
                    crate::session::IMAGE
                ),
                "hurad image build",
            );
        }
        // The same for a host older than this hurad's: chats work on it, and
        // the windows quietly offer less.
        if !crate::image::chat_host_current(crate::session::IMAGE) {
            return Check::warn(
                "image",
                format!(
                    "{} predates {}: the first chat session will rebuild it",
                    crate::session::IMAGE,
                    crate::image::CHAT_HOST_BROUGHT
                ),
                "hurad image build",
            );
        }
        // The agent's own version. The base image freezes whatever Claude Code
        // was current when it was published, and the agent cannot upgrade itself
        // from inside a sandbox -- so without this an image built months ago
        // looks perfectly healthy while running an agent that is months behind.
        match (
            crate::image::claude_version(),
            crate::image::latest_claude_version(),
        ) {
            (Some(built), Some(latest)) if crate::image::is_older(&built, &latest) => Check::warn(
                "image",
                format!(
                    "{} carries claude {built}; {latest} is out",
                    crate::session::IMAGE
                ),
                "hurad image build",
            ),
            (Some(built), _) => Check::ok(
                "image",
                format!("{} built, claude {built}", crate::session::IMAGE),
            ),
            // Nothing to compare: an image whose `claude --version` cannot be
            // read is odd, but it is not what doctor is here to diagnose.
            (None, _) => Check::ok("image", format!("{} built", crate::session::IMAGE)),
        }
    } else {
        Check::warn(
            "image",
            format!(
                "{} missing: the first session pulls it, or builds it if it cannot",
                crate::session::IMAGE
            ),
            "hurad image pull; or hurad image build to build it here",
        )
    }
}

/// The toolchain variants that are built, and whether they are still current.
///
/// Only when there are some: a variant is a per-session choice, so its absence is
/// not a problem to report -- unlike the base image, which every session needs.
///
/// The staleness half is the part worth a check. A variant is `FROM
/// hura-sandbox:latest`, so rebuilding the base for a newer agent leaves every
/// variant behind it, and nothing about that looks wrong from outside: sessions
/// start, the toolchain works, and the agent is whatever version it was when the
/// variant was built.
fn rebuild_commands(tags: &[String]) -> Vec<String> {
    tags.iter()
        .filter_map(|tag| tag.split_once(':'))
        .map(|(_, toolchains)| {
            format!(
                "hurad image build --toolchain {}",
                toolchains.replace('-', ",")
            )
        })
        .collect()
}

fn check_toolchains() -> Option<Check> {
    let variants = crate::image::variants();
    if variants.is_empty() {
        return None;
    }

    let stale = crate::image::stale_variants();
    if !stale.is_empty() {
        return Some(Check::warn(
            "toolchains",
            format!(
                "{} older than {}, so still on its previous agent",
                stale.join(", "),
                crate::session::IMAGE
            ),
            // One command per variant, because each is its own build. The tag's
            // toolchains are joined with `-` and `--toolchain` takes them
            // comma-separated, so `hura-sandbox:dotnet-rust` turns back into
            // `--toolchain dotnet,rust`.
            rebuild_commands(&stale).join("; "),
        ));
    }

    // What each one carries, read from the image's own manifest rather than
    // inferred from its tag: the tag is a claim about what was asked for, the
    // manifest is what the layers installed.
    let built: Vec<String> = variants
        .iter()
        .map(|tag| {
            let carried = crate::image::toolchains_in(tag)
                .iter()
                .map(|(name, version)| format!("{name} {version}"))
                .collect::<Vec<_>>()
                .join(", ");
            if carried.is_empty() {
                tag.clone()
            } else {
                format!("{tag} ({carried})")
            }
        })
        .collect();

    Some(Check::ok("toolchains", built.join("; ")))
}

/// How long to wait for a published MCP port to answer.
///
/// It is on this machine's loopback, so a server that is up answers in
/// microseconds and anything slower is a firewall or a wrong address. Short
/// enough that a misconfigured entry does not make `doctor` feel broken.
const MCP_CONNECT_TIMEOUT: Duration = Duration::from_millis(500);

/// Whether the MCP servers the config names are actually there.
///
/// The quietest failure this feature has: a server that is not running, or one
/// running where no sandbox can reach it, produces a session whose agent comes
/// up with a tool it cannot reach, and the agent reports that as "needs
/// authentication", which sends anyone looking in the wrong direction entirely.
///
/// Three shapes, checked differently because they fail differently. A
/// **managed** entry is asked of [`mcp::statuses`], which is the same answer the
/// window's integrations screen shows: one implementation, so a check that
/// passes here cannot disagree with a screen that says something is wrong. One
/// of your own reached **through this machine** is connected to on
/// `127.0.0.1`, where the sandbox runtime takes `host.docker.internal`. And
/// one named by **a container's name** is said to be unreachable outright: a
/// sandbox cannot resolve the names of this machine's containers.
fn check_mcp(entries: &[mcp::Entry]) -> Check {
    let mut problems: Vec<String> = Vec::new();
    let live = mcp::statuses(entries);

    for (entry, status) in entries.iter().zip(&live) {
        let s = &entry.server;
        let problem = if entry.is_managed() {
            status.problem.clone()
        } else if s.via_host() {
            (!port_open("127.0.0.1", port_of(s))).then(|| {
                format!(
                    "nothing is listening on 127.0.0.1:{}, which is where `{}` points from inside a sandbox",
                    port_of(s),
                    s.host()
                )
            })
        } else {
            container_problem(s.host(), port_of(s))
        };
        if let Some(p) = problem {
            problems.push(format!("{}: {p}", s.name));
        }
    }

    let named = entries
        .iter()
        .map(|e| e.name())
        .collect::<Vec<_>>()
        .join(", ");
    if problems.is_empty() {
        return Check::ok("mcp", named);
    }
    Check::warn(
        "mcp",
        problems.join("; "),
        format!(
            "a managed one starts from the window's integrations screen; one of your \
             own is published on 127.0.0.1 and named as `{}` in its url",
            mcp::HOST_ALIAS
        ),
    )
}

/// Whether an MCP url names one of this machine's containers, which no
/// sandbox can resolve. `None` for any other host, which is somewhere a
/// sandbox can be given a rule for.
fn container_problem(name: &str, port: &str) -> Option<String> {
    probe(&["docker", "inspect", name, "--format", "{{.Name}}"])?;
    Some(format!(
        "`{name}` is a container here, and a sandbox cannot reach containers by name; \
         publish it on 127.0.0.1:{port} and use `http://{}:{port}`",
        mcp::HOST_ALIAS
    ))
}

fn port_of(s: &mcp::Server) -> &str {
    s.endpoint.rsplit_once(':').map_or("", |(_, p)| p)
}

fn port_open(host: &str, port: &str) -> bool {
    let Ok(mut addrs) = format!("{host}:{port}").to_socket_addrs() else {
        return false;
    };
    addrs.any(|a| TcpStream::connect_timeout(&a, MCP_CONNECT_TIMEOUT).is_ok())
}

/// Whether the skills the config names are where it says they are.
///
/// A skill is a directory the agent loads on sight, so the failure is quiet in
/// the same way a stale provider name is: nothing errors, the session simply
/// comes up without it and the agent no longer knows how to do the thing you
/// wrote down. Here is the only place that can be said before it happens.
fn check_skills(configured: &[skills::Skill]) -> Check {
    let problems: Vec<String> = configured
        .iter()
        .filter_map(|s| s.problem().map(|p| format!("{}: {p}", s.name)))
        .collect();
    let named = configured
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if problems.is_empty() {
        return Check::ok("skills", named);
    }
    Check::warn(
        "skills",
        problems.join("; "),
        format!(
            "a skill is a directory with a SKILL.md in it; `skills` takes a name              under {} or a path to one",
            skills::host_skills_dir().display()
        ),
    )
}

/// `config` is the load result rather than a [`Config`], because a file that
/// cannot be read is exactly the kind of thing this command exists to say out
/// loud -- every other command refuses to run until it is fixed, so this is the
/// only place the error can be shown next to its fix.
/// Which way WSL2 is wired, when this is WSL2 at all.
///
/// Two ways of being reachable, and the difference is invisible from inside:
/// with mirrored networking the Windows side reaches this at `localhost`, and
/// with the default NAT it reaches it at an address that changes whenever WSL
/// restarts. Getting it wrong looks exactly like a firewall problem and is not
/// one, which is why this is a check rather than a paragraph in a document.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum WslNetworking {
    Mirrored,
    Nat,
}

/// `None` when this is not WSL, so an ordinary Linux box gets no line about it.
pub fn wsl_networking() -> Option<WslNetworking> {
    if !is_wsl() {
        return None;
    }
    Some(if mirrored() {
        WslNetworking::Mirrored
    } else {
        WslNetworking::Nat
    })
}

fn is_wsl() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| {
            let s = s.to_ascii_lowercase();
            s.contains("microsoft") || s.contains("wsl")
        })
        .unwrap_or(false)
}

/// Mirrored mode, from what it *does* rather than from what was configured.
///
/// The `loopback0` interface is mirrored networking's own, and unlike
/// `.wslconfig` it does not depend on `/mnt/c` being mounted or on guessing
/// which Windows user's file is in force. The config file is still consulted,
/// because a machine where the interface naming changes should still get the
/// right answer from the thing that decided it.
fn mirrored() -> bool {
    if std::path::Path::new("/sys/class/net/loopback0").exists() {
        return true;
    }
    let Ok(users) = std::fs::read_dir("/mnt/c/Users") else {
        return false;
    };
    users
        .flatten()
        .filter_map(|u| std::fs::read_to_string(u.path().join(".wslconfig")).ok())
        .any(|text| wslconfig_is_mirrored(&text))
}

/// Whether a `.wslconfig` selects mirrored networking.
///
/// Windows is not fussy about the case of either half, and the file is edited
/// by hand often enough to have stray spaces in it.
fn wslconfig_is_mirrored(text: &str) -> bool {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .any(|(k, v)| {
            k.trim().eq_ignore_ascii_case("networkingMode")
                && v.trim().eq_ignore_ascii_case("mirrored")
        })
}

/// What a client on Windows should dial to reach a server running here.
///
/// The port is passed in rather than known here: it belongs to the protocol,
/// and the protocol crate is built *on* this one, so importing it would be a
/// cycle. One caller with both is cheaper than a second copy of the number.
pub fn check_wsl(port: u16) -> Option<Check> {
    match wsl_networking()? {
        WslNetworking::Mirrored => Some(Check::ok(
            "wsl",
            format!("mirrored networking: a client on Windows uses localhost:{port}"),
        )),
        WslNetworking::Nat => {
            let addrs = own_addresses();
            let address = addrs.first().cloned().unwrap_or_else(|| "<this vm>".into());
            Some(Check::warn(
                "wsl",
                format!("NAT networking: a client on Windows uses {address}:{port}, not localhost"),
                "that address changes when WSL restarts, and every restart then needs \
                 pairing again with the new one. `networkingMode=mirrored` in \
                 %USERPROFILE%\\.wslconfig makes it localhost and keeps it there",
            ))
        }
    }
}

/// This machine's non-loopback addresses, best effort.
fn own_addresses() -> Vec<String> {
    let Ok(text) = std::fs::read_to_string("/proc/net/fib_trie") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(addr) = line.trim().strip_prefix("|-- ") else {
            continue;
        };
        if !lines.peek().is_some_and(|n| n.contains("LOCAL")) {
            continue;
        }
        if let Ok(ip) = addr.trim().parse::<std::net::IpAddr>()
            && !ip.is_loopback()
        {
            let s = ip.to_string();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

pub fn run(backend: &dyn Backend, config: &Result<Config, config::Error>) -> Vec<Check> {
    let mut checks = vec![check_version(), check_config(config), backend.health()];
    let sbx = sbx_client(config);
    checks.extend(check_sbx_diagnose(&sbx));
    checks.push(check_sbx_policy(&sbx));
    // systemd's, so Linux's. On a Mac launchd starts the daemon, and on Windows
    // it is started per user by the CLI itself; there `sbx diagnose` above and
    // the backend's health are what say it is answering.
    if cfg!(target_os = "linux") {
        checks.push(check_sbx_daemon_unit());
    }
    checks.push(check_docker());
    // `hurad attach` on Unix runs the session through a host tmux pane. On
    // Windows nothing does: a worktree session's multiplexer is checked with
    // the rest of what worktrees need, and only when they are on.
    if cfg!(unix) {
        checks.push(check_tmux());
    }
    if cfg!(target_os = "linux") {
        checks.push(check_linger());
    }
    checks.push(check_image());
    checks.extend(check_template());
    checks.extend(check_toolchains());
    // Only when the file names some, since the check is about the file being
    // right rather than about providers existing.
    if let Ok(cfg) = config
        && !cfg.providers().is_empty()
    {
        checks.push(check_config_providers(backend, cfg.providers()));
    }
    // Same reasoning: the check is about the file being right, so it only runs
    // when the file says something.
    if let Ok(cfg) = config
        && !cfg.mcp().is_empty()
    {
        checks.push(check_mcp(cfg.mcp()));
    }
    if let Ok(cfg) = config
        && !cfg.skills().is_empty()
    {
        checks.push(check_skills(cfg.skills()));
    }
    if let Ok(cfg) = config {
        checks.extend(check_azure(cfg.credentials()));
        checks.extend(check_github(cfg.credentials()));
        if cfg.credentials().iter().any(|c| {
            c.github_host()
                .is_some_and(|h| h != crate::forge::GITHUB_HOST)
        }) {
            checks.extend(check_github_hosts(cfg.credentials(), &policies()));
        }
    }
    checks
}

/// Every policy a session can be created with, shipped and your own, each
/// with the global lists' rules beside its own, as every sandbox has them.
fn policies() -> Vec<(String, Vec<sbx_client::RuleSpec>)> {
    use crate::policy;
    let lists = crate::endpoints::Lists::load()
        .map(|l| l.rules())
        .unwrap_or_default();
    policy::TEMPLATES
        .iter()
        .map(|t| t.name.to_string())
        .chain(policy::user_templates().into_iter().map(|t| t.name))
        .filter_map(|name| {
            let mut rules = policy::resolve(&name).ok()?.rules;
            rules.extend(lists.iter().cloned());
            Some((name, rules))
        })
        .collect()
}

/// Which policies open the host of each `github` credential that is not for
/// github.com.
///
/// No shipped template opens a GHE.com host, so until a policy of your own
/// does, a session given the credential is refused its clone. Said here as
/// well as at create, since this is where a new credential gets looked at.
fn check_github_hosts(
    credentials: &[crate::credentials::Credential],
    policies: &[(String, Vec<sbx_client::RuleSpec>)],
) -> Vec<Check> {
    credentials
        .iter()
        .filter_map(|c| Some((c, c.github_host()?)))
        .filter(|(_, host)| *host != crate::forge::GITHUB_HOST)
        .map(|(c, host)| {
            let api = crate::forge::github_api_host(host);
            let opening: Vec<&str> = policies
                .iter()
                .filter(|(_, rules)| {
                    let reach = crate::policy::github_reach(rules, host, "owner", "repo");
                    reach.git && reach.api
                })
                .map(|(name, _)| name.as_str())
                .collect();
            if opening.is_empty() {
                Check::warn(
                    "github",
                    format!(
                        "`{}` is for {host}, and no policy opens git there and {api}, so a \
                         session given it is refused its clone",
                        c.name
                    ),
                    format!(
                        "add rules for {host}'s info/refs, git-upload-pack and git-receive-pack \
                         paths and for {api} to a policy of your own in {}, as \
                         docs/policy.md shows",
                        crate::policy::user_dir().display()
                    ),
                )
            } else {
                Check::ok(
                    "github",
                    format!("`{}` ({host}): opened by {}", c.name, opening.join(", ")),
                )
            }
        })
        .collect()
}

/// Whether each `github` credential reaches git as well as the API.
///
/// git needs the token in another form than `gh` does, and only a `command`
/// can be wrapped to store it (see [`crate::credentials`]). From a `ref` a
/// session still has `gh` and still clones a public repository, so this is a
/// warning; but a push or a private clone is refused with "could not read
/// Username", which says nothing about why. Silent for a `command`, the
/// usual case, since there is nothing to check without spending the token.
fn check_github(credentials: &[crate::credentials::Credential]) -> Vec<Check> {
    use crate::credentials::{Delivery, Source};
    credentials
        .iter()
        .filter(|c| {
            matches!(
                c.delivery,
                Delivery::GitHub {
                    source: Source::Ref(_),
                    ..
                }
            )
        })
        .map(|c| {
            Check::warn(
                "github",
                format!(
                    "`{}` is a `ref`, which reaches GitHub's API but not git: no push, and no \
                     private clone",
                    c.name
                ),
                "give it a `command` that prints the token instead, such as \
                 `op read 'op://Private/github/token'`",
            )
        })
        .collect()
}

/// Whether each `azure-cli` credential's `az` can mint a token here.
///
/// The sandbox runtime runs it, so a signed-out `az` is not a failure until a
/// session asks for a token, and then it is every Azure call in the session
/// failing at once with an error from inside the sandbox. Asked for the
/// token's expiry rather than the token, so nothing secret is printed.
fn check_azure(credentials: &[crate::credentials::Credential]) -> Vec<Check> {
    use crate::credentials::Delivery;
    credentials
        .iter()
        .filter_map(|c| match &c.delivery {
            Delivery::Azure { az, resources } => Some((c, az, resources)),
            _ => None,
        })
        .map(|(c, az, resources)| {
            let first = &resources[0].resource;
            // Through the same shell the runtime gives a credential's command,
            // which on Windows is Git Bash rather than none at all.
            let Some(shell) = crate::host::posix_shell() else {
                return Check::fail(
                    "azure",
                    format!("`{}`: no POSIX shell to ask {az} through", c.name),
                    "install Git for Windows",
                );
            };
            let out = crate::host::command(shell)
                .arg("-c")
                .arg(format!(
                    "{az} account get-access-token --resource {} --query expiresOn -o tsv",
                    crate::seed::sh_quote(first)
                ))
                .output();
            match out {
                Ok(o) if o.status.success() => Check::ok(
                    "azure",
                    format!(
                        "`{}`: {az} is signed in; {} resource{}",
                        c.name,
                        resources.len(),
                        if resources.len() == 1 { "" } else { "s" }
                    ),
                ),
                Ok(o) => Check::fail(
                    "azure",
                    format!(
                        "`{}`: {az} could not mint a token for {first}: {}",
                        c.name,
                        String::from_utf8_lossy(&o.stderr)
                            .lines()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or("no reason given")
                            .trim()
                    ),
                    "az login, as the user hurad runs as",
                ),
                Err(e) => Check::fail(
                    "azure",
                    format!("`{}`: {}", c.name, crate::plain::spawn(az, &e)),
                    "install the Azure CLI, or set `az = \"/path/to/az\"` in the credential",
                ),
            }
        })
        .collect()
}

fn check_config(config: &Result<Config, config::Error>) -> Check {
    match config {
        Err(e) => Check::fail(
            "config",
            e.to_string(),
            "fix the file, or delete it to go back to the defaults",
        ),
        Ok(c) if c.present => Check::ok("config", c.path.display().to_string()),
        Ok(c) => Check::ok("config", format!("{} (defaults)", c.path.display())),
    }
}

/// Whether the providers the config file ticks by default are credentials it
/// defines.
///
/// A name that is not is the quietest failure hura has: the create form simply
/// does not tick it, the sandbox comes up without the credential, and the clone
/// fails for what looks like an authentication problem several steps later.
fn check_config_providers(backend: &dyn Backend, named: &[String]) -> Check {
    let existing = match backend.providers() {
        Ok(list) => list,
        Err(_) => return Check::ok("providers", "not checked"),
    };
    let missing: Vec<&str> = named
        .iter()
        .map(String::as_str)
        .filter(|n| !existing.iter().any(|p| p.name == *n))
        .collect();
    if missing.is_empty() {
        return Check::ok("providers", named.join(", "));
    }
    Check::warn(
        "providers",
        format!("no credential named {}", missing.join(", ")),
        "add it under [credentials.NAME], or fix `providers` in the config file",
    )
}

/// Print the report. Returns the process exit code.
pub fn report(checks: &[Check]) -> i32 {
    for c in checks {
        println!("[{}] {:<12} {}", c.level.tag(), c.name, c.detail);
        if c.level != Level::Ok
            && let Some(fix) = &c.fix
        {
            println!("{:>8} fix: {fix}", "");
        }
    }

    let failed = checks.iter().filter(|c| c.level == Level::Fail).count();
    let warned = checks.iter().filter(|c| c.level == Level::Warn).count();
    let warnings = if warned == 1 { "warning" } else { "warnings" };
    println!();
    if failed > 0 {
        println!("{failed} failed, {warned} {warnings}");
        1
    } else if warned > 0 {
        println!("all required checks passed, {warned} {warnings}");
        0
    } else {
        println!("all checks passed");
        0
    }
}

/// The fix a stale variant is given has to be the command that rebuilds *that*
/// variant, not the base image: rebuilding the base is what made it stale.
#[cfg(test)]
mod toolchain_tests {
    use super::rebuild_commands;

    #[test]
    fn a_stale_variant_is_told_how_to_rebuild_itself() {
        assert_eq!(
            rebuild_commands(&["hura-sandbox:dotnet".to_string()]),
            ["hurad image build --toolchain dotnet"]
        );
        // The tag joins with `-`, the flag takes `,`.
        assert_eq!(
            rebuild_commands(&["hura-sandbox:dotnet-rust".to_string()]),
            ["hurad image build --toolchain dotnet,rust"]
        );
        // One command each, since each is its own build.
        assert_eq!(
            rebuild_commands(&["hura-sandbox:dotnet".into(), "hura-sandbox:rust".into()]).len(),
            2
        );
        // Nothing invented from something that is not a tag.
        assert!(rebuild_commands(&["hura-sandbox".to_string()]).is_empty());
    }
}

#[cfg(test)]
mod wsl_tests {
    use super::*;

    /// Windows is not fussy about case and the file is hand-edited, so neither
    /// half can be matched exactly.
    #[test]
    fn a_wslconfig_selecting_mirrored_is_recognised_however_it_is_written() {
        for yes in [
            "[wsl2]\nnetworkingMode=mirrored",
            "[wsl2]\nnetworkingMode = Mirrored\n",
            "[wsl2]\nNETWORKINGMODE=MIRRORED",
            "[wsl2]\nmemory=8GB\nnetworkingMode=mirrored\nswap=0",
        ] {
            assert!(wslconfig_is_mirrored(yes), "{yes:?}");
        }
        for no in [
            "",
            "[wsl2]\nmemory=8GB",
            "[wsl2]\nnetworkingMode=nat",
            // A mode named in a comment is not the mode in force.
            "[wsl2]\n# networkingMode is mirrored on the other machine",
        ] {
            assert!(!wslconfig_is_mirrored(no), "{no:?}");
        }
    }

    /// The check has to be silent on an ordinary Linux box: a line about WSL
    /// where there is no WSL is noise in the one command people read closely.
    #[test]
    fn there_is_no_wsl_line_unless_this_is_wsl() {
        assert_eq!(check_wsl(17671).is_some(), wsl_networking().is_some());
        if !is_wsl() {
            assert!(check_wsl(17671).is_none());
        }
    }

    /// Whichever way it is wired, the advice names the port a client dials --
    /// which is the whole content of it.
    #[test]
    fn the_wsl_advice_carries_the_port_it_was_given() {
        if let Some(check) = check_wsl(12345) {
            assert!(check.detail.contains("12345"), "{}", check.detail);
        }
    }
}

#[cfg(test)]
mod github_tests {
    use super::*;
    use crate::credentials::{Credential, Kind, Source};

    /// Only a reference is worth a line: a command reaches git and the API
    /// alike, and the other kinds have no git form to miss.
    #[test]
    fn only_a_github_reference_is_warned_about() {
        let checks = check_github(&[
            Credential::value("cmd", Kind::GitHub, Source::Command("gh auth token".into())),
            Credential::value("vault", Kind::GitHub, Source::Ref("op://P/gh/token".into())),
            Credential::value(
                "ado",
                Kind::AzureDevOpsPat,
                Source::Ref("op://P/ado/pat".into()),
            ),
        ]);
        let [check] = checks.as_slice() else {
            panic!(
                "one warning: {:?}",
                checks.iter().map(|c| &c.detail).collect::<Vec<_>>()
            );
        };
        assert_eq!(check.level, Level::Warn);
        assert!(check.detail.contains("`vault`"), "{}", check.detail);
        assert!(check.fix.as_deref().unwrap().contains("command"));
    }

    /// A credential for a GHE.com host is said with the policies that open
    /// it, or warned about when none does; github.com's says nothing here.
    #[test]
    fn a_ghe_com_credential_is_said_with_the_policies_that_open_it() {
        let shipped: Vec<(String, Vec<sbx_client::RuleSpec>)> = crate::policy::TEMPLATES
            .iter()
            .map(|t| {
                (
                    t.name.to_string(),
                    crate::policy::parse(t.name, t.toml).unwrap(),
                )
            })
            .collect();
        let credentials = [
            Credential::value("personal", Kind::GitHub, Source::Command("true".into())),
            Credential::github("work", Source::Command("true".into()), "contoso.ghe.com"),
        ];
        let checks = check_github_hosts(&credentials, &shipped);
        let [check] = checks.as_slice() else {
            panic!(
                "one line: {:?}",
                checks.iter().map(|c| &c.detail).collect::<Vec<_>>()
            );
        };
        assert_eq!(check.level, Level::Warn);
        assert!(
            check.detail.contains("`work` is for contoso.ghe.com"),
            "{}",
            check.detail
        );
        assert!(
            check
                .fix
                .as_deref()
                .unwrap()
                .contains("api.contoso.ghe.com")
        );

        let mut with_own = shipped.clone();
        with_own.push((
            "webapp".into(),
            crate::policy::parse(
                "webapp",
                r#"
                [[rule]]
                hosts = ["contoso.ghe.com:443"]
                methods = ["GET"]
                path = "/**/info/refs*"

                [[rule]]
                hosts = ["contoso.ghe.com:443"]
                methods = ["POST"]
                path = "/**/git-upload-pack"

                [[rule]]
                hosts = ["api.contoso.ghe.com:443"]
                "#,
            )
            .unwrap(),
        ));
        let checks = check_github_hosts(&credentials, &with_own);
        let [check] = checks.as_slice() else {
            panic!();
        };
        assert_eq!(check.level, Level::Ok);
        assert_eq!(check.detail, "`work` (contoso.ghe.com): opened by webapp");
    }
}
