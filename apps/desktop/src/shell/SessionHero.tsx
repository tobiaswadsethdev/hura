// A worktree's head, in the page's shape: what a pull request's and a ticket's
// pages open with (`Pull.tsx`, `Ticket.tsx`), so a session reads as one more
// page rather than a different kind of thing. Its title in the titles' serif,
// its slug beside it when the title is not the slug, and under them where it
// stands as a pill, its branch and what it grew from, the diff, the model, and
// where it runs. Its pull request and ticket, when it has them, at the end.
// See docs/plans/grove.md, phase 2.

import type { Poll } from "../gen/Poll";
import type { PullRequest as Pull } from "../gen/PullRequest";
import type { Session } from "../gen/Session";
import { NoSandbox, PullRequest, Sandbox, StatusWorking, Tracker } from "../icons";
import { pullName } from "../inboxNotify";
import { BranchChip, DiffStat } from "../Page";
import { modelName } from "../panes/Chat";
import { statusOf } from "../Tree";

export function SessionHero({
  session,
  poll,
  pull,
  onPull,
}: {
  session: Session;
  poll: Poll | null;
  pull: Pull | null;
  onPull: (pull: Pull) => void;
}) {
  const title = session.title ?? session.name;
  const branch = poll?.branch ?? session.work_branch;
  const status = statusOf(session.state, poll?.status?.detail ?? null);
  const model = poll?.usage?.model ?? session.model;
  const stat = poll?.stat;
  return (
    <div className="page-hero session-hero">
      <div className="page-title-row">
        <h1 className="page-title">
          {title} {session.title && session.title !== session.name && <span className="page-title-key">{session.name}</span>}
        </h1>
      </div>
      <div className="page-meta">
        {status ? (
          <span className={`state-pill ${STATE_TONE[session.state] ?? "draft"}`}>
            <status.icon aria-hidden />
            {status.label}
          </span>
        ) : (
          <span className="state-pill draft">
            <StatusWorking aria-hidden />
            Ready
          </span>
        )}
        {/* A chat's branch is the empty repository's, and says nothing. */}
        {session.repo && branch && (
          <span className="page-branches">
            <BranchChip name={branch} title="Its branch" copyable />
            {session.base_branch && <span className="hint">from {session.base_branch}</span>}
          </span>
        )}
        {stat && (stat.added > 0 || stat.removed > 0) && <DiffStat additions={stat.added} deletions={stat.removed} />}
        {model && <span className="hint">{modelName(model)}</span>}
        {session.backend === "sandbox" ? (
          <span className="detail-chip" title="Runs in a sandbox, under its policy">
            <Sandbox aria-hidden />
            Sandboxed
          </span>
        ) : (
          <span className="detail-chip warn" title="Runs in a directory on the server, outside a sandbox">
            <NoSandbox aria-hidden />
            Not sandboxed
          </span>
        )}
        {pull && (
          <button className="detail-chip link" title={pull.title} onClick={() => onPull(pull)}>
            <PullRequest aria-hidden />
            {pullName(pull)}
          </button>
        )}
        {session.ticket && (
          <a className="detail-chip link" href={session.ticket.url} target="_blank" rel="noreferrer" data-browser>
            <Tracker aria-hidden />
            {session.ticket.key}
          </a>
        )}
      </div>
    </div>
  );
}

/// The pill's tint, by the state's meaning: the colours the sidebar's words
/// are in. Prefixed, since a bare `.working` is the spinner's class.
const STATE_TONE: Partial<Record<Session["state"], string>> = {
  creating: "is-working",
  seeding: "is-working",
  running: "is-working",
  waiting: "is-attention",
  failed: "is-failed",
  dead: "is-failed",
};
