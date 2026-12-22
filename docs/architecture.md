# Architecture

A tour of the code, for anyone about to change some of it: this is the map.

## The shape of it

```
      +-------------------------+     +---------------------------+
      |   hurad (the CLI)        |     |  apps/desktop (webview)   |
      | ls | diff | policy      |     |  projects | tabs | dock   |
      |    | events | attach   |     +-------------+-------------+
      +-----------+-------------+                   | tauri commands
                  |                   +-------------+-------------+
                  |                   |  hura-client (pinned TLS)  |
                  |                   +-------------+-------------+
                  |                                 | https + wss
                  |                   +-------------+-------------+
                  |                   |  hurad  (/rpc, /ws)        |
                  |                   +-------------+-------------+
                  |                                 |
                +-+---------------------------------+-+
                |             hura-core                |   nothing here draws
                |  ops, sessions, policy, events,     |
                |  seed, git, files, projects         |
                +-----------------+-------------------+
                                  |
                    +-------------+-------------+
                    |     Backend (a trait)     |   where a session runs
                    +-------------+-------------+
                                  |
                              Sandboxed      (or Worktree, when the config allows it)
                                  |
   SessionStore              sbx-client
   (~/.config/hura/         (CLI subprocess)
    sessions.json)                |
                   Docker Sandboxes daemon (sbx)
                   and its proxy, on this machine
                           |
        +------------------+-------------------+
        |                  |                   |
    microVM A          microVM B           microVM C
   clone+agent        clone+agent         clone+agent
   +Docker Engine     +Docker Engine      +Docker Engine
```

The repository is grouped by what ships, and each of the three things that
ship has its own version and its own releases:

| | ships as | version in | tagged |
| --- | --- | --- | --- |
| `hurad/` | the server: `install.sh`, `hurad update` | `Cargo.toml` (`[workspace.package]`) | `hurad-vX.Y.Z` |
| `apps/desktop/` | the desktop app: a Windows setup and installers, a Mac disk image | `apps/desktop/src-tauri/tauri.conf.json` and four more | `desktop-vX.Y.Z` |
| `apps/ios/` | the iPhone app, through TestFlight | `apps/ios/Config/Version.xcconfig` | `ios-vX.Y.Z`, and `ios-vX.Y.Z+N` per upload |
| `services/` | hura cloud and the push relay, deployed from `main` | -- | -- |
| `crates/` | the libraries the server, hura cloud and the desktop app share | hurad's | -- |

Up to v0.54.0 there was one version for all of it, tagged `v...`. What a client
and a server have to agree on is the protocol, `hura_proto::VERSION`, which
each checks on connecting; the release numbers are free to drift. The shared
crates carry hurad's number because `hura-core` and `hura-proto` report it, in
`hurad update` and in the hello a client reads. CONTRIBUTING.md says how each
is released.

Inside that, the crates and an application:

| | |
| --- | --- |
| `crates/sbx-client` | everything the rest of the tool knows about Docker Sandboxes, behind one trait, so a change in the CLI's surface lands in one file. Measured rather than read off its documentation; the module comment says what was measured. Sessions ran on OpenShell before this, through a crate of the same shape |
| `crates/hura-core` | everything `hura` *does*: sessions, policy, events, seeding. No renderer may appear in it, which is what lets something other than a terminal sit on top |
| `crates/hura-proto` | one definition of every message on the wire, so a server and a client cannot drift. Built on `hura-core`, because the types it carries are the core's own rather than a second set kept in step by hand |
| `hurad/daemon` | the whole server side, on Linux, macOS and Windows: the clap CLI, and the server behind TLS, one token check, `/rpc` and `/ws`. Async only where it has to be -- everything it calls is blocking and goes to `spawn_blocking`. `crates/hura` carried the CLI and a ratatui TUI beside it until v0.4.0, when two front ends onto one set of sessions stopped earning their keep |
| `crates/hura-client` | the client half: paired servers, and one certificate-pinned connection to each. Its own crate because the CLI and the desktop application both need it, and a webview cannot pin a certificate for itself |
| `hurad/images`, `hurad/policies`, `hurad/toolchains` | the sandbox image the server builds, the policy templates it ships and the toolchain definitions, compiled into `hura-core` |
| `services/cloud` | the hura cloud service: accounts, devices, the trackers they keep, which the apps read through it, and the paid plan, sold through Stripe and the App Store; on Postgres. See [cloud.md](cloud.md) |
| `services/cloud/src/relay` | the push relay, which holds the APNs key, served by hura cloud under `/relay`. See [relay-api.md](relay-api.md) |
| `services/relay` | the relay's old address: a Cloudflare Worker that forwards to hura cloud, until nothing uses it |
| `apps/desktop` | Tauri v2 and React. Deliberately *not* a workspace member: `cargo build --workspace` would otherwise need a GUI toolkit installed to check that a session store reconciles |
| `apps/desktop/setup` | the Windows setup: a second, small Tauri window drawn with the app's own `src/`, which carries the NSIS installer and runs it silently. Its own workspace, for the same reason |

