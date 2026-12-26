//! `hurad` - run several coding agents in parallel, each in its own sandbox.
//!
//! One binary for the whole Linux side: the server the desktop application
//! dials, and the commands for the machine it runs on. It absorbed `hura` in
//! v0.4.0 -- there used to be a second binary carrying this CLI and a terminal
//! interface beside it, and keeping two front ends honest about one set of
//! sessions cost more than the terminal one was worth. The window is the
//! interactive surface now; this is everything else.
//!
//! Argument parsing, printing, and [`attach`] -- the one piece that is
//! genuinely about the terminal this process was started in. Every behaviour
//! belongs to [`hura_core`], which is what lets the window and this agree.

mod access;
mod attach;
mod auth;
#[cfg(windows)]
mod console;
mod forward;
mod hibernate;
#[cfg(windows)]
mod job;
mod push;
mod qr;
mod relay;
mod restart;
mod rpc;
mod schedule;
mod serve;
mod share;
mod signin;
mod stream;
mod tls;
mod when;

use std::io::IsTerminal as _;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use hura_client as remote;
use hura_core::backend::Backends;
use hura_core::{
    chat, config, doctor, endpoints, events, image, mcp, naming, ops, pane, policy, queue, repos,
    session, store, toolchain, update,
};
use hura_proto::{DEFAULT_PORT, Pairing};

use auth::Tokens;
use config::Config;
use hura_core::state;
use session::{Session, State};
use store::Store;

