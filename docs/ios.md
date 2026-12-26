# The iPhone app

The phone side of hura: the sessions on your servers, their conversations and
terminals, what is true about each sandbox, your tickets and pull requests, and
a notification when an agent waits on you. It talks to `hurad` over the same
paired, pinned TLS connection the desktop application uses, so it does what
the desktop does to a session rather than a reduced version of it.

It has four tabs: **Servers**, **Inbox**, **Account**, and **Search**, which
iOS 26 draws as a button of its own beside the bar.

## Getting it

The app is for iPhone, on iOS 18 or newer. It is in testing on TestFlight and
not yet on the App Store; a new build arrives through TestFlight, and the
app's About screen says which one you have.

Servers and sessions need no account. A [hura cloud account](account.md) is
only for trackers: the Inbox tab is empty until you sign in.

## Pairing with a server

On the machine running `hurad`, mint a token whose address the phone can
reach. Over Tailscale that is the machine's tailnet address or MagicDNS name:

```sh
hurad pair phone --host box.tailnet-name.ts.net
```

It prints a QR code above the `hura://…` line. On the Servers tab, the
scanner button (or **Pair a Server**, with none paired yet) opens the camera;
point it at the code. The Camera app works too, and opens the link in hura.
Pasting the line does the same.

Before anything is sent, the app shows the address, the port and the start of
the certificate's fingerprint, and asks what to call the server on this phone.
**Pair** then connects only to a server presenting exactly that certificate,
sends the token only after it has, and keeps nothing until the server has
accepted the token. See [server.md](server.md#pairing) for what a token is
worth and `hurad tokens` for the ones a server accepts.

A swipe on a server in the list removes it from the phone. That deletes the
token from the phone's Keychain and nothing else: `hurad revoke phone` on the
server is what stops the server accepting it.

## The lock

The app locks whenever it opens or comes back from the background, and
unlocks with Face ID, or the passcode when Face ID fails. Its content is
covered whenever it is not in front, so the app switcher shows only the icon.
A phone with no passcode set has nothing to lock with, and the app does not
pretend to.

## A server

Each server in the list says how it stands: how many sessions are active, how
many need you, and how many are working, or that it is offline. Tapping it
opens its sessions, arranged as the desktop's sidebar arranges them:

* **Pinned** at the top, then each **project** as a folder with its worktrees
  under it, a project's **groups** first. **Chats** (sessions with no
  project) and sessions that belong to no project the server knows follow.
* **Snoozed** and **Settled** are shelves at the foot, folded until opened.
* A field at the top finds a worktree by its title, name, branch or project,
  wherever it is kept.

Each row shows the session's state as a dot and a word: blue while the agent
works, amber when it waits on you, with what it waits on in a line under it.
The row also marks its pull request in the colour of its checks, a session
that is not sandboxed, and messages waiting to be said to it.

