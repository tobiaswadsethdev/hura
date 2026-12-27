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
certificate the server will present. Paste it into the window: **Paste a
Pairing String** on the empty screen, or, once something is paired, **Pair a
Server…** in the menu on the sidebar's foot, which opens Settings at Servers.
The name is optional and defaults to the host.

![Settings › Servers: the hint about hurad pair desktop --host, a pairing string pasted into Pairing, "work" typed as the Name, the Connect button, and devbox in the Paired list with its address and a bin to forget it](images/servers.png)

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

The bin beside a paired server **forgets** it: that drops the token this
machine holds and nothing on the server. The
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

A workspace, not a list. The **sidebar** on the left holds the **projects** and
the **worktrees** in them; the middle is the selected worktree as a **page**,
with what you have open in it as tabs; beside those, the **panel** carries what
is true about that worktree; and at the window's right edge, when it is open,
**your tickets and pull requests**, whatever is selected.

![The window: the hura and storefront projects and their worktrees down the left, each with its agent's mark, docs-search working and relay-tls and price-rounding needing you; relay-tls open as a page, its title, state, branch and diff over the conversation, where the agent asks to edit relay/src/tls.ts with Allow, Allow and don't ask again, and Decline; the Files tab of its panel beside it; and the pull requests waiting on you, yours and everyone else's at the right edge](images/workspace.png)

Every edge between them drags.

**A worktree is a page**, in the shape a pull request's is. Along the top, a
header says where you are -- the project, then the worktree; the project's name
starts another worktree in it -- and carries the project's
[scripts](#scripts), and at its right the toggles for the panel and for the
tickets column. Under it is the worktree's head: its title, then where it
stands as a pill in the sidebar's words, its branch and what it grew from, the
diff, whether it runs in a sandbox, and its pull request and ticket as chips
that open them. Its name, the one `hurad` knows it by, and its model are in the
panel's **Facts** tab. Under the head are two columns: what is open, in tabs,
and the panel, whose tabs sit in the same row.

On macOS the header and the sidebar's head are the title bar, with the traffic
lights inset; on Windows and Linux the window has no frame of its own and draws
its own minimise, maximise and close at the top right. Either way the headers
drag the window, and a double-click on them maximises it.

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
size. When even that does not fit, the panel or the tickets sidebar folds away:
whichever you opened less recently, so opening one folds the other instead. None of this changes the widths you chose. Widen the window and
they come back, so a laptop screen does not overwrite a layout set up on a wider
one. Dragging a handle while the sidebars are narrowed keeps the widths you see.

**Your tickets and pull requests are the sidebar on the far right**, beside the
workspace and beside every screen, so they are read with the agent still in
view. Its toggle is the inbox at the right end of the header over the
worktree, beside the panel's, in the order the two stand. **Ctrl+Shift+T**
(⌘⇧T on macOS) folds it away and opens it again, from anywhere, and so do the
Tickets and Pull Requests toggles on the left sidebar's foot, which carry the
two counts. See [Tickets and pull
requests](#tickets-and-pull-requests) and [tickets.md](tickets.md).

### The sidebar

Its head has the name and this window's version, which open
[About](#keeping-it-current), and the button that hides the sidebar. Under it,
a search narrows the list to the worktrees that match as you type, with **New
Project** beside it, and then the sidebar's one filled button: **New
Worktree**, in the project of the worktree in front, or **New Chat** when there
is no project to put one in.

**The foot says where you are**: your initials (from your hura cloud account),
the server by name, and whether it answers -- *Connected*, *Connecting…* or *Not
reachable*, with a dot in the states' colours. A click opens a menu of the
paired servers, to switch between them (each opens on the worktree you last
had open there), then **Pair a Server…**, **Search
Conversations**, **Usage**, **Integrations**, **Settings**, and **Account** (or
**Sign In to hura cloud…**). Beside it are **Tickets** and **Pull Requests**, two
toggles with their counts; the pull requests' count turns amber, and counts
only those, while some are waiting on you. A dot on Tickets means a tracker
could not be read.

**A project is a row** with its monogram -- a letter or two on a tile of its own
colour, the same for the same name every time -- and folds the worktrees under
it. Its `+`, shown when the row is pointed at, starts a worktree there.

**A worktree is a row, title first.** Its state is a dot before the title and a
word where its age would otherwise be (*Working*, *Needs you*, *Awaiting input*,
*Plan to review*, *Failed*, *Setting up*). Under it is one quiet line: the branch
when it says something, its pull request, the diff, the marks that are news
-- a globe while something in the sandbox is listening, green while this
machine previews it, and a mark for messages waiting to be said to it -- and
last, at the right edge, the mark of the agent it runs, Claude Code's or
Codex's. One
waiting on you says what it asks in an amber line under that. Only the selected
one is drawn as a card. Pointed at, a row offers to snooze it, pin it or settle
it; its menu has the rest (see [Actions are in menus](#actions-are-in-menus)).

Projects and the worktrees in each can be dragged into the order you want,
moved a step from the menu, or with Option (Alt) and an arrow key. The order is
kept on the server, so the phone shows the same one.

**Pinned** worktrees sit above the projects. **Snoozed** ones (for an hour,
until this evening, tomorrow morning or next week) and **Settled** ones (done
for now) go to two shelves at the foot of the list, folded until opened, each
row with the shelf's mark and a short note: *in 3h*, *Sun*, *1d*. One waiting on
you is never put out of sight, whatever it was snoozed or settled as. Within a
project, related worktrees can be put in a **group**, from a worktree's menu or
by dragging it onto the group's heading; a folded group says how many in it
need you. A worktree started to review a pull request is listed under that
pull request rather than here, unless it is pinned or waiting on you. A session
waiting to start -- queued, scheduled for a time, or repeating -- is a quieter
row after its project's worktrees. All of this is kept on the server; see
[server.md](server.md#pinned-settled-snoozed-and-grouped), which also says why
a settled session goes to sleep, and
[server.md](server.md#queued-and-scheduled-sessions).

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
than hidden. A chat started with no project, which has no repository at all, is
in a **Chats** group of its own there. Forgetting a project leaves its
worktrees alive and moves them there; a sandbox is a real thing with an agent
in it, and removing one is `hurad rm`'s job, said out loud.

### Tabs, shells and the panel

**Tabs are per worktree.** A tab is a thing you have open *in* a working copy,
so switching worktree switches the set and coming back finds it as you left it.
Every tab stays mounted and is hidden rather than unmounted: a terminal that
unmounts closes its channel and detaches, so switching to the diff and back
would lose the screen and re-attach. Each tab is its mark and a label, with a
rule under the open one; tabs drag into a different order, and when there are
more than fit, the strip scrolls sideways and a middle click closes one.

**Shells live in a drawer** under the conversation rather than in tabs over it.
``Ctrl+` `` (Ctrl on a Mac too), or the terminal button at the end of the tab
strip, opens and shuts it; it has a tab for each of the worktree's shells, a
`+` for another, and a grip along its top to make it taller. Opening the
drawer on a worktree with no shell starts one.

**A terminal behaves like one.** tmux has no status line in a pane, and the
wheel scrolls its history; typing, pasting or **Back to latest** returns to the
live screen. Everything else the mouse does is the pane's rather than tmux's:
a drag selects, a double-click takes a word, and a right-click opens a menu to
copy, paste and select all. Ctrl+Shift+C and Ctrl+Shift+V copy and paste (⌘C
and ⌘V on macOS), as do Ctrl+C with something selected and Shift+Insert, and
Ctrl+V on Windows. Ctrl-click (⌘-click) opens an address; a link to a ticket or
a pull request a tracker can read opens in the window. A terminal is light
or dark with the window, unless Settings keeps terminals dark. Anything a program in the
sandbox copies through OSC 52 lands on the clipboard; nothing can read it back.
The status line and the mouse are set on hura's own tmux sessions when a pane
attaches, so a worktree's sessions behave the same on the server user's tmux
without touching their other sessions.

**`+` in the tab strip opens something new** in the same sandbox, under the
same policy: in a chat session a menu of **Chat** (another conversation; see
[talking to the agent](#talking-to-the-agent)) and **Shell**, and in a terminal
session a shell, or a menu with **Agent** too when the agent has been closed.
A shell is not a way around the isolation; it is a second prompt inside it,
which is the point -- you can run the tests while the agent is still working.
Each shell is its own tmux session in the sandbox, so they do not contend:
`attach -d` evicts a client left behind by a crash, and two tabs on one tmux
session would evict each other instead.

What shells exist is asked of the **sandbox**, not remembered here. tmux already
knows, and its answer outlives this window closing, the server restarting and a
second window opening -- a list kept in a client would show a shell that had
been closed from elsewhere and hide one opened from elsewhere. The server also
names them, because two windows adding a shell at once would otherwise both
pick `shell-2` and the second would silently attach to the first's.

Closing a shell kills what is running in it. **The agent's tab closes too**,
after asking, and that stops the agent: the worktree and its sandbox stay, with
no agent in them until `+` starts another, which it offers for as long as there
is none. A new agent is a new conversation, without the task -- that was the
first one's. Closing every tab leaves an empty page, *Nothing running here*,
that offers the same ways back in. A closed agent stays closed when the sandbox
is restarted. `kill_shell` still refuses anything that is neither the
agent nor prefixed `shell-`, rather than trusting the request.

**The panel is not a tab bar in the middle, and that is deliberate.** **Files**,
**Git**, **Sandbox**, **Ports** and **Facts** are its tabs, in a column beside
the editor, each its glyph and its name (the glyph alone, named by its tooltip,
when the column is too narrow for the names). **Ctrl+Shift+B** (⌘⇧B), or its
toggle in the header, folds it away. Files and Git are places you work *from*
-- look at what changed, open it, come back -- and a diff you are reading
should not have to give up its place so you can see what else changed. Sandbox
(what it let through and refused, and the rules it decided by) and Facts are
what is true about the worktree, and keeping them one click away rather than
behind a tab is the point: the isolation being *visible* is the reason this is
worth building rather than adopting an ADE built on git worktrees, and a denial
you have to go looking for is one you will not find. It costs width the editor
would otherwise have; that is the trade. A worktree session, which runs on the
server with no sandbox ([worktrees.md](worktrees.md)), has no Sandbox or Ports
tab: nothing decides its requests and its ports are the server's own.

## Talking to the agent

A new session's agent is a **chat** by default: the first tab is a
conversation, drawn by the window, rather than Claude Code's terminal. Your
messages on the right; each of the agent's turns headed by its mark and its
name, its replies as markdown and its steps hanging from a timeline. Every tool
call is one card: what it ran in the header, what came back underneath. A
command shows its output, an edit shows its diff (one for each change, when it
made several at once), the plan is a checklist,
and what a subagent did sits inside the call that started it. Claude Code
adds and ticks off its plan a task at a time: each of those rows says what it
did (**Add task**, **Start**, **Finish**), opens on the whole plan as it then
stood, and the latest one is open. The steps between
two things Claude said fold into one row saying what they came to, and one
click opens them; thinking is folded away the same way. A code review's
findings are not one of those steps: their card stands on its own, open, with
each finding numbered as the agent refers to it, the file and line it is
about, what is wrong and how it goes wrong.

![A code review's turn: the steps folded into one row, then the Review card open with three numbered findings, each with its file and line, its category and verdict, what is wrong and how it goes wrong, and Claude's reply under it referring to them by number](images/findings.png)

The reply is drawn as
it is written, and a code block in it has a button that copies it.

![The docs-search conversation: your message, Claude Code's reply under its name, a folded run of steps and a test command still running, a message queued for after the turn, and the composer with two background commands on it; beside it the Git tab, two commits ahead of the remote, with the commit box and the staged and changed files](images/chat.png)

**What it waits on you for is a card, not a prompt to find.** A permission
request says what the agent wants to do and shows it (the command, the diff) with
three answers: **Allow**, **Allow, and don't ask again** for calls like it, or
**Decline…** with a word about what to do instead. A plan is shown whole,
approved into accepting edits or asking for each, or sent back with **Keep
planning…**. A question from the agent is asked from the composer instead: a
drawer on the box with one question at a time ("1/2"), its options as rows
numbered so a key picks one, a preview under an option where Claude drew one,
and the box itself for an answer of your own. The drawer gives way as it grows,
so the box stays in view.
Each card carries the sidebar's own mark for what the session waits on, because it
is the same thing as the row that sent you there: a shield for a permission
("Needs you"), a speech bubble for a question or a plan ("Awaiting input", "Plan
to review"). That mark is the one place the attention hue appears in a
conversation. The phone draws the same marks and words.

**Enter sends, Shift+Enter is a new line, Esc stops the turn.** A message sent
while the agent is working waits for the turn to end, which is how Claude Code
treats one; **Ctrl+Enter** (⌘↵) instead stops the turn and says it now. In an
empty box the up arrow steps back through what you have said in this
conversation. The composer is one card. Along its foot: **`+`**, which holds
**Attach Files…**, **Send Later…** and **Put Aside**; the model and its
reasoning effort as one pill, named as a person would ("Opus 5.5 High" rather
than an id); the permission mode (Auto, Ask, Accept Edits, Plan) as another;
then how full the context is (see [below](#what-it-tells-you-without-being-asked))
and the round button that sends, or stops the turn while one runs and nothing
is written. The model and the mode are kept with the conversation.

**Put Aside** (Ctrl+S, ⌘S) takes what is written out of the box and keeps it on
this computer, one list for the whole window, since a prompt is often put aside
to be sent somewhere else; `+` lists what is put aside, and a click puts one
back in the box. **Send Later…** asks for a time, and how often after that (once, every
day, every weekday, every hour), and the server says it then; see
[server.md](server.md#queued-and-scheduled-sessions). Messages waiting to be
said are drawn above the box as dashed bubbles, each with when, and a way to
take it back into the box or not say it at all.

**An `@` mentions a file.** What follows it is looked for in the working copy,
and the paths that fit are offered over the box until one is picked or Esc
puts them away.

**Earlier messages can be said again.** Pointed at, a message of yours offers
to say something else in its place: its words go back into the box, and
sending them starts a new conversation forked from just before it, leaving this
one as it was. **`/btw`** asks a question on the side: a conversation forked
from this one opens beside it, with its context, without interrupting the turn,
and closing it ends it.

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
time sits under it, and each new day starts with a line naming it. A message
shows as soon as it is sent, with its time and no tick until the sandbox has
it. One tick means the sandbox has the message; two mean Claude Code has
taken it into a turn. A message sent while the agent is working keeps its one tick (*queued*,
on hover) and waits at the bottom, under the turn in progress, until that turn ends: that is when Claude
Code reads it, not when it arrives. Once read it takes its place in the
conversation there, right before the reply to it, so the conversation reads
in the order Claude saw it.
The line at the end of each turn starts with the time it ended. A session whose
agent started before receipts existed shows the times and no ticks. A tool call
that failed stays folded, like the rest, with the failure in its header.

**Work beside the conversation is on the composer's card.** An agent the
conversation starts, and a command Claude left running in the background, is
listed along the top of the card, running ones first, with whether it is still
at it, finished or failed: one or two as chips, and past that the newest and a
summary that opens a tray of all of them. One started in the background
outlives the turn that started it: its call returns at once and the
conversation moves on, so its card is folded away far above while it keeps
working. Click its chip, or *Follow this agent beside the conversation* in its
card, and it opens beside the conversation (a command, its output as it is
written): what
it was asked, a line on what it is doing now, how long it has run, its tool
calls and tokens, and everything it has said and done, followed as it happens.
Its report to the agent that started it is drawn whole. A subagent resumed
with a new message stays one agent. The host forwards a subagent's text and
thinking as well as its tool calls, which makes a transcript with many
subagents longer than it was. The phone has the same list, opening a sheet.

A skill that runs as a subagent of its own, as `/code-review` does, is one of
these agents too, though Claude Code marks it as housekeeping: its Skill card
holds everything it did, and its chip says it is running. Typed as a command,
it has no tool call behind it, so the conversation gets a Skill card of its
own, and the message counts as read once the skill starts. Claude Code hands
over what a typed skill did only when it is done, so until then the card and
the chip are all there is to see: running, for as long as it takes.

**Files go in with the message.** Drop them anywhere on the conversation, paste
a screenshot into the box, or pick them with **Attach Files…** under `+`; they wait above
what you write until it is sent, a picture as itself and anything else by name.
The host saves each one under `.hura/uploads/` in the session (the sandbox, or
the record directory of a session on the server), outside the working copy so
nothing sent is committed by accident, and the message tells the agent the
paths; Claude Code may read there without asking. A PNG, JPEG, GIF or WebP
under 5 MB goes to the model as well, as a picture pasted into Claude Code's
terminal does, so it is seen without a tool call. A message carries up to
10 MB of files. Closing a conversation deletes its files with its transcript.
A session whose agent started before this existed drops files, so the
**Attach Files…** is not offered there and a drop says so; a new session takes them.

**A picture opens over the window when clicked**, in a message or a ticket,
fitted to the window. It zooms as Preview does: pinch, or scroll with ⌘
held (Ctrl off a Mac), about the pointer; click it to see it pixel for pixel
where you clicked, and click again to fit it; or **+**, **−** and **0**, which
the bar at its foot also has, with how far in it is. Zoomed in, drag it or
scroll to move around it. A click beside it, or Escape, puts it away.

**Chat, under `+` in the tab strip, opens another conversation** beside the agent's: the same sandbox, the
same working copy and the same policy, with a context of its own. Two agents in
one working copy edit the same files, which is what running `claude` in a shell
beside the agent always meant. Closing one ends it and forgets its transcript,
the agent's own included, which the host then does not start again; this
computer keeps its copy, which [search](#searching-every-conversation) still
finds. A review
goes to the agent's conversation while there is one, then to the conversation
most recently in use, or to a new one when every conversation has been closed.
Shells are still there, on the same menu, and open in the drawer.

**Where it runs.** Not in this window, and not on the server: the image carries
`hura-agent`, a small process that runs Claude Code through the Agent SDK
*inside the sandbox*, using the image's own `claude`. So what reaches the API
still goes out under the session's rules, and the credential is still a
placeholder the sandbox runtime swaps for the token on the way out. It lives in the agent's tmux session and keeps every
conversation's transcript on disk there, which is why a window opened later, a
second window, or one that lost its connection is sent the whole conversation
and carries on from it. It also writes the status and usage files a terminal
agent's hooks write, so the tree, the notifications and the usage page do not
know the difference. The server reaches it through the same forward a preview
uses.

**Nothing here is a security boundary**, and the terminal was not one either:
the agent runs as the same user as the process that asks you, and could answer
for itself, as it could always type into its own tmux pane. What it can reach is
the policy's to decide, and that has not changed.

**The terminal is still there.** **Agent** under Settings, New Worktrees, and
the new worktree's own choice, pick between Chat and Terminal for new sessions, and `interface` in the config
file is the same choice. A session made before chat existed stays a terminal.
`hurad attach` on a chat session shows the host's log, which is what is worth
reading from a terminal when a conversation will not start.

## Searching every conversation

**Search Conversations**, in the menu on the sidebar's foot or the command
palette, or **Ctrl+Shift+F** (⌘⇧F on macOS), searches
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

The panel's **Sandbox** tab has two views. **Activity** is the allow/deny
feed, re-read every few seconds, in two readings:

- **By endpoint** folds it by destination, denied above allowed: `docs.rs:443`,
  how many times it was denied and allowed, whether the policy opens it *now*,
  and which global list it is on. Expanding a row shows its recent decisions. A
  denied row carries an **Allow** button, and **Paths** where the host was
  refused outright.
- **As a log** is the feed in order, newest first: time, verdict, what it was
  about, and why. The runtime counts rather than lists, so a line stands for
  every time the same thing happened, with `×3` beside it.

The chips above both filter to All, Denied or Allowed.

Right-click an endpoint (or a log line naming one) to change what the session
may reach:

- **Allow in This Session** opens the whole host, applied at once, and the row
  flips to *open*.
- **Allow in Every New Session Too** does the same and puts it on the global
  allow list.
- **Allow Only Some Paths…** opens the same panel on *only these paths*: a
  method and a path glob per row, so a package feed can be opened without the
  rest of its host. A URL pasted into a row is cut down to its path.
- **Show the Paths It Asks For** (or **Paths** on the row) has the runtime
  read each request to a host it refused outright, so the next try shows its
  method and path. It lets nothing through; see
  [policy](policy.md#only-some-paths). **Stop Reading Its Requests** undoes it.
- **Allow This Path…** (or **Allow These Paths…**) replaces the one-click
  allows on a denial that a rule's own paths made, beside **Allow the Whole
  Host…**. It names the request it refused, and the panel starts from that
  request instead of handing over the whole host.
- **Block…** denies an endpoint the policy opens, for everything in the sandbox
  (git included, if it is git's), so it asks under the row first, with the
  same *every new session too* option.

**Rules**, the other view, is the policy the sandbox decides by, and has menus
as well: block a host, remove a rule, take an entry off a list. See [policy.md](policy.md#acting-on-a-denial) for what each change
does to the session's rules.

## Previews

When something in a sandbox starts listening -- `npm run dev`, a Python
server, anything on loopback or on every address -- the panel's **Ports** tab
counts it, and the session's row in the sidebar shows a globe. The pane lists
each port. **Preview in the Window** opens it in a tab beside the conversation,
with a path to type, reload, a phone's width (390 pixels) or the tab's, and
**Open in Browser**; **Preview in Browser** opens it in your browser. Either
way it is served at `localhost:<the same port>`, or another number when this
machine already uses that one, and **Copy Address** copies that. A port the
list does not show can be typed in. The command palette offers the worktree's
ports as well.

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
pane and on the session's row in the sidebar, and a second line saying where it is
on this machine and how many connections are open through it -- here and on
the server. Its square button (**Stop Forwarding and Close Every Connection**)
stops it: this machine stops listening, every
open connection is closed (a tab's live-reload socket included), and the
server's forward is stopped too rather than left for its idle minutes. A
forward another client paired with the same server started shows up as well,
and stops the same way.

**Killing the process.** The bin on a port, or on a row of the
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

**Usage**, in the menu on the sidebar's foot, opens the settings card on what
the worktrees have spent and what each Claude account has left: every
account's 5-hour and 7-day windows with when each resets, grouped by the
account the worktrees on it were started on; then the cost, the time spent
working and the lines added and removed, in total; then each worktree by what
it cost, a click away from opening it. All of it is the status line's own
numbers, arriving with the poll each row already gets, so it moves as they do.
An account's windows are what its worktrees last heard, since Claude Code says
how much of an allowance is gone only in its answers to the agent: an account
with nothing running says nothing new.

How full one conversation's context is sits in its composer, as a
[ring](#what-it-tells-you-without-being-asked); the panel's **Facts** tab has
how long the session has worked and the lines it changed.

## Actions are in menus

Anything you can do to a row that is not the reason you clicked it is in its
**context menu**: right-click, or the Menu key or Shift+F10 on a focused row,
then the arrows and Enter. A row of icons beside every row is a row you read
past, and it put destroy, discard and block one stray click from the row you
were only trying to select. The menu names each action in words, and the
dangerous ones are red and last.

| Row | Menu |
|---|---|
| project | New Worktree, New Group, Copy Repository URL, Move Up and Down, Forget Project |
| group of worktrees | Rename…, Remove Group (its worktrees stay) |
| worktree | Rename…, Pin to the Top, Snooze, Settle, its group, Move Up and Down, Copy Name, Copy Branch, Open its pull request, Destroy Worktree |
| waiting to start | Start Now (Start One Now when it repeats), Copy Name, Remove from Queue (Stop Repeating) |
| changed file | Open Diff, Stage or Unstage, Copy Path, Discard Changes… |
| file | Open (Expand or Collapse a folder), Download (Download as Zip), Copy Path, Copy Name |
| endpoint, log line | the allows, Block…, Copy Endpoint, Copy Line |
| policy host, rule, list entry | Block…, Remove This Rule, Remove from the List, Copy |
| ticket, pull request | Open, Open in the Browser, Copy Key or Copy Branch, Copy Link |

A few actions stay on the row as well, shown on hover: **+** on a project,
because starting a worktree is the reason to be pointing at one; snooze, pin
and settle on a worktree, where its state is; and stage or unstage on a
changed file, because it is done forty times an hour.

Menus, dropdowns, the command palette and tooltips are drawn in one floating
material, and a tooltip is the window's own rather than the system's. One that
is open stays open while the conversation behind it moves on.

## Getting around

Every shortcut, and the palette's prefixes, are listed in
[shortcuts.md](shortcuts.md).

**The command palette** is **Ctrl+K** (⌘K): one box to go anywhere and do
anything. What is typed narrows a list in groups -- the worktrees, each with
its state as the sidebar says it; New Chat and a new worktree in each project;
your tickets and pull requests; and things to do, among them the project's
scripts, a preview of each port the worktree in front listens on, the panes'
toggles, the settings' pages and the theme. The arrows move, Enter does the one
lit, and Esc puts it away. On a ticket or a pull request, **Ctrl+Enter** (⌘↵)
starts a worktree from it instead of opening it. In a terminal on Windows and
Linux, Ctrl+K stays the shell's.

A first character narrows it to one kind, and the palette's foot names them:
`>` things to do, `@` worktrees, `#` tickets and pull requests, `+` something
new. It also reads what is typed. A link opens in the window when a tracker
can read it, and in the browser when none can. A Jira key (`WEB-12`) opens that
ticket, whether or not it is in the sidebar. A pull request is `#12` in the
project in front, `project#12`, or `owner/name#12`. After `+`, `+web fix the
flaky test` offers a new worktree in `web` with that as its task, and words
with no project name offer them to the project in front, or to a new chat.

**Shortcuts**, as they ship (Ctrl on Windows and Linux, ⌘ on a Mac):

| Keys | Does |
|---|---|
| Ctrl+K | the command palette |
| Ctrl+Shift+P | the palette's things to do (`>`) |
| Ctrl+Shift+O | open a ticket or pull request (`#`) |
| Ctrl+Shift+N | a new worktree in a project (`+`) |
| Ctrl+F | find in this view |
| Ctrl+Shift+F | search conversations |
| Ctrl+Shift+T | show or hide the tickets and pull requests |
| Ctrl+Shift+B | show or hide the panel |
| ``Ctrl+` `` | show or hide the terminal drawer (Ctrl on a Mac too) |
| Ctrl+Alt+↓, Ctrl+Alt+↑ | the next and the previous worktree, in the sidebar's order |
| Ctrl+, | settings |
| Ctrl+S | put the prompt aside |

Hiding the sidebar, a new worktree, a new chat and running the project's first
script have commands but no keys until you give them some. **Keybindings**, in
Settings, changes any of them: press the keys to record a binding, and one
changed shows how to put it back.

**Find in this view** is Ctrl+F (⌘F): a bar that finds in the view the keyboard
is in, or the one last clicked, or else the pull request, ticket or
conversation on screen -- the panel's panes, a file or diff tab, a pull
request's files. Enter and Shift+Enter step through what it found. What is not
drawn is not found: a tool call folded shut, the lines a diff folds away. A
terminal keeps Ctrl+F, readline's forward a character.

**Everything that is not a worktree** is behind the sidebar's foot, the palette
or a shortcut, rather than in a row of buttons along the header. The header
keeps only the toggles for what stands beside the worktree, the panel and the
tickets column, in the order they stand. Every icon-only button carries a
tooltip and an `aria-label`, so the word is one hover away for as long as it
takes to learn the glyph, and a button whose only content is an SVG has no
accessible name at all without the second one. The one whose view is showing
is lit, so the foot's toggles say where you *are* and not only what they can do;
pressing the lit one goes back.

**Settings is a card over the window**, with the window blurred behind it and
its pages listed down its left, with a search over them that finds a setting by
the words somebody would look for it with. Esc, its close button or a click on
the window behind closes it. **Search Conversations**, a **pull request** and a
**ticket** are screens instead: each takes the middle of the window, where a
worktree would be, because they are places you read in rather than questions to
answer. A new worktree is a draft in the middle too ([Starting
work](#starting-work)).

The dialogs left are the questions: **New Project**, the project's
**Scripts**, and the confirmation before anything that ends something.
`Confirm.tsx` is the only `alertdialog` in the window and the only thing that
takes it hostage.

**The workspace is hidden, not unmounted, while a screen is open.** Every
terminal lives under it, and a terminal that unmounts closes its channel and
detaches from tmux -- so opening a pull request would drop the agent's stream
and every shell's beside it. Nothing would be lost, because tmux holds the
screen; it would simply be a window that flickers every time you look at
something else.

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
`lucide-react` but `fileIcons.tsx`, for its folders, and `main.tsx`, for the
provider. That rule is what keeps an icon-led interface honest: an icon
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

Everything renders on one grid: 14 pixels, with a stroke of 1.75 *actual*
pixels, set centrally by `LucideProvider` in `main.tsx`: lucide's own 2 reads
as bold beside 13 and 14 pixel text, and the 1.25 it used to be read as faint. The empty-state glyphs
are the deliberate exception at 26 and 40 pixels, and they pass lucide's `size`
prop rather than being resized in CSS -- `absoluteStrokeWidth` divides the
stroke by the size at render time, so a `width: 26px` in a stylesheet scales a
stroke computed for 14 and lands at more than 3 pixels: a bold icon in a window
that has none. File and folder icons are the other exception, at 16 pixels, as
the file tree draws them.

## What it tells you without being asked

**A worktree that starts waiting on you sends an OS notification** -- on a
permission, a question or a plan. It is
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
[sandbox-image.md](sandbox-image.md) -- so the Facts tab can show what a session
has done, the Usage page what it cost, and the chat composer how full its
context is and the account's rate-limit windows.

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

The name at the head of the sidebar carries the window's version, and opens
**About** in the settings card: this window's version, the paired `hurad`'s,
the agent's, and links to the releases, the docs and the issue tracker. The window and the
server release separately and their versions need not match; what is flagged
is the two speaking different protocols, and then the older one needs an
update.

The window asks gethura.app (`site/desktop/latest.json`, which every desktop
release rewrites) whether there is a newer release at launch, again when
it comes back into focus after six hours, and whenever **Check** is pressed on
About -- so learning about a release never needs a restart. When there is one,
a badge with the new version appears at the head of the sidebar; it opens
About, which shows what's new and **Install & Restart**. That downloads it,
checks it, runs the installer and relaunches. On Windows the installer is the
setup, in the same window as a first install
([install.md](install.md#windows)).

About does the same for the server: it says whether a newer `hurad` is out, and
**Update & Restart** fetches it and restarts `hurad` with it, after asking --
sessions keep running, and every window and phone connected to it reconnects.
**Restart** alone is there too. A server that cannot update itself from there
says so.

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
so there is nothing for an updater to fetch: About says the build is
from source, and no badge ever appears.

## Tickets and pull requests

The sidebar on the far right is what is yours on your trackers. It has two
views, a tab for each with its count (their marks alone when the column is too
narrow for the names), and shows one at a time so neither is scrolled past to
reach the other. **Tickets** are those assigned to you and those you created,
with a group for each of a Jira tracker's JQL filters between the two.
**Pull requests** are those waiting on you (a review asked of you, one you
reviewed that has moved on since, or assigned to you) and those you opened;
under them, everybody else's open pull requests, where a tracker reads a
repository, which are not counted in the tab and never
notify. A row in two groups is in the first. Every tracker is asked the same
question, so the sidebar means the same thing whichever tracker it reads. Its
menu sorts each view and reads them again.

It sits in `main` beside the workspace *and* beside any screen, so it does not
go away when a pull request or the search is open. Folded, it takes no room;
its toggle in the header, the two toggles on the left sidebar's foot and
**Ctrl+Shift+T** move between the two.

**A row is two lines.** A pull request is led by its author's picture with the
forge's mark on it, a ticket by its mark ringed in its status's colour. The
title takes the first line with its age; under it one sentence, where a state
is a word in its colour (`#229 · Changes requested · on saved-carts · checks
failing`), with its worktree early on it so it is the last to be cut short.

**A row knows its worktree.** A ticket a session was started from, or one a
worktree's branch is named after, shows that worktree and its agent's state;
so does a pull request a session was started from, or whose branch a worktree
in the same repository is on. Clicking it selects the worktree. A row with no
worktree has a start button. For a ticket it asks which project (the selected
worktree's first); for a pull request it offers to **work on it** or **review
it**, in a project that is a clone of its repository. Either opens a new
worktree's draft, filled in.

**A ticket or a pull request is read in the middle of the window**, where a
worktree would be, as a page: a bar naming it, a large title with where it
stands, then what it says, with its facts in a column beside. A Jira ticket or
a Fizzy card is changed there too -- its status from the pill under its title,
its fields behind **Edit**, its comments where they are read. Other trackers'
tickets open in the browser. A link to a ticket or a pull request, in a
conversation, a terminal or the command palette, opens it here when a tracker
can read it.

**A pull request's page** is laid out as GitHub's new one is: a bar with where
its merge stands and your review, the title, its state, whose it is and which
branch goes where, then **Overview**, **Commits**, **Checks** and **Files
Changed**. The overview says whether it can merge -- its checks, its comments,
its approvals, each opening to the detail -- then the description and the
conversation, newest first, filtered to all of it, what is unresolved, or yours.
A check opens to its steps, read from GitHub Actions or Azure Pipelines and
read again while it runs. The files open to their diffs in the same Monaco
editor the panel's diff tabs use, narrowed to some of the commits when you pick
them, or to those since your last review. From here you can comment on it or on a line, reply to a thread and
resolve it, change or delete what you said, approve, ask for changes, and merge
it, now or once it can (GitHub's auto-merge, Azure DevOps' auto-complete), with
the branch deleted after if you choose. People's pictures are shown throughout.
[tickets.md](tickets.md#reading-and-reviewing-a-pull-request) has the detail.

**Starting from a pull request** is the button at the end of its title, where
GitHub has its Code button. **Work on It** starts a worktree on its branch,
whose pushes update the pull request. Its menu has **Review It**, a worktree
whose agent reads it and reports back, and **Review in Background**, whose
agent files what it finds as draft comments that appear in the files, to be
rewritten, dismissed, asked about, and published as one review with the verdict
you choose. With more than one project that is a clone of its repository, the
menu also picks which. Once there is a worktree on it, the button goes to it.

**A worktree on one of those pull requests says so in the sidebar**: its row
carries the pull request's mark, with its checks on hover, and a click on the
mark opens the pull request rather than selecting the worktree.

**What its reviewers said goes back to that worktree's agent** as one message,
in the format of a review written on a diff: by file and line, with what was
said about the pull request as a whole first. Every thread that is still open
and has a word in it from someone other than the pull request's author, with
the author's replies under it; a thread with a new reply goes again, whole. The
server remembers which comments each session has been sent, so the agent hears
each one once however many times it is asked. **Send Comments to the Agent**,
under the worktree in the pull request's side column and in the menu of the
button that goes to it, does it now. **Send review comments to their agents**,
under Settings, General, does it for every pull request you opened each time
the sidebar is read, while the window is open. It is off by default, because it
types into an agent that may be busy with something else.

What is worth interrupting for is something *changing*: a ticket's status,
somebody else's comment, a ticket newly yours, a review asked of you, your
pull request's checks failing or its review coming back. hura cloud, which
keeps the trackers and reads them all day, tells the window as it finds it,
and the window says so as an OS notification; it is a switch under Settings,
General. Signed out of hura cloud there are no trackers, and the sidebar says
so. A tracker that could not be read says so at the top of the
sidebar rather than leaving its rows quietly missing.
[tickets.md](tickets.md) is the whole of it.

## Integrations

**Integrations**, in the menu on the sidebar's foot or the settings card, is
what the server holds on your sessions' behalf: the MCP servers and what each
one is doing, the secret names it has, and the skills this machine has pushed
to it. Three
things that used to be three procedures in a document -- a `docker run` line to
copy, a `-e` argument in a shell history, a path in a config file that cannot
reach your laptop. Trackers used to be here too; they have a page of their own
in Settings now, beside the hura cloud account that keeps them.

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

**Settings** -- in the menu on the sidebar's foot, the command palette, or
**Ctrl+,** (⌘,) -- is a card over the window with its pages down the left:
**General**, **Appearance**, **Diffs** and **Keybindings**, which are this
window's; **New Worktrees**, **Projects** and **Integrations** under *Server*;
**Servers**, **Trackers** and **Account** under *Connections*; and **About**.
**Usage** opens in the same card from the foot's menu. The **Account** page is
your hura cloud account: see [account.md](account.md). A search over the pages
finds a setting by the words somebody would look for it with. The split between
the pages is the only structure that matters: **who owns the answer**, and each
page says which in the line over it.

**New Worktrees** writes the *server's* config file: the branch prefix, the
agent (chat or terminal), the base branch, the policy and credentials a new
session starts with, whether a worktree started without a name is named by
Claude Haiku, how many queued sessions run at once, and whether `hurad` updates
itself (and keeps its sandbox images at their newest builds). Those belong to
the server because they hold for every session on it, including the ones
`hurad new` starts from a terminal -- a window keeping its own branch prefix
would be a second convention that disagrees with the first, and the
disagreement would show up as a branch name nobody's commit hooks recognise.
The page says which file it writes, because that file may be on another
machine. See [configuration.md](configuration.md#editing-it-from-the-window)
for what it does and does not touch, and why it edits the file rather than
regenerating it. Above them, **Claude accounts** signs the server in to the
Claude accounts a worktree can be started on, kept on the server for every
window and phone connected to it, and **ChatGPT accounts** does the same for
Codex: **Sign in with ChatGPT** shows a code to enter on the page it opens, and
**Done** keeps the account once it has been.

**Projects** is what each project's new worktrees start with -- each choice
either the server's default or the project's own -- kept with the project on
the server, so every window starting a worktree there agrees. A new worktree's
draft opens with them.

**General**, **Appearance**, **Diffs** and **Keybindings** never leave this
machine: whether the OS is told when an agent starts waiting or when your
tickets and pull requests change, and whether reviewers' comments go to their
agents; the mode (dark, light or the system's), a VS Code theme imported in
place of Grove's colours, whether terminals stay dark, the interface and code
fonts and sizes; diffs side by side or stacked, and whether whitespace-only
changes are hidden; and the shortcuts. The sidebars' widths are kept with them,
set by dragging rather than on a page. All of it is in `localStorage`, which
for a Tauri window is a file in its own data directory -- so it survives the
window closing without a request, a round trip or a file format. Every value
is read back through a validator, because the store is on disk and an older
build may have written something else into it. **Servers** is the saved list
of [paired servers](#connecting-it-to-a-server), and **Account** and
**Trackers** are hura cloud's, which do leave this machine: see
[tickets.md](tickets.md#setting-one-up).

New Worktrees saves on **Save**, in the card's header, and every other page
applies as you change it, which is the one place this application acts on a
press rather than immediately. A config file re-read by every command is not
somewhere to land a half-typed branch name, and the server refuses a policy
that is not a template -- an error per character while somebody types
`feature-work` is not a form. A font size has nothing to validate against and
the whole point of it is seeing it.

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

**Destroy Worktree** -- in the row's context menu, in red at the bottom -- is
the one that ends something. The sandbox goes (for a worktree session, its
directory), and with it anything the agent has not pushed. It asks first, and says so. Its conversations are kept on
this computer, so [search](#searching-every-conversation) still finds them. It used to be an icon on the card,
revealed on hover; a menu is a deliberate gesture, and the card gets its width
back. A worktree whose sandbox has gone from under it says so in place of its
page, *No sandbox behind this worktree*, with the reason when there is one and
**Remove** to clear it away.

`hurad rm <name>` is the same operation from the command line, and it is the same
function underneath -- so a record cannot be left behind by one that the other
would then report as a session whose sandbox has died.

## Starting work

**New Project**, beside the sidebar's search, opens the picker; picking a
checkout makes the project. Then **New Worktree**, **+** beside a project, the
project's name in the header, or `+` in the command palette starts a worktree
in it, without the repository question -- the project is the standing answer
to that one, and what is left is the part that differs between one worktree and
the next. **New Chat** starts a session with no project and no code behind it:
a conversation in a sandbox of its own.

![A new worktree in hura: "What should we build in hura?" over the task's composer, with Claude Code, Chat, the account, the model and Now; under it where it runs (Sandbox, from main, under feature-work), and the toolchains, credentials, skills and MCP servers it will get](images/new-worktree.png)

**A new worktree is a draft in the middle of the window**, not a dialog. It asks
*What should we build in* the project (a menu, to pick another, or *What should
we talk about* for a chat), and under that is a composer for the task, which
grows as it is typed and takes files as a message does. Its controls hold what
differs, each with a default good enough to send on sight: the agent (**Claude
Code** or **Codex**, on a server that runs both; see [codex.md](codex.md)), how
you talk to it (**Chat** or **Terminal**), the account it runs on, the model,
and when it starts --
**Now**, **When one is free** (once fewer are running than the server's limit),
**At a time**, or **On a schedule**, a new worktree each time it comes round;
see [server.md](server.md#queued-and-scheduled-sessions). Under the composer, as
pills: the server, a **Sandbox** or a **Worktree** on the server without one
([worktrees.md](worktrees.md)), the base branch, the network policy and the
name; and under those, rows of the toolchains, credentials, skills and MCP
servers. A project's own defaults, from Settings, Projects, are what it starts
with. The models offered for an account are the ones a chat on it last
listed, which is the sandbox's own Claude Code or Codex signed in as that
account; before any chat has, the ones the server's own `claude` or `codex`
lists, which can be an older version, or for Codex signed out, and differ.
Enter starts it, or schedules it. Started from a ticket or a pull
request, the draft says which, and for a pull request whether its pushes update
it or it is a review with no pushes.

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
  it has already answered that question -- unless the project's defaults name
  them. All of them are listed anyway: a form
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
not a name come back as errors against the request that caused them. Until it
is ready, the worktree's page says which step it is on: creating the sandbox,
then cloning and starting the agent.

One difference from the terminal interface that preceded it, worth naming
rather than hiding: the picker's filter is a substring match, where that ranked
with the fuzzy score in
`repos::score`. The alternative to a second copy of that scorer in TypeScript is
a request per keystroke, and of the three a plainer match on the same list is
the one that cannot go quietly wrong. If they ever need to agree exactly, the
scorer moves to the server.

## Scripts

A project's scripts are the commands it is worked with -- its dev server, its
tests, its linter -- a click away in the header over a worktree. The first is a
button that runs it; the menu beside it has the rest and **Edit Scripts…**, and
a project with none has **Add Script**. The **Scripts** dialog has a row for
each: an icon (run, test, build, lint, debug, configure), a name and a command.
Each runs in a new shell in the worktree's sandbox, in the drawer, from the top
of the repository. The command palette lists them too, and the project's first
can be given a shortcut under Keybindings.

They are kept on this computer, per server and project, in the window's
`localStorage`: they are how this window works with a project, and a project's
own configuration is the repository's to say.

## The working copy

The file tree is the panel's **Files** tab, and opening a file opens a tab. One
directory per request, expanded as it is opened: a repository is tens of
thousands of files, every listing is an exec into the sandbox, and a tree only
ever shows the branches someone has opened. Collapsing a directory forgets it,
so reopening re-reads -- the agent is still editing, and a tree cached from an
hour ago would be a tree of what used to be there.

**Read-only, because the agent owns the working copy.** Two writers with no
shared lock is how a file ends up with half of each. What you want here is to
see what it did and say something about it, which is what the review is for.

**A name is marked wherever else it is used.** Click in a method, a parameter
or a variable, or select one, in a file, a diff or a pull request's **Files
Changed**, and every other place it is spelt the same in that file is marked
in the accent colour. It goes by the text, not by what the code means: another
variable with the same name, or the word in a comment, is marked too. In a diff
it marks the side you clicked in, not the other.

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

The one feature taken back from the editor's own is the word highlighter
(`contrib/wordHighlighter`), which marks a name's other uses by its text and
needs no language service. Not `multicursor`, whose selection highlight would
bring Monaco's find with it, to answer ⌘F where the window has its own.

## Git

The panel's **Git** tab is the working copy as git describes it. At its head,
the branch, with fetch, pull, push and re-read beside it; under that, the
upstream it tracks with how far ahead (↑) and behind (↓) it is, or *In sync*, or
*Not on the remote yet*. Then the commit message box, which stays put however
long the lists under it grow (Ctrl+Enter commits, and **Commit** says how many
files are staged), and the **Staged** and **Changes** lists, each a tree of
folders with the file tree's own icons, folding, with a button on its heading to
stage or unstage all of it. A clean working copy is a tick. The tab re-reads
itself every few seconds while it is open, so the agent's edits appear as it
makes them, and it remembers a half-written commit message per worktree.

Clicking a changed file opens its diff as a tab -- Monaco's diff editor, side
by side or stacked as Settings, Diffs says, `HEAD` against the index for
something staged and the index against the working copy for something not,
which is the distinction staging exists for.

Stage and unstage are on the row, and on a folder for everything in it;
discarding is in the row's context menu. `push` uses `-u` every time, not only
the first: it is a no-op once set, and without it a branch that has never been
pushed has no upstream to report ahead and behind against afterwards -- which
is why the push button wears the publish glyph, and the line under the branch
says *Not on the remote yet*, until there is one.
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
a line's number in a file's diff to write one about that line, or select words
in it and click **Comment** beside them to write one about those, which are
quoted to the agent in place of the line; a click in the text only selects. A
remark is marked in the margin, listed under the diff with a bin to remove it,
and the review waits until it is sent.

The whole review is the **Review** section at the foot of the **Git** tab: every
remark under its file and line, which opens that diff, with **Send Review to the
Agent** under them. A diff tab's own remarks end with the same button and say
how many of the review's are elsewhere, since what it sends is the review, not
the file. Sending empties both, and the Git tab keeps the message the agent was
given, folded, until the next. The phone's Git pane sends the same review, and
the server keeps it for whichever sends it.

![The Git tab of docs-search: the staged and changed files, and under them the review, a remark on search.ts line 3 and one on build-search-index.ts line 2, with Send Review to the Agent](images/review.png)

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
from you, which is what everything below is arranging for a terminal. (This is
the review written on a diff in the window; a pull request's review is on its
own page, under [Tickets and pull requests](#tickets-and-pull-requests).)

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
