# hura

[![CI](https://github.com/tobiaswadsethdev/hura/actions/workflows/ci.yml/badge.svg)](https://github.com/tobiaswadsethdev/hura/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.89%2B-orange.svg)](https://www.rust-lang.org)

A desktop workspace and a CLI for running several coding agents in parallel,
each in its own [Docker Sandboxes](https://docs.docker.com/ai/sandboxes/)
microVM.

Network policy names hosts, and for the ones that matter the requests allowed on
them, so a session can be configured such that:

```
git clone https://github.com/octocat/Hello-World.git   -> SUCCEEDS
git push origin hura/readme-fix                         -> SUCCEEDS
curl https://github.com/settings                        -> DENIED
curl https://pastebin.com                               -> DENIED
docker run --rm hello-world                             -> SUCCEEDS, inside the session
```

The window is a workspace: projects and their worktrees down the side, each
saying whether its agent is working or waiting on you; the conversation with
the agent in the middle, with shells beside it; and a panel with the working
copy's files, git, the sandbox, its ports and its facts. Diffs open in an
editor, with comments that go back to the agent.

![The hura workspace: the hura and storefront projects and their worktrees on the left, docs-search working and relay-tls and price-rounding waiting on you; relay-tls open in the middle, where the agent asks to edit relay/src/tls.ts and shows the diff with Allow, Allow and don't ask again, and Decline, above two messages queued for later; the working copy's files beside it; and the pull requests waiting on you, yours and everyone else's on the right](docs/images/workspace.png)

**The isolation is not a claim, it is a pane.** The sandbox's activity is every
allow and deny the sandbox runtime made, folded by where it was going: how
often each endpoint was refused or let through, and whether the policy opens it
now. Here the model API, npm and the git traffic to github.com have been let
through all along, while a path on github.com that no rule names was refused,
pastebin.com was refused by a rule that denies it, and Google Fonts was refused
for not being in the policy at all, as was the `apt-get update` the sandbox
runtime itself runs while making a sandbox:

![The Sandbox tab's Activity for relay-tls, by endpoint: pastebin.com:443 denied by a deny rule; fonts.googleapis.com:443 and archive.ubuntu.com:80 denied as not in the policy, each with Paths and Allow buttons; api.anthropic.com:443 and registry.npmjs.org:443 allowed and open; and github.com:443 allowed, with a refused GET on /settings/tokens beside six allowed requests](docs/images/events.png)

A denial is something to act on, not only to read. Right-click it to open the
endpoint, all of it or only some paths, for this session or for every new
session too, or to be shown the paths it asks for the next time it tries; or
right-click an open one to block it:

![The menu on the denied fonts.googleapis.com:443: Allow in This Session, Allow in Every New Session Too, Allow Only Some Paths…, Show the Paths It Asks For, and Copy Endpoint](docs/images/events-menu.png)

The rules behind those decisions are the sandbox's other half: a card per host,
and under it each rule, every request or a method and a path, first the ones
for this session and then the ones for every sandbox, with a deny marked as
one:

![The Sandbox tab's Rules: the feature-work policy's seven rules as a card per host, such as github.com:443 with its three git paths and api.anthropic.com:443 open to every request, and under Every sandbox, pastebin.com:443 denied](docs/images/policy.png)

## What it does

- **One sandbox per session.** The agent clones the repository inside it and
  works on `hura/<name>`; your worktree is never handed over. For work a Linux
  VM cannot do, such as an iOS app on a Mac, a server can be allowed plain
  `git worktree` sessions with no sandbox around them, off by default; see
  [docs/worktrees.md](docs/worktrees.md).
- **Credentials the sandbox never sees.** A credential is a command or a
  1Password reference on this machine; the sandbox runtime resolves it and swaps
  it into requests to its hosts, and inside the sandbox there is only a
  placeholder. hura never reads the value either.
- **Docker inside every session.** Each sandbox is a microVM with its own Docker
  Engine, so the agent can build and run containers, compose included, with no
  path to the Docker on your machine.
- **Isolation you can look at, and change.** The panes above are one click away
  in the window, and `hurad policy` / `hurad events` on the command line. A
  denied endpoint is opened, all of it or some paths, for this session or every
  new one, from a right-click on the denial, and an open one is blocked the same
  way.
  This is the part an ADE built on git worktrees has no equivalent for.
- **The agent as a conversation.** A new session's agent is a chat the window
  draws: replies as they are written, every tool call as a card with its output
  or its diff, and permission prompts and questions as buttons. It runs through
  the Agent SDK *inside* the sandbox, on the same `claude` under the same policy,
  and the terminal is one setting away. More conversations, or shells, open
  beside it. See [docs/desktop.md](docs/desktop.md#talking-to-the-agent).
- **Claude Code or Codex.** A worktree runs OpenAI's Codex instead when you
  choose it, on a ChatGPT plan signed in from Settings or an API key, in the
  same sandbox, as a chat or a terminal. See [docs/codex.md](docs/codex.md).
- **Several agents at once, without babysitting.** A session blocked on a
  permission prompt says so in the list -- and the window sends an OS
  notification the moment it starts waiting, so watching costs nothing at all.
  What each session has spent, and how much of the account's rate-limit window
  is gone, come from the agent's own status line.
- **A toolchain when the task needs one.** `--toolchain dotnet` runs the session
  on an image carrying the SDK the repository pins, and opens nuget for reading
  in that session. The create form ticks it from what the repository contains.
  .NET, node, Rust and Playwright's libraries ship with hura; anything else is a
  short TOML file of your own in `~/.config/hura/toolchains`.
- **The parts of your setup that matter, carried in.** Skills are copied into
  each sandbox -- pushed from the machine you are sitting at, so editing one
  reaches the next session even when the sessions are somewhere else. MCP
  servers run on the host, holding their own credentials, and each session is
  granted the ones it is given; `hurad` can own their containers and their
  secrets, with a screen that says what each one is doing.
- **Your tickets and pull requests, beside your work.** A sidebar of what is
  yours on Jira, Azure DevOps, GitHub and Fizzy: tickets assigned to you or created by
  you, and pull requests you opened or that wait on your review, with their
  checks and reviews. Trackers are kept in a [hura cloud
  account](docs/account.md), token and all, and read there, with nothing to
  configure on the server; the desktop and the phone are told when something
  of yours changes. Each row shows the worktree working on it, and
  one button turns a ticket into a session with the task, the name and the
  branch already right. A pull request opens in the window, with its checks,
  conversation and diffs, to comment on, approve or send back, and starts a
  session on its own branch to work on it or to review it.
- **Set up once, from the window.** The branch prefix a work branch is named
  under, and the base branch, policy and credentials a new session starts with,
  are edited on the settings screen and written into the server's own config
  file -- so `tobias/PROJ-123-add-the-changelog` is what a session is called
  whether it was started here or from `hurad new`. The comments that file was
  created with survive the edit, because they are most of what it is for. See
  [docs/configuration.md](docs/configuration.md).
- **Your sessions on your phone.** An iOS app shows each server's projects and
  worktrees, starts new ones, and carries a chat session's conversation live,
  a terminal, the inbox, and the dock's files, git, sandbox and ports. When an
  agent asks permission to run something, the notification says what, and
  Allow or Deny on it answers that request and no other. The text is
  encrypted end to end, through a small relay that holds the APNs key, and
  the phone connects over the same pinned TLS as the window. See [docs/ios.md](docs/ios.md) and
  [docs/notifications.md](docs/notifications.md).
- **The window can be somewhere else.** `hurad` serves its sessions over one
  authenticated TLS port, so the machine you sit at needs no sandbox runtime, no
  Docker and no tmux of its own. A Linux server inside WSL with the window out
  on Windows is the case it was built for. See [docs/server.md](docs/server.md).

## Quickstart

Linux with systemd, KVM and a Docker daemon (WSL 2 counts, with nested
virtualization), or Windows 11 with the Windows Hypervisor Platform, which has
[its own section](docs/install.md#running-the-server-on-windows) and its own
installer, `install.ps1`. You need [Docker Sandboxes](https://docs.docker.com/ai/sandboxes/)
signed in with its `deny-all` policy, Docker to build the image, and tmux, plus
Rust 1.89 or newer, but only to build it yourself.
[docs/install.md](docs/install.md) walks through all of it, including the
credentials.

```sh
curl -fsSL https://raw.githubusercontent.com/tobiaswadsethdev/hura/main/install.sh | sh

hurad doctor                           # every prerequisite, and what to do about the missing ones
hurad image pull                       # the sandbox image (also happens on first `hurad new`)
hurad new --repo <url> --task "fix the readme typo"
```

The script needs no checkout and no Rust toolchain: it fetches the newest
release for your machine, checks it against the published `SHA256SUMS`, and
puts the binary in `~/.local/bin` -- then runs `hurad doctor` to say what is still
missing. It falls back to building with `cargo` when no release matches your
machine, and `--bin-dir`, `--version` and `--from-source` are there when you
want to decide those yourself. From a checkout, `cargo install --path
hurad/daemon` does the same job.

`hurad update` fetches, verifies and replaces the binary the same way, on
demand. It also keeps itself current without being asked: `hurad serve`
*downloads* a newer release in the background and leaves it beside the running
binary, and the swap happens at the next start rather than under a live session
-- `auto_update = false` turns that off. The window checks at launch and offers
to install; it never installs unasked.

**The window is installed separately, and can be on another machine.** On Linux
it is built from the tree; on Windows and on a Mac it is an installer from the
[releases page](https://github.com/tobiaswadsethdev/hura/releases) and is all
that side needs -- it pairs with a server from its own screen, so there is no `hurad` to
install there. Both are [docs/install.md](docs/install.md#the-desktop-application).

`hurad doctor` is the one to run when something looks wrong. It checks the
sandbox runtime and its daemon, its global policy, Docker, tmux, lingering, the
image and the Claude Code version in it, plus the credentials, skills and MCP
servers your config names, your own toolchain definitions, and the images
with toolchains you have built:

```
[  ok  ] sbx          v0.47.0 (daemon v0.47.0)
[  ok  ] sbx checks   13 passed
[  ok  ] sbx policy   deny-all: only what a session's rules allow gets out
[  ok  ] sbx daemon   sbx-daemon.service
[  ok  ] docker       server 29.7.2
[  ok  ] tmux         tmux 3.6
[  ok  ] linger       enabled
[  ok  ] templates    1 loaded
```

## Commands

```sh
hurad doctor                                    # check the sandbox runtime, docker, tmux, image
hurad grant                                     # on a Mac: ask for the permissions agents need, once
hurad image pull                                # fetch the published sandbox image (automatic on first use)
hurad image refresh                             # the base to its newest build, toolchains rebuilt on it (hurad serve does it every 6 h)
hurad image build                               # build the base here instead, from this binary's Dockerfile
hurad image build --toolchain dotnet,rust       # build the image with toolchains ahead of the first session wanting it
hurad new --repo <url> --task "what to do"      # sandbox + clone + branch + agent
hurad new ... --at 18:00                        # start it later (or --queue: once there is room)
hurad queue                                     # what is waiting to start, and what is waiting to be said
hurad ls                                        # sessions, reconciled with their sandboxes
hurad attach <name>                             # attach to the agent; Ctrl-b d to detach
hurad diff <name>                               # what the agent has changed so far
hurad policy <name>                             # the rules on a session's sandbox
hurad events <name>                             # recent allow/deny decisions
hurad policies                                  # the policy templates shipped in the binary, then your own
hurad endpoints                                 # the allow and block lists every new sandbox starts with
hurad toolchains                                # the toolchains a sandbox image can be built with, shipped and your own
hurad config                                    # the defaults in force, and where they came from
hurad config --init                             # write a commented ~/.config/hura/config.toml
hurad update                                    # fetch and verify the newest release
hurad rm <name>                                 # delete session and sandbox

hurad serve                                    # serve this machine's sessions over one TLS port
hurad pair <client>                            # a string that pairs a client with this machine
hurad tokens                                   # the clients this server accepts; hurad revoke <name> drops one
hurad mcp                                      # the MCP catalog, and what each managed one is doing
printf %s "$TOKEN" | hurad secret <NAME>       # store a secret a managed MCP server needs
hurad skills                                   # the skills a client has uploaded here
hurad connect <string>                          # pair with a server
hurad remotes                                   # the servers this machine is paired with
hurad --server=<name> ls                        # ... and ask it instead of this machine
hurad watch <name> --server=<name>              # follow a session's events and state as they happen
```

`--policy` takes a template name or a path to a template file of your own.
Three templates ship in the binary, and `feature-work` is the default:

| Template           | Egress                                               |
| ------------------ | ---------------------------------------------------- |
| `readonly-explore` | clone and read; no model API, no push, no PRs        |
| `feature-work`     | clone, agent, push, open PRs; nothing else reachable |
| `net-open`         | `feature-work` plus the npm and PyPI registries      |

A package registry is otherwise a _toolchain's_ to open, not a template's:
`--toolchain rust` opens crates.io for reading in that session, and in no other.
See [docs/toolchains.md](docs/toolchains.md).

## Documentation

|                                            |                                                                       |
| ------------------------------------------ | --------------------------------------------------------------------- |
| [Install](docs/install.md)                 | prerequisites, Docker Sandboxes, credentials, `hurad`, and the window on Linux, Windows and macOS |
| [The desktop app](docs/desktop.md)         | projects and worktrees, files, git, the editor, and the review        |
| [The iPhone app](docs/ios.md)              | the phone side: sessions, conversations, the inbox, and notifications |
| [The server](docs/server.md)               | `hurad`, pairing a client on another machine, WSL, what a token is worth |
| [Configuration](docs/configuration.md)     | `~/.config/hura/config.toml`, and which default wins                   |
| [Policy and events](docs/policy.md)        | what is enforced, the audit feed, and acting on a denial              |
| [Your hura cloud account](docs/account.md) | signing in, the trackers the account keeps, and what Pro buys over free |
| [Tickets](docs/tickets.md)                 | your tickets and pull requests, reviewing, sessions from both         |
| [Git hosts](docs/git-hosts.md)             | GitHub and Azure DevOps, and how pushing keeps the token away         |
| [Worktree sessions](docs/worktrees.md)     | sessions that are a plain git worktree on the server, for work a Linux VM cannot do |
| [Toolchains](docs/toolchains.md)           | node, .NET and Rust in a sandbox, your own toolchains, and the registry each one may reach |
| [Skills](docs/skills.md)                   | carrying your own skills into a sandbox                               |
| [MCP servers](docs/mcp.md)                 | servers hurad runs or you do, their secrets, and what one costs you    |
| [Notifications](docs/notifications.md)     | being told on a phone when a session waits on you, and answering it from there |
| [hura cloud](docs/cloud.md)                | the service behind signing in and trackers: running it, and its API   |
| [The relay](docs/relay-api.md)             | the push relay between `hurad` and the iOS app, and how notification text is encrypted |
| [The sandbox image](docs/sandbox-image.md) | what the image bakes in, and why the agent runs in auto mode          |
| [Architecture](docs/architecture.md)       | how the pieces fit, for anyone reading the code                       |
| [moon](docs/moon.md)                       | running any check in the repository, and how CI runs only the affected ones |

## Contributing

Contributions are welcome -- issues, questions and pull requests alike.
[CONTRIBUTING.md](CONTRIBUTING.md) covers the development loop, the test
strategy and what a reviewable change looks like here; the short version is:

```sh
cargo test --workspace               # over a thousand tests, no sandbox runtime or Docker needed
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

[docs/architecture.md](docs/architecture.md) is a tour of the crates and
modules, and worth ten minutes before a first change.

By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md). Security
reports have their own route: [SECURITY.md](SECURITY.md).

## License

Apache-2.0. See [LICENSE](LICENSE).
