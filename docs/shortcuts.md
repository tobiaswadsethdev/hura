# Keyboard shortcuts

The desktop application can be driven from the keyboard: one palette to go
anywhere and do anything, and a shortcut for the things done often enough to
want one. Every shortcut can be changed.

Below, **Mod** is Command on a Mac and Ctrl elsewhere, so one binding serves
both. The window writes a binding the platform's way: `⌘⇧F` on a Mac,
`Ctrl+Shift+F` elsewhere.

## The command palette

**Mod+K** opens it, and again puts it away. Type to narrow what it lists; the
arrows move, **Enter** does the one lit, and **Esc** closes it.

![The command palette over the window, nothing typed: the prefixes for things to do, worktrees, tickets and pull requests, and something new; the worktrees with their states; and the projects' New Chat and New Worktree](images/palette.png)

It lists, in groups:

| Group | What is in it |
| --- | --- |
| Worktrees | every live worktree, by title, with its project, branch and state. Enter goes to it |
| Projects | a new chat with no project, and a new worktree in each project |
| Tickets and Pull Requests | what is in your tickets sidebar, with its status or review state. Enter opens it |
| Do | everything else: a new project or chat, the next or previous worktree, showing or hiding the sidebar, the panel, the tickets column and the terminal, Search Conversations, Settings and each of its pages, and switching between dark, light and the system's appearance. With a worktree in front, its project's scripts and a preview of each port it listens on |

**A first character narrows it to one kind**, and with nothing typed the
palette offers them as buttons:

| | |
| --- | --- |
| `>` | things to do |
| `@` | worktrees |
| `#` | tickets and pull requests |
| `+` | something new |

Backspace on the character alone goes back to everything.

**What you type can be opened directly**, as the first row:

* **A link** opens beside the sidebar when one of your trackers reads it, and
  in the browser otherwise.
* **A Jira key**, `WEB-12`, opens that ticket, read from Jira when the
  sidebar does not have it.
* **A pull request**: `#12` in the project in front, `project#12`, or
  `owner/name#12`, or a bare number after `#`. GitHub reads it by its
  repository, Azure DevOps by its number.
* After `+`, **a prompt**: `+fix the flaky login test` starts a new worktree
  in the project in front with that prompt in its composer, or a new chat;
  `+shop fix the flaky login test` starts it in the project called `shop`.

**Mod+Enter** on a ticket or a pull request starts a worktree from it instead
of opening it: a ticket in the project in front, a pull request in the
project it belongs to, to work on it if it is yours and to review it if not.
The palette's foot says what Mod+Enter will do for the row lit.

In a terminal on Linux and Windows, Ctrl+K stays the shell's (it deletes to
the end of the line); Ctrl+Shift+P still opens the palette there, at `>`.

## Shortcuts

| Command | macOS | Linux and Windows |
| --- | --- | --- |
| Command Palette | ⌘K | Ctrl+K |
| Command Palette: Things to Do (opens it at `>`) | ⌘⇧P | Ctrl+Shift+P |
| Open a Ticket or Pull Request… (opens it at `#`) | ⌘⇧O | Ctrl+Shift+O |
| New Worktree in a Project… (opens it at `+`) | ⌘⇧N | Ctrl+Shift+N |
| Find in This View | ⌘F | Ctrl+F |
| Search Conversations | ⌘⇧F | Ctrl+Shift+F |
| Tickets and Pull Requests (the column on the right) | ⌘⇧T | Ctrl+Shift+T |
| Show or Hide the Panel | ⌘⇧B | Ctrl+Shift+B |
| Show or Hide the Terminal | ⌃\` | Ctrl+\` |
| Next Worktree | ⌥⌘↓ | Ctrl+Alt+↓ |
| Previous Worktree | ⌥⌘↑ | Ctrl+Alt+↑ |
| Settings | ⌘, | Ctrl+, |
| Put the Prompt Aside | ⌘S | Ctrl+S |
| Show or Hide the Sidebar | none | none |
| New Worktree (in the project in front) | none | none |
| New Chat | none | none |
| Run the Project's First Script | none | none |

Most have Shift in them because the plain Ctrl letters belong to readline in a
terminal: Ctrl+F is forward a character, Ctrl+B back, Ctrl+T transpose. Find
is Ctrl+F all the same, as everywhere else, and leaves a terminal its own.

**Find in This View** finds in the view the keyboard is in, or else the one
last clicked, or else the pull request, ticket or conversation on screen: a
conversation, a pull request or a ticket, a panel's pane, or a file or diff
tab. **Enter** and **Shift+Enter** step through the matches and **Esc**
closes it. What is folded away is not searched. Search Conversations, across
every conversation, is [desktop.md](desktop.md#searching-every-conversation).

**Next Worktree** and **Previous Worktree** step through the sidebar's
worktrees in its order, round from the last to the first.

**Put the Prompt Aside** empties the composer and keeps what was in it, as
**Put Aside** on the composer's **+** menu does. **Put Aside (n)** on the same
menu lists what is kept, newest first, and a click puts one back into the box;
it is one list for the window, not one per
conversation, so a prompt can be put aside in one conversation and sent in
another. It holds the last hundred.

## Changing them

**Settings › Keybindings** lists every command with its binding. Click one
and press the keys for it; **Backspace** leaves the command without one, and
**Esc** stops without changing it. A binding another command also has is
marked with which. **Reset** puts one back, and **Restore Defaults** all of
them. They are kept on this computer.

## In the composer

| | |
| --- | --- |
| Enter | send. While a turn runs, it waits for the turn to end |
| Shift+Enter | a new line |
| Mod+Enter | while a turn runs: stop it and send now |
| Esc | stop the turn; or put away the list of slash commands or files |
| ↑ and ↓ | in an empty box, back and forth through what you have said in this conversation |
| 1 to 9 | while the agent asks a question and nothing is typed, pick that option |
| Tab | complete a slash command or a file's name |

The rest of what the composer does is in
[desktop.md](desktop.md#talking-to-the-agent).

## Elsewhere

* **Alt+↑ and Alt+↓** on a focused worktree or project in the sidebar move it
  up or down the list.
* **Shift+F10** or the Menu key on a focused row opens its context menu; see
  [desktop.md](desktop.md#actions-are-in-menus).
* **/** in Settings, anywhere that is not taking typing, goes to its search.
* **Ctrl+Enter** (⌘Enter) saves a ticket's fields, and sends a comment, a
  reply on a pull request, or a commit.
* Copying and pasting in a terminal are in
  [desktop.md](desktop.md#what-it-shows).


---

[← Documentation](README.md) · [README](../README.md)
