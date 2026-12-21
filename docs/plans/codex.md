# Codex as a second agent

OpenAI's Codex beside Claude Code: a session runs one or the other, chosen when
it is made, as a terminal or as a chat. GitHub Copilot is left for later; the
sandbox runtime knows it too (`sbx run copilot`, a `copilot` secret service),
and the same seams would take it.

What was there before this: a session's record names its agent
(`Session.agent`, `"claude"` unless it says otherwise), `agents.tsx` has
OpenAI's mark, and `session::agent_provider_type` answers `None` for Codex.
Nothing could make a Codex session.

## Measured, against Codex 0.179.0

- **`codex app-server`** is JSON-RPC over stdio, a message a line, no
  `jsonrpc` field: `initialize` then the `initialized` notification, then
  `thread/start` (or `thread/resume`, `thread/fork` with `lastTurnId`),
  `turn/start` with `approvalPolicy`, `model` and `effort` per turn,
  `turn/interrupt`, `model/list` (each model with its reasoning efforts),
  `account/rateLimits/read`. Items arrive as `item/started` and
  `item/completed`, text as `item/agentMessage/delta`; approvals and questions
  are requests *from* the server (`item/commandExecution/requestApproval`,
  `item/fileChange/requestApproval`, `item/tool/requestUserInput`).
  `codex app-server generate-ts --out DIR` writes the whole protocol.
- **Hooks.** Codex reads Claude Code's `hooks.json` shape from
  `$CODEX_HOME/hooks.json` (`hooks/list` lists them), with a
  `PermissionRequest` event Claude Code lacks. Each is untrusted until its
  hash is recorded (`[hooks.state."<file>:<event>:0:0"] trusted_hash`, the
  hash `hooks/list` reports, which follows the hook's content and not its
  path); the image records them when it is built, rather than passing
  `--dangerously-bypass-hook-trust`, which Codex warns about on every start.
- **Sign-in through the proxy.** The runtime's own Codex kit (in the `sbx`
  binary) does it two ways, and hura copies both with its per-sandbox secrets:
  - an API key: `OPENAI_API_KEY` is a placeholder, `auth.json` holds it, and
    the proxy puts the key in `Authorization` for `api.openai.com`;
  - a ChatGPT plan: a model provider in `config.toml` with
    `base_url = "https://chatgpt.com/backend-api/codex"` and a bearer that is a
    placeholder, and `requires_openai_auth = false`, so Codex never holds or
    refreshes a token. The proxy swaps in the access token at `chatgpt.com`.
  The access token lives hours and its refresh token rotates, so hura keeps
  the login on the server and refreshes it there (`agent_auth.rs`), and the
  secret's command prints a fresh access token.

## The chat host

`hura-codex.mjs` beside `hura-agent.mjs` in the image: a `query()` with the
SDK's shape (an async iterator of SDK messages, `interrupt`, `setModel`,
`setPermissionMode`, `applyFlagSettings`, `supportedModels`,
`getContextUsage`) over `codex app-server`. So the conversation, its
transcript, receipts, permission requests, the status and usage files, and
both apps' chat views are unchanged. `HURA_AGENT_KIND=codex` picks it.

| Codex | as the SDK's |
| --- | --- |
| `commandExecution` | `Bash` |
| `fileChange` | `Edit` / `Write` / `Delete` per file, the diff split into `old_string` and `new_string` |
| `turn/plan/updated` | `TodoWrite` |
| `item/tool/requestUserInput` | `AskUserQuestion` |
| `mcpToolCall` | `mcp__server__tool` |
| `reasoning` | a thinking block |
| `turn/completed` | `result`; interrupted is `error_during_execution` |
| rate limits (300 and 10080 minutes) | `rate_limit_event` five-hour and weekly |

Permission modes are approval policies: `default` and `plan` ask
(`untrusted`), `auto` and `acceptEdits` leave it to the model (`on-request`),
`bypassPermissions` never asks. Codex's own sandbox is off
(`danger-full-access`): the microVM is the boundary. No cost in dollars, no
slash commands. A pull request review stays on Claude Code.