## Where things live

The module docs at the top of each file are the real documentation; this is the
index into them.

Everything is in `hura-core` unless the second column says otherwise.

| Module | What it owns |
| --- | --- |
| `main.rs` | *(hurad)* the clap CLI, and dispatch into `ops` |
| `ops.rs` | the operations the CLI and the window both need, so neither reimplements the other. Everything here takes a `Backend` rather than a runtime client |
| `backend.rs` | *where* a session runs, as a trait, so the scripts never name the runtime. `backend/sandboxed.rs` is the one this tool exists for: making a sandbox, its rules, its secrets, finding hura's among the runtime's. `backend/worktree.rs` is the other, a plain `git worktree` on the server with no isolation, for work a Linux VM cannot do; it was removed once, and came back off by default, behind `worktrees = true` in the config file. See [worktrees.md](worktrees.md) |
| `builds.rs` | what a build leaves in a worktree (`node_modules`, Cargo's `target`, .NET's `bin` and `obj`), and clearing it from a session that sleeps |
| `session.rs` | what a session *is*: identity, the derived branch and sandbox names, and the metadata record written inside the sandbox |
| `agent_auth.rs` | the Claude and ChatGPT accounts the server is signed in to: their tokens, the default, the models each Claude account offers, and running `claude` as one |
| `chatgpt.rs` | a ChatGPT login for Codex, kept on the server and refreshed there, so a sandbox only ever has its access token's placeholder |
| `codex.rs` | what a session running Codex needs that one running Claude Code does not: how it signs in, its MCP servers and skills, its command, the hosts it reaches, and its model list |
| `naming.rs` | naming a session from its task: a slug and a title from Claude Haiku, through the `claude` command as the session's own account, and the slug rules when it does not answer |
| `store.rs` | the local cache and its reconciliation against the sandboxes that exist; every write is locked |
| `removed.rs` | the names of destroyed sessions, kept until the sandbox behind them has actually gone. Deletion is asynchronous, and a sandbox still listed with its record already dropped is the exact shape of an orphan worth adopting -- so without this a removed session came back on the next refresh, and the name could not be used again |
| `seed.rs` | the detached script that clones, cuts the branch, writes the record and starts the agent |
| `status.rs` | what the agent is doing, from hooks and from its screen |
| `usage.rs` | what a session has spent and how much of the account's rate-limit window is gone, from the copy of Claude Code's status-line payload the image keeps |
| `ports.rs` | what is listening inside a sandbox, read by the status poll, for a window or the phone to offer as a preview |
| `effort.rs` | the reasoning effort a new sandbox's agent starts at: the server user's own, copied in from Claude Code's settings when the sandbox is made |
| `triage.rs` | pinning a worktree to the top, settling it onto a shelf once its work is done, or snoozing it until a time; on the session's record, so every client draws the same list |
| `chat.rs` | a chat session: the agent driven through the Agent SDK by `hura-agent` inside the sandbox. The frames between it, the server and the window, the script that starts it, and the execs that list, open and close conversations. The SDK's own messages are carried whole rather than modelled |
| `policy.rs` | the templates, the mid-run widen/tighten, and `View`: the policy pane as facts, which each renderer words for itself |
| `endpoints.rs` | the global allow and block lists applied to every new session |
| `events.rs` | the allow/deny feed, merged and kept on disk per session |
| `forge.rs` | which git host a session works against, derived from the repo URL |
| `tracker.rs` | reading your tickets and pull requests from GitHub, Azure DevOps, Jira and Fizzy over REST, with a token handed in: hura cloud calls it with the account's, and a hura server never does. The parsers are pure and tested against captured answers, because reading somebody else's JSON is the part that is easy to get wrong quietly |
| `image.rs` | the sandbox image, with its whole build context embedded in the binary; built by Docker and loaded into the runtime's own store |
| `credentials.rs` | the credentials a session can be given, and the sandbox-scoped secret each becomes. hura holds a command or a reference, never a value |
| `toolchain.rs` | toolchain definitions, shipped and your own, the image each set is built as, and the registries each one opens |
| `pins.rs` | the files a checkout pins its toolchains' versions in, read from the commit a sandbox will clone |
| `skills.rs` | packing host skills into a session, and the server-side library a client pushes its own into |
| `mcp.rs` | MCP servers on the host, and the endpoints granted for them. `mcp/managed.rs` is the half `hurad` runs itself: an image and a port instead of a url, the container's lifecycle, and what Docker says about it |
| `secrets.rs` | the values a managed MCP container is given. In one way only: `get` is `pub(crate)`, so no request handler can reach a value |
| `integrations.rs` | the MCP catalog, the secret names and the skill library as one answer, which every action on that screen returns |
| `repos.rs` | the git repositories on the machine `hurad` runs on -- the only module that reads that host's filesystem |
| `projects.rs` | the repositories someone has said they are working on, which is what worktrees are grouped under. A decision, not a discovery: stored rather than derived from the sessions that exist |
| `git.rs` | the working copy inside a sandbox as git describes it, and the operations on it. The status parser is pure, because git's output is the part that is easy to get subtly wrong and impossible to notice |
| `files.rs` | reading a worktree's files from outside it, one directory at a time. Read-only: the agent owns the working copy. And taking one file out whole, or a folder as a zip, from anywhere in the sandbox, for a window or the phone to save |
| `queue.rs` | sessions waiting to start, at a time or once fewer than the limit are running, and messages waiting to be said to a session's agent. On disk, and taken off only once done, so a restart of the server or the machine carries on where it was. What to start and what to say are pure functions over the sessions as seen; the looking is `schedule.rs`'s |
| `schedule.rs` | *(hurad)* acting on the queue every few seconds: starting what is due through the same path a window's create takes, and telling an idle agent its next message. Polls sessions only when something waiting needs to know |
| `comments.rs` | review comments on a diff, kept per session until they go to the agent as one message; a pull request's reviewers' comments sent the same way, each once |
| `zip.rs` | writing a zip, stored rather than deflated, for a folder taken out of a sandbox |
| `config.rs` | `~/.config/hura/config.toml`, and which default wins |
| `settings.rs` | the config file's editable defaults, written back from a client as a text edit, so the file's comments survive |
| `plain.rs` | failures in words: the system's error messages said as what they mean here, once, for every place that would pass them through |
| `cloud.rs` | hura cloud's answers as a client shows them, the account and its devices, here so the desktop's TypeScript is generated from them |
| `doctor.rs` | the preflight checks, each carrying its fix |
| `dirs.rs` | where config, state and data live on each platform, and the home directory |
| `host.rs` | starting programs on this machine the same way everywhere: no console windows on Windows, its own `tar` and `curl`, and Git Bash as the POSIX shell there |
| `update.rs` | fetching, verifying and replacing the `hurad` binary itself |
| `ansi.rs` | one tokenizer for captured screens, into style types of its own, shared by everything that shows them and the matcher that reads them |
| `pane.rs` | the markup the text panes share, so styling stays in one place |
| `attach.rs` | *(hurad)* raw mode, and handing this terminal to the agent |
| `lib.rs` | *(hura-client)* the servers this machine is paired with, pairing with one, and one request against one. `pair` is shared: `hurad connect` and the desktop application's servers screen are both it |
| `history.rs` | *(hura-client)* every conversation this machine has seen, kept on it as it passed to the window, and searched: what was said, the tools used and the files touched. A copy rather than an index on the server, so a removed session's conversations outlive its sandbox without `hurad` storing anything about it |
| `cloud.rs` | *(hura-client)* this machine signed in to hura cloud: the session, the account's trackers and the requests read on them, and the stream of what changed |
| `pin.rs` | *(hura-client)* judging a server by its certificate's fingerprint and nothing else |
| `http.rs` | *(hura-client)* enough HTTP/1.1 to ask an `hurad` a question |
| `state.rs` | where secrets live: keys, tokens, and saved connections |
| `lib.rs` | *(hura-proto)* every message on the wire, carrying the core's own types |
| `stream.rs` | *(hura-proto)* the multiplexed websocket: the channels, and the frames both ends speak |
| `pairing.rs` | *(hura-proto)* the pairing string, `hura://host:port/<token>#<fingerprint>`, parsed in one place for both ends |
| `push.rs` | *(hura-proto)* what a client tells `hurad` so it can reach a phone through the relay, and what it is told back |
| `ws.rs` | *(hura-client)* the streaming half, and the pty a terminal channel needs on this side of it |
| `rpc.rs` | *(hurad)* one request in, one outcome out; every arm a call into `ops` |
| `serve.rs` | *(hurad)* the routes, the token check, and keeping blocking work off the runtime |
| `stream.rs` | *(hurad)* the channels a client subscribes to, the pty behind a terminal, and the connection to a chat session's host through a forward |
| `auth.rs`, `tls.rs` | *(hurad)* one bearer token per client, kept as a SHA-256 hash; and the self-signed certificate a client pins by its fingerprint |
| `push.rs` | *(hurad)* notifications on a phone through the relay: `push/watch.rs` decides what is worth one, `push/crypto.rs` encrypts its text end to end. See [notifications.md](notifications.md) |
| `forward.rs`, `relay.rs` | *(hurad)* previews: a port inside a sandbox carried to a client's loopback, through a `socat` in the sandbox that `hurad relay` starts |
| `share.rs` | *(hurad)* a preview at an address a browser can open, served by `hurad` over HTTPS, for a phone to hand to Safari |
| `hibernate.rs` | *(hurad)* putting settled sessions to sleep once their agent has stopped, and waking them; and clearing the builds of a worktree that has slept for an hour |
| `signin.rs` | *(hurad)* signing the server in for a client: `claude setup-token`, or `codex login --device-auth`, under a pty of its own |
| `restart.rs` | *(hurad)* restarting the server because a client asked, by itself rather than through whatever supervises it |
| `access.rs` | *(hurad)* on a Mac, what macOS lets `hurad` do, and `hurad grant` asking for more |
| `App.tsx` | *(desktop)* the workspace: the project tree, the tabs and the dock |
| `charSize.ts` | *(desktop)* the font metrics WebKit gets wrong, and the probe that corrects them |
| `panes/` | *(desktop)* the terminal, a conversation, a file in Monaco, a file's diff with the review on it, the sandbox's events and policy, its ports and previews, and its facts |
| `chat/` | *(desktop)* a transcript folded into things to draw, tool calls as cards, and what the agent is waiting on you for |
| `Search.tsx` | *(desktop)* searching the kept conversations, and reading one that exists nowhere else |
| `hura-agent.mjs` | *(the image)* the process that runs the Agent SDK inside a chat session's sandbox: conversations, their transcripts, permission requests, and the status and usage files. `hurad/images/hura-base/` |
| `hura-codex.mjs` | *(the image)* Codex behind the same `query()` `hura-agent.mjs` drives Claude Code through: `codex app-server`, its events turned into the Agent SDK's messages |

