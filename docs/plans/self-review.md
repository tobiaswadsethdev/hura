# Plan: reviewing your own work with an agent, in bounded rounds

A second agent reviews what a session has done, before there is a pull
request, and files what it finds as **drafts** at their lines, the way a
background review of a pull request does (`pr-review.md`). You keep the ones
that are right, and the kept ones go to the session's own agent to fix. Then
the reviewer looks again, at what the fixes changed and nothing else. That is
a **round**, and the rounds end: when a round finds nothing that matters,
when they have run as many times or spent as much as you allowed, or when
there is nothing new to look at. Nothing runs on until somebody notices.

This is a plan, worked on in increments. Each phase below is meant to be a pull
request or a few, and to leave everything working when it lands. Tick a phase
off here when it does.

## Decisions

| | |
|---|---|
| **In hura, not a tool of its own** | The drafts, their tools, their anchoring to lines and a commit, and the views that show them are there already for pull requests. A tool of its own would build them again. For a repository hura does not have, `/code-review` is a review that ends, if not a loop. |
| **The reviewer is a second conversation in the session's host** | Not a session of its own: the work is in this working copy and may be nowhere else yet, not even committed. The host keeps several conversations already; the reviewer is one more, marked so (`reviewer` on its record), and it is the only one given the review tools. The session's own agent never sees them. |
| **The reviewer starts each round knowing nothing but the diff** | A fresh context is a cheaper one, and a reviewer that watched the work being done agrees with it. What it is told is the change, the drafts still open, and the ones you threw away. |
| **The reviewer reads, it does not write** | `Edit`, `Write`, `MultiEdit` and `NotebookEdit` are not its tools (`disallowedTools`), and a `PreToolUse` hook refuses them and every `Bash` command but one git command that reads (`diff`, `show`, `log`, `blame`, `grep` and the like), piped through filters (`head`, `wc`, `grep`…), with no redirection, chaining or substitution (`readOnlyCommand`). A hook rather than `canUseTool`, which is not asked about what the conversation's mode allows already. What the hook would allow is not asked about either: a review you approve each `git diff` of is one you sit through. It is in the sandbox like the rest. |
| **A round is pinned to a commit** | The working copy moves under a review, because the session's agent may still be at it. A round reviews a snapshot: `HEAD` when nothing has changed, otherwise a commit on it of every file as it is, made through an index of its own (`snapshot`), so the session's index, its files and the stash shared with other worktrees are untouched, and untracked files are in it, which `git stash create` would leave out. Kept under `refs/hura/review/<commit>` so it is not collected. The reviewer reads from it (`git show <snap>:<path>`), not from the files. |
| **The first round reviews the branch; the next, what changed** | The first is `merge-base(base, snap)..snap`. Each after is `last..snap`, and the drafts still open are checked against it the way "Review What Changed" checks them (`hura-agent.mjs`, the recheck prompt). A round costs what the fix cost to make, not what the branch did. |
| **A round is one `query()`, with its own limits** | `maxTurns` and `maxBudgetUsd` count from the start of a `query()` call, and in a conversation fed messages they count across all its turns, so the reviewer's query is started for a round and closed when the round's result comes. `error_max_turns` and `error_max_budget_usd` end the round and say so; the drafts filed by then are kept. |
| **The loop has its own limits** | A number of rounds (3 unless you say, never more than 10) and a budget for all of them ($5 unless you say, never more than $50), counted from each round's `total_cost_usd` and from what the session's agent spends on what it was handed, since fixing is what the loop set going too. A round's own budget is cut to what the loop has left. Kept with the session, so a host restarted halfway resumes the count and does not reset it. |
| **The loop ends for a reason, and says which** | Judged in one place, `Review.judge`, after each round. `clean`: nothing left open at the severity you asked about (`risk` and worse unless you say). `rounds`: as many as allowed. `budget`: as much spent. `unchanged`: the agent's turn left the working copy as the last round saw it. `repeating`: a round filed nothing, and tried to file what was thrown away. `cut`: a round ran into its own limits. `interrupted`: a round did not finish. `stopped`: you stopped it. |
| **What you threw away does not come back** | A draft has a fingerprint: its path and the lines it quotes with the whitespace taken out, or for one on the whole change what it says (`fingerprint`). Not its severity, nor its words on lines: the same objection to the same lines put another way, or called a risk this time, is the same objection, and that is how a reviewer goes round in circles. `propose_comment` refuses one whose fingerprint is a dismissed draft's and tells the agent so, rather than only being asked not to in the prompt. |
| **Fixing is a message to the session's agent** | The kept drafts go to it as one message, quoted at their lines, as your own comments on the diff do (`comments::message`), and each is marked as handed over once the message has gone. The next round checks them: the reviewer marks one the work has fixed `resolved`, and it is kept no longer. |
| **You decide between rounds unless you said not to** | By default a round ends with the drafts waiting for you. **Until clean** hands over every draft at the severity you asked about without waiting, and is still held to the rounds and the budget. |
| **Chat sessions only** | A terminal session's agent has no host to run a second conversation in, as with a pull request's review. |

