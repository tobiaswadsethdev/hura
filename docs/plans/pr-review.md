# Plan: reviewing pull requests with an agent

An agent reviews a pull request in the background and files what it finds as
**drafts**: comments on lines of the diff, or on the pull request as a whole,
that you read in the pull request view, edit, throw away, ask about, and
publish as one review when you are happy with them. Finding the pull requests
to review changes too: some teams never ask anybody on the forge, and hand
reviews out on a Jira board instead.

This is a plan, worked on in increments. Each phase below is meant to be a pull
request or a few, and to leave everything working when it lands. Tick a phase
off here when it does.

## Decisions

| | |
|---|---|
| **The board is a source of pull requests** | A Jira tracker can have a review queue: a status tickets wait in, the status they move to once picked, and the person field that says who picked them. The pull requests are the links people wrote in the ticket's comments and description. Jira's development panel is not read: its Azure DevOps integration links the wrong pull requests to the wrong tickets often enough to be worse than nothing. |
| **Picking is what the board does by hand** | You in the reviewer field, then the ticket moved. Checked first, so two people picking at once do not both think it is theirs, and undone when the move is refused. |
| **The agent files drafts through tools, not prose** | A review in a chat message is something to read, not something to act on line by line. The agent is given tools for a draft on a line, a draft on the whole, a change to one, a reply on one, and a summary with a verdict; what it calls them with is the draft, typed. |
| **The drafts live in the sandbox, with the agent** | The tools are an MCP server the host (`hura-agent`) runs in-process, and the drafts are a file beside the transcript. The agent can read what you changed without a round trip, and nothing outside the sandbox has to be reachable from it. |
| **The host is the only writer** | A client's change goes to the host as a request, like a message does, so the agent's tool calls and your edits are never two processes writing one file. |
| **Asking about a draft is a message** | The question goes to the agent as one message naming the draft, and the answer comes back on the draft (`reply_on_draft`), with the draft changed if the answer changes it. The conversation keeps both, so nothing said is only on a card. |
| **Publishing is one review** | The drafts you keep go to the forge as one review: on GitHub one `POST /reviews` with every line comment and the verdict, on Azure DevOps a thread each and then the vote. A draft remembers what it became, so publishing twice does not post twice. |
| **A draft is anchored to a commit** | Each says which head it was written against and quotes the lines. When the pull request moves, a draft whose lines are still there moves with them, and one whose lines are not is marked outdated rather than pointed somewhere else. |

## Phase 1: the review queue