## Steps

- [x] `hura-codex.mjs`, its tests, and `hura-agent.mjs` choosing it.
- [x] The record: `agent` on `NewSession` and `Draft`, `hurad new --agent`,
      refused for a review and for a worktree session.
- [x] Credentials: `openai-api-key`, and ChatGPT accounts as `codex:<label>`
      (sign in with `codex login --device-auth` on the server, refresh there).
- [x] The image: Codex's release binary at a pinned version, checked like
      Claude Code's; `~/.codex/config.toml`, `hooks.json`; the chat host's
      second file; a label for `image::supports`.
- [x] Seeding: config, auth, MCP servers as `[mcp_servers]`, skills under
      `~/.codex/skills`, effort as `model_reasoning_effort`; the terminal
      command, and `codex resume --last` to start one again.
- [x] Status: the Codex screen's markers, from captured specimens.
- [x] The network: `api.openai.com` and `chatgpt.com`, opened on a Codex
      session's own sandbox when its template opens the model API, rather
      than in the templates, which would open them for Claude sessions too.
- [x] Desktop: the agent in the create form, Codex's models and accounts,
      Settings' ChatGPT accounts, modes a Codex chat has.
- [x] iPhone: the same.
- [x] `fake-hurad.py`, docs, pictures.

## Measured against a real plan, 2026-12-21

Codex 0.179.0, a personal ChatGPT plan, a dev `hurad` from this branch and the
image built from it:

- **The image builds**, and its `codex` takes hura's `config.toml` under
  `--strict-config` and loads `hooks.json`.
- **Signing in**: `codex login --device-auth` on the server, the code entered on
  OpenAI's page, **Done**; the login kept as `codex:personal`, and
  `hurad agent-token` hands out its access token.
- **A chat** ran its task (a `Bash` call and its result, a reply, a successful
  turn) through the ChatGPT provider and the proxy's placeholder; the usage
  file had the context and the plan's five-hour and weekly windows. No
  `ChatGPT-Account-ID` header was needed for a personal account.
- **A permission request** in Ask mode reached the host with its command,
  was allowed from outside, and the command ran.
- **An interrupt** ended the turn as stopped, and the message queued behind it
  started next, with its receipt.
- **A terminal** ran the task, its hooks wrote the status file, and the screen
  read as idle once it was done. It showed two startup warnings, both from
  `--dangerously-bypass-hook-trust`; the image now records its hooks as trusted
  and the terminal runs `codex --no-daemon` instead, which starts with none.
- **Waiting in a terminal**: asked to write in a read-only sandbox, Codex drew
  its choices numbered with the first selected (`› 1. Yes, proceed (y)`),
  which the screen reader takes as waiting, and its `PermissionRequest` hook
  wrote the wait on `Bash` at the same moment. The capture is a specimen.

Found by it: `model_provider` appended to the end of `config.toml` landed in
the `[projects."/sandbox"]` table, and Codex ignored it and went to
`api.openai.com` with no credential. It is written first now, and the test
parses the result.

- **`/review`** in a chat: Codex's review mode, whose `exitedReviewMode` item
  is the review as text (`Full review comments:`, or `Review comment:` for
  one), read back into a `ReportFindings` call so it is drawn as a Claude Code
  review's findings are (the drawing is on the `surface-reportfindings-tool-calls`
  branch). Measured twice, with two findings and with one.
- **The iPhone**, against the fake on an iOS 26.5 simulator: the agent row and
  its menu, Codex's account and models in the create form, the ChatGPT
  accounts section and its sign-in with the code, Done and Cancel, and
  OpenAI's mark on a Codex session.

## Not yet measured

- **A ChatGPT workspace (Team or Enterprise) account**, which may want a
  `ChatGPT-Account-ID` header the provider does not send.
- **An OpenAI API key** in a real session.