**A swipe or a long press acts on a row.** Swipe right to settle or pin it,
left to delete it (after asking) or take it out of its group. A long press
also renames it, snoozes it (for an hour, until this evening, until tomorrow
morning, or until next week), puts it in a group, and opens its pull request.
All of this is kept on the server, so the desktop shows the same list; see
[server.md](server.md#pinned-settled-snoozed-and-grouped) for what settling
does to a sandbox.

Deleting a sandboxed session deletes its sandbox and everything in it that
has not been pushed. Deleting a [worktree session](worktrees.md) deletes its
worktree and its changes, and keeps a branch that has commits on it.

The **+** at the top makes a **New Project** (a repository on the server's
disk, from its `repo_roots`), a **New Worktree** in one of the projects, or a
**New Chat**. A project's own **+** starts a worktree in it, and its menu
makes a group, sets the project's **Defaults for New Worktrees**, or forgets
it; forgetting leaves its worktrees running and the checkout untouched.

The **⋯** menu has the server's own screens, and **Reorder**, which gives
every row a handle to drag, and the projects too:

| | |
| --- | --- |
| Integrations | MCP servers to start, restart or stop, the secrets they are given, and the skills new sessions get. See [mcp.md](mcp.md) and [skills.md](skills.md). A phone has no skills of its own to push |
| Settings | the server's name on this phone, [notifications](#notifications-and-the-live-activity), and the server's config file: branch prefix, base branch, agent, credentials, how sessions are named, how many run at once, whether it updates itself, its Claude accounts ([install.md](install.md#installing-the-pieces)), and its ChatGPT accounts for Codex, signed in by entering the code it shows on the page it opens and then **Done** ([codex.md](codex.md#signing-it-in)). **Save** writes the file |
| Usage | the Claude accounts' rate limits and when each resets, what the running worktrees have spent, and each worktree by what it cost |
| About | this app's version, the server's `hurad` and protocol version, its address and certificate, and updating or restarting it ([install.md](install.md#updating-from-the-desktop-or-the-phone)) |

![The devbox server's screen: its sessions as rows under their projects, docs-search working, relay-tls and price-rounding needing you with what they ask, saved-carts setting up, release-notes queued next, and cart-totals on Codex, each row with its agent's mark](../site/images/ios-servers.png)

## Starting a worktree

A new worktree starts from a composer, as on the desktop: write what the
agent should do and send it. Under the box are the agent (**Chat** or
**Terminal**), the model, and when it **Starts**:

* **Now**.
* **When one is free**: once fewer sessions are running than the server's
  queue allows.
* **At a time**.
* **On a schedule**: every day, every weekday, one day each week or every
  hour, at a time on the phone's clock. The server keeps the rule on its own
  clock and shows it back in yours.

Rows under the composer choose where it runs (a sandbox, or a worktree on the
server when the server allows them), the **Agent** (**Claude Code** or
**Codex**, on a server that runs both; see [codex.md](codex.md)) and the
account it runs on, the base branch, the network policy and
the name; and below those the toolchains, credentials, skills and MCP servers,
each only when the server has any. The form opens with the project's defaults,
and the server's where the project sets none. A name left blank is made by
the server. **+** in the composer sends photos or files with the first message.

What is waiting shows under its project, with when it starts; a swipe or a
long press starts it now or takes it off. See
[server.md](server.md#queued-and-scheduled-sessions).

## A worktree

A session opens on its agent. The tabs along the top are its agent, the other
conversations of a chat session, and the shells beside it. Which of them exist
is asked of the sandbox, so one opened or closed on the desktop shows here.

The **⋯** menu (**Worktree**) switches tab, opens a **New Conversation** (or a
**New Agent**, when the agent has been stopped) or a **New Shell**, runs one of
the project's **Scripts**, closes the tab in front, and opens **Details**:
its state, branch and base, project, agent, policy, toolchains, credentials,
task, and why it failed or what it waits on. Scripts are a name and a command,
each run in a shell of its own; they are kept on this phone.

### A conversation

The phone draws a chat session as the desktop does: your messages, the agent's
replies, a card for each tool call, and a card for whatever it waits on you
for. A permission request is answered with **Allow**, **Allow, and don't ask
again**, or **Decline** with a word on what to do instead; a plan is approved
or sent back; a question is answered from the composer. See
[desktop.md](desktop.md#talking-to-the-agent) for how these behave.

The composer:

* **/** lists the session's slash commands, with what each takes and does.
  `/btw` asks a question on the side, in a sheet over the conversation, without
  interrupting the turn.
* A message that starts with **!** is a command run in the working copy;
  Claude reads what it printed with your next message.
* **+** attaches photos from the library or files from Files. A photo goes as
  a JPEG of at most 2048 pixels on its long side. The same menu has **Put
  Aside**, which keeps what is written for later and empties the box, and
  **Send Later**.
* **Send Later** turns the send button into a clock: the message is said at
  the time you pick, once or on a repeating rule, or when the turn running then
  ends. The server keeps it.
* While a turn runs, send waits for it to end. A long press on send offers
  **Send Now**, which stops the turn and says it at once. With nothing written,
  the button stops the agent.
* The pills under the box are the model and effort, and the permission mode.
  The ring is how full the context is; a tap shows it, with the account's
  limits.

A long press on one of your messages copies it, or **Edit from Here** says it
again, differently, in a new conversation forked from just before it. A file a tool call produced can be
downloaded to the share sheet, where Save to Files, Photos and AirDrop are.

![The relay-tls chat under its glass header, asking to edit relay/src/tls.ts with its diff and Allow and Decline, below two messages queued for later](../site/images/ios-relay.png)

### A terminal

A terminal session's agent, and any shell, is a terminal, with a key bar over
the keyboard: the arrows, esc, ctrl, alt, tab, clear, and `~ | / -`. A long
press selects text with the magnifier and handles, a swipe scrolls tmux's
history, and typing or **Latest** goes back to the live screen. A pinch
changes the size of the text.

## Files, git and policy

**Files, Git and Policy**, the button beside the ⋯ menu, opens the
worktree's dock: the desktop's, as one screen with a pane for each.

| | |
| --- | --- |
| Files | the working copy, read-only. Images are shown and zoom; text is drawn as a diff is, with its syntax colours and the text size and wrapping of the **View** menu. A file, a folder (as a zip), or a path typed anywhere in the sandbox can be taken out to the share sheet |
| Git | what is staged and what is not, commit, push and pull. Tapping a file opens its group, **Staged** or **Changes**, as a pull request's files are: every file's diff in one scroll, each under a header that folds it, opened at the file tapped, with **Files** to jump to another. Tapping a line of a diff adds a review remark; **Send Review to the Agent** sends them all as one message |
| Events | what the sandbox reached and was refused, grouped by endpoint: allow the host or only some paths, or block it. See [policy.md](policy.md#acting-on-a-denial) |
| Policy | the sandbox's rules, to remove one |
| Ports | what the sandbox listens on, and its processes, to preview or stop |
| Facts | the task, the repository and branch, what it was given, and what it has spent |

A worktree session has no events, policy or ports, because nothing sits
between it and the network.

**A preview opens in Safari.** **Preview** on a port asks the server to share
it at an address of its own, behind a private link, and Safari opens that; it
warns about the certificate the first time, which is the one the phone pairs
with. A long press opens it in hura instead, tunnelled to the sandbox over the
paired connection. See [server.md](server.md#shared-previews).

## Notifications and the Live Activity

Notifications are per server: turn them on in the server's Settings, under
**Notifications**, where each kind can also be turned off and a test sent.
The kinds are Claude needing input or permission, Claude finishing a turn, a
session failing, and the Live Activity. The text is encrypted on the server
and opened on the phone; Apple and the relay see only which kind it is.

A permission request arrives with **Allow** and **Deny**. Allow runs something
on the server, so it needs the phone unlocked; Deny does not. Either answers
that one request, and says so if it was already answered elsewhere. Tapping a
notification opens its session.

**One Live Activity covers every session** on every server the phone has
notifications from, on the Lock Screen and in the Dynamic Island: how many
agents are active and how many need you, over a row for each, the ones
waiting on you first. The row waiting on a permission carries Allow and Deny
under the same rules. The same activity shows, smaller and without buttons, on
CarPlay's dashboard and in the Apple Watch's Smart Stack. A tap opens the
first session waiting on you, or the first session when none is. The activity is started and updated by pushes,
so the app does not have to be running.

[notifications.md](notifications.md) covers the server's side: what notifies,
when, and how the text is encrypted.

## Inbox

![The Inbox's pull requests: two waiting on your review; four of yours, two of them stacked on the price-rounding one and set in under it, and one with changes asked for; and everyone else's, each with its author, checks and comments](../site/images/ios-inbox.png)

Your tickets and pull requests from GitHub, Azure DevOps, Jira and Fizzy, kept
in your hura cloud account and the same on every device signed in to it.
**Tickets** and **Pull Requests** are a switch at the top; the tab's badge
counts the tickets assigned to you and the reviews asked of you that you have
not yet seen there. A Jira or Fizzy ticket opens in full, to change its status
and fields and comment; a pull request opens with its checks,
reviewers, conversation and files, to reply and review. Either starts a
worktree. The **Trackers** button adds and edits trackers, and turns on being
told when they change, whether or not the app is open.

Stacked pull requests are drawn as a stack here as well: one opened onto
another's branch is set in under it, its line says **on #231**, which a tap
opens, and the bottom of the stack says how many are stacked on it. A pull
request in a stack has a **Stack of 3** section, listing the stack in the
order it merges, with this one in bold and the others a tap away, and while
the one it is stacked on is still open, the merge summary says that merging it
now puts it into that one's branch, or, in one of GitHub's own stacks, that
GitHub merges that one with it. A sub-task is set in under its parent in the
Tickets list the same way.

A pull request's **Files Changed** is every file's diff in one scroll, as in
GitHub's app. Each file's header stays at the top while its diff goes by, and
a tap on it folds the file; folding one part way down its diff leaves its
header where it was, with the next file straight under it. A path too long for
the header scrolls sideways, and opens at its end, where the file's name is.
The circle at the end of a header marks the file as viewed, which folds it and
is counted under the title, as **1/6 viewed**. Like the desktop's **Viewed**
box it is kept on the device, apart from the desktop's, and forgotten when the
branch moves.

All of it is in [tickets.md](tickets.md). A link to a ticket or pull request
one of your trackers reads opens in the app, from anywhere in it.

## Search

Every conversation this phone has seen, including ended ones and those of
deleted sessions: words in what was said, `file:auth.rs` for the tool calls
that touched a file, `tool:Bash` for one tool, and `"two words"` for a phrase.
A result opens its conversation at the message, or, when the conversation is
gone, what the phone kept of it.

The copy searched is the phone's own, kept out of backups and caught up from
the server as each turn ends.

## Account and settings

The Account tab signs in to hura cloud, with an emailed code or with Apple,
and shows the plan, the devices signed in, and buying, exporting and deleting.
See [account.md](account.md).

Its settings button holds what is this phone's alone:

| | |
| --- | --- |
| Appearance | System, Light or Dark. A conversation and a terminal follow it |
| Keep Terminals Dark | for programs drawn for a dark terminal, when the app is light |
| Hide Whitespace Changes | diffs show lines that differ only in leading or trailing whitespace as unchanged |


---

[← Documentation](README.md) · [README](../README.md)
