# The desktop application

A window onto an `hurad`: the sessions it is running, and what is true about each
one. It talks to the server the CLI talks to, over the same protocol, and it is
built out of the same types.

```
   +---------------------------+
   |  webview (React)          |   the panes, and nothing else
   +-------------+-------------+
                 |  tauri commands
   +-------------+-------------+
   |  hura-desktop (Rust)       |   hura-client: one pinned TLS connection
   +-------------+-------------+
                 |  https, one token
   +-------------+-------------+
   |  hurad                     |
   +---------------------------+
```

**The webview never speaks to `hurad`.** It cannot: the certificate is pinned by
fingerprint, and `fetch` has no say in which certificate it will accept. Asking
someone to click through a warning is how a self-signed server quietly becomes
an unauthenticated one. So the connection is made on the Rust side, by
`hura-client` -- the same client `hura --server` uses -- and the webview calls
commands.

## Connecting it to a server

**It needs a server to talk to**, and saying which is the first thing a new
window asks. On the machine with the sandboxes:

```sh
hurad serve                              # or under systemd; see server.md
hurad pair desktop --host 127.0.0.1      # ... or the address the window will dial
```

`pair` prints one line -- an address, a token, and the fingerprint of the
certificate the server will present. Paste it into the window: **paste a
pairing string** on the empty screen, or the servers icon in the header once
something is paired. The name is optional and defaults to the host.

```
   +---------------------------------------------------------------+
   |  [=] servers                                              x   |
   |                                                               |
   |  pairing   hura://box.lan:17671/8f3c…#d8fa…                    |
   |  name      work                                               |
   |                                                    [connect]  |
   |                                                               |
   |  PAIRED                                                       |
   |  wsl         127.0.0.1:17671                          [bin]   |
   +---------------------------------------------------------------+
```

`hurad connect 'hura://…'` in a terminal does the same thing, and a server paired
either way appears in both -- they are one saved list (`~/.local/state/hura/remotes.json`,
or `%LOCALAPPDATA%\hura\remotes.json` on Windows) and one implementation:
`hura_client::pair`, called by the command and by the screen. Two implementations of "is this a
server I can talk to" would be one implementation and one place a mistake is
silent.

**The screen is there because the machine holding the window may have no `hurad`
on it.** On Windows there is none to install: the CLI drives Docker, tmux and the
sandbox runtime, which are on the Linux side. Requiring a terminal to pair would have
made the Windows client depend on a program that cannot run there.

What it does with the string is what `connect` does. It parses it, dials the
address, accepts the certificate only if it matches the fingerprint the string
carries, checks that what answered is an `hurad` speaking this protocol version
-- and saves nothing until all of that has happened. A pairing string that names
nothing fails there, in front of you, rather than on every request afterwards.
What comes back on success is the server's own version, which is the one thing
a paste cannot fake.

The string is a credential, so it is never echoed back into an error message:
the errors say what is wrong with the *shape* of a pairing string, never what
was pasted.

**`--host` is the one to get right.** Without it the string carries the server's
own hostname, which is often not what the client should dial and on a
Debian-family box resolves to `127.0.1.1` while `hurad` is bound to `127.0.0.1`
-- `Connection refused` from a server that is running perfectly well.
[server.md](server.md) has the two-machine case in full, and the WSL case, where
the address depends on how WSL is networked.

**forget** drops the token this machine holds and nothing on the server. The
server stops accepting one when `hurad revoke` says so, which is the half that
matters if a pairing string has been somewhere it should not.

## Running it