## Three rules worth knowing before you change anything

**Nothing in `hura-core` may depend on a renderer.** It is the invariant the crate
split exists to hold, and it is load-bearing rather than tidy: a core that knows
about a renderer cannot be linked into a server. It is also easy to breach by
accident, because reaching for a colour type in a module that builds a pane body
is the obvious thing to do -- `ansi.rs` tokenizes into a `Style` of its own for
exactly that reason, and raw-mode attaching lives in `attach.rs` in the binary
rather than in the core.

The rule used to be tested by a ratatui TUI and a headless server both linking
the core. The TUI went in v0.4.0, so what enforces it now is the webview: a
renderer that cannot link Rust at all, and reaches the core only through
`hura-proto`. That is a stricter test than the one it replaced.


**Nothing that paints does I/O.** Every runtime call is a subprocess round trip
costing hundreds of milliseconds, so none of them happen on a path that draws.
The window reaches them over `/rpc`, and `hurad` runs each on `spawn_blocking`. A
feature that needs to ask the runtime something adds an op, not a call in a
handler that renders.

**The sandbox is the source of truth.** Seeding writes
`/sandbox/.hura/meta.json`, so a session describes itself and survives losing the
local cache. The runtime has no labels, so a sandbox's name is its identity:
`hura-<session>`, which says both that it is hura's and which session it is.