#[derive(Parser)]
#[command(
    name = "hurad",
    version,
    about = "Parallel coding agents in Docker Sandboxes, and the server for them"
)]
struct Cli {
    /// Ask a paired `hurad` instead of this machine's own sandboxes.
    ///
    /// `--server` alone when one server is paired, `--server=<name>` otherwise;
    /// `hurad remotes` lists them. The name has to be attached with `=`, because
    /// a detached value cannot be told apart from the subcommand -- `hurad
    /// --server ls` would otherwise mean a server called `ls`.
    ///
    /// Reading commands work over a connection. The ones that need this
    /// terminal, or that change a session, do not yet.
    #[arg(
        long,
        global = true,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "",
        value_name = "NAME"
    )]
    server: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Listen. The default when no command is given.
    Serve(Serve),
    /// Print a pairing string for a new client, once.
    Pair {
        /// What the client is, so this token can be revoked without the others.
        #[arg(default_value = "client")]
        name: String,
        /// The host a client should dial, when it is not this machine's own
        /// name -- a WSL server reached from Windows, or a box behind a
        /// forwarded port.
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value_t = DEFAULT_PORT)]
        port: u16,
        /// Print only the pairing string, not the QR code a phone scans. The
        /// code is also left out when the output is not a terminal.
        #[arg(long)]
        no_qr: bool,
    },
    /// The tokens this server accepts.
    Tokens,
    /// Stop accepting a token.
    Revoke { name: String },
    /// The MCP servers in the config file, and what each managed one is doing.
    Mcp {
        /// Start, restart or stop one of them. Omit to list.
        #[arg(long, value_name = "ACTION")]
        action: Option<McpAction>,
        /// Which one. Required with --action.
        name: Option<String>,
    },
    /// The secret names this server holds. Never the values.
    Secrets,
    /// Store a secret a managed MCP server needs.
    ///
    /// The value is read from stdin, not from an argument: an argument lands in
    /// the shell history and in `ps` output, and this is a credential that a
    /// container will hold for months.
    ///
    ///   printf %s "$TOKEN" | hurad secret SENTRY_TOKEN
    Secret {
        name: String,
        /// Forget it instead of storing one.
        #[arg(long)]
        forget: bool,
    },
    /// The skills a client has uploaded into this server's library.
    Skills,
    /// Check that everything hura depends on is present and working.
    Doctor,
    /// Ask macOS for the permissions agents need, granted to hurad once.
    ///
    /// Full Disk Access, so reading Downloads or Desktop never waits on a
    /// prompt nobody sees; Screen Recording and Accessibility, for an agent
    /// that screenshots or clicks in an app. `hurad doctor` says which are
    /// missing. Elsewhere there is nothing to grant.
    Grant,
    /// The check `doctor` and `grant` run as hurad itself. Not for typing.
    #[command(hide = true)]
    AccessProbe {
        #[arg(long)]
        request: bool,
    },
    /// Carry a port inside a session's sandbox to a loopback port here. Run by
    /// the server for each preview; not for typing.
    #[command(hide = true)]
    Relay {
        sandbox: String,
        port: u16,
        host: String,
    },
    /// Print an agent account's access token, refreshed first when it is
    /// about to expire. Run by the sandbox runtime for a Codex account's
    /// secret; not for typing.
    #[command(hide = true)]
    AgentToken {
        agent: String,
        file: std::path::PathBuf,
    },

    /// Start a session: create a sandbox, clone the repo, cut a work branch.
    New(NewArgs),

    /// What is waiting to start, and what is waiting to be said.
    ///
    /// Sessions are added with `hurad new --at` or `--queue`, and started by
    /// `hurad serve`, which keeps going through a restart. Without an action,
    /// lists what is waiting.
    Queue {
        #[command(subcommand)]
        action: Option<QueueAction>,
    },

    /// List sessions, reconciled against the sandbox runtime.
    #[command(alias = "list")]
    Ls,

    /// Attach to a session's agent. Detach with Ctrl-b d.
    Attach {
        /// Session name.
        name: String,
    },

    /// Print a session's diff against the branch it started from.
    Diff {
        /// Session name.
        name: String,
    },

    /// Print the rules on a session's sandbox.
    Policy {
        /// Session name.
        name: String,

        /// Widen egress to the package registries, without restarting the
        /// agent -- for the task that turns out to need a dependency
        /// installed. This was `w` in the terminal interface.
        #[arg(long)]
        widen: bool,

        /// Tighten it back again. This was `t`.
        #[arg(long, conflicts_with = "widen")]
        tighten: bool,
    },

    /// Print a session's recent allow/deny decisions, newest first.
    Events {
        /// Session name.
        name: String,
    },

    /// Follow a session's events and agent state as they happen.
    ///
    /// Needs `--server`: the stream is the server's to push, and a session on
    /// this machine is already being watched by the TUI.
    Watch {
        /// Session name.
        name: String,
    },

    /// Pair with an `hurad`, using the string `hurad pair` printed.
    Connect {
        /// `hura://host:port/<token>#<fingerprint>`.
        pairing: String,

        /// What to call it. Defaults to the server's host.
        #[arg(long)]
        name: Option<String>,
    },

    /// The servers this machine is paired with.
    Remotes {
        /// Forget one, by name.
        #[arg(long)]
        forget: Option<String>,
    },

    /// List the policy templates: the ones shipped with this binary, then your own in ~/.config/hura/policies.
    Policies,

    /// List the toolchains a sandbox image can be built with: the ones shipped with this binary, and your own in ~/.config/hura/toolchains.
    Toolchains,

    /// Show the defaults read from the config file, and where they came from.
    Config {
        /// Write a commented starter file. Refuses to overwrite one.
        #[arg(long)]
        init: bool,

        /// Print the file's path and nothing else.
        #[arg(long)]
        path: bool,
    },

    /// Manage the sandbox image.
    Image {
        #[command(subcommand)]
        action: ImageAction,
    },

    /// Update hurad itself to the newest published release.
    #[command(alias = "self-update")]
    Update {
        /// Say what an update would do, and do none of it.
        #[arg(long)]
        check: bool,

        /// Install one named release, like `v0.1.0`. Defaults to the newest.
        #[arg(long)]
        tag: Option<String>,

        /// Install even when the newest release is what is already running.
        #[arg(long)]
        force: bool,
    },

    /// The global endpoint allow and block lists, applied to every new sandbox.
    ///
    /// Prints them with no flags. `--allow` and `--block` are what the terminal
    /// interface's `A` and `B` did against a denial in the events feed, and are
    /// the only way to edit these lists since that went: nothing else writes
    /// them, and a list you can only read is a list that rots.
    ///
    /// This records the rule for sandboxes started from now on. It does not
    /// touch a session that is already running; the window's events pane does
    /// that, for one session at a time.
    Endpoints {
        /// Put an endpoint on the allow list, e.g. `crates.io:443`.
        #[arg(long, value_name = "ENDPOINT")]
        allow: Option<String>,

        /// Put an endpoint on the block list.
        #[arg(long, value_name = "ENDPOINT", conflicts_with = "allow")]
        block: Option<String>,

        /// Narrow an `--allow` to one method and path glob, e.g.
        /// `GET /org/_packaging/feed/nuget/v3/**`, or a bare path for GET.
        /// Repeatable; nothing else on the endpoint is opened.
        #[arg(long = "path", value_name = "[METHOD] PATH", requires = "allow")]
        paths: Vec<String>,
    },

    /// Delete sessions and their sandboxes.
    #[command(alias = "delete")]
    Rm {
        /// Session names to remove.
        #[arg(required = true)]
        names: Vec<String>,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum McpAction {
    Start,
    Restart,
    Stop,
}

#[derive(clap::Args)]
struct Serve {
    /// Address to listen on. Loopback by default: anything else is reachable
    /// from the network, and an authenticated client can create containers here.
    #[arg(long, default_value = "127.0.0.1")]
    bind: String,
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,
    /// An extra name or address to put in the certificate. Repeatable.
    #[arg(long = "san")]
    sans: Vec<String>,
}

#[derive(clap::Args)]
struct NewArgs {
    /// Repository to clone inside the sandbox. Defaults to `repo` in the
    /// config file.
    #[arg(long)]
    repo: Option<String>,

    /// Session name. Derived from the task when omitted.
    #[arg(long)]
    name: Option<String>,

    /// What the agent should do. Becomes the agent's opening prompt.
    #[arg(long, default_value = "")]
    task: String,

    /// Branch to clone from. Defaults to `base` in the config file, else the
    /// remote's default branch.
    #[arg(long)]
    base: Option<String>,

    /// Policy to apply: a template name, or a path to a template file (TOML).
    ///
    /// Defaults to `policy` in the config file, else `feature-work`. See
    /// `hurad policies` for the templates; a spec containing a `/` or ending in
    /// `.toml` is always read as a path.
    #[arg(long)]
    policy: Option<String>,

    /// Credential provider to attach. Repeatable. Any given here replace
    /// `providers` in the config file rather than adding to them.
    #[arg(long = "provider")]
    providers: Vec<String>,

    /// Toolchain the sandbox should carry. Repeatable, or comma-separated.
    ///
    /// Each set of toolchains is an image of its own, layered onto the base
    /// image and built on first use, at the versions the checkout pins;
    /// `hurad toolchains` lists them. A toolchain also opens its package
    /// registries for reading, on this session's sandbox and no other.
    #[arg(long = "toolchain", value_delimiter = ',')]
    toolchains: Vec<String>,

    /// Create the sandbox and clone, but do not start the agent.
    #[arg(long)]
    no_start: bool,

    /// The agent: `claude` (Claude Code) or `codex` (OpenAI's Codex).
    /// Defaults to `claude`.
    #[arg(long)]
    agent: Option<String>,
    /// What the agent is: `chat`, drawn by the window, or `terminal`, the
    /// agent's own interface in tmux. Defaults to `interface` in the config
    /// file, else `chat`.
    #[arg(long, value_parser = parse_interface)]
    interface: Option<chat::Interface>,
    /// The model the agent starts on: for Claude Code `opus`, `sonnet`,
    /// `haiku`, or a model id; for Codex a model id. Defaults to the agent's
    /// own default.
    #[arg(long)]
    model: Option<String>,
    /// A plain `git worktree` on this machine instead of a sandbox, running
    /// with this machine's own rights. Needs `worktrees = true` in the config
    /// file, and `--repo` to be a checkout on this machine.
    #[arg(long)]
    worktree: bool,

    /// Start it later rather than now: `02:00` (the next time it is two
    /// o'clock here), `2026-11-20 14:30`, or `+90m`, `+2h`, `+1d`.
    ///
    /// Kept by `hurad serve`, which starts it at that time whether or not
    /// anything is connected, and after a restart of the server or of this
    /// machine.
    #[arg(long, conflicts_with = "queue")]
    at: Option<String>,

    /// Add it to the queue instead, to start once fewer than `queue_limit`
    /// sessions are running. Started by `hurad serve`.
    #[arg(long)]
    queue: bool,
}

fn parse_interface(text: &str) -> Result<chat::Interface, String> {
    chat::Interface::parse(text).ok_or_else(|| format!("`{text}` is not `chat` or `terminal`"))
}

#[derive(Subcommand)]
enum QueueAction {
    /// Take a waiting session or message off the queue.
    Rm { id: u64 },
    /// Start a waiting session now, whatever the limit says.
    Start { id: u64 },
    /// Say something to a session's agent once it has finished what it is
    /// doing, after anything already waiting for it.
    Say {
        /// Session name.
        name: String,
        /// Not before then: the forms `hurad new --at` takes. Said at that
        /// time, or when the agent's turn ends if it is busy then.
        #[arg(long)]
        at: Option<String>,
        /// What to say. Words are joined with spaces.
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ImageAction {
    /// Build the sandbox image (community base plus tmux).
    Build {
        /// Toolchain to layer in. Repeatable, or comma-separated.
        ///
        /// Builds the image carrying them on top of the base image, as a
        /// checkout pinning no versions would have it, building the base first
        /// if it is missing. Without this, the base image itself is built,
        /// which is what a session with no toolchain runs.
        #[arg(long = "toolchain", value_delimiter = ',')]
        toolchains: Vec<String>,
    },
    /// Pull the published base image, built nightly, instead of building it.
    ///
    /// From `image_registry` in the config file, ghcr.io unless it says
    /// otherwise. Replaces the local tag, so this is also how to pick up the
    /// newest agent without building anything. Images with toolchains are not
    /// published: they are built here, on the base.
    Pull,
    /// Bring the base image up to its newest published build, build the
    /// images with toolchains again on it, and remove the ones it replaced.
    ///
    /// What `hurad serve` does on its own every six hours while `auto_update`
    /// is on. A base built here after the published one is left as it is, and
    /// with `image_registry` empty nothing is pulled.
    Refresh,
    /// Write the build context for an image to a directory, to build it
    /// somewhere else.
    ///
    /// The Dockerfile and every file it copies, exactly as `image build` would
    /// build them. The nightly publishing workflow builds from this.
    Context {
        /// Toolchain to layer in. Repeatable, or comma-separated.
        #[arg(long = "toolchain", value_delimiter = ',')]
        toolchains: Vec<String>,
        /// Where to write it. Created if missing.
        dir: std::path::PathBuf,
    },
}

fn main() -> ExitCode {
    // Before the arguments are even parsed. A release downloaded by an earlier
    // run is put in place here and nowhere else, so the swap can never land
    // halfway through a command -- and `exec` rather than carrying on, because
    // this process is still the old binary and a caller who restarted to pick
    // up an update should not have to restart twice.
    //
    // `exec` replaces this process image, so nothing below runs on that path.
    // If it returns at all it failed, and carrying on as the version we already
    // are is the right answer: the update is not worth refusing to start over.
    //
    // Not for `relay`, which is not a start: it is the server running its own
    // binary again for a forward, and the server reads what it prints. One that
    // updated would swap the file under the server and then run as a version
    // the server is not.
    let relay = std::env::args_os().nth(1).is_some_and(|a| a == "relay");
    let applied = if relay { None } else { update::apply_staged() };
    // On Windows, which has no `exec`, the new binary runs as a child on this
    // console and this process waits for it and leaves with its code: see
    // `restart::run_in_place`.
    if let Some(at) = applied {
        match restart::run_in_place(&at) {
            Ok(code) => return ExitCode::from(code),
            Err(err) => eprintln!(
                "hurad: updated to {}, but could not restart: {err}",
                at.display()
            ),
        }
    }

    let cli = Cli::parse();

    // Before anything else, because a file that cannot be read has to stop the
    // command rather than be quietly replaced by the built-in defaults -- the
    // one exception being `doctor`, whose job is to say what is wrong.
    let loaded = Config::load();
    let cfg = match (&loaded, &cli.command) {
        (Ok(c), _) => c.clone(),
        (Err(_), Some(Command::Doctor)) => Config::default(),
        (Err(e), _) => {
            eprintln!("hurad: {e}");
            return ExitCode::FAILURE;
        }
    };

    // Every command that works on a session goes through this rather than a
    // client of its own.
    let backends = Backends::from_config(&cfg);

    // Read out before the match, which moves `cli.command`.
    let chosen = cli.server.clone();

    let result = match cli.command {
        // No subcommand: listen. This used to open a terminal interface, and
        // before that `hurad serve` was a subcommand you had to name. Serving is
        // what the machine this runs on is for.
        None => serve(Serve {
            bind: "127.0.0.1".into(),
            port: DEFAULT_PORT,
            sans: Vec::new(),
        }),
        Some(Command::Serve(s)) => serve(s),
        Some(Command::Pair {
            name,
            host,
            port,
            no_qr,
        }) => pair(&name, host, port, no_qr),
        Some(Command::Tokens) => list_tokens(),
        Some(Command::Revoke { name }) => revoke(&name),
        Some(Command::Mcp { action, name }) => mcp(action, name),
        Some(Command::Secrets) => list_secrets(),
        Some(Command::Secret { name, forget }) => secret(&name, forget),
        Some(Command::Skills) => list_skills(),
        Some(Command::Relay {
            sandbox,
            port,
            host,
        }) => relay::run(&sandbox, port, &host).map_err(Into::into),
        Some(Command::AgentToken { agent, file }) => {
            if agent == "codex" {
                hura_core::chatgpt::access_token(&file).map(|token| println!("{token}"))
            } else {
                Err(format!("hura keeps no refreshing token for `{agent}`"))
            }
            .map_err(Into::into)
        }
        Some(Command::Doctor) => {
            let mut checks = doctor::run(backends.sandboxed(), &loaded);
            // Appended here rather than inside `doctor::run`, because both need
            // things the core does not have: the protocol's port, and a client
            // for it.
            checks.extend(doctor::check_wsl(DEFAULT_PORT));
            checks.extend(remote::checks());
            checks.extend(access::checks());
            // Only when they are on: a server that never asked for them has
            // nothing to be missing.
            if cfg.worktrees {
                checks.push(backends.of_kind(session::Kind::Worktree).health());
            }
            return match doctor::report(&checks) {
                0 => ExitCode::SUCCESS,
                _ => ExitCode::FAILURE,
            };
        }
        Some(Command::Grant) => access::grant().map_err(Into::into),
        Some(Command::AccessProbe { request }) => access::probe(request),
        Some(Command::Config { init, path }) => cmd_config(&cfg, init, path),
        Some(Command::New(args)) if args.at.is_some() || args.queue => cmd_enqueue(args, &cfg),
        Some(Command::New(args)) => cmd_new(&backends, args, &cfg),
        Some(Command::Queue { action }) => cmd_queue(action, &cfg),
        Some(Command::Ls) => match server(chosen.as_deref()) {
            Ok(Some(r)) => remote_ls(&r),
            Ok(None) => cmd_ls(&backends),
            Err(e) => Err(e),
        },
        Some(Command::Attach { name }) => cmd_attach(&backends, &name),
        Some(Command::Diff { name }) => match server(chosen.as_deref()) {
            Ok(Some(r)) => remote_diff(&r, &name),
            Ok(None) => cmd_diff(&backends, &name),
            Err(e) => Err(e),
        },
        Some(Command::Policy {
            name,
            widen,
            tighten,
        }) => match server(chosen.as_deref()) {
            // Reading works over a connection; changing a policy does not yet,
            // and saying so beats printing the remote policy as though the
            // flag had been honoured.
            Ok(Some(_)) if widen || tighten => {
                Err("--widen and --tighten need the machine the sandbox is on".into())
            }
            Ok(Some(r)) => remote_policy(&r, &name),
            Ok(None) => cmd_policy(&backends, &name, widen, tighten),
            Err(e) => Err(e),
        },
        Some(Command::Events { name }) => match server(chosen.as_deref()) {
            Ok(Some(r)) => remote_events(&r, &name),
            Ok(None) => cmd_events(&backends, &name),
            Err(e) => Err(e),
        },
        Some(Command::Watch { name }) => match server(chosen.as_deref()) {
            Ok(Some(r)) => remote_watch(&r, &name),
            Ok(None) => Err("watch needs a server: try `hurad --server watch <name>`".into()),
            Err(e) => Err(e),
        },
        Some(Command::Connect { pairing, name }) => cmd_connect(&pairing, name.as_deref()),
        Some(Command::Remotes { forget }) => cmd_remotes(forget.as_deref()),
        Some(Command::Policies) => {
            println!("{}", policy::help());
            return ExitCode::SUCCESS;
        }
        Some(Command::Toolchains) => {
            println!("{}", toolchain::help());
            return ExitCode::SUCCESS;
        }
        Some(Command::Image { action }) => match action {
            ImageAction::Build { toolchains } => match toolchain::resolve(&toolchains) {
                Ok(chains) => image::build_variant(&chains).map_err(Into::into),
                Err(e) => Err(e.into()),
            },
            ImageAction::Pull => match cfg.image_registry() {
                Some(registry) => image::pull(registry).map_err(Into::into),
                None => Err(format!(
                    "`image_registry` is empty in {}, so images are only built here: try `hurad image build`",
                    cfg.path.display()
                )
                .into()),
            },
            ImageAction::Refresh => {
                let done = image::refresh(cfg.image_registry());
                report_refresh(&done);
                if done.failed.is_empty() {
                    Ok(())
                } else {
                    Err("some images were not refreshed".into())
                }
            }
            ImageAction::Context { toolchains, dir } => match toolchain::resolve(&toolchains) {
                Ok(chains) => image::write_build_context(&chains, &dir).map_err(Into::into),
                Err(e) => Err(e.into()),
            },
        },
        Some(Command::Update { check, tag, force }) => cmd_update(check, tag.as_deref(), force),
        Some(Command::Endpoints {
            allow,
            block,
            paths,
        }) => cmd_endpoints(allow.as_deref(), block.as_deref(), &paths),
        Some(Command::Rm { names }) => cmd_rm(&backends, names),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("hurad: {e}");
            ExitCode::FAILURE
        }
    }
}

type Fallible = Result<(), Box<dyn std::error::Error>>;

/// The server a command should talk to, if any.
///
/// `None` is the ordinary case: this machine's own sandboxes, through the
/// sandbox runtime, exactly as before. The flag is what turns `hura` into a
/// client of something else, which is also the second implementation of the
/// protocol, and the reason it exists before there is a user interface.
fn server(flag: Option<&str>) -> Result<Option<remote::Remote>, Box<dyn std::error::Error>> {
    let Some(name) = flag else {
        return Ok(None);
    };
    // `--server` with nothing after it means "the paired one", which is what a
    // machine with a single server almost always wants to say.
    let wanted = (!name.is_empty()).then_some(name);
    let remotes = remote::Remotes::load()?;
    Ok(Some(remotes.select(wanted)?.clone()))
}

fn cmd_connect(pairing: &str, name: Option<&str>) -> Fallible {
    // The checking and the saving are `hura_client::pair`, because the desktop
    // application's connect dialog does the same thing and two implementations
    // of "is this a server I can talk to" would be one implementation and one
    // place a mistake is silent. What is left here is what a terminal adds.
    let (remote, hello) = remote::pair(pairing, name)?;
    println!(
        "paired with `{}` at {} (hurad {})",
        remote.name,
        remote.address(),
        hello.version
    );
    println!("try: hurad --server {} ls", remote.name);
    Ok(())
}

fn cmd_remotes(forget: Option<&str>) -> Fallible {
    let mut remotes = remote::Remotes::load()?;

    if let Some(name) = forget {
        if !remotes.remove(name) {
            return Err(format!("no server named `{name}`").into());
        }
        remotes.save()?;
        println!("forgot `{name}`");
        return Ok(());
    }

    if remotes.is_empty() {
        println!("no servers paired. run `hurad pair` on one, then `hurad connect <string>`");
        return Ok(());
    }
    println!("{:<20} {:<28} CERTIFICATE", "NAME", "ADDRESS");
    for r in remotes.list() {
        println!(
            "{:<20} {:<28} {}",
            r.name,
            r.address(),
            &r.fingerprint[..16]
        );
    }
    Ok(())
}

/// The same four commands, asked of a server instead of the sandbox runtime.
///
/// Each one prints through the same helper the local path does, so the two
/// cannot drift into showing the same session differently.
fn remote_ls(remote: &remote::Remote) -> Fallible {
    let hura_proto::Reply::Ls {
        sessions,
        adopted,
        dead,
        warnings,
    } = remote.call(hura_proto::Request::Ls)?
    else {
        return Err("the server answered something other than a session list".into());
    };

    for name in &adopted {
        println!("adopted `{name}`");
    }
    for name in &dead {
        println!("`{name}` is gone");
    }
    for warning in &warnings {
        eprintln!("hurad: {warning}");
    }

    // One `Poll` per ready session, the same as the local path -- and the same
    // reasoning: a command that prints once and exits can afford it. It is a
    // round trip each rather than an exec each, which is the one place this is
    // meaningfully slower than being on the machine itself.
    let rows = sessions
        .into_iter()
        .map(|s| {
            let state = match s.state {
                State::Ready => poll_state(remote, &s.name).unwrap_or(s.state),
                other => other,
            };
            (s, state)
        })
        .collect::<Vec<_>>();

    print_sessions(&rows);
    Ok(())
}

/// The agent's state, or `None` if the server could not say.
///
/// A session that cannot be polled keeps its recorded state rather than failing
/// the whole listing: one wedged sandbox should not stop the other nine being
/// printed.
fn poll_state(remote: &remote::Remote, name: &str) -> Option<State> {
    match remote.call(hura_proto::Request::Poll { name: name.into() }) {
        Ok(hura_proto::Reply::Poll(poll)) => poll.status.map(|r| r.state),
        _ => None,
    }
}

fn remote_diff(remote: &remote::Remote, name: &str) -> Fallible {
    let stat = match remote.call(hura_proto::Request::Poll { name: name.into() })? {
        hura_proto::Reply::Poll(poll) => poll.stat,
        _ => None,
    };
    let hura_proto::Reply::Diff { body } =
        remote.call(hura_proto::Request::Diff { name: name.into() })?
    else {
        return Err("the server answered something other than a diff".into());
    };
    print_diff(stat, &body);
    Ok(())
}

fn remote_policy(remote: &remote::Remote, name: &str) -> Fallible {
    let hura_proto::Reply::Policy(view) =
        remote.call(hura_proto::Request::Policy { name: name.into() })?
    else {
        return Err("the server answered something other than a policy".into());
    };
    // The server's view, not one assembled here: the template and the global
    // lists in it are the ones that machine is enforcing with.
    print_policy(&view);
    Ok(())
}

/// Follow a session until interrupted.
///
/// The third thing to speak the protocol, after the server and the desktop
/// application, and the cheapest place to notice that a frame does not say what
/// it needs to: a terminal shows you the feed with nothing between you and it.
fn remote_watch(remote: &remote::Remote, name: &str) -> Fallible {
    use hura_proto::stream::{Channel, ClientFrame, ServerFrame};

    let stream = remote.stream()?;
    const EVENTS: u32 = 1;
    const STATUS: u32 = 2;

    stream.send(ClientFrame::Open {
        id: EVENTS,
        channel: Channel::Events {
            session: name.to_string(),
        },
    });
    stream.send(ClientFrame::Open {
        id: STATUS,
        channel: Channel::Status {
            session: name.to_string(),
        },
    });

    println!("watching {name}; Ctrl-C to stop");

    for message in stream.frames() {
        match message {
            remote::Incoming::Frame(frame) => match *frame {
                ServerFrame::Events { events, .. } => print_events(&events),
                ServerFrame::Status { poll, .. } => {
                    if let Some(report) = poll.status {
                        let detail = report
                            .detail
                            .as_deref()
                            .map(|d| format!("  {d}"))
                            .unwrap_or_default();
                        println!("-- {}{detail}", report.state);
                    }
                }
                ServerFrame::Closed {
                    reason: Some(reason),
                    ..
                } => return Err(reason.into()),
                _ => {}
            },
            remote::Incoming::Ended(reason) => {
                return match reason {
                    Some(reason) => Err(reason.into()),
                    None => Ok(()),
                };
            }
        }
    }
    Ok(())
}

fn remote_events(remote: &remote::Remote, name: &str) -> Fallible {
    let hura_proto::Reply::Events { events } =
        remote.call(hura_proto::Request::Events { name: name.into() })?
    else {
        return Err("the server answered something other than an event feed".into());
    };
    print_events(&events);
    Ok(())
}

fn cmd_new(backends: &Backends, args: NewArgs, cfg: &Config) -> Fallible {
    let repo = args.repo.or_else(|| cfg.repo.clone()).ok_or_else(|| {
        format!(
            "no repository: pass --repo, or set `repo` in {}",
            cfg.path.display()
        )
    })?;

    // A name from --name, else one made from the task -- by a model when the
    // config file allows, else the slug rules -- else the repo's last path
    // segment, with a counter on a made one that is taken, as the window's has.
    let providers = if args.providers.is_empty() {
        cfg.providers().to_vec()
    } else {
        args.providers
    };
    let agent = hura_core::session::agent_named(args.agent.as_deref())?;
    if hura_core::session::is_codex(&agent)
        && args.worktree
        && hura_core::agent_auth::codex().is_none()
    {
        return Err(hura_core::codex::NOT_ON_SERVER.into());
    }
    let (name, title) = match args.name {
        Some(n) => (n, None),
        None => {
            // As the account the session will run on.
            let login = hura_core::agent_auth::login_for(&providers, cfg.credentials());
            let named = naming::name(
                &args.task,
                &repo,
                cfg.naming(),
                &Store::load()?.names(),
                login.as_ref(),
            )
            .ok_or("could not derive a session name; pass --name")?;
            (named.name, named.title)
        }
    };

    let draft = ops::Draft {
        // The convention, from the config file, because this builds a `Draft`
        // directly rather than going through `NewSession::into_draft` -- which
        // is the server's one place for this and is where the window's answer
        // comes from. Left `None` it would be `hura/<name>` whatever the file
        // says, which is two answers on one machine.
        branch: Some(format!("{}/{name}", cfg.branch_prefix())),
        // No inbox here: a session started from a ticket is the window's.
        ticket: None,
        pull: None,
        // The terminal has no projects; see `Session::project`.
        project: None,
        name,
        title,
        repo,
        task: args.task,
        base: args.base.or_else(|| cfg.base.clone()),
        policy: args.policy.unwrap_or_else(|| cfg.policy().to_string()),
        // Replace rather than merge: `--provider` on the command line is the
        // whole answer for this session, and a config entry silently added to it
        // would attach a credential nobody asked for.
        providers,
        // No flag to override this: an MCP server is a tool the agent has, set
        // up once in the config file next to the container that serves it, and
        // a URL typed on a command line would be a policy hole opened by hand.
        mcp: cfg.mcp_servers(),
        skills: cfg.skills().to_vec(),
        // Resolved before anything is created, so an unknown name fails here
        // rather than as a docker tag nothing has ever built.
        toolchains: toolchain::resolve(&args.toolchains)?,
        // What the image made ready below is: see `ops::create`.
        image: None,
        start: !args.no_start,
        interface: args.interface.unwrap_or_else(|| cfg.interface()),
        worktree: args.worktree,
        model: ops::clean_model(args.model)?,
        agent,
        files: Vec::new(),
    };
    if draft.worktree && !cfg.worktrees {
        return Err(format!(
            "worktree sessions are off; set `worktrees = true` in {}",
            cfg.path.display()
        )
        .into());
    }

    // Here rather than inside ops::create, which never builds the image: the
    // build streams docker's output to the terminal, which only a command-line
    // caller can afford. The first session wanting a toolchain pays for the
    // variant; every one after it starts as fast as any other. A chat session
    // also needs an image new enough to carry its host.
    //
    // Before the create rather than as its `prepare`, which is what the server
    // does: here the build is on screen as it happens, and one that fails is
    // better left as an error to run again than as a record to remove first.
    let image = image::ensure_session(&draft, cfg)?;
    // The managed MCP containers, before the seeder points the agent at them.
    // Here rather than in `ops::create` for the reason the image build is here:
    // it is a side effect on this machine, with output of its own, and `ops` is
    // what both front ends share.
    for warning in mcp::ensure(cfg.mcp()) {
        eprintln!("hurad: warning: {warning}");
    }

    let repo = draft.repo.clone();
    let created = ops::create(
        backends,
        &draft,
        &mut || Ok(image.clone()),
        &mut |step| match step {
            // The URL is worth naming, since this is the slow step and the one that
            // fails when a credential or a policy is wrong.
            ops::Step::Clone => println!("cloning {repo} ..."),
            other => println!("{} ...", other.label()),
        },
    )?;

    for warning in &created.warnings {
        eprintln!("hurad: warning: {warning}");
    }
    let s = created.session;
    if !draft.start {
        println!(
            "agent not started (--no-start); attach with: hurad attach {}",
            s.name
        );
    }

    println!();
    println!("session  {}", s.name);
    if let Some(title) = &s.title {
        println!("title    {title}");
    }
    let backend = backends.for_session(&s);
    match s.backend {
        session::Kind::Sandbox => println!("sandbox  {}", s.sandbox),
        session::Kind::Worktree => println!("where    this machine, not isolated"),
    }
    println!("policy   {}", s.policy.as_deref().unwrap_or("-"));
    if !s.toolchains.is_empty() {
        println!("tools    {}", s.toolchains.join(", "));
    }
    println!("branch   {}", s.work_branch);
    println!("workdir  {}", backend.paths(&s).repo);
    Ok(())
}

/// `hurad new --at` and `--queue`: the same request a window sends, kept for
/// `hurad serve` to start.
fn cmd_enqueue(args: NewArgs, cfg: &Config) -> Fallible {
    let at = match &args.at {
        Some(text) => Some(when::parse(text, chrono::Local::now())?),
        None => None,
    };
    let repo = args.repo.or_else(|| cfg.repo.clone()).ok_or_else(|| {
        format!(
            "no repository: pass --repo, or set `repo` in {}",
            cfg.path.display()
        )
    })?;
    // Resolved now so an unknown name fails while someone is reading, as it
    // does for a session started straight away.
    toolchain::resolve(&args.toolchains)?;
    let new = ops::NewSession {
        project: None,
        name: args.name,
        title: None,
        repo,
        task: args.task,
        base: args.base.or_else(|| cfg.base.clone()),
        branch: None,
        policy: args.policy.unwrap_or_else(|| cfg.policy().to_string()),
        providers: if args.providers.is_empty() {
            cfg.providers().to_vec()
        } else {
            args.providers
        },
        toolchains: args.toolchains,
        start: !args.no_start,
        ticket: None,
        pull: None,
        interface: Some(args.interface.unwrap_or_else(|| cfg.interface())),
        worktree: args.worktree,
        model: ops::clean_model(args.model)?,
        agent: args.agent,
        files: Vec::new(),
    };
    let id = queue::add(new, at, None, cfg)?;
    let q = queue::view(cfg)?;
    let Some(s) = q.sessions.iter().find(|s| s.id == id) else {
        return Ok(());
    };
    match at {
        Some(at) => println!("`{}` starts {} (#{id})", s.name(), local_time(at)),
        None => {
            let ahead = q
                .sessions
                .iter()
                .filter(|s| s.at.is_none() && s.id != id)
                .count();
            println!(
                "`{}` is queued (#{id}), behind {ahead}; it starts once fewer than {} sessions are running",
                s.name(),
                q.limit
            );
        }
    }
    println!("`hurad serve` starts it; `hurad queue` lists what is waiting");
    Ok(())
}

/// `hurad queue`: list what is waiting, or change it.
fn cmd_queue(action: Option<QueueAction>, cfg: &Config) -> Fallible {
    let missing = |id: u64| format!("nothing waiting is #{id}, or it has already started");
    match action {
        Some(QueueAction::Rm { id }) => {
            if !queue::update(|q| q.remove(id))? {
                return Err(missing(id).into());
            }
        }
        Some(QueueAction::Start { id }) => {
            if !queue::update(|q| q.start_now(id, queue::now()))? {
                return Err(missing(id).into());
            }
            println!("#{id} starts within a few seconds, if `hurad serve` is running");
            return Ok(());
        }
        Some(QueueAction::Say { name, at, text }) => {
            let at = match &at {
                Some(text) => Some(when::parse(text, chrono::Local::now())?),
                None => None,
            };
            let id = queue::say(&name, &text.join(" "), at, None)?;
            match at {
                Some(at) => println!(
                    "queued for `{name}` (#{id}); said {}, or when its agent's turn ends after that",
                    local_time(at)
                ),
                None => println!("queued for `{name}` (#{id}); said once its agent has finished"),
            }
            return Ok(());
        }
        None => {}
    }

    let q = queue::view(cfg)?;
    if q.sessions.is_empty() && q.messages.is_empty() {
        println!("nothing is waiting");
        return Ok(());
    }
    if !q.sessions.is_empty() {
        println!("{:<5} {:<32} WHEN", "ID", "SESSION");
        for s in &q.sessions {
            let when = if s.started {
                "starting".to_string()
            } else if let Some(why) = &s.failed {
                format!("could not start: {why}")
            } else {
                match s.at {
                    Some(at) if at <= queue::now() => "now".to_string(),
                    // A repeating one's time is only its next.
                    Some(at) if s.repeat.is_some() => {
                        format!(
                            "{}, and again after (started {} times)",
                            local_time(at),
                            s.runs
                        )
                    }
                    Some(at) => local_time(at),
                    None => format!("when fewer than {} are running", q.limit),
                }
            };
            println!("{:<5} {:<32} {when}", s.id, s.name());
        }
    }
    if !q.messages.is_empty() {
        if !q.sessions.is_empty() {
            println!();
        }
        println!("{:<5} {:<32} MESSAGE", "ID", "TO");
        for m in &q.messages {
            let first = m.text.lines().next().unwrap_or_default();
            let short: String = first.chars().take(60).collect();
            let more = if short.len() < m.text.len() {
                "..."
            } else {
                ""
            };
            println!("{:<5} {:<32} {short}{more}", m.id, m.session);
        }
    }
    Ok(())
}

/// An instant as this machine's clock reads it.
fn local_time(at: u64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(at as i64, 0).single() {
        Some(t) => t.format("at %Y-%m-%d %H:%M").to_string(),
        None => format!("at {at}"),
    }
}

/// Show, or create, the config file.
///
/// The effective value and where it came from, rather than the file's contents:
/// what a person wants to know is what the next `hurad new` will do, and the
/// answer is a mix of the file and the built-in defaults.
/// `hurad update`.
///
/// Prints what it is about to do before doing it, because replacing the binary
/// the caller is running is not a thing to do quietly -- and `--check` is the
/// same walk with the last step left out.
fn cmd_update(check: bool, tag: Option<&str>, force: bool) -> Fallible {
    if check {
        match update::check() {
            update::Status::Newer { running, latest } => {
                println!("hurad {running} is running; {latest} is out");
                println!("  update with: hurad update");
            }
            update::Status::Current(v) => println!("hurad {v} is the newest release"),
            update::Status::Ahead(v) => {
                println!("hurad {v} is ahead of the newest release (a build from a checkout)")
            }
            // Never "up to date": the question was not answered.
            update::Status::Unknown => {
                println!(
                    "hurad {}; could not read the release list",
                    update::current()
                )
            }
        }
        return Ok(());
    }

    match update::install(tag, force)? {
        update::Outcome::NoChange { version } => {
            println!("hurad {version} is the newest release; nothing to do");
            println!("  reinstall it anyway with: hurad update --force");
        }
        update::Outcome::Updated { from, to, at } => {
            println!("hurad {from} -> {to}  ({})", at.display());
            // Replacing the file does not replace the process: Linux keeps a
            // running server on the old inode until something restarts it (and
            // Windows on the file it was moved aside to), and
            // one still answering the previous version is exactly the confusion
            // this line exists to prevent.
            println!(
                "  restart it to pick this up: {}",
                if cfg!(target_os = "macos") {
                    "launchctl kickstart -k gui/$(id -u)/dev.hura.hurad"
                } else if cfg!(windows) {
                    "Stop-ScheduledTask hurad; Start-ScheduledTask hurad"
                } else {
                    "systemctl --user restart hurad"
                }
            );
            // The sandbox image is versioned separately and an update is the
            // moment its recipe most likely changed underneath it.
            println!("  `hurad image build` picks up any change to the sandbox image");
        }
    }
    Ok(())
}

fn cmd_config(cfg: &Config, init: bool, path_only: bool) -> Fallible {
    if path_only {
        println!("{}", cfg.path.display());
        return Ok(());
    }

    if init {
        if cfg.path.exists() {
            return Err(format!(
                "{} already exists; edit it, or delete it first",
                cfg.path.display()
            )
            .into());
        }
        if let Some(dir) = cfg.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&cfg.path, config::EXAMPLE)?;
        println!("wrote {}", cfg.path.display());
        println!("every key is commented out, so nothing has changed yet");
        return Ok(());
    }

    println!("{}", cfg.path.display());
    if !cfg.present {
        println!("  (no file; create one with: hurad config --init)");
    }
    println!();

    // `-` for a default and `*` for something the file says, so the two are
    // distinguishable at a glance -- which is the whole question this command
    // answers.
    let row = |key: &str, set: bool, value: String| {
        println!("{} {:<12} {}", if set { "*" } else { "-" }, key, value);
    };
    row(
        "sbx",
        cfg.sbx.is_some(),
        cfg.sbx
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| sbx_client::locate().display().to_string()),
    );
    row(
        "sandbox_cpus",
        cfg.sandbox_cpus.is_some(),
        cfg.sandbox_cpus
            .map(|c| c.to_string())
            .unwrap_or_else(|| "(every host CPU)".into()),
    );
    row(
        "sandbox_memory",
        cfg.sandbox_memory.is_some(),
        cfg.sandbox_memory
            .clone()
            .unwrap_or_else(|| "(half the host's memory)".into()),
    );
    row(
        "credentials",
        !cfg.credentials().is_empty(),
        if cfg.credentials().is_empty() {
            "(none; add [credentials.NAME] tables)".into()
        } else {
            cfg.credentials()
                .iter()
                .map(|c| format!("{} ({})", c.name, c.kind.name()))
                .collect::<Vec<_>>()
                .join(", ")
        },
    );
    row(
        "repo",
        cfg.repo.is_some(),
        cfg.repo
            .clone()
            .unwrap_or_else(|| "(--repo each time)".into()),
    );
    row(
        "base",
        cfg.base.is_some(),
        cfg.base
            .clone()
            .unwrap_or_else(|| "(the remote's default branch)".into()),
    );
    row("policy", cfg.policy.is_some(), cfg.policy().to_string());
    row(
        "providers",
        cfg.providers.is_some(),
        if cfg.providers().is_empty() {
            "(none; the create form guesses)".into()
        } else {
            cfg.providers().join(", ")
        },
    );
    row(
        "repo_roots",
        cfg.repo_roots.is_some(),
        repos::roots(cfg.repo_roots.as_deref())
            .iter()
            .map(|r| r.path.display().to_string())
            .collect::<Vec<_>>()
            .join(" "),
    );
    // Only the terminal interface ever read this, and that went in v0.4.0. The
    // key is still parsed, so a config file written before then still loads --
    // but nothing acts on it, and saying so beats printing a number that looks
    // like it does something.
    row(
        "refresh",
        cfg.refresh.is_some(),
        cfg.refresh
            .map(|d| format!("{}ms (unused)", d.as_millis()))
            .unwrap_or_else(|| "(unused)".into()),
    );
    // Name and url both, because the url is the half that is wrong when an
    // agent reports a tool it cannot reach.
    row(
        "mcp",
        !cfg.mcp().is_empty(),
        if cfg.mcp().is_empty() {
            "(none)".into()
        } else {
            cfg.mcp()
                .iter()
                .map(|e| {
                    // A managed entry's url is derived from the port this server
                    // publishes, so what is worth printing is the image it
                    // runs; an external one is a url somebody else operates.
                    match &e.managed {
                        Some(m) => format!("{} -> {} (managed)", e.name(), m.image),
                        None => format!("{} -> {}", e.name(), e.server.url),
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        },
    );
    println!();
    println!("* set here, - built-in default");
    Ok(())
}

fn cmd_ls(backends: &Backends) -> Fallible {
    let refreshed = ops::refresh_with(backends, true)?;

    for name in &refreshed.adopted {
        println!("adopted `{name}`");
    }
    for warning in &refreshed.warnings {
        eprintln!("hurad: {warning}");
    }

    let rows: Vec<(Session, State)> = refreshed
        .sessions
        .into_iter()
        .map(|s| {
            // One poll per session. Fine for a command that prints once and
            // exits, unlike the TUI, which has to keep this bounded as sessions
            // are added.
            let state = match s.state {
                State::Ready => ops::poll(backends.for_session(&s), &s)
                    .status
                    .map_or(s.state, |report| report.state),
                // Anything else is a fact about the sandbox, which outranks
                // anything the agent inside it has to say.
                other => other,
            };
            (s, state)
        })
        .collect();

    print_sessions(&rows);
    Ok(())
}

/// The session table, for whichever client fetched the rows.
///
/// Shared rather than written twice, because two clients printing the same
/// thing differently is precisely the drift the protocol exists to prevent --
/// and a difference in this table is the one a person would notice first.
fn print_sessions(rows: &[(Session, State)]) {
    if rows.is_empty() {
        println!("no sessions. create one with: hurad new --repo <url> --task <what to do>");
        return;
    }

    let now = session::now_epoch();
    println!(
        "{:<20} {:<10} {:>5}  {:<24} REPO",
        "NAME", "STATE", "AGE", "BRANCH"
    );
    for (s, state) in rows {
        println!(
            "{:<20} {:<10} {:>5}  {:<24} {}",
            s.name,
            state.to_string(),
            session::humanize_age(s.created_at, now),
            s.work_branch,
            s.repo,
        );
        // Under its row rather than in a column, like the failure below: the
        // name is what a command here is typed with, so it keeps the column,
        // and the title is a sentence.
        if let Some(title) = &s.title {
            println!("  {title}");
        }
        // Under its row rather than in a column: it is a sentence, and only a
        // failed or dead session has one.
        if let Some(why) = &s.failure {
            println!("  {why}");
        }
    }
}

fn cmd_diff(backends: &Backends, name: &str) -> Fallible {
    let session = require_session(name)?;
    print_diff(
        ops::poll(backends.for_session(&session), &session).stat,
        &ops::repo_diff(backends.for_session(&session), &session),
    );
    Ok(())
}

fn print_diff(stat: Option<ops::DiffStat>, body: &str) {
    if let Some(stat) = stat {
        println!(
            "+{} -{}  {} untracked",
            stat.added, stat.removed, stat.untracked
        );
    }
    println!("{body}");
}

/// A session by name, or an error naming what to do about it.
fn require_session(name: &str) -> Result<Session, Box<dyn std::error::Error>> {
    Store::load()?
        .get(name)
        .cloned()
        .ok_or_else(|| format!("no session `{name}`; see hurad ls").into())
}

fn cmd_policy(backends: &Backends, name: &str, widen: bool, tighten: bool) -> Fallible {
    let session = require_session(name)?;
    let backend = backends.for_session(&session);

    // The change first, so what is printed below is the policy that came back
    // from applying it rather than the one from before. A rule applies to the
    // next request, so this is not a race.
    let view = if widen {
        let view = ops::widen(backend, &session)?;
        println!("widened to {}", policy::REGISTRIES.label);
        view
    } else if tighten {
        let view = ops::tighten(backend, &session)?;
        println!("tightened from {}", policy::REGISTRIES.label);
        view
    } else {
        ops::policy(backend, &session)?
    };
    print_policy(&view);
    Ok(())
}

fn print_policy(view: &policy::View) {
    print!("{}", pane::to_plain(&policy::render(view)));
}

fn cmd_events(backends: &Backends, name: &str) -> Fallible {
    let session = require_session(name)?;
    print_events(&ops::events(backends.for_session(&session), &session)?);
    Ok(())
}

fn print_events(events: &[events::Event]) {
    if events.is_empty() {
        println!("no policy decisions in the recent log");
        return;
    }
    for e in events {
        let verdict = match e.verdict {
            events::Verdict::Allowed => "allow",
            events::Verdict::Denied => "DENY",
            events::Verdict::Neutral => "-",
        };
        // The runtime counts a decision rather than logging it each time, so
        // one line can stand for many.
        let times = if e.count > 1 {
            format!("  x{}", e.count)
        } else {
            String::new()
        };
        println!(
            "{}  {:<5}  {:<16} {}{times}{}",
            e.clock_utc(),
            verdict,
            e.class,
            e.subject,
            e.policy
                .as_deref()
                .map(|p| format!("  [{p}]"))
                .unwrap_or_default(),
        );
        if let Some(reason) = &e.reason {
            println!("                                   {reason}");
        }
    }
}

fn cmd_attach(backends: &Backends, name: &str) -> Fallible {
    let session = require_session(name)?;

    // A chat session's agent is drawn by the window. What this terminal gets is
    // the host that runs it: its log, which is what is worth seeing from here
    // when the window says something is wrong.
    if session.interface == chat::Interface::Chat {
        println!(
            "{name} is a chat session: its conversations are in the window. \
             This is the log of the process that runs them."
        );
    }
    println!("attaching to {name} - detach with Ctrl-b d");

    let status = attach::interactively(backends, &session)?;
    if !status.success() {
        return Err(format!("attach exited with {status}").into());
    }
    Ok(())
}

/// Read or edit the global endpoint lists.
///
/// Through [`endpoints::update_at`] rather than a load/modify/save here,
/// because that takes the lock file the window's own writes take: two processes
/// editing this at once is not exotic when one of them is a server.
fn cmd_endpoints(allow: Option<&str>, block: Option<&str>, paths: &[String]) -> Fallible {
    let path = endpoints::Lists::default_path();
    if let Some(endpoint) = allow {
        let routes = paths
            .iter()
            .map(|p| match p.trim().split_once(char::is_whitespace) {
                Some((method, glob)) => endpoints::Route::checked(method, glob),
                None => endpoints::Route::checked("GET", p),
            })
            .collect::<Result<Vec<_>, _>>()?;
        endpoints::update_at(&path, path.with_extension("lock"), |l| {
            if routes.is_empty() {
                l.allow(endpoint)
            } else {
                l.allow_routes(endpoint, routes)
            }
        })?;
        println!("{endpoint} is on the allow list");
    } else if let Some(endpoint) = block {
        endpoints::update_at(&path, path.with_extension("lock"), |l| l.block(endpoint))?;
        println!("{endpoint} is on the block list");
    }

    let lists = endpoints::Lists::load().unwrap_or_default();
    if lists.is_empty() {
        println!("no global endpoint rules ({})", path.display());
        return Ok(());
    }
    for a in &lists.allow {
        println!("{:<7} {}", "allow", a.endpoint);
    }
    for r in &lists.routes {
        println!("{:<7} {}", "allow", r.endpoint);
        for route in &r.routes {
            println!("{:<7} {:<32} only {route}", "", "");
        }
    }
    for e in &lists.block {
        println!("{:<7} {e}", "block");
    }
    Ok(())
}

fn cmd_rm(backends: &Backends, names: Vec<String>) -> Fallible {
    let mut failures = 0;

    for name in names {
        // One name at a time, each persisting as it goes: `hurad rm a b` that
        // fails on `b` must still have forgotten `a`, or a retry would try to
        // delete a sandbox that is already gone and call that the failure.
        match ops::destroy(backends, &name) {
            Ok(ops::Destroyed::Sandbox) => println!("deleted {name}"),
            Ok(ops::Destroyed::RecordOnly) => println!("{name} was already gone"),
            Err(e) => {
                eprintln!("hurad: {e}");
                failures += 1;
            }
        }
    }

    if failures > 0 {
        return Err(format!("{failures} session(s) could not be removed").into());
    }
    Ok(())
}

/// The catalog and what Docker says about it, or one action on one entry.
///
/// The same [`hura_core::mcp`] calls the window's integrations screen makes, so a
/// headless server is not a second-class one -- and so a state this prints
/// cannot disagree with a state that screen shows.
fn mcp(action: Option<McpAction>, name: Option<String>) -> Fallible {
    let cfg = hura_core::config::Config::load()?;
    if let Some(action) = action {
        let name = name.ok_or("which mcp server? give a name with --action")?;
        let entry = cfg
            .mcp()
            .iter()
            .find(|e| e.name() == name)
            .ok_or_else(|| format!("no mcp server named `{name}` in {}", cfg.path.display()))?;
        if !entry.is_managed() {
            return Err(format!("`{name}` is a url this server does not run").into());
        }
        match action {
            McpAction::Start => {
                if let Some(e) = hura_core::mcp::ensure(std::slice::from_ref(entry)).first() {
                    return Err(e.clone().into());
                }
            }
            McpAction::Restart => hura_core::mcp::start(entry)?,
            McpAction::Stop => hura_core::mcp::stop(entry.name())?,
        }
    }

    let live = hura_core::mcp::statuses(cfg.mcp());
    if live.is_empty() {
        println!("no mcp servers in {}", cfg.path.display());
        return Ok(());
    }
    println!("{:<16} {:<10} WHAT", "NAME", "STATE");
    for s in &live {
        println!(
            "{:<16} {:<10} {}",
            s.name,
            if s.managed {
                format!("{:?}", s.state).to_lowercase()
            } else {
                "external".into()
            },
            s.image.clone().unwrap_or_else(|| s.url.clone()),
        );
        if let Some(problem) = &s.problem {
            println!("{:<16} {problem}", "");
        }
    }
    Ok(())
}

fn list_secrets() -> Fallible {
    let names = hura_core::secrets::names();
    if names.is_empty() {
        println!("no secrets. `printf %s \"$TOKEN\" | hurad secret <NAME>` stores one.");
        return Ok(());
    }
    // Names only, and this is the only thing that ever prints them: there is no
    // command that reads a value back, on purpose.
    for name in names {
        println!("{name}");
    }
    Ok(())
}

fn secret(name: &str, forget: bool) -> Fallible {
    if forget {
        hura_core::secrets::forget(name)?;
        println!("forgot `{name}`");
        return Ok(());
    }
    use std::io::Read as _;
    let mut value = String::new();
    std::io::stdin().read_to_string(&mut value)?;
    // Trailing newline trimmed and nothing else: a token with a space in it is
    // not a thing, and `printf` without `\n` is not what anybody types.
    hura_core::secrets::set(name, value.trim_end_matches(['\n', '\r']))?;
    println!("stored `{name}`; restart the servers that use it: hurad mcp --action restart <name>");
    Ok(())
}

fn list_skills() -> Fallible {
    let library = hura_core::skills::library();
    if library.is_empty() {
        println!(
            "no uploaded skills in {}. A client pushes its own when it creates a session.",
            hura_core::skills::library_dir().display()
        );
        return Ok(());
    }
    println!("{:<24} FROM", "NAME");
    for s in &library {
        println!("{:<24} {}", s.name, s.origin);
    }
    Ok(())
}

fn serve(opts: Serve) -> Fallible {
    // Before anything could have replaced the binary: see `restart`.
    restart::remember_exe();
    let dir = state::dir();
    state::private_dir(&dir)?;
    // Started by a scheduled task, with a console window of its own: let go of
    // it, and write to a log instead. See `console.rs`.
    #[cfg(windows)]
    if console::put_away(&dir.join("hurad.log")) {
        println!("hurad {} serving without a console", update::current());
    }

    let identity = tls::ensure(&dir, &tls::default_sans(&opts.sans))?;
    let tokens = Tokens::load()?;

    if tokens.is_empty() {
        // Starting with nothing that can connect is legal and almost never
        // meant. Said at start rather than left for the first client to
        // discover as an unexplained 401.
        eprintln!("hurad: no tokens yet, so nothing can connect. Run `hurad pair` to make one.");
    }

    let addr: SocketAddr = format!("{}:{}", opts.bind, opts.port).parse()?;
    println!("{}", serve::describe(addr));
    // Shared previews listen where this does, with the same certificate.
    share::listen_on(addr.ip(), &identity.cert_pem, &identity.key_pem);
    println!("certificate {}", identity.fingerprint);

    // Once, at startup rather than per request: repairing a record left mid
    // lifecycle costs an exec per session, and what it fixes is a create that
    // died, which cannot happen again while the server is down.
    match hura_core::ops::refresh_with(&rpc::backends(), true) {
        Ok(r) => {
            for name in &r.adopted {
                println!("adopted `{name}`");
            }
            for warning in &r.warnings {
                eprintln!("hurad: {warning}");
            }
        }
        // Not fatal. The runtime can come back, and a server that refuses to
        // start without it is one you cannot reach to find out why.
        Err(e) => eprintln!("hurad: the sandbox runtime did not answer at startup: {e}"),
    }

    // The managed MCP containers, brought up with the server that owns them.
    //
    // Here rather than left to the first create, because a session is not the
    // only thing that uses them: an agent already running reconnects to one
    // that comes back, and a person opening the integrations screen after a
    // reboot should see them running rather than have to press start. Anything
    // already running is left exactly alone -- restarting it would drop the
    // connections of every live session using it.
    if let Ok(cfg) = hura_core::config::Config::load() {
        let managed = cfg.mcp().iter().filter(|e| e.is_managed()).count();
        if managed > 0 {
            let warnings = hura_core::mcp::ensure(cfg.mcp());
            println!(
                "{managed} managed mcp server{} ({} could not start)",
                if managed == 1 { "" } else { "s" },
                warnings.len()
            );
            for warning in &warnings {
                eprintln!("hurad: {warning}");
            }
        }
    }

    let pusher = Arc::new(push::Pusher::open(push::Pusher::default_dir())?);
    let server = Arc::new(serve::Server {
        tokens: std::sync::RwLock::new(tokens),
        push: pusher.clone(),
    });

    // Delivery blocks on HTTPS, so it has a thread of its own rather than a
    // runtime worker.
    let delivering = {
        let pusher = pusher.clone();
        std::thread::Builder::new()
            .name("push".into())
            .spawn(move || pusher.run(&push::Https::new()))?
    };

    // Whether to look for new releases while running, and for newer builds of
    // the sandbox images. On by default: a server that sits behind a window for
    // months is exactly the thing that goes stale without anyone noticing, and
    // its images with it.
    let auto_update = hura_core::config::Config::load()
        .ok()
        .and_then(|c| c.auto_update)
        .unwrap_or(true);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let stopping = pusher.clone();
    let served = runtime.block_on(async move {
        if auto_update {
            tokio::spawn(watch_for_releases());
            tokio::spawn(keep_images_current());
        }
        tokio::spawn(keep_feeds());
        tokio::spawn(push::watch::run(server.clone(), pusher));
        // Sessions queued or scheduled to start, and messages waiting to be
        // said. On disk, so what was waiting when the server stopped carries
        // on from here.
        tokio::spawn(schedule::run());
        // Settled sessions put to sleep once they are quiet, and unsettled
        // ones woken if the request that unsettled them did not manage it.
        tokio::spawn(hibernate::run());

        let config = axum_server::tls_rustls::RustlsConfig::from_pem(
            identity.cert_pem.into_bytes(),
            identity.key_pem.into_bytes(),
        )
        .await?;

        // A client's *Restart*: stop listening, give what is open a moment,
        // and come back out of `block_on` to run the binary again below.
        let handle = axum_server::Handle::new();
        tokio::spawn({
            let handle = handle.clone();
            async move {
                restart::requested().await;
                println!("hurad: restarting, as a client asked");
                handle.graceful_shutdown(Some(restart::GRACE));
            }
        });

        axum_server::bind_rustls(addr, config)
            .handle(handle)
            .serve(serve::app(server).into_make_service())
            .await?;

        if restart::wanted() {
            forward::stop_all().await;
        }
        Ok::<_, std::io::Error>(())
    });

    if !restart::wanted() {
        served?;
        return Ok(());
    }

    // Whatever is still running on the runtime -- a release check halfway
    // through its download, a session being created -- is not waited for
    // past this. A create cut short is repaired by the next start's refresh.
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    stopping.stop();
    // The delivery in flight finishes rather than being sent twice. Bounded
    // by the relay's own timeouts.
    let _ = delivering.join();

    let code = restart::relaunch()
        .map_err(|e| format!("could not restart: {e}. Start hurad again by hand"))?;
    // Only Windows gets here: the new server has ended, and so does this.
    std::process::exit(i32::from(code));
}

/// How often every session's feed is read into its record. The runtime's log
/// starts again whenever its daemon does, so this is how much of it a restart
/// can take before anything has kept it. One `sbx policy log` per session.
const FEED_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

/// Keep every live session's allow/deny feed, whether or not a window is
/// showing it. See [`hura_core::ops::keep_feeds`].
///
/// `spawn_blocking` for the reason the release check is: each read is a
/// subprocess.
async fn keep_feeds() {
    loop {
        tokio::time::sleep(FEED_EVERY).await;
        if let Err(e) =
            tokio::task::spawn_blocking(|| hura_core::ops::keep_feeds(&rpc::backends())).await
        {
            eprintln!("hurad: the feeds were not kept this time: {e}");
        }
    }
}

/// Ask github for a newer release, and download one if there is.
///
/// Downloads only. The staged file sits beside the binary until something
/// starts `hurad` again, at which point `main` swaps it in -- so a session
/// running right now is never interrupted by this, and the server keeps
/// answering as the version it started as. That is the whole reason this is
/// two halves rather than one.
///
/// Every failure is a log line and nothing more. A server that could not reach
/// github is a server that is working; the only thing that has not happened is
/// an update, and `hurad doctor` says so on demand anyway.
///
/// `spawn_blocking` because the work underneath is `curl`, `sha256sum` and
/// `tar` -- subprocesses, which would otherwise hold a runtime thread that has
/// requests to serve.
async fn watch_for_releases() {
    // Not immediately at startup. A restart is the most likely moment for
    // several things to want the network at once, and nothing here is urgent
    // enough to join that.
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    loop {
        match tokio::task::spawn_blocking(update::stage).await {
            Ok(Ok(Some(v))) => {
                println!(
                    "hurad {v} downloaded and waiting; it is applied the next time hurad starts"
                )
            }
            Ok(Ok(None)) => {}
            Ok(Err(e)) => eprintln!("hurad: could not check for a new release: {e}"),
            // The blocking pool cancelled or panicked. Not a reason to stop
            // checking for the lifetime of the process.
            Err(e) => eprintln!("hurad: the update check did not run: {e}"),
        }
        tokio::time::sleep(update::CHECK_EVERY).await;
    }
}

/// How long after a start the images are first looked at: after the release
/// check, and after whatever a restart has set off, a session's create among it.
const IMAGES_FIRST: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Pull the base sandbox image again, put in place any newer build, and build
/// the images with toolchains again on it, every six hours: see
/// [`image::refresh`]. The base is rebuilt every night, and a pull that finds
/// nothing new costs a request and builds nothing.
///
/// The registry is read each time, so the config file emptying it stops this
/// without a restart. Every failure is a log line, as the release check's are:
/// an image that was not refreshed is the one sessions were already using.
async fn keep_images_current() {
    tokio::time::sleep(IMAGES_FIRST).await;
    loop {
        let registry = hura_core::config::Config::load()
            .ok()
            .and_then(|c| c.image_registry().map(str::to_string));
        if let Some(registry) = registry {
            match tokio::task::spawn_blocking(move || image::refresh(Some(&registry))).await {
                Ok(done) => report_refresh(&done),
                Err(e) => eprintln!("hurad: the images were not refreshed this time: {e}"),
            }
        }
        tokio::time::sleep(update::CHECK_EVERY).await;
    }
}

/// What a refresh did, said the same from the server and the command line.
fn report_refresh(done: &image::Refreshed) {
    for tag in &done.replaced {
        println!("images: {tag} is now its newest published build");
    }
    for tag in &done.rebuilt {
        println!("images: built {tag} on it");
    }
    for tag in &done.removed {
        println!("images: removed {tag}, built on an earlier base");
    }
    for (tag, why) in &done.failed {
        eprintln!("hurad: images: {tag} was not refreshed: {why}");
    }
    if let Some(size) = &done.freed {
        println!("images: removed the builds replaced, freeing {size}");
    }
}

fn pair(name: &str, host: Option<String>, port: u16, no_qr: bool) -> Fallible {
    let dir = state::dir();
    state::private_dir(&dir)?;

    // Generated now if the server has not run yet, so a pairing string can be
    // made before the first start -- and so the fingerprint in it is the one
    // that server will actually present.
    let identity = tls::ensure(&dir, &tls::default_sans(&[]))?;

    let mut tokens = Tokens::load()?;
    let token = tokens.create(name)?;

    let host = host.unwrap_or_else(default_host);
    let pairing = Pairing {
        host,
        port,
        token,
        fingerprint: identity.fingerprint,
    };

    // For the iOS app to scan. Only on a terminal: a script reading this wants
    // the string, and a code drawn into a file is escape codes.
    let qr = (!no_qr && std::io::stdout().is_terminal())
        .then(|| qr::render(&pairing.to_string()))
        .flatten();
    if let Some(qr) = &qr {
        print!("{qr}");
        println!();
    }
    println!("{pairing}");
    println!();
    if qr.is_some() {
        println!("Scan the code with the hura app on a phone, or paste the line into a client.");
        println!("It is shown here and nowhere else --");
    } else {
        println!("Paste that into the client once. It is shown here and nowhere else --");
    }
    println!("the server keeps only a hash, so a lost token is replaced, not recovered.");
    if let Some(hint) = wsl_hint() {
        println!();
        println!("{hint}");
    }
    Ok(())
}

fn default_host() -> String {
    // `/etc/hostname` is Linux's; a Mac has none, and asking `hostname` is
    // what keeps it from being `localhost` there.
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        })
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty() && !h.contains(char::is_whitespace))
        .unwrap_or_else(|| "localhost".to_string())
}