Installing it is [install.md](install.md#the-desktop-application): a Windows
installer from the release page, or built from the tree on Linux, where
`webkit2gtk-4.1`, `gtk3` and `libsoup3` and their development headers are the
prerequisite.

From a checkout:

```sh
cd apps/desktop
npm install
npm run tauri dev
```

**Run it that way rather than running the binary.** A development build loads
the frontend from Vite's dev server rather than from the bundle, and `npm run
tauri dev` is what starts that server. Launching `src-tauri/target/debug/
hura-desktop` on its own gives you a window that says `Operation was cancelled`,
or nothing at all -- which reads exactly like a broken frontend and is not one.
That mistake cost an afternoon; it is written here so it costs nobody else one.

A build that stands alone:

```sh
npm run tauri build
```

Debug builds open the web inspector on start. It is the only way to see a
console message from inside that window, and the alternative is guessing.

## The types are generated

Every message the webview sees is generated from the Rust type that produces
it, into `src/gen/`:

```sh
./scripts/gen-bindings.sh
```

CI fails if the checked-in files disagree with what that produces. This is not
ceremony. `State` is lowercase on the wire and `Verdict` is PascalCase -- an
inconsistency that stays because events are persisted as JSONL per session, so
renaming would make every file already on disk unreadable. A hand-written
`e.verdict === "denied"` compiles, runs, and silently paints every denial as
neutral. Generated, it is a type error.

## What it shows

A workspace, not a list. **Projects** on the left containing **worktrees**, what
you have open in the middle as tabs, a **dock** beside it carrying what is true
about the selected worktree, and on the far right **your tickets and pull
requests**, whatever is selected.

```
   +-----------+---------------------+-----------+-----------+
   | projects  |  agent | diff | ...  |  events   |  tickets  |
   |  worktree |                     |  policy   |  pull     |
   |  worktree |   whatever is open  |  facts    |  requests |
   | projects  |                     |           |           |
   +-----------+---------------------+-----------+-----------+
               ^                     ^           ^
               every edge drags
```

**Every sidebar drags.** The handle is zero pixels wide in the layout and its hit
area overhangs the border in both directions, so what you aim at is the line
that was already on screen -- there is no gutter, because a visible grab strip
is what makes an application look like a prototype of one. A double-click puts
one back; the separator is focusable and takes arrow keys, `Home`, `End` and
`Enter`, because a layout only a mouse can change is one a keyboard user cannot
change at all. Widths are this window's own and kept on this machine -- see
[settings](#settings).

**A narrow window keeps the middle.** When the sidebars are wider than the
window has room for, they narrow toward their minimums so that what is open in
the middle keeps at least 320 pixels, which is what it has at the default window
size. When even that does not fit, the dock or the tickets sidebar folds away:
whichever you opened less recently, so opening one folds the other instead. None of this changes the widths you chose. Widen the window and
they come back, so a laptop screen does not overwrite a layout set up on a wider
one. Dragging a handle while the sidebars are narrowed keeps the widths you see.

**Your tickets and pull requests are the sidebar on the far right**, beside the
workspace and beside every screen, so they are read with the agent still in
view. Its toggle is the inbox at the right end of the header over the
conversation, beside the panel's, in the order the two stand. **Ctrl+Shift+T**
(⌘⇧T on macOS) folds it away and opens it again, from anywhere, and so do the
Tickets and Pull Requests buttons on the left sidebar's foot, which carry the
two counts. See [Tickets and pull
requests](#tickets-and-pull-requests) and [tickets.md](tickets.md).

**Worktrees are indented under their project, with a rule down the indent.** The
rule is the part doing the work rather than the offset: project headers are
sticky, so once a long list has scrolled, the header above a card is not that
card's project, and the line is what still connects it to the one it belongs to.

It was a flat session list, and that was right while a session was the unit of
work. It stopped being right at four repositories: a list sorted by name says
nothing about which four they are.

**A project is a decision, not a discovery.** `repos::discover_in` finds every
checkout on the machine, which is tens of them; a project is the handful someone
has said they are working on, made by picking one. So it is stored rather than
derived from the sessions that exist -- a project with no worktrees yet is the
normal state of one you just made, and grouping sessions by clone URL could
never represent it.

A worktree records the project it was started in rather than being matched back
to one by URL, because two projects may share a URL: two checkouts of one
repository is a normal thing to have, and the worktree would otherwise belong to
both. Anything with no project -- everything `hurad new` creates, since the
terminal has none -- is grouped by clone URL at the bottom of the tree rather
than hidden. Forgetting a project leaves its worktrees alive and moves them
there; a sandbox is a real thing with an agent in it, and removing one is
`hurad rm`'s job, said out loud.

**Tabs are per worktree.** A tab is a thing you have open *in* a working copy,
so switching worktree switches the set and coming back finds it as you left it.
Every tab stays mounted and is hidden rather than unmounted: a terminal that
unmounts closes its channel and detaches, so switching to the diff and back
would lose the screen and re-attach.

**A terminal behaves like one.** tmux has no status line in a pane, and the
wheel scrolls its history; typing, pasting or **Back to latest** returns to the
live screen. Everything else the mouse does is the pane's rather than tmux's:
a drag selects, a double-click takes a word, and a right-click opens a menu to
copy, paste and select all. Ctrl+Shift+C and Ctrl+Shift+V copy and paste (⌘C
and ⌘V on macOS), as do Ctrl+C with something selected and Shift+Insert, and
Ctrl+V on Windows. Ctrl-click (⌘-click) opens an address. A terminal is light
or dark with the window, unless Settings keeps terminals dark. Anything a program in the
sandbox copies through OSC 52 lands on the clipboard; nothing can read it back.
The status line and the mouse are set on hura's own tmux sessions when a pane
attaches, so a worktree's sessions behave the same on the server user's tmux
without touching their other sessions.

**`+` opens another shell** in the same sandbox, under the same policy. In a
chat session it is a menu of two, another conversation or a shell; see
[talking to the agent](#talking-to-the-agent). It is
not a way around the isolation; it is a second prompt inside it, which is the
point -- you can run the tests while the agent is still working. Each shell is
its own tmux session in the sandbox, so they do not contend: `attach -d` evicts
a client left behind by a crash, and two tabs on one tmux session would evict
each other instead.

What shells exist is asked of the **sandbox**, not remembered here. tmux already
knows, and its answer outlives this window closing, the server restarting and a
second window opening -- a list kept in a client would show a shell that had
been closed from elsewhere and hide one opened from elsewhere. The server also
names them, because two windows adding a shell at once would otherwise both
pick `shell-2` and the second would silently attach to the first's.

Closing a shell kills what is running in it. **The agent's tab closes too**,
after asking, and that stops the agent: the worktree and its sandbox stay, with
no agent in them until `+` starts another, which it offers as a third choice
for as long as there is none. A new agent is a new conversation, without the
task -- that was the first one's. Closing every tab leaves an empty editor that
offers the same two ways back in. A closed agent stays closed when the sandbox
is restarted, and a review sent with no agent running is refused rather than
typed into a shell. `kill_shell` still refuses anything that is neither the
agent nor prefixed `shell-`, rather than trusting the request.

**The dock is not a tab bar, and that is deliberate.** Files, git, facts, policy
and events sit in a sidebar beside the editor, chosen by a strip of five glyphs
-- a tree, a branch, a pulse, a shield and an `i` -- for the reason the header's
destinations have none either. Files and git are places you work
*from* -- look at what changed, open it, come back -- and a diff you are reading
should not have to give up its place so you can see what else changed. Facts,
policy and events are what is true about the worktree, and keeping them one
click away rather than behind a tab is the point: the isolation being *visible*
is the reason this is worth building rather than adopting an ADE built on git
worktrees, and a denial you have to go looking for is one you will not find. It
costs width the editor would otherwise have; that is the trade.

## Talking to the agent

A new session's agent is a **chat** by default: the first tab is a
conversation, drawn by the window, rather than Claude Code's terminal. Your
messages on the right, the agent's replies as markdown, and every tool call as
one card: what it ran in the header, what came back underneath. A command shows
its output, an edit shows its diff, the todo list is a checklist, and what a
subagent did sits inside the call that started it. Thinking is folded away and
one click opens it. The reply is drawn as it is written.

```
   +--------------------------------------------------------------+
   |  agent | chat-1 | shell-1 | +                                 |
   |                                  [ add a greeting to NOTES ]  |
   |  > Read  NOTES.md                                              |
   |  v Edit  NOTES.md                                              |
   |      - hello from chat                                         |
   |      + Hello from the chat pane.                               |
   |  +----------------------------------------------------------+  |
   |  | (?) Claude wants to run npm test                          |  |
   |  |     npm test                                              |  |
   |  |     [allow]  allow, and don't ask again   decline...      |  |
   |  +----------------------------------------------------------+  |
   |  +----------------------------------------------------------+  |
   |  | tell the agent what to do                                 |  |
   |  | ask v  Opus 5.5 (1M) v                ctx 2%  $0.13  [^]  |  |
   |  +----------------------------------------------------------+  |
   +--------------------------------------------------------------+
```

**What it waits on you for is a card, not a prompt to find.** A permission
request says what the agent wants to do and shows it (the command, the diff) with
three answers: allow, allow and stop asking for calls like it, or decline with a
word about what to do instead. A plan is shown whole, approved into accepting
edits or asking for each, or sent back. A question from the agent is asked from
the composer instead, as T3 Code asks it: a drawer on the box with one question
at a time ("1/2"), its options numbered so a key picks one, a preview under an
option where Claude drew one, and the box itself for an answer of your own.
Each card carries the tree's own mark for what the session waits on, because it
is the same thing as the row that sent you there: a shield for a permission
("Needs you"), a speech bubble for a question or a plan ("Awaiting input", "Plan
to review"). That mark is the one place the attention hue appears in a
conversation. The phone draws the same marks and words.

**Enter sends, Shift+Enter is a new line, Esc stops the turn.** A message sent
while the agent is working waits for the turn to end, which is how Claude Code
treats one. In the box, under what you write, are the permission mode (auto,
ask, accept edits, plan) and the model, named as a person would (Opus 5.5 rather
than its id), both kept with the conversation, and how full its context is and
what it has cost.

**A `/` is a slash command, as in Claude Code's terminal.** Typing one lists the
commands this session's Claude Code offers, its skills and plugins' included,
each with what it takes and what it does, best match first: `/rev` finds
`/code-review`, and `/cost` finds `/usage` by its other name. The arrow keys move
through the list, Tab or Enter completes the name, and Esc puts the list away.
A command the session has is coloured as you type it, with what it takes shown
after it until you type something there, and its description under the box;
it keeps its colour in your message once sent. The list is the one Claude Code
gave the last time any conversation in the session started, so a new tab has it
before anything has been said. The commands that only work in a terminal, such
as `/doctor`, are left out.

**A `!` runs a command in the sandbox.** `!git status` is run by the chat host in
the working copy rather than sent to Claude: the box turns to code, and Enter
runs it. What it prints is a card in the conversation, open, with its exit
code when it failed, and Esc stops one still running. Claude reads the command
and its output with your next message, in the tags Claude Code's terminal uses
for one, without a turn of its own, so `!npm test` and then "fix that" works as
it does there. A command has ten minutes; something meant to keep running
belongs in a shell tab. A session whose image predates this lists the slash
commands by name alone, and has no `!`.

**Every message says when it was sent and whether Claude has read it.** The
time sits under it, and each new day starts with a line naming it. One tick
means the sandbox has the message; two mean Claude Code has taken it into a
turn. A message sent while the agent is working says `queued` and waits at the
bottom, under the turn in progress, until that turn ends: that is when Claude
Code reads it, not when it arrives. Once read it takes its place in the
conversation there, right before the reply to it, so the conversation reads
in the order Claude saw it.
The line at the end of each turn starts with the time it ended. A session whose
agent started before receipts existed shows the times and no ticks. A tool call
that failed stays folded, like the rest, with the failure in its header.

**Subagents have a strip of their own.** An agent the conversation starts is
listed above the box, running ones first, with whether it is still at it,
finished or failed. One started in the background outlives the turn that
started it: its call returns at once and the conversation moves on, so its
card is folded away far above while it keeps working. Click it in the strip,
or *follow this agent* in its card, and it opens beside the conversation: what
it was asked, a line on what it is doing now, how long it has run, its tool
calls and tokens, and everything it has said and done, followed as it happens.
Its report to the agent that started it is drawn whole. A subagent resumed
with a new message stays one agent. The host forwards a subagent's text and
thinking as well as its tool calls, which makes a transcript with many
subagents longer than it was. The phone has the same strip, opening a sheet.

A skill that runs as a subagent of its own, as `/code-review` does, is one of
these agents too, though Claude Code marks it as housekeeping: its Skill card
holds everything it did, and its chip says it is running. Typed as a command,
it has no tool call behind it, so the conversation gets a Skill card of its
own, and the message counts as read once the skill starts. Claude Code hands
over what a typed skill did only when it is done, so until then the card and
the chip are all there is to see: running, for as long as it takes.

**Files go in with the message.** Drop them anywhere on the conversation, paste
a screenshot into the box, or pick them with the paperclip; they wait above
what you write until it is sent, a picture as itself and anything else by name.
The host saves each one under `.hura/uploads/` in the session (the sandbox, or
the record directory of a session on the server), outside the working copy so
nothing sent is committed by accident, and the message tells the agent the
paths; Claude Code may read there without asking. A PNG, JPEG, GIF or WebP
under 5 MB goes to the model as well, as a picture pasted into Claude Code's
terminal does, so it is seen without a tool call. A message carries up to
10 MB of files. Closing a conversation deletes its files with its transcript.
A session whose agent started before this existed drops files, so the
paperclip is not offered there and a drop says so; a new session takes them.

**`+` opens another conversation** beside the agent's: the same sandbox, the
same working copy and the same policy, with a context of its own. Two agents in
one working copy edit the same files, which is what running `claude` in a shell
beside the agent always meant. Closing one ends it and forgets its transcript,
the agent's own included, which the host then does not start again; this
computer keeps its copy, which [search](#searching-every-conversation) still
finds. A review
goes to the agent's conversation while there is one, then to the conversation
most recently in use, or to a new one when every conversation has been closed.
Shells are still there, on the same menu.

**Where it runs.** Not in this window, and not on the server: the image carries
`hura-agent`, a small process that runs Claude Code through the Agent SDK
*inside the sandbox*, using the image's own `claude`. So what reaches the API
still goes out under the session's rules, and the credential is still a
placeholder the sandbox runtime swaps for the token on the way out. It lives in the agent's tmux session and keeps every
conversation's transcript on disk there, which is why a window opened later, a
second window, or one that lost its connection is sent the whole conversation
and carries on from it. It also writes the status and usage files a terminal
agent's hooks write, so the tree, the notifications and the spend strip do not
know the difference. The server reaches it through the same forward a preview
uses.

**Nothing here is a security boundary**, and the terminal was not one either:
the agent runs as the same user as the process that asks you, and could answer
for itself, as it could always type into its own tmux pane. What it can reach is
the policy's to decide, and that has not changed.

**The terminal is still there.** The settings screen and the create form choose
between `chat` and `terminal` for new sessions, and `interface` in the config
file is the same choice. A session made before chat existed stays a terminal.
`hurad attach` on a chat session shows the host's log, which is what is worth
reading from a terminal when a conversation will not start.

## Searching every conversation

The magnifier in the header, or **Ctrl+Shift+F** (⌘⇧F on macOS), searches
every conversation this computer has seen, on every paired server, including
conversations that have ended and sessions that have been removed. Words are
looked for in what was said, by you and by Claude. A tool call is found by the
tool and by the files it touched: `file:auth.rs` lists the calls that read or
edited it, `tool:Bash` the commands Claude ran, and `tool:shell` your own `!`
commands. A phrase goes in double quotes. What a tool *answered*, the file it
read or a command's output, is not searched, or every word in the repository
would match the conversation that happened to read it.

Results are newest first, each saying which worktree and conversation it is
in, who said it and what it touched. Clicking one opens that conversation in
front, scrolled to the message and lit for a moment, with the turn around it
opened if it was folded. A conversation that exists nowhere else any more
opens on the search screen instead, read from what was kept, with nothing to
send.

**What is searched is a copy this computer keeps**, under `history/` in the
state directory beside the pairing tokens and readable only by you: every
entry that reaches the window is written there as it arrives, which is the
same stream the panes' cache is filled from. Pictures are left out, and a
tool's result is cut to its start. A conversation no pane had open is caught up
when a turn in it ends, and a session's conversations are caught up before it
is destroyed, as a conversation is before it is closed: the host forgets
both, and this is then the only copy. Neither catch-up starts a stopped
sandbox, because a turn only ends in a running one, and a session being
destroyed was going anyway. A session removed from the phone or the command
line has only what this computer had seen of it. The phone keeps a copy of its
own, by the same rules, and searches it from its Search tab; the two copies
are not shared.

## The traffic pane

The dock's **events** view is the allow/deny feed, re-read on the window's
refresh interval, in two readings:

- **endpoints** folds it by destination: `docs.rs:443`, how many times it was
  denied and allowed, whether the policy opens it *now*, and which global list
  it is on. Expanding a row shows its recent decisions.
- **log** is the feed in order: time, verdict, what it was about, and why. The
  runtime counts rather than lists, so a line stands for every time the same
  thing happened, with `×3` beside it.

The chips above both filter to all, denied or allowed.

Right-click an endpoint (or a log line naming one) to change what the session
may reach:

- **Allow in this session** opens the whole host, applied at once, and the row
  flips to *open*.
- **Allow in every new session too** does the same and puts it on the global
  allow list.
- **Allow only some paths…** opens the same panel on *only these paths*: a
  method and a path glob per row, so a package feed can be opened without the
  rest of its host. A URL pasted into a row is cut down to its path.
- **Show the paths it asks for** (or **paths** on the row) has the runtime
  read each request to a host it refused outright, so the next try shows its
  method and path. It lets nothing through; see
  [policy](policy.md#only-some-paths).
- **Allow this path…** replaces the two one-click allows on a denial that a
  rule's own paths made. It names the request it refused, and the panel starts
  from that request instead of handing over the whole host.
- **Block…** denies an endpoint the policy opens, for everything in the sandbox
  (git included, if it is git's), so it asks under the row first, with the
  same *every new session too* option.

The policy pane has menus as well: block a host, remove a rule, take an entry
off a list. See [policy.md](policy.md#acting-on-a-denial) for what each change
does to the session's rules.

## Previews

When something in a sandbox starts listening -- `npm run dev`, a Python
server, anything on loopback or on every address -- the globe on the dock's
**ports** tab counts it, and the session's row in the tree shows a globe too.
The pane lists each port. *Preview* opens it in your browser at
`localhost:<the same port>`, or another number when this machine already uses
that one. A port the list does not show can be typed in.

It goes through the paired connection, not around it. The window listens on
this machine's loopback and carries each connection to `hurad` as a channel on
the websocket it already has open; `hurad` runs one relay per port, a `socat`
inside the sandbox that the sandbox runtime publishes on the server's loopback,
shared by every connection to it and stopped after two idle minutes. So a
preview works wherever the window can reach the server (WSL on NAT networking,
a server across a VPN), and the dev server is reachable from this machine alone,
never from the network.

The status poll is what finds the ports: it reads the sandbox's listening
sockets from `/proc/net/tcp` in the same exec that reads the agent's state, so
noticing a new server costs nothing. A server bound to `localhost` under a
recent Node listens on `::1` only, and the preview targets that rather than
`127.0.0.1`, where it would find nothing.

**Seeing and stopping it.** A port being previewed has a green globe, in the
pane and on the session's row in the tree, and a second line saying where it is
on this machine and how many connections are open through it -- here and on
the server. Its square button stops it: this machine stops listening, every
open connection is closed (a tab's live-reload socket included), and the
server's forward is stopped too rather than left for its idle minutes. A
forward another client paired with the same server started shows up as well,
and stops the same way.

**Killing the process.** The trash button on a port, or on a row of the
**processes** list under the ports, stops a process inside the sandbox: `TERM`,
then `KILL` two seconds later, after asking. The agent and its tmux are listed
and cannot be killed from here -- that is ending the session, which is what
destroying the worktree is for.

Which process holds a port is read from the processes' own descriptors, which
the poll can see for anything running as the sandbox's user. A server started
with `sudo` cannot be read that way, and its owner is a guess, marked with a
`?`: the one process whose command line names the port, when exactly one does.
A root server that does not name its port has no owner shown; stop it from the
process list.

## What it is spending

Every worktree's row carries what its session has spent and a ring for how
full its context is; the ring turns amber past 80%, which is about where the
agent compacts and forgets. The foot of the tree is the total across every
session that has reported, with the breakdown on hover. All of it is the status
line's own numbers, arriving with the poll the row already gets.

## Actions are in menus

Anything you can do to a row that is not the reason you clicked it is in its
**context menu**: right-click, or the Menu key or Shift+F10 on a focused row,
then the arrows and Enter. A row of icons beside every row is a row you read
past, and it put destroy, discard and block one stray click from the row you
were only trying to select. The menu names each action in words, and the
dangerous ones are red and last.

| Row | Menu |
|---|---|
| project | new worktree, copy repository URL, forget project |
| worktree | copy name, copy branch, destroy worktree |
| changed file | open diff, stage or unstage, copy path, discard changes |
| file | open or expand, copy path, copy name |
| endpoint, log line | allow, block, copy endpoint, copy line |
| policy host, rule, list entry | block, remove the rule, remove from the list, copy |

Two actions stay on the row as well, shown on hover: **+** on a project, because
starting a worktree has no other door, and stage/unstage on a changed file,
because it is done forty times an hour.

## Where it goes, and why it is all icons

The window has four buttons in the top-right of the header: new project, then
the integrations, the servers and the settings. **None of them carries a
word.** The row used to read `inbox  new project  integrations servers
settings`, about 210 pixels of label for five things pressed once each per
sitting, in a 40-pixel strip that also has to hold a rate-limit
reading and an error message.

The old note in `icons.tsx` said an icon-only toolbar is a quiz. It was right
about the failure mode and wrong that there was no answer, and the answer is
three things that had to be built rather than asserted:

- every button carries a `title` and an `aria-label`, so the word is one hover
  away for as long as it takes to learn four glyphs, and a button whose only
  content is an SVG has no accessible name at all without the second one;
- the screen each button opens is **headed by the same glyph beside its name**,
  so pressing one teaches what it was;
- the one that is showing is lit, so the strip says where you *are* and not
  only what it can do. Pressing the lit one goes back to the workspace, which
  means the press that taught you what a glyph meant is also the press that
  undoes it.

A tooltip on its own would have been the quiz with an answer key.

One hairline divides `new project` from the three after it, because that one is
an **action** and the rest are **places**. Without it the header is four
buttons of which one does not come back. The tickets used to be a fourth place;
they are a sidebar now, because what is yours is worth seeing while you work
and not only when you go and look.

**The places are screens, not dialogs.** They were modal, and being modal
was wrong for all of them in the same way: a dialog is the right shape for a
question that must be answered before anything else can happen, and none of
these asks anything -- they are places you go to look at a list and change
something in it. What it cost concretely: the integrations screen is a
container per row with its own log under it, living in a 760-pixel box with a
`max-height: 82vh` and a scrollbar of its own inside a window that already had
one, while the scrim reserved a third of the display to draw black over. These
screens also *explain* the workspace behind them (a secret that is not stored
is why an MCP server will not start), and a scrim dimmed the evidence while
you read about it.

The create forms stayed dialogs, and so did the destroy confirmation. Those are
questions with a submit button, asked from somewhere and answered back to it.
`Confirm.tsx` is the only `alertdialog` in the window and the only thing that
takes it hostage.

**The workspace is hidden, not unmounted, while a screen is open.** Every
terminal lives under it, and a terminal that unmounts closes its channel and
detaches from tmux -- so opening the settings would drop the agent's stream and
every shell's beside it. Nothing would be lost, because tmux holds the screen;
it would simply be a window that flickers every time you look at a setting.

### Nothing here, said with a glyph

Twelve panes used to keep twelve sentences for having nothing in them --
`nothing changed`, `no policy decisions in the recent log`, `Nothing assigned
to you — or no trackers yet, which is what the tickets screen adds`. The
cost was not the words; it was that none of them looked like the others, so a
pane you had not seen before greeted you with a paragraph to read before you
could tell whether anything was wrong.

They are one component now (`Empty.tsx`) at three sizes, and the glyph is each
pane's **own subject gone quiet**: an unplugged plug for no MCP servers, a key
for no secrets, a ticket for no trackers, an open folder for an empty
directory, a pulse for a feed with nothing in it. A single shared "no data"
symbol would have said "something is missing" twelve times without once saying
what. One look settles the three states a pane can be in -- a grey glyph is
empty, a spinner is still reading, red text is broken -- with no reading
involved, which is possible precisely *because* an empty pane has no content to
compete with and the mark can be large.

A note survives only where the absence has a cause someone can act on, and then
as a fragment rather than a sentence: `no trackers yet` is a thing to go and
fix, and `nothing changed` is not.

**The one absence allowed a colour is the clean working copy.** A tick in
`--ok`, because it is the only nothing in the window that is an *answer* rather
than a shortfall. Every other mark is `--dimmer`. That is the rule at the top of
`style.css` holding: the four state hues mean "an agent is working", "an agent
wants you", "it passed" and "it failed", and a grey pane with nothing in it is
not one of them -- which is also why a pane fetching its own contents draws a
neutral spinner rather than borrowing the working one.

### The vocabulary is in one file

`icons.tsx` names every glyph the window uses, and nothing else imports
`lucide-react`. That rule is what keeps an icon-led interface honest: an icon
is now a *term*, and a term used in two panes has to be the same picture in
both. A `RefreshCw` imported straight from the library in one pane beside a
`RotateCw` in another would be two words for one idea, and there is no label
beside it to correct the guess.

The renames say which button a glyph sits on rather than what shape it is --
`Stop`, `Store`, `Publish`, `Forget` -- so the day one is drawn better the
change is a line in that file. `Fetch` and `Pull` are drawn differently on
purpose, because both bring refs down and only one touches the working copy;
`Push` and `Publish` likewise, because a branch the remote has never heard of
is a different operation from one that is merely behind.

Everything renders on one grid: 14 pixels, with a stroke of 1.25 *actual*
pixels, set centrally by `LucideProvider` in `main.tsx`. The empty-state glyphs
are the deliberate exception at 26 and 40 pixels, and they pass lucide's `size`
prop rather than being resized in CSS -- `absoluteStrokeWidth` divides the
stroke by the size at render time, so a `width: 26px` in a stylesheet scales a
stroke computed for 14 and lands at 2.3 pixels: a bold icon in a window that
has none.

## What it tells you without being asked

**A worktree waiting on a permission prompt sends an OS notification.** It is
the single thing this window has that a terminal cannot: watching four agents is
exactly the case where a terminal loses, and a `waiting` badge in a list you are
not looking at is a badge nobody sees.

On the transition, not on the state -- a session sits in `waiting` until
somebody answers it, and notifying on the state would notify every few seconds
for as long as it waits. And never for the first list after the window opens:
three sessions already waiting are three things that have been true for an hour,
not three things that have just happened.

That needs the agent's own state, which the session list does not carry: `Ls`
reports what the *record* says -- `ready`, `idle`, `failed` -- and what the agent
is doing is only ever in a poll. So the window opens a status channel per
worktree rather than for the selected one, which is also what puts a live state
badge on every row. The server polls each subscribed sandbox and sends a frame
only when something changed, which is what that channel exists for.

**Cost and rate limits come from the agent's own status line.** Claude Code has
no file it writes them to and no endpoint to ask; what it has is a `statusLine`
command it invokes on every render with a JSON payload. The image bakes one in
whose real job is to keep the payload where a poll can read it -- see
[sandbox-image.md](sandbox-image.md) -- so the facts pane can show what a session
has done, and the chat composer how full its context is and the account's
rate-limit windows.

**The context is a ring in the composer**, hollow when a conversation is new and
closing as it fills, yellow past 70% and red past 90%. It is there rather than
in the facts pane because whether the next message will be the one that
compacts is a question asked while writing it, when the facts pane is not open.
It is the conversation's own figure, from its chat state, not the session's: two
conversations in one session have two contexts. A click opens the figures --
the context against the window's size, then the 5-hour and 7-day windows with
when each resets. Those are labelled as the *account's*, since every session
reports the same percentages.

## Keeping it current

The wordmark in the top-left corner carries the window's version, and opens
the **about** screen: this window's version, the paired `hurad`'s, the agent's,
and links to the releases, the docs and the issue tracker. The window and the
server release separately and their versions need not match; what is flagged
is the two speaking different protocols, and then the older one needs an
update.

The window asks gethura.app (`site/desktop/latest.json`, which every desktop
release rewrites) whether there is a newer release at launch, again when
it comes back into focus after six hours, and whenever *check* is pressed on the
about screen -- so learning about a release never needs a restart. When there
is one, a badge with the new version appears beside the wordmark; it opens the
about screen, which shows the release notes and *install & restart*. That
downloads it, checks it, runs the installer and relaunches.

**It asks rather than acting.** What arrives is verified against a signature
made when the release was built, so the risk was never what gets installed --
it is *when*. A window watching four agents is a window somebody is using, and
replacing it mid-session is the same mistake [`hurad` refuses to make with its
own binary](install.md#updating-without-being-asked). The difference between
the two is only that a window has somebody in front of it to ask, and a server
does not.

Windows and the Mac, and not Linux, which is not an oversight: the release
page carries a Windows installer and a Mac app and no Linux one, because a
Tauri bundle links against the webkit2gtk of the distribution that built it.
On a Mac the update is the app bundle, replaced where it was installed. On Linux the window is built from the tree,
so there is nothing for an updater to fetch: the about screen says the build is
from source, and no badge ever appears.

## Tickets and pull requests

The sidebar on the far right is what is yours on your trackers: the tickets
assigned to you or created by you, and the pull requests you opened or that are
waiting on you, each heading in those two groups. It replaced a tickets screen
that hid the workspace to show one column per filter, and the filters and the
Jira board went with it. Every tracker is asked the same question, so there is
nothing to write, and the sidebar means the same thing whichever tracker it
reads.

It sits in `main` beside the workspace *and* beside any screen, so it does not
go away when the settings are open. Folded, it takes no room; its toggle in
the header, the two counts on the left sidebar's foot and **Ctrl+Shift+T** move
between the two. Its top is a tab for each, with its count, which drop their names for
their marks when the column is too narrow for both.

**A row knows its worktree.** A ticket a session was started from, or one a
worktree's branch is named after, shows that worktree and its agent's state;
so does a pull request a session was started from, or whose branch a worktree
in the same repository is on. Clicking it selects the worktree. A row with no
worktree has a start button. For a ticket it asks which project (the selected
worktree's first); for a pull request it offers to **work on it** or **review
it**, in a project that is a clone of its repository. Either opens the create
form filled in.

**A Jira ticket opens beside the sidebar**, over the dock rather than in a
column of its own: it is read and put away, and the workspace should not reflow
for it. It is the same panel the tickets screen had, status, fields and
comments all changeable. Other trackers' tickets open in the browser.

**So does a pull request**, wider, in three tabs: the overview (description,
every check by name, the reviewers and your own review), the conversation
(comments, reviews and threads on lines, with replies), and the files, each
opening to its diff in the same Monaco editor the dock's diff pane uses. You can
comment, reply, approve and ask for changes from there; merging and resolving
threads stay on the forge, one click away in its header.

**A worktree on one of those pull requests says so in the tree**: its number
and checks sit on the branch line, and a click on them opens the pull request
rather than selecting the worktree.

**What its reviewers said goes back to that worktree's agent** as one message,
in the format of a review written in the dock: by file and line, with what was
said about the pull request as a whole first. Every thread that is still open
and has a word in it from someone other than the pull request's author, with
the author's replies under it; a thread with a new reply goes again, whole. The
server remembers which comments each session has been sent, so the agent hears
each one once however many times it is asked. **Send Comments to the Agent**
in the pull request's footer does it now. A switch on the settings screen does
it for every pull request you opened each time the sidebar is read, while the
window is open. It is off by default, because it types into an agent that may
be busy with something else.

What is worth interrupting for is something *changing*: a ticket's status,
somebody else's comment, a ticket newly yours, a review asked of you, your
pull request's checks failing or its review coming back. hura cloud, which
keeps the trackers and reads them all day, tells the window as it finds it,
and the window says so as an OS notification; it is a switch on the settings
screen. Signed out of hura cloud there are no trackers, and the sidebar says
so. A tracker that could not be read says so at the top of the
sidebar rather than leaving its rows quietly missing.
[tickets.md](tickets.md) is the whole of it.

## Integrations

The integrations icon in the header opens what the server holds on your
sessions' behalf: the MCP servers and what each one is doing, the secret names it has, and the skills this machine has pushed to it. Three
things that used to be three procedures in a document -- a `docker run` line to
copy, a `-e` argument in a shell history, a path in a config file that cannot
reach your laptop. Trackers used to be here too; they are on the settings
screen now, under the hura cloud account that keeps them.

Every button there answers with the whole view, re-read, for the reason the git
view does the same: they explain each other, and a container that will not start
is usually a secret that is not there. A managed server has start, restart and
stop; one of your own says `not ours to start`, because whoever runs it started
it. A container that keeps exiting shows its own last output, which is
the only thing that ever says why -- and otherwise a `docker logs` on a machine
you may not be sitting at.

A secret is stored and forgotten from here and never *shown*: the protocol
carries names and whether each is set, and nothing in it returns a value. The
warning about what an MCP server costs you is beside the list rather than only
in [mcp.md](mcp.md), which is a document nobody re-reads at the moment it
matters.

The skills section pushes this machine's own `~/.claude/skills` to the server,
which also happens before every create -- so editing a skill here still means
the next session gets the edit, across two machines. The reading and packing
happen on the Rust side of the bridge, because a webview cannot see your home
directory. See [skills.md](skills.md).

## Settings

The settings icon in the header opens two halves, and the split between them is
the only structure the screen has -- because it is the only one that matters: **who owns
the answer.**

The top half writes the *server's* config file: the branch prefix, the base
branch, the policy and providers a new session starts with, and whether `hurad`
fetches releases in the background. Those belong to the server because they hold
for every session on it, including the ones `hurad new` starts from a terminal --
a window keeping its own branch prefix would be a second convention that
disagrees with the first, and the disagreement would show up as a branch name
nobody's commit hooks recognise. The screen says which file it writes, because
that file may be on another machine. See
[configuration.md](configuration.md#editing-it-from-the-window) for what it does
and does not touch, and why it edits the file rather than regenerating it.

The bottom half never leaves this machine: the three sidebar widths, how often
the worktree list is re-read, whether the OS is told when an agent starts
waiting or when your tickets and pull requests change. Below it are the hura
cloud **account** and the **trackers** it keeps, which do leave this machine:
see [tickets.md](tickets.md#setting-one-up). The rest is in `localStorage`, which for a Tauri window is a file in its own data
directory -- so it survives the window closing without a request, a round trip
or a file format. Every value is read back through a validator, because the
store is on disk and an older build may have written something else into it.

The server half saves on a button and the window half applies as you change it,
which is the one place this application acts on a press rather than immediately.
A config file re-read by every command is not somewhere to land a half-typed
branch name, and the server refuses a policy that is not a template -- an error
per character while somebody types `feature-work` is not a form. A width has
nothing to validate against and the whole point of it is seeing it.

Turning notifications off gates the notification and not the bookkeeping: the
states seen keep being recorded, or turning them back on would find every
waiting session to be a fresh transition and announce a queue of things that have
been true for an hour.

## Ending work

Two removals, deliberately not the same control and deliberately not next to
each other.

**Forget a project** -- in its context menu -- is bookkeeping. The project
is a repository someone said they were working on; forgetting it takes the
grouping away and **leaves every worktree in it alive**, which is why it is
allowed to be one click with no question. They reappear grouped by their clone
URL at the bottom of the tree, because a session is a real thing with an agent
in it and no amount of bookkeeping removes one.

**Destroy a worktree** -- in the row's context menu, in red at the bottom -- is
the one that ends something. The sandbox goes, and with it anything the agent
has not pushed. It asks first, and says so. Its conversations are kept on
this computer, so [search](#searching-every-conversation) still finds them. It used to be an icon on the card,
revealed on hover; a menu is a deliberate gesture, and the card gets its width
back.

`hurad rm <name>` is the same operation from the command line, and it is the same
function underneath -- so a record cannot be left behind by one that the other
would then report as a session whose sandbox has died.

## Starting work

**new project** opens the picker; picking a checkout makes the project. Then
**+** beside a project starts a worktree in it, which is the form without the
repository question -- the project is the standing answer to that one, and what
is left is the part that differs between one worktree and the next.

The repositories in the picker are the **server's**. A checkout only ever names
a remote (the sandbox clones `origin` over the network either way), but which
checkouts exist is a fact about the machine that will do the cloning, and
`repo_roots` is configured there. So `Repos` and `Inspect` are requests like any
other, and a window pointed at a server on another continent lists that server's
repositories rather than a set of paths it cannot reach.

Nothing in the form decides anything `hurad new` decides differently, and that is
enforced by where the decisions live rather than by care:

* **The name is derived by the server** when the field is left blank, by the
  same `derive_name` the command line uses. A slug rule reimplemented in
  TypeScript would be a second answer to what a session is called.
* **The toolchains arrive ticked**, from `Inspect` on the project's checkout --
  it has already answered that question. All of them are listed anyway: a form
  that hid `dotnet` because there is no `.csproj` yet would be one you cannot
  use to start writing one.
* **The credentials arrive ticked too**, by the same rule the CLI uses --
  `ops::preselect_providers`, which moved into the core when this form needed
  it. A session without the agent's credential comes up to a login prompt and
  one without the repository host's cannot clone a private repository, so both
  are ticked where the kind identifies exactly one credential; where it does
  not, the credentials the last session for that host was given break the tie.
  A config file naming them in `providers` replaces the rule rather than adding
  to it.
* **The base branch is the checkout's own.** `Inspect` resolves it server-side
  when the request does not name one, which is what `None` on that request has
  always meant. Unresolved, `base_on_remote` reports every branch as missing
  from the remote and the form silently falls back to the remote's default --
  which is what it did for about an hour.
* **Skills and MCP servers are shown, not offered.** They are one decision about
  what your agents can reach, made in the server's config file, and
  `NewSession::into_draft` reads them from there rather than from the request --
  so a client cannot attach a tool, or the endpoint the policy then opens for
  it, by asking.

`Create` answers as soon as the request is accepted, not when the agent is
running. Creating takes tens of seconds and the states it passes through --
`creating`, `seeding`, `ready` -- are already on the worktree and already
polled, so a request that waited would hold a connection open for a minute to
say what the tree was about to say anyway. Everything that can be judged from
the request is judged before it returns: an unknown toolchain and a name that is
not a name come back as errors against the request that caused them.

One difference from the terminal interface that preceded it, worth naming
rather than hiding: the picker's filter is a substring match, where that ranked
with the fuzzy score in
`repos::score`. The alternative to a second copy of that scorer in TypeScript is
a request per keystroke, and of the three a plainer match on the same list is
the one that cannot go quietly wrong. If they ever need to agree exactly, the
scorer moves to the server.

## The working copy

The file tree is one of the dock's views, and opening a file opens a tab. One
directory per request, expanded as it is opened: a repository is tens of
thousands of files, every listing is an exec into the sandbox, and a tree only
ever shows the branches someone has opened. Collapsing a directory forgets it,
so reopening re-reads -- the agent is still editing, and a tree cached from an
hour ago would be a tree of what used to be there.

**Read-only, because the agent owns the working copy.** Two writers with no
shared lock is how a file ends up with half of each. What you want here is to
see what it did and say something about it, which is what the review is for.

Paths are checked on the server rather than trusted, by component rather than by
looking for `..` in the string -- `a/../b` is fine and `..config` is a real
filename, and a component that *is* `..` is the one case that escapes. Contents
come back base64: an exec's stdout is already lossy UTF-8, so a source file with
a stray byte in it would otherwise come back altered. A NUL in the first block
means binary, which is what git decides on too and is right more often than any
extension list.

**An image is shown, not withheld.** A PNG, JPEG, GIF or WebP -- told by its
first bytes, not its name -- comes back whole, up to 16 MB, instead of capped at
the half megabyte a text file is, because half a picture is no picture. The chat
draws images too: one a tool answered with (a screenshot `Read` looked at), and
one a reply names in Markdown when it is a file in the working copy, read the
same way. A URL is never loaded: the window fetches nothing from the network on
an agent's say-so, and an image elsewhere stays its alt text.

**Taking a file out.** A screenshot the agent took or a report it wrote is no
use locked in the sandbox, so any file can be downloaded whole, up to 32 MiB,
or a folder as a zip -- up to 32 MiB and a thousand files, `.git` left out --
into this computer's Downloads folder and shown there in Finder or Explorer --
no dialog, the way a browser does it. From the tree's menu on a file or a
folder; from the
file's tab when it is binary or only partly shown; and from the conversation,
since those files land wherever the agent's tools chose, `/tmp` as often as the
working copy. A tool call that wrote or saved files lists them under its answer
(a screenshot a browser tool saved, a file `Write` made) and its header's menu
offers every one it names; a path in a reply written as code --
`/tmp/report.md`, or a folder's, `/tmp/shots/` -- opens a menu to download it.
The zip is put together on the server, stored rather than compressed: what
comes out is mostly screenshots, which are compressed already. And for what the
agent made and never named -- a script that wrote into `/tmp` and said
nothing -- **Download a path…** under the tree takes any path in the sandbox,
typed or pasted. That one request takes an
absolute path as well as a relative one, and still only reads. A line at the
foot of the window says it is downloading, then where it went or why it could
not. On the phone the same file goes to the share sheet instead: Save to
Files, Photos, AirDrop.

### Monaco, and the worker that is not optional

The viewer is Monaco, and it renders correctly in WebKitGTK -- measured before
anything was built on it, in the same harness that found the terminal's font
metrics, because that engine had already cost two bugs. Character width comes
back as 8.4 rather than the zero xterm's canvas path returns, and the editor
paints with highlighting, line numbers and no clipping.

**But Monaco computes its diff in a web worker, and without one it fails
quietly.** The editor still renders; the diff editor shows two panes with no red
or green in them, which reads as an empty diff rather than a missing worker. The
probe caught it because it counted decorations instead of trusting the
screenshot: three with the worker configured, zero without. Vite needs the
worker named explicitly, and the specifier is `monaco-editor/editor/...` --
Monaco 0.56's export map is `"./*": "./esm/vs/*.js"`, so the path everyone
writes from memory does not resolve.

What is imported matters as much. `import * as monaco from "monaco-editor"`
brings the language *services* -- IntelliSense for TypeScript, CSS, HTML and
JSON -- which is four more workers and takes the bundle to 15MB, to power
completions in a viewer that cannot be typed into. The editor API plus
`basic-languages`, which is the tokenising on its own, is 4MB and keeps the one
worker that computes diffs.

## Git

The dock's **git** view is the working copy as git describes it: the branch, how
far it has diverged, what is staged and what is not. Clicking a changed file
opens its diff as a tab -- Monaco's side-by-side editor, `HEAD` against the
index for something staged and the index against the working copy for something
not, which is the distinction staging exists for.

Staging, unstaging, discarding, commit, push, pull and fetch. Stage and unstage
are on the row; discarding is in the row's context menu. `push` uses `-u`
every time, not only the first: it is a no-op once set, and without it a branch
that has never been pushed has no upstream to report ahead and behind against
afterwards -- which is why the button says **publish** until there is one.
`pull` is `--ff-only`, because a merge commit made behind the agent's back, in a
working copy it is still editing, is not a thing to do on a button press.

**The agent is editing while this is on screen**, and that is the fact the whole
view is shaped around. A status is a snapshot already slightly out of date.
Staging a file records the version of it that exists at that moment, which may
not be the version that gets committed. Discarding races whatever the agent is
doing to that file, so it asks first and says so. None of this is fixable from
here -- git's index is the only lock there is and the agent does not take it --
so what the view does instead is never pretend otherwise: every action re-reads
the status from the server rather than adjusting the list it already had, and
every one reports git's own words rather than a sentence written here about
them.

## Reviewing, and telling the agent

The comments are the half with no equivalent in a code host. They are not going
to a pull request; they are going to an agent that is **still running**. Click
any line of a file's diff to write one; it is marked in the margin, and the
review waits until it is sent.

They live in the diff editor now rather than in a unified text pane, and nothing
about the review had to change to move them: `hura_core::comments` has always
stored `{file, line, excerpt}`, which is already per file. That is the reward
for having stored the excerpt rather than a line identity -- the anchor did not
depend on which rendering of the diff it was written against.

**A review is one message, sent once.** Telling the agent about each remark as
it is written would interrupt it six times to say six things that belong
together, and the second interruption would land while it is acting on the
first. So the review accumulates and `SendComments` delivers it whole,
grouped by file and in line order, quoting the line each remark was written
against -- the working copy moves under a review, and a line number that has
gone stale is worth less than the line itself.

**It is kept on the server, per session**, beside the events feed and for the
same reason: a client is a window onto a session, and a review half-written when
the window closes is work. It also makes the review the session's rather than
the window's, so a second client sees it and the agent is told once whichever
one sends it.

In a chat session the review goes to the agent's conversation as one message
from you, which is what everything below is arranging for a terminal.

Delivery is `tmux load-buffer` then `paste-buffer -p`, not `send-keys`. The
difference is everything for text with newlines in it: `send-keys` types a
message a key at a time, so a review of six comments arrives as six
submissions and the agent starts on the first while the rest is still being
typed at it. A bracketed paste is one block of text however many lines it has,
and the single `Enter` afterwards is the submission. The review is cleared only
once the paste has landed, so a sandbox that was briefly unreachable costs the
delivery rather than the work.

## The font metrics WebKit gets wrong

The terminal pane did not draw at all in WebKitGTK, which is the engine Tauri
links against on Linux; once it drew, every row was sheared off two pixels short
of the top. One cause underneath both: WebKit reports a font's vertical metrics
wrongly, and xterm believes them. `src/charSize.ts` corrects both under a single
probe, and does nothing on an engine that measures correctly.

**The cell had no height.** xterm sizes its grid by measuring one character, and
everything else is that measurement: a zero-sized cell is a renderer that skips,
a `FitAddon` that returns `undefined` instead of a column count, and a pane that
stays blank with the agent's screen sitting in the buffer behind it.
`buffer.active.getLine(1)` read `▐███▌  Claude Code v2.1.251` the whole time.

`CharSizeService` measures with a canvas where it can and falls back to
measuring a DOM element where it cannot, and the test it applies is whether
`fontBoundingBoxAscent` and `fontBoundingBoxDescent` **exist**. In WebKitGTK
they exist and are always zero -- for an ordinary canvas as much as an offscreen
one -- so the height comes out zero and the fallback is never reached. Zero is
then read as "the element is `display:none`, keep the value from last time", and
there is no value from last time. Measured in 2.52.6 at `13px monospace`:

```
canvas  measureText('W')  ->  width 7.8,     ascent + descent 0
DOM     offsetWidth / 32  ->  width 7.8125,  height 17
```

So the canvas is asked whether it can measure a height, and where it cannot,
`OffscreenCanvas` is taken away for exactly as long as xterm is choosing a
strategy -- which is inside `Terminal.open` and nowhere else. xterm throws,
catches its own throw, and measures the DOM, which on this engine is right.

**Then the rows were drawn too high.** The DOM fallback measures a span whose
`line-height` is `normal`, so the height it returns *is* the font's natural line
box. xterm takes that number and renders each row with `line-height: <that>px`
-- the same number, and in WebKit not the same thing:

```
line-height: normal   ->  baseline 13px from the top of the row
line-height: 17px     ->  baseline  8px from the top of the row
```

Capitals ink 10px above the baseline and brackets 12px, and rows are
`overflow: hidden`, so at a baseline of 8 the top of every line is shaved:
`README` reads as `KEADME`, `HEAD` as `HEAU`.

**It is not a terminal problem**, which took a second sighting to notice. The
same two pixels come off any element in the window that clips -- a filename with
`overflow: hidden` and `text-overflow: ellipsis`, which is most of a sidebar --
because the body sets `line-height: 1.5` and that is an explicit one too. At
19.5px the baseline lands at 9 and capitals ink 10, so `NOTES.md` renders as
`NOIES.md`: legible enough to read as a font choice rather than a bug, which is
why it survived a whole increment. `charSize.ts` marks the document as well as
the terminal, and one rule on `body` fixes every clipped element at once. Raising xterm's `lineHeight`
option is not a fix -- it moves the baseline by only half of what it adds, and
could not lift brackets clear at any row height anyone would want. Restoring
`line-height: normal` on the rows' spans puts the baseline back at 13 and costs
nothing, and it is not a nudge until it looks right: the cell height was
*measured* as the natural line box, so rendering at the natural line box is the
only setting consistent with it. That equivalence would break if xterm's
`lineHeight` option moved off 1, which is why nothing does that.

**And a third, which is the same zero metrics costing the opposite thing.** A
form control takes its height from its line-height -- rows times that, for a
textarea -- and `font: inherit` on a form control hands it the `normal` the fix
above put on the document, which this engine resolves from metrics it reports as
zero. Every input and textarea in the window collapsed to a sliver with its text
clipped through the middle: a three-row textarea 14 pixels high, a placeholder
sheared in half, and nothing about it that looks like a line-height. It survived
because the fields are usually typed into rather than read, and because a
`<select>` beside them renders correctly -- a native control brings its own
metrics. Found while adding the connect dialog, where a pairing string is the
one thing you *do* read back. These need the explicit line-height the rest of
the document must not have, and the padding they already carry absorbs the two
pixels it puts the baseline out by, so the rule stops at controls.

All three are worth reporting upstream. The first belongs in that constructor,
which should measure once and reject a strategy that returns nothing rather than
trust a property that exists but does not work.

Two things this cost that are worth not re-deriving. The renderer *was* running
even when nothing appeared -- `.xterm-rows` had its row elements and their text
-- so a DOM inspection that stops at "is the text there" says everything is
fine. Every row simply had no height. And ruling out WebKit's sandbox,
`requestAnimationFrame`, font availability and a missing stylesheet ruled out
nothing, because the failure was never in any of them.

Verified in the running application, not only in a harness: against a live
`hurad` and a real sandbox, the pane draws the sandbox's shell, renders colour
from `git log`, paints bytes as they arrive, sends what is typed into it, and
draws `README HEAD 7fd1a60 EIT013 pqy|{[()]}` with every glyph whole. `tput
cols` inside the sandbox reads **113**, matching `tmux list-clients` -- so the
grid is sized from a measured cell rather than the 80x24 a zero cell used to
leave behind.

Whether WebView2 on Windows was ever affected is still untried. The probe makes
it moot: if its metrics work, nothing here changes.

## Wayland, X11, and WSLg

The window is a Wayland client wherever there is a Wayland compositor, WSLg
included, and nothing here overrides that. `GDK_BACKEND=x11` puts it through
XWayland, which is worth knowing only because X11 screenshot tooling can see an
XWayland surface and cannot see a Wayland one.

If you do capture it that way, capture the *window*, not a region of the screen:

```sh
WID=$(xdotool search --name '^hura$' | head -1)
ffmpeg -f x11grab -window_id $WID -i $DISPLAY -frames:v 1 -y shot.png
```

A region grab of a redirected window comes back solid black, which looks like a
renderer that has failed and is a capture that has.

---

[← Documentation](README.md) · [README](../README.md)
