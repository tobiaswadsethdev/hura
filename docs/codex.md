# Codex

A worktree can run OpenAI's Codex instead of Claude Code. The choice is made
when the worktree starts, in the create form's agent menu or with
`hurad new --agent codex`, and the worktree keeps it. Everything else is the
same: the same sandbox and policy, a chat or a terminal, the same panes, the
same notifications. This page is what differs.

![A new worktree in hura with the agent menu open under the composer: Claude Code, by Anthropic, and Codex, by OpenAI, ticked; beside it Chat, the ChatGPT account work, Default Model and Now](images/new-worktree-codex.png)

## Signing it in

Codex reaches its model one of two ways, and a worktree is given one of them as
it is given any credential.

**A ChatGPT plan.** **Settings → ChatGPT accounts** in the desktop app or on
the phone signs the server in. Give the account a name and choose **Sign in
with ChatGPT**: the server runs `codex login --device-auth`, the page that
opens asks for the one-time code the row shows, and **Done** keeps the login
once it has been entered. Each account is a credential named `codex:<name>`,
offered in the create form's account menu when Codex is the agent, and a
Codex worktree given none of them gets the default. Signing in needs `codex`
on the server (`npm install -g @openai/codex`); a server without it says so.

**An OpenAI API key**, billed per token, as a credential in the config file:

```toml
[credentials.openai]
kind    = "openai-api-key"
command = "tr -d '\r\n' < /home/you/.config/hura/tokens/openai"
```

Name it in `providers`, a project's defaults or `--provider`, or tick it in the
create form. See [configuration.md](configuration.md#credentials).

## What the sandbox holds

Neither the key nor the plan's tokens. With a key, Codex's `auth.json` holds a
placeholder and the proxy writes the key into requests to `api.openai.com`, as
it does for every credential. With a plan, Codex is configured with a model
provider whose requests go to `chatgpt.com/backend-api/codex` with a
placeholder for a bearer, and the proxy writes the plan's access token there.
That is how the sandbox runtime's own Codex setup does it.

**The login stays on the server.** A ChatGPT login is an access token that
lasts days and a refresh token that changes every time it is used, kept in the
state directory (`agent-auth/codex/<name>`). The runtime asks `hurad` for the
access token every half hour, and `hurad` refreshes it there an hour before it
expires. No sandbox ever has the refresh token, so two worktrees on one
account cannot sign each other out.

**`chatgpt.com` is opened whole** for a Codex worktree on a plan, since the
backend Codex speaks to is under it, and the access token goes to any request
there. A rule can only say where a request goes, not which program sent it, so
anything in the sandbox could use the plan through that host, as anything in a
Claude worktree could use its subscription through `api.anthropic.com`.

## The network

A Codex worktree's sandbox is given `api.openai.com` and `chatgpt.com` on top of
its policy, when the policy opens the model API at all: `feature-work` and
`net-open` do, `readonly-explore` keeps the agent off it, for Codex too. The
rule is that worktree's alone, so a Claude worktree's policy is what the
template says. See [policy.md](policy.md).

## A chat

A Codex chat is drawn as a Claude Code one is: its messages, the commands it
runs, the files it changes with their diffs, its plan as a checklist, its
questions, and a permission request answered from the composer or a
notification. The chat host in the image runs `codex app-server` and turns
what it says into the messages the window already draws; see
[sandbox-image.md](sandbox-image.md#the-chat-agents-host).

**`/review`** is Codex's own review mode, its one slash command here. With
nothing after it, it reviews the work against the branch the worktree started
from, or the uncommitted changes when no base branch was given; with words
after it (`/review the error handling`), what they say. Its findings are drawn
as a code review's are: numbered, each with its priority (`P1`, `P2`), its file
and line, and what goes wrong, with Codex's conclusion under them. A question
Codex asks in passing, without stopping to wait, is listed under its message,
and answered with the next one.

What it does not have:

* **No Plan mode.** The mode menu offers **Auto** (Codex asks when it judges it
  should), **Ask** (before anything that is not plainly a read) and **Accept
  Edits**, which for Codex is the same as **Auto**. Codex's own sandbox is
  off: the microVM is the boundary, as it is for Claude Code.
* **No other slash commands**, and no cost in dollars. The context ring and a plan's
  five-hour and weekly limits are shown.
* **Models are Codex's own**, as the server's `codex` lists them; the create
  form's model menu has them once the server has asked, and the chat's model
  menu has them from Codex itself.
* **A pull request review runs on Claude Code**, whose review tools a Codex
  chat does not have. The agent menu says so for a review.

## A terminal

A terminal worktree runs `codex` in tmux with the task, as one runs `claude`.
Reopened after its sandbox has stopped, it carries on with `codex resume
--last`. The list reads what it is doing from its screen, and from the same
hooks the image gives Claude Code, which Codex reads too. Codex also says when
it is waiting on you, which Claude Code's hooks do not, so that is believed
over the screen.

## What else is the same, and what is not

* **Skills** are Codex's too: a Codex worktree's are put where Codex looks
  (`~/.agents/skills`) as well as where Claude Code does. See
  [skills.md](skills.md).
* **MCP servers** are registered with Codex. Codex speaks streamable HTTP only,
  so a server on the older SSE transport is left out of a Codex worktree, said
  in its seed log. See [mcp.md](mcp.md).
* **The reasoning effort** a new sandbox starts at is Claude Code's, copied
  from your settings; Codex starts at its own default, and a chat's effort is
  chosen beside its model.
* **A worktree session runs the server's own `codex`**, signed in and
  configured as the server user left it, rather than the image's: none of
  this page's sign-in, network or hooks apply, and the agent menu offers Codex
  for a worktree only when the server has `codex` installed. See
  [worktrees.md](worktrees.md#codex-in-a-worktree).
* **Naming** a worktree from its task is still done by Claude Haiku, through a
  signed-in Claude account, when there is one; otherwise by the slug rules.

GitHub Copilot is not an agent hura runs yet. The sandbox runtime knows it,
and it would come in the same way Codex has.