/// Said at pairing time, because this is the one place the address in the
/// string is chosen, and the WSL answer is not the machine's own hostname.
fn wsl_hint() -> Option<String> {
    if !is_wsl() {
        return None;
    }
    Some(
        "This is WSL. If the client is on Windows, the host above is probably not\n\
         what it should dial: with mirrored networking use `localhost`, and with the\n\
         default NAT use the address `hostname -I` prints. `hurad doctor` says which."
            .to_string(),
    )
}

fn is_wsl() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| {
            let s = s.to_ascii_lowercase();
            s.contains("microsoft") || s.contains("wsl")
        })
        .unwrap_or(false)
}

fn list_tokens() -> Fallible {
    let tokens = Tokens::load()?;
    if tokens.is_empty() {
        println!("no tokens. `hurad pair` makes one.");
        return Ok(());
    }
    println!("{:<24} {:<12} CREATED", "NAME", "HASH");
    for entry in tokens.list() {
        println!(
            "{:<24} {:<12} {}",
            entry.name,
            &entry.hash[..12],
            entry.created_at
        );
    }
    Ok(())
}

fn revoke(name: &str) -> Fallible {
    let mut tokens = Tokens::load()?;
    match tokens.revoke(name)? {
        0 => Err(format!("no token named `{name}`; see `hurad tokens`").into()),
        1 => {
            println!("revoked `{name}`");
            Ok(())
        }
        n => {
            println!("revoked {n} tokens named `{name}`");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_host_is_a_name_and_never_empty() {
        let host = default_host();
        assert!(!host.is_empty());
        assert!(!host.contains(char::is_whitespace), "{host}");
    }

    /// The hint is only useful where it applies, and misleading everywhere
    /// else -- it tells you to dial something other than what was printed.
    #[test]
    fn the_wsl_hint_appears_only_under_wsl() {
        assert_eq!(wsl_hint().is_some(), is_wsl());
    }
}