A sandbox stops when the runtime's daemon does, and any exec starts it again. So
nothing that only *looks* at a session execs into a stopped one: a refresh reads
it as idle, and it is started by being opened, when the status poll brings its
agent back if it had one. See `seed::resume_check`.

The local cache is disposable: each session's record lives inside its own
sandbox, so deleting `~/.config/hura/sessions.json` and running `hurad ls`
re-adopts everything still running. Every write to it is a locked
read-modify-write, because more than one writer is the normal case -- a window
reconciling the list every second while `hurad new` in another terminal walks a
session from `seeding` to `ready`, which on a large repository takes minutes.

**Seeding runs inside the sandbox, detached from the command that asks for it.**
`hurad new` writes a script into the sandbox, starts it with `setsid`, and then
only *watches* it: the clone, the work branch, the metadata record and the agent
all happen in there, and they finish whether or not the tool that started them is
still running. Killing `hurad new` with `SIGKILL` two seconds into a clone leaves a
session that comes up complete on its own.

The seeder reports each step into `/sandbox/.hura/seed.state` and its output to
`seed.log`, which is what makes the difference between the three things that used
to look identical from outside: still cloning, finished while nobody was looking,
and stopped. The first refresh of any `hurad` command reads that file for a session
whose record still says `creating` or `seeding` and catches the record up --
`seed-kill: seeding -> ready (seeding finished)` -- or marks it failed with the
reason git gave. A seeder still running is left alone, however long it takes.

## Tests

The suite is hermetic on purpose, so a contributor with no sandbox runtime can
still change almost anything:

* pane classification runs against real captures in `crates/hura-core/tests/panes/`,
  included at compile time by `status.rs`;
* the tracker parsers run against captured answers, and `crates/hura-core/tests/tracker.rs`
  checks what goes on the wire against a tracker standing on loopback;
* hura cloud's tests need a Postgres (`HURA_CLOUD_TEST_DATABASE_URL`, see
  [cloud.md](cloud.md)), and skip themselves without one.

What that cannot cover is the runtime's contract, which lives in ignored tests
in `crates/sbx-client/tests/live.rs` and needs a signed-in `sbx` and KVM. They
create and remove real sandboxes named `hura-test-*`, one at a time:

```sh
cargo test -p sbx-client -- --ignored --test-threads=1
```

[CONTRIBUTING.md](../CONTRIBUTING.md) has the rest of the development loop.

---

[← Documentation](README.md) · [README](../README.md)