Taken out again on 2026-12-21. Being a reviewer on the forge is what counts
now: a pull request you reviewed is waiting on you again once your review is
dismissed, or once commits land after a comment or a request for changes (see
[tickets.md](../tickets.md#a-review-you-gave)). The board's queue and picking
are gone from the core, the desktop and the phone.

- [x] A Jira tracker's review queue (`tracker::review`): the ready and picked
  searches, the links in comments then the description, read with the Azure
  DevOps tracker for the link's organisation (one active list per project) or
  the GitHub tracker for its host (one GraphQL request for every link).
- [x] Picking (`review_pick`), from the inbox on the desktop and the phone.
- [x] A GitHub tracker on a GitHub Enterprise Server: its own address for the
  inbox, the pull request view and everything written from it.
- [x] Notifications: a pull request new to the queue is said; one you picked
  is not news to you.

## Phase 2: drafts from a background review

- [x] The host's review tools, and the drafts file, when the session was
  started to review a pull request (`review.json`, written from the session's
  `PullOrigin::review`): `propose_comment`, `update_draft`, `reply_on_draft`,
  `list_drafts`, `summarize`. An MCP server on stdio that the same
  `hura-agent` file runs (`review-mcp`), since the SDK's in-process one needs
  zod, which the image leaves out; each call is a request to the host.
- [x] The drafts over the protocol: `Request::Review` and
  `Request::ChangeReview` (add your own, edit, dismiss or restore, ask the
  agent about one, mark one published), through `chat::review`.
- [x] "Review in Background", on the pull request's row and in its view: a
  chat session on its branch with the project's defaults, started without the
  form and without leaving what you are doing. Its progress is its worktree's
  state on the row, and it says it is done the way any session does.
- [ ] Not yet tried against a real agent in a sandbox: the tools are tested
  over MCP against a stand-in, and the host end to end without Claude Code.

## Phase 3: drafts in the pull request view

- [x] Drafts drawn in the diff at their lines (`Drafts.tsx`: a Monaco view
  zone after each draft's last line, the card rendered into it, its height
  following the card's), the lines marked in the margin, and a file the
  review talks about shown whole so a draft on an unchanged line is not
  folded away. A Drafts tab with every draft, the ones on the whole first.
- [x] Edit, dismiss, restore, change severity, ask, and the answers on the
  card; a draft of your own from any line ("Add to the Review") or on the
  whole.
- [x] Publish the kept drafts as one review (`tracker::pull_review`): the
  summary as its text, the verdict chosen from this forge's (the agent's
  suggestion first), each published draft marked so it is not posted twice.
- [x] When the pull request moves: drafts written at an older commit are
  marked, and "Review What Changed" asks the agent to bring its working copy
  up, move its drafts to their lines and review what is new.
- [x] GitHub refuses a comment on any line outside the diff's hunks ("Line
  could not be resolved", even the line just after one), and one refused
  comment refuses the whole review; measured on a throwaway repository on
  2026-12-05. So the hunks are read before publishing, and a draft outside
  them goes in the review's text, naming its lines (`fold_outside`).
  Azure DevOps takes a thread on any line.

- [x] Reshaped after the first real run (2026-12-05): the pull request opens
  full screen, where a worktree would be, rather than as a flyout; its files
  are a tree beside one scroll of every diff, each editor as tall as its
  content; the Drafts tab is gone, the drafts are at their lines only, with
  the review (what it says, its verdict, Publish) in a bar over the files
  and the drafts on the whole under it. Review sessions keep to a Reviews
  shelf at the foot of the sidebar, shut, unless one waits on you or is
  pinned.

## Phase 4: the phone

- [x] Drafts in the phone's pull request view (`DraftsViews.swift`): a
  Drafts segment with the review, its verdict and Publish, the drafts on the
  whole and by file, each with its menu and swipes (rewrite, ask, severity,
  dismiss or keep); drafts under their lines in a file's diff, opening whole
  when tapped; "Add to the Review" from a line; the outdated warning and
  "Review What Changed".
- [x] A review started from the phone is a chat session whose `PullOrigin`
  says `review`, so its agent has the tools.
- [ ] Not seen on a device or the simulator yet: built and unit-tested only.

## Later: sandbox sessions on GitHub Enterprise

The trackers read an Enterprise Server already (Phase 1), so its pull requests
are listed, picked, read, commented on and merged. A sandbox session needs
three more things on a host other than github.com: the host recognised as a
GitHub forge from the repository's URL, a policy rule for it, and a git
credential for it, since a github.com token is not one there.

- [x] GitHub Enterprise Cloud with data residency (`NAME.ghe.com`). A URL on
  a host one label under `ghe.com` is GitHub's (`forge.rs`). A `github` credential
  names its host (`host = "NAME.ghe.com"`, github.com by default): git's Basic
  form goes to the host and the token to `api.NAME.ghe.com`, with `GH_HOST`
  set, without which `gh` takes the clone's remote for an unknown host
  (measured). The create form ticks the credential whose host is the
  repository's. The policy rule is not made from the credential: a policy of
  your own opens the host, so a policy file stays the whole of what a session
  may reach, and a create under one that does not is warned about by name,
  in the failed clone's reason too, as `hurad doctor` warns about a
  credential no policy opens. Tried on 2026-12-17 against a real enterprise:
  clone, fetch, `git push --dry-run`, `gh pr list`, `gh pr checks`, and the
  warning under `feature-work`. A tracker on a GHE.com site reads
  `api.NAME.ghe.com` as well, the host `gh` uses (the site answers on
  `/api/v3` and `/api/graphql` too, measured).
- [ ] A GitHub Enterprise Server. Its host cannot be told from its URL, so it
  is GitHub's only when a `github` credential names it, and every caller of
  `Remote::parse` (the create, the seeder, preselection, the providers used
  before) then needs the configured hosts; until then the credential refuses
  such a host. Its API is on the host itself (`/api/v3`), so both of the
  credential's secrets go to one host, which is not measured with the runtime.
  `gh` reads `GH_ENTERPRISE_TOKEN` for a Server, and needs `GH_HOST`; for a
  GHE.com host it reads `GH_TOKEN` alone (given only the other, it went out
  unauthenticated and got a 401, measured). Until then a sandbox
  session on a Server, a background review's included, clones without a
  credential; a worktree session uses your own `git` and `gh`.

Also: hura cloud reads the trackers, so an Enterprise Server behind a VPN is
out of its reach unless the cloud's address is let through.