## Phase 1: limits on every review

- [x] `maxTurns` and `maxBudgetUsd` on the `query()` of a review session
  (`REVIEW_LIMITS`: 60 turns, $2; `limits` in `review.json` when it says
  otherwise, which nothing writes yet: choosing them is Phase 4's), and what
  each turn cost and the limit that stopped it kept with the review
  (`review/drafts.json` has `spent` and `ended`; `chat::Review` reads them).
  A query stopped by one is let go of, so the next message, or a question
  on a draft, starts another with as much again.
- [x] The stop said in the conversation ("The review stopped after 60
  turns…") and in the pull request view's review bar, with what it has
  spent.
- [x] Its query let go of after a round, seen with a real agent (the test
  drive below). Not yet seen running into a limit for real.

## Phase 2: one round on the session's own work

- [x] A review target that is not a pull request: `review.json` with
  `{local: {base}}`, written by the host when the first round is asked for
  (`Review.beLocal`) and refused in a pull request's; read by `Review` in
  the host and `chat::Review` in the core (`local`, `rounds`, a draft's
  `round`); its own prompt (`LOCAL_REVIEW_PROMPT`).
- [x] The reviewer conversation (`review`, `reviewer` on its record): the
  only one given the review tools, read-only as above, a new Claude session
  each round (`Conversation.restart`), its query let go of when the round's
  result comes so the next has its limits whole. Questions about a draft go
  to it. A round whose query dies, or whose host restarts, is marked
  `interrupted`.
- [x] The snapshot and its ref; the first round on
  `merge-base(origin/<base>, snap)..snap`, each after on `last..snap`, with
  the drafts still open and the ones thrown away in its message
  (`roundMessage`). Refused while a round is going, when nothing changed
  since the last, and on a branch with nothing on it.
- [x] `ReviewChange::Round`, with the session's base branch added by the
  core. "Review My Changes" (then "Review Again") in the session's Git pane
  (`OwnReview`, over the lists, shown whether or not anything is
  uncommitted), with how the last round went, what it cost, and the kept
  drafts, each opening its file's diff against the base; the drafts at their
  lines in the session's diffs (`DraftZones`).
- [x] Tried with real agents: the test drive below. The host is `hurad`'s
  (`include_str!`), written into each new session, so no image rebuild.
- [ ] Not yet looked at in the window.
- [ ] The drafts' lines are the snapshot's; a diff of the working copy that
  has moved on since shows them where they were. Phase 3's next round puts
  them right.

## Phase 3: handing over and looking again

- [x] "Fix These" in the Git pane: the kept drafts not yet fixed nor handed
  over, as one message to the session's agent (`fixMessage`, to the agent's
  conversation or the last other than the reviewer's, `Host.worker`), each
  marked `handed` once it has gone (`ReviewChange::Handover`). A card says
  "with the agent" and "fixed".
- [x] `resolved` on `update_draft`: the next round's message asks the
  reviewer to mark what the work fixed, and a resolved draft is neither
  kept, handed over again, nor listed as open to the round after.
- [x] Fingerprints, and `propose_comment` refusing a dismissed draft's, in
  a pull request's review as well.
- [ ] A draft of your own on the session's diff, to go with the reviewer's:
  your comments on the diff (`comments`) go to the agent already, by their
  own button. One list would be better than two; not yet.

## Phase 4: the loop

- [x] The loop (`ReviewChange::Loop`, `Host.startLoop`): its first round at
  once, then after each, `Review.judge`; going on, it waits on you (keep,
  dismiss, "Fix These") or, **until clean**, hands over what is open at its
  severity by itself (`Host.afterRound`). The next round starts when the
  session's agent ends a turn with nothing queued behind it after the
  hand-over (`Host.workDone`). A draft handed over before a round and still
  open after it goes again. A loop that cannot start its first round is
  ended, not left waiting.
- [x] Its limits and severity with the defaults and caps above, the agent's
  fixing counted against its budget, each round's budget cut to what is
  left.
- [x] Stop (`ReviewChange::Stop`): the loop ended, the round under way
  interrupted, what it filed kept.
- [x] The Git pane: One Round, Rounds (you hand over) or Rounds Until Clean;
  the loop's round, spend and who it waits on; Stop; why it ended.
- [x] Tested on a host and a real repository with both agents stubbed: a
  loop from first round to `clean`, `unchanged`, Stop, and each of
  `judge`'s endings.
- [ ] Choosing the loop's rounds, budget and severity in the window, with
  defaults in the project's settings: the window asks with the host's
  defaults for now.
- [ ] A notification when a loop ends, the way a session says it is done.

## Test drive, 2026-12-06

A development `hurad` with its own config and state, a worktree chat session
on a scratch repository, its agent on Sonnet asked to commit `mean` (dividing
by `len - 1`) and `parse` (failing on a blank field), and the host's review
ops called as the core calls them.

- Round 1 found both, on their lines at the snapshot, from the right fork
  point: 7 turns, $0.28, a summary asking for changes. The reviewer's first
  command chained two git commands; the hook refused it and it went on with
  one. `Edit` and `Write` were not among its tools.
- One round, then **until clean**, refused to start: nothing had changed
  since the round. Fixed: a loop on the same code starts from the last
  round's drafts.
- The loop, with the parse finding dismissed: the blocking one handed over,
  the agent fixed it and committed, round 2 started by itself on what
  changed, a new Claude session, marked the fix `resolved` and moved it to
  its new line, did not raise the dismissed one, and the loop ended `clean`:
  $0.47 reviewing and $0.09 fixing, of $2.
- Round 2 said the work "commits" a `__pycache__` file it had only left
  untracked; the snapshot carries untracked files. Fixed in the prompt,
  with one git command to a call: round 3 refused nothing, and reviewed an
  uncommitted edit through its snapshot, leaving the index and the stash
  alone.
- Stop mid-round: the round interrupted and the loop stopped, but the
  reviewer's Claude Code was left running and the turn's cost was counted
  in the total only. Fixed: let go of, and its cost put on the round.
- The reviewer ran on the default model (Opus here), not the session's:
  a new conversation has none chosen. Fixed in the second pass, below.

## Second pass, 2026-12-06

The same set-up, with `hurad serve` and every change sent over `/rpc` as the
window sends it, then the window's own components in a page of their own.

- **The model.** A round and a loop take `model`; without one the reviewer
  runs on the session's agent's model and effort as each round begins
  (`reviewModel` refuses anything that is not an alias or an id). Seen:
  a round asked for on Haiku ran on `claude-haiku-5-5`, found both planted
  bugs, for $0.009 (Opus: $0.28); a loop without one ran its round on the
  session's `claude-sonnet-5-5`. The window's choice is "Same as Session",
  Opus, Sonnet or Haiku, and a round says what it ran on.
- **`/rpc`.** Round, loop, edit, ask and review all went through the core;
  the core added the session's base branch.
- **Limits, for real.** With `turns` at 2 a round ended at `turns`, said
  so, and its Claude Code was let go of; asking about a draft after it
  resumed the reviewer, which answered on the draft. Its leaving with a
  failing status was a second error in the conversation; no longer.
- **A round cut short left its change unreviewed**: the next looked only at
  what changed since it. Fixed: a round reviews from the last round that
  finished, and "nothing has changed" is against that one too. Seen: after
  a cut round 6, round 7 reviewed from round 5 and found what 6 had missed.
- **The window**, mounted alone against the development server (the real
  `OwnReview`, cards, diff pane and `api.ts`, with only Tauri's `invoke`
  stood in for), in WebKit: no console errors. Found and fixed: the Review
  button ran out of a narrow pane; an ended loop counted rounds and dollars
  after it (it keeps its own, `done` and `spent`, now, and is not said once
  a round after it is); "Fix These" above the round it was about, and
  offered while a loop waited on the agent; "Agent" on the reviewer's
  drafts; fixed and dismissed drafts drawn between the lines of a diff. A
  loop until clean, started and seen through from the pane, ended `clean`;
  Stop from the pane interrupted its round.
- A draft's "line N" opened its file's diff but not at the line; and a loop
  stopped mid-round left the round's last cost, arriving after, off the
  loop's total. Both fixed after: a diff tab takes a line to show (`reveal`,
  not part of its key, so the open tab is given it), seen centring line 150
  and then 40 of a long file; and a late cost goes on the loop the round
  was the last of.

## Phase 5: the phone

- [x] HuraKit's `Review` with `local`, `limits`, `spent`, `ended`, `rounds`
  and `loop` (each read as none from an older host), a draft's `round`,
  `handed` and `resolved`, and `ReviewChange` round, loop, handover and
  stop, with a model; the round's and loop's lines in words, as the
  desktop's.
- [x] The Git pane's Review section (`OwnReview.swift`): One Round, Rounds
  (you hand over) or Rounds Until Clean; the reviewer's model, Same as
  Session unless chosen; Review My Changes, Start or Stop; the loop's and
  the round's lines; Fix These, when no loop is racing it; the kept drafts
  (`DraftRow`, "Reviewer" where it was "Agent"), each opening its file's
  diff at its line; how many were fixed and dismissed.
- [x] The reviewer's open drafts under their lines in a file's diff
  (`DraftRemark`), and the diff opened at a line opens the fold that hides
  it.
- [x] Seen on an iPhone simulator (iOS 26.5) against a development server:
  a round started from the pane ran on the session's Sonnet and filed both
  planted bugs; a draft opened `calc.py` with both drafts under their
  lines; Rounds Until Clean on Haiku, chosen in the pane, handed both over,
  the agent fixed them, and the loop ended `clean`. `-HuraServer` and
  `-HuraDock` (debug builds) choose the server `-HuraOpen` uses and open the
  dock on a pane, for a simulator with other servers paired from before.

## Not in this plan

- A reviewer of another model or effort than the session's: the
  conversation's own model and effort settings already allow it, and a
  cheaper model for the rounds after the first is worth measuring before
  it is a default.
- Publishing a self-review to a forge: once there is a pull request, its
  background review is the way.
