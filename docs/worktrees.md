# Worktree sessions

A session is a sandbox: its own Linux VM, under a network policy, with the
credentials swapped in by the runtime's proxy. Some work cannot happen there.
An iOS app is built with Xcode, on a Mac, and the sandbox is Linux.

So a server can also make **worktree sessions**: a plain `git worktree` of a
project's checkout, on the server itself, with the agent running there. They
are off unless the config file turns them on:

```toml
worktrees = true
# worktree_root = "~/.local/share/hura/worktrees"
```

Then the create form, on the desktop and on the phone, has a choice of where
the session runs, **Sandbox** or **Worktree** (*Where it runs* under the box on
the desktop, *Runs in* on the phone), for any worktree in a project; a chat
with no project is always a sandbox. A project can make either its default,
with **Runs in** under its defaults on the settings screen. `hurad new
--worktree --repo ~/dev/thing` makes one from the command line.

## What you give up

A worktree session runs **with the server's own rights**, and the apps say so
wherever one appears: a shield with a slash through it, in the warning colour,
on its row and in its facts, on the desktop and on the phone.

* **No policy.** The agent reaches whatever the server's network reaches.
  There are no events and no policy pane, because nothing is deciding anything.
* **The server user's credentials.** It pushes with their git credentials,
  signs in to Claude, or to Codex, as they have, and reads their files. There
  is no credential to choose, and the accounts under **Settings → ChatGPT
  accounts** are not used.
* **The server user's tools.** No toolchains: what is installed on the server
  is what it has. Skills and MCP servers are not installed for it; the ones in
  the server user's own `~/.claude` apply, as they do to any `claude` they run,
  and for Codex the ones in their `~/.codex`.
* **No previews.** Its ports are the server's own, so the ports pane is not
  shown. A dev server it starts is on the server's loopback.
* **Codex is the server's own.** See [Codex in a worktree](#codex-in-a-worktree).

Turn it on for a machine that is yours and whose user is the one you would
run Claude Code as anyway.

## How it works

* The worktree is added to the **project's checkout** on the server, so a
  worktree session needs a project (or `--repo` naming a checkout). It shares
  that checkout's object store: no clone, and its branch is visible there.
* The working copies go under `worktree_root`, one directory each; the records
  under `$XDG_STATE_HOME/hura/worktrees/<name>`, never inside the worktree.
* The agent runs in the **server user's tmux**, in a session named
  `hura-<name>`; its shells are `hura-<name>-shell-N`.
* A **terminal** agent is the server's `claude`, started with `--settings`
  pointing at hooks that report its state, so the list still knows when it is
  waiting on you. The first time it opens a new worktree, Claude Code asks
  whether to trust the folder; answer it in the terminal.
* A **chat** agent is the same host the sandbox image carries, written out by
  `hurad`, running on the server's `node`. The Agent SDK it needs is installed
  under `$XDG_STATE_HOME/hura/agent-host` the first time, paired with the
  server's Claude Code. Each chat host listens on a port of its own, from
  47800 up.
* **A settled one sleeps.** Where a settled sandbox session is stopped, a
  settled worktree session whose agent has been neither working nor waiting
  for three minutes has its agent and shells ended, and the worktree is left
  as it is. Both apps mark it with a moon. Opening its terminal or chat starts
  the agent again, resumed.
* **One that has slept for an hour is cleared of its builds.** See
  [below](#what-a-sleeping-worktree-keeps).
* **Removing** one stops its tmux sessions and removes the worktree. Its
  branch is deleted only when there is nothing on it; a branch carrying
  commits is left in the checkout.

`hurad doctor` checks for `git`, `tmux`, `claude`, `node` and `npm` when
worktrees are on.

## Codex in a worktree

A worktree session can run [Codex](codex.md) as well as Claude Code. It runs
the server's own `codex`, so the agent menu offers Codex for a worktree only
when the server has one (`npm install -g @openai/codex`); without it the menu
says **Codex isn't installed on the server**, and `hurad new --worktree
--agent codex` refuses. A sandbox needs none of this: its image carries Codex.

* **It signs in as the server user has**, with whatever `codex login` left in
  their `~/.codex`, and reads its configuration from there: the model, the
  approval policy, Codex's own sandbox, its MCP servers. hura writes nothing
  into that directory. Sign the server user in before starting one, or the
  first thing it shows is Codex's sign-in.
* **A terminal** runs `codex --no-daemon` in tmux with the task, and carries on
  with `codex resume --last` after it has slept. Codex asks whether to trust a
  new folder, as Claude Code does; answer it in the terminal. It has **no
  hooks**: they would have to be written into the server user's `~/.codex`,
  so the list reads what it is doing from its screen alone.
* **A chat** is the same chat host, running the server's `codex app-server`,
  and needs no Agent SDK. It runs **with Codex's own sandbox off**, as it does
  in a sandbox, where the microVM is the boundary. Here there is none: the
  approval policy the mode menu sets is all that stands between the agent and
  the server user's files and network.

## What a sleeping worktree keeps

A worktree that has been built is mostly build output: on a .NET repository,
20 GB of 21. Once a settled worktree session has been asleep for an hour,
`hurad serve` deletes what a build would make again:

| | |
| --- | --- |
| `node_modules` | wherever it is |
| `target` | Cargo's, known by the `CACHEDIR.TAG` in it |
| `bin` and `obj` | beside a `.csproj`, `.fsproj` or `.vbproj` |

Each goes only if git ignores it and tracks nothing in it. Everything else
stays: the source, the commits, changes not committed, files git does not know
about, and ignored files such as a `.env`. The project's own checkout is never
cleared.

Nothing brings the output back when the session wakes. The next build makes it
again, so it takes as long as a first one, and `node_modules` needs its
install run, which may need the network. A session opened within the hour
keeps its builds, and the hour starts again when it next goes to sleep. The
server's log says what was cleared.

## On Windows

A server [on Windows](install.md#running-the-server-on-windows) makes worktree
sessions too, for the work that has to happen on Windows. The scripts are the
same ones, run by Git Bash, and **psmux**, a tmux for Windows, holds the
agents and shells:

| | |
| --- | --- |
| Git for Windows | its `bash.exe` runs every script, and every pane is a login Git Bash. Claude Code on Windows needs it anyway |
| [psmux](https://github.com/psmux/psmux) | `winget install psmux`, or `cargo install psmux`. hura runs it as `psmux` |
| jq | `winget install jqlang.jq`. The hooks read the agent's state with it, and Git for Windows does not carry it |
| Claude Code, Node.js and npm | as everywhere: the agent, and the chat host |

What is different there:

* **Attach by hand** with `psmux attach -t hura-<name>`, from a terminal.
* **Scripts longer than about 8 KiB go to Git Bash as a file** in the
  temporary directory, because it cuts a longer argument off.
* **A pane is Git Bash, not PowerShell**, which is psmux's default, because
  hura types POSIX shell into it. Your own psmux sessions are left as they are.
* **A restart of the machine brings agents back** as on Linux, although
  Windows keeps the temporary directory the marker is in: its name carries
  when the machine started.

`hurad doctor` checks for Git Bash, `git`, `psmux`, `claude`, `node`, `npm`
and `jq` there.
