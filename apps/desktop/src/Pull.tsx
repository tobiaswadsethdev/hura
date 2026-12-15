// One pull request, read in full and reviewed, beside the sidebar.
//
// The row says where a pull request stands; this says what it is: its
// description, every check by name, who has reviewed it and how, the
// conversation, and the files it changes with both sides of each. It also
// does what a reviewer does without needing the forge's page: comment on it or
// on a line of a file, reply to a thread and resolve it, rewrite or delete
// what you said, approve, ask for changes, and merge it, now or once it can
// (GitHub's auto-merge, Azure DevOps' auto-complete). Suggesting a change
// stays on the forge, one click away in the header.
//
// Three tabs rather than one long page, because a pull request with a hundred
// threads and forty files is three different things to read, and the
// overview is what it is opened for most of the time.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as monaco from "monaco-editor/editor/editor.api";

import { api, messageOf } from "./api";
import { Remembered } from "./cache";
import { useConfirm } from "./Confirm";
import { ChatPane } from "./panes/Chat";
import { type Drafts, DraftZones, ReviewBar, useDrafts, WholeDrafts } from "./Drafts";
import { Empty, Waiting } from "./Empty";
import { FileIcon, Folder } from "./fileIcons";
import type { FileDiff } from "./gen/FileDiff";
import type { Project } from "./gen/Project";
import type { PullCheck } from "./gen/PullCheck";
import type { PullDetail } from "./gen/PullDetail";
import type { PullFile } from "./gen/PullFile";
import type { PullFiles } from "./gen/PullFiles";
import type { PullComment } from "./gen/PullComment";
import type { PullLine } from "./gen/PullLine";
import type { PullMerge } from "./gen/PullMerge";
import type { PullRequest as Pull } from "./gen/PullRequest";
import type { PullThread } from "./gen/PullThread";
import type { PullVerdict } from "./gen/PullVerdict";
import type { ReviewDraft } from "./gen/ReviewDraft";
import type { Session } from "./gen/Session";
import {
  Chevron,
  Close,
  Comments,
  Diff,
  Edit,
  Elsewhere,
  Failing,
  Forget,
  Minus,
  NotText,
  Passing,
  Pending,
  PullDraft,
  PullRequest,
  Quote,
  Refresh,
  Review,
  Send,
  SidebarToggle,
  Start,
  StateDot,
} from "./icons";
import { pullName } from "./inboxNotify";
import { Markdown } from "./Markdown";
import { openExternal } from "./open";
import { showSides } from "./panes/sides";
import { Select } from "./Select";
import { ago, Nobody, Who } from "./Ticket";
import { MarkdownBox } from "./TicketEdit";

/// What a session started from a pull request is for: carrying on with it on
/// its own branch, or reading it and saying what is wrong.
/// How a worktree on it starts: to work on it, to review it in the form, or
/// to review it in the background without leaving what you are doing.
export type PullStart = "work" | "review" | "background";

type Tab = "overview" | "conversation" | "files" | "agent";

/// What the conversation and the files do to it, from wherever a thread is
/// shown: the conversation, or under the file it is on.
type Talk = {
  /// The tracker, for the images in what was said.
  tracker: string;
  /// Which change is in flight: a comment's or a thread's id, `comment`,
  /// `line`.
  working: string | null;
  reply: (thread: string, body: string) => Promise<boolean>;
  edit: (comment: string, body: string) => Promise<boolean>;
  remove: (comment: PullComment) => void;
  /// `thread` is a `PullThread.resolve`.
  resolve: (thread: string, resolved: boolean) => Promise<boolean>;
};

/// A path as both sides of a pull request write it: Azure DevOps starts
/// them with `/`, in its threads and its files alike, and GitHub does not.
const bare = (path: string) => path.replace(/^\//, "");

/// Something said on a line, or on the pull request but with replies.
const isThread = (t: PullThread) => t.path != null || t.can_reply || t.resolve != null;

export function PullPanel({
  server,
  pull,
  projects,
  session,
  onStart,
  onSelect,
  onClose,
  onChanged,
  sidebarOpen = true,
  onSidebar,
}: {
  /// Whether the projects sidebar is showing; when it is not, the header
  /// offers it back, as a worktree's does.
  sidebarOpen?: boolean;
  onSidebar?: () => void;
  /// The server `session` is on, which is what its reviewers' comments are
  /// sent through.
  server: string | null;
  /// The sidebar's row, which is what is shown until the full read answers.
  pull: Pull;
  /// The projects that are clones of this pull request's repository, which
  /// are the only places a session for it can start.
  projects: Project[];
  /// The worktree already on its branch, if there is one.
  session: Session | null;
  onStart: (project: Project, pull: Pull, mode: PullStart) => void;
  onSelect: (session: string) => void;
  onClose: () => void;
  /// Something was said or decided from here, so the sidebar is out of date.
  onChanged?: () => void;
}) {
  const [detail, setDetail] = useState<PullDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("overview");
  // Once opened, the files stay drawn under the other tabs, editors and
  // scroll and all, so coming back to them is not reading them again.
  const [filesOpened, setFilesOpened] = useState(false);
  useEffect(() => {
    if (tab === "files") setFilesOpened(true);
  }, [tab]);
  // Which change is in flight (`comment`, `vote`, or a thread's id) and what
  // went wrong with the last one.
  const [working, setWorking] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  /// What became of the last sending of its comments to the agent.
  const [told, setTold] = useState<string | null>(null);
  /// A thread's file, to open once the files tab is up, and its line.
  const [focus, setFocus] = useState<{ path: string; line: number | null } | null>(null);
  const [where, setWhere] = useState(projects[0]?.name ?? "");
  // What the review session on it has filed, when the worktree on it is one.
  const drafts = useDrafts(server, session?.name ?? null);
  const kept = drafts.review?.drafts.filter((x) => x.state === "draft").length ?? null;
  const project = projects.find((p) => p.name === where) ?? projects[0];
  const panel = useRef<HTMLElement>(null);

  // Focused on opening, so Escape closes this rather than the screen behind.
  useEffect(() => panel.current?.focus({ preventScroll: true }), []);

  const read = useCallback(() => {
    let live = true;
    setError(null);
    api.pull(pull.tracker, pull.repo, pull.id).then(
      (d) => live && setDetail(d),
      (e) => live && setError(messageOf(e)),
    );
    return () => {
      live = false;
    };
  }, [pull.tracker, pull.repo, pull.id]);

  useEffect(() => {
    setDetail(null);
    return read();
  }, [read]);

  // How many files it changes. GitHub says so with the pull request and
  // Azure DevOps does not, so there the list is read now rather than when
  // the tab is first opened -- which then has it at once.
  const [listed, setListed] = useState<number | null>(null);
  const uncounted = detail !== null && detail.changed_files === null;
  useEffect(() => {
    if (!uncounted) return;
    const seenAs = filesKey({ tracker: pull.tracker, repo: pull.repo, id: pull.id });
    const seen = filesSeen.get(seenAs);
    if (seen) {
      setListed(seen.files.length);
      return;
    }
    let live = true;
    api.pullFiles(pull.tracker, pull.repo, pull.id).then(
      (f) => {
        filesSeen.set(seenAs, f);
        if (live) setListed(f.files.length);
      },
      // The tab says why when it is opened; the count is only left out.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [uncounted, pull.tracker, pull.repo, pull.id]);

  /// One change, then the pull request read again, here and in the sidebar.
  const change = async (what: string, run: () => Promise<void>): Promise<boolean> => {
    setWorking(what);
    setFailed(null);
    try {
      await run();
      read();
      onChanged?.();
      return true;
    } catch (e) {
      setFailed(messageOf(e));
      return false;
    } finally {
      setWorking(null);
    }
  };

  const d = detail;
  const fileCount = d?.changed_files ?? listed;
  const forge = pull.kind === "git-hub" ? "GitHub" : "Azure DevOps";
  const Mark = (d?.draft ?? pull.draft) ? PullDraft : PullRequest;
  const state = d?.state ?? "open";
  const fork = d?.fork ?? pull.fork;
  const comment = (body: string, thread: string | null) =>
    change(thread ?? "comment", () => api.pullComment(pull.tracker, pull.repo, pull.id, body, thread));
  const { ask, dialog } = useConfirm();
  const talk: Talk = {
    tracker: pull.tracker,
    working,
    reply: (thread, body) => comment(body, thread),
    edit: (id, body) =>
      change(id, () => api.pullEditComment(pull.tracker, pull.repo, pull.id, id, body)),
    remove: (c) =>
      ask({
        title: "Delete this comment?",
        body: (
          <>
            Your comment on <code>{pullName(pull)}</code> goes from {forge}, for everybody. There is
            no undo.
          </>
        ),
        confirm: "Delete",
        onConfirm: () =>
          void change(c.id, () => api.pullDeleteComment(pull.tracker, pull.repo, pull.id, c.id)),
      }),
    resolve: (thread, resolved) =>
      change(thread, () => api.pullResolve(pull.tracker, pull.id, thread, resolved)),
  };

  /// What its reviewers said, to the agent of the worktree that owns it.
  /// Only what that agent has not been sent: the server remembers, so this
  /// and the automatic sending (`App.tsx`) never say a thing twice.
  const tell = async (to: Session) => {
    if (!server) return;
    setWorking("tell");
    setFailed(null);
    setTold(null);
    try {
      const message = await api.sendPullComments(server, to.name, pull.tracker, pull.repo, pull.id);
      setTold(message ? `Sent to ${to.title ?? to.name}.` : "Nothing new: it has been told everything still open.");
    } catch (e) {
      setFailed(messageOf(e));
    } finally {
      setWorking(null);
    }
  };

  // A review session on it is shown here, in a tab of its own, rather than
  // as a worktree to go to.
  const reviewing = session?.pull?.review === true ? session : null;
  // What its footer said: the worktree on it, or the ways to start one.
  const starts = reviewing ? (
    <button
      className="inbox-worktree pull-go"
      title="The review's conversation with its agent"
      onClick={() => setTab("agent")}
    >
      <StateDot state={reviewing.state} />
      <span>Review</span>
    </button>
  ) : session ? (
    <>
      <button
        className="inbox-worktree pull-go"
        title={`Go to ${session.title ?? session.name}`}
        onClick={() => onSelect(session.name)}
      >
        <StateDot state={session.state} />
        <span>{session.title ?? session.name}</span>
      </button>
      <button
        className="quiet"
        disabled={working !== null || !server}
        title="Its open review comments, in one message, leaving out the ones the agent has been sent"
        onClick={() => void tell(session)}
      >
        <Send /> {working === "tell" ? "Sending…" : "Send Comments to the Agent"}
      </button>
    </>
  ) : fork ? (
    <span className="hint">Opened from a fork, so its branch is not in this repository to start a worktree on.</span>
  ) : state !== "open" ? (
    <span className="hint">It is {state}, so there is nothing to start on.</span>
  ) : projects.length === 0 ? (
    <span className="hint">
      No project is a clone of <code>{pull.repo}</code>. Make one to start a worktree here.
    </span>
  ) : (
    <>
      {projects.length > 1 && (
        <Select
          className="ticket-project"
          aria-label="Project to start it in"
          value={project?.name ?? ""}
          onChange={setWhere}
          options={projects.map((p) => ({ value: p.name, label: p.name }))}
        />
      )}
      <button
        className="quiet"
        disabled={!project}
        title="A worktree on its branch that reads it and reports back, without pushing"
        onClick={() => project && onStart(project, pull, "review")}
      >
        <Review /> Review It
      </button>
      <button
        className="quiet"
        disabled={!project}
        title="Review it without leaving what you are doing: its findings arrive in the files as drafts"
        onClick={() => project && onStart(project, pull, "background")}
      >
        <Review /> Review in Background
      </button>
      <button
        className="go"
        disabled={!project}
        title="A worktree on its branch, whose pushes update this pull request"
        onClick={() => project && onStart(project, pull, "work")}
      >
        <Start /> Work on It
      </button>
    </>
  );

  return (
    <section
      ref={panel}
      tabIndex={-1}
      className="screen pull-screen"
      aria-label={`${pullName(pull)} ${pull.title}`}
      onKeyDown={(e) => {
        if (e.key === "Escape" && !e.defaultPrevented) {
          e.preventDefault();
          onClose();
        }
      }}
    >
      <header className="screen-head pull-screen-head">
        {!sidebarOpen && (
          <button className="quiet-icon" title="Show the Sidebar" onClick={onSidebar}>
            <SidebarToggle aria-label="Show the Sidebar" />
          </button>
        )}
        <Mark className={`detail-mark pull-mark ${state}${d?.draft ? " draft" : ""}`} aria-hidden />
        <span className="ticket-panel-key">{pullName(pull)}</span>
        <h1 className="pull-screen-title" title={d?.title ?? pull.title}>
          {d?.title ?? pull.title}
        </h1>
        <span className="ticket-panel-tools">
          <button className="quiet-icon" title="Read It Again" onClick={() => void read()}>
            <Refresh aria-label="Refresh" />
          </button>
          <a className="quiet-icon" href={pull.url} target="_blank" rel="noreferrer" data-browser title={`Open on ${forge}`}>
            <Elsewhere aria-label="Open in the Browser" />
          </a>
          <button className="quiet-icon" title="Close" onClick={onClose}>
            <Close aria-label="Close" />
          </button>
        </span>
      </header>

      {/* Where it stands and whose it is, on one line, with what can be
          started from it at the end of the line. */}
      <div className="pull-screen-facts">
        <span className={`stage pull ${(d?.draft ?? pull.draft) && state === "open" ? "draft" : state}`}>
          {(d?.draft ?? pull.draft) && state === "open" ? "Draft" : state.charAt(0).toUpperCase() + state.slice(1)}
        </span>
        {(d?.conflicts ?? pull.conflicts) && state === "open" && <span className="detail-chip bad">Conflicts</span>}
        <span className="pull-screen-fact">{d?.author ? <Who person={d.author} /> : pull.author}</span>
        <span className="pull-branches">
          <code title="Its branch">{d?.branch ?? pull.branch}</code>
          <span className="hint">into</span>
          <code title="The branch it merges into">{d?.base ?? pull.base}</code>
        </span>
        {(fileCount != null || (d?.additions != null && d.deletions != null)) && (
          <span className="pull-size">
            {fileCount != null && (
              <span className="files">
                {fileCount} {fileCount === 1 ? "file" : "files"}
              </span>
            )}
            {d?.additions != null && d.deletions != null && (
              <>
                {" "}
                <span className="added">+{d.additions}</span> <span className="removed">−{d.deletions}</span>
              </>
            )}
          </span>
        )}
        {d?.created && (
          <span className="detail-when" title={d.created}>
            opened {ago(d.created)}
          </span>
        )}
        <span className="pull-screen-actions">{starts}</span>
      </div>

      {(d?.conflicts ?? pull.conflicts) && state === "open" && (
        <p className="warn pull-screen-note">
          It conflicts with <code>{d?.base ?? pull.base}</code>, so it cannot merge as it stands.
        </p>
      )}
      {error && <p className="error pull-screen-note">{error}</p>}
      {failed && <p className="error pull-screen-note">{failed}</p>}
      {told && <p className="hint pull-screen-note">{told}</p>}
      {d?.warnings.map((w) => (
        <p key={w} className="warn pull-screen-note">
          {w}
        </p>
      ))}

      <nav className="pull-tabs" role="tablist" aria-label="What to read">
        {(
          [
            ["overview", "Overview", null],
            ["conversation", "Conversation", d ? d.conversation.filter((t) => !t.resolved).length : pull.comments],
            ["files", "Files", fileCount],
            ...(reviewing ? ([["agent", "Agent", null]] as const) : []),
          ] as const
        ).map(([key, label, count]) => (
          <button
            key={key}
            role="tab"
            aria-selected={tab === key}
            className={tab === key ? "on" : undefined}
            onClick={() => setTab(key)}
          >
            {key === "agent" && reviewing && <StateDot state={reviewing.state} />}
            {label}
            {count != null && <span className="count">{count}</span>}
            {key === "files" && kept != null && kept > 0 && (
              <span className="count drafts" title="Drafts in the review, shown at their lines">
                {kept} {kept === 1 ? "draft" : "drafts"}
              </span>
            )}
          </button>
        ))}
      </nav>

      <div className={`pull-screen-body${tab === "files" ? " files" : tab === "agent" ? " agent" : ""}`}>
        {tab === "agent" && reviewing && server && (
          <ChatPane
            key={`${reviewing.name}:chat:agent`}
            server={server}
            name={reviewing.name}
            conv="agent"
            agent={reviewing.agent}
            nested
            usage={null}
            pull={null}
            onPull={() => {}}
          />
        )}
        {!d && !error && <Waiting />}
        {d && tab === "overview" && (
          <div className="pull-reading">
            <Overview
              detail={d}
              working={working}
              onVote={(verdict, body) =>
                change("vote", () => api.pullVote(pull.tracker, pull.repo, pull.id, verdict, body))
              }
              onMerge={(how, deleteBranch) =>
                ask({
                  title: `${d.kind === "azure-dev-ops" ? "Complete" : "Merge"} ${pullName(pull)}?`,
                  body: (
                    <>
                      {mergeWords(d.kind).method(how)}: <code>{d.branch}</code> into <code>{d.base}</code>
                      {d.merging?.head && (
                        <>
                          {" "}
                          at <code>{d.merging.head.slice(0, 7)}</code>
                        </>
                      )}
                      {deleteBranch && d.merging?.deletes_branch == null && ", and the branch deleted"}. If anything
                      was pushed since this was read, it is refused.
                    </>
                  ),
                  confirm: d.kind === "azure-dev-ops" ? "Complete" : "Merge",
                  onConfirm: () =>
                    void change("merge", () =>
                      api.pullMerge(pull.tracker, pull.repo, pull.id, how, d.merging?.head ?? null, deleteBranch),
                    ),
                })
              }
              onAutoMerge={(how, deleteBranch) =>
                change("merge", () => api.pullAutoMerge(pull.tracker, pull.repo, pull.id, how, deleteBranch))
              }
            />
          </div>
        )}
        {d && tab === "conversation" && (
          <div className="pull-reading">
            <Conversation
              detail={d}
              forge={forge}
              talk={talk}
              onComment={(body) => comment(body, null)}
              onShow={(path, line) => {
                setFocus({ path, line });
                setTab("files");
              }}
            />
          </div>
        )}
        {(tab === "files" || filesOpened) && (
          <div className="pull-files-host" hidden={tab !== "files"}>
          <Files
            pull={pull}
            detail={d}
            focus={focus}
            talk={talk}
            drafts={drafts}
            onPublished={() => {
              read();
              onChanged?.();
            }}
            onLineComment={(body, on) =>
              change("line", () => api.pullLineComment(pull.tracker, pull.repo, pull.id, body, on))
            }
          />
          </div>
        )}
      </div>
      {dialog}
    </section>
  );
}

// ---------------------------------------------------------------- overview

function Overview({
  detail: d,
  working,
  onVote,
  onMerge,
  onAutoMerge,
}: {
  detail: PullDetail;
  working: string | null;
  onVote: (verdict: PullVerdict, body: string) => Promise<boolean>;
  onMerge: (how: PullMerge, deleteBranch: boolean) => void;
  /// `how` null takes it back.
  onAutoMerge: (how: PullMerge | null, deleteBranch: boolean) => Promise<boolean>;
}) {
  return (
    <>
      <section className="ticket-section">
        <h3>Description</h3>
        {d.body.trim() ? <Markdown text={d.body} forge={d.tracker} /> : <Nobody>No description</Nobody>}
      </section>

      <section className="ticket-section">
        <h3>
          Checks <span className="count">{d.checks.length}</span>
        </h3>
        {d.checks.length === 0 ? (
          <Nobody>
            {d.kind === "azure-dev-ops" ? "No policy or status says anything" : "None ran"}
          </Nobody>
        ) : (
          <ul className="pull-checks">
            {/* Failing first: that is what the list is read for. */}
            {[...d.checks]
              .sort((a, b) => CHECK_ORDER[a.state] - CHECK_ORDER[b.state])
              .map((c, i) => (
                <CheckRow key={`${c.name}:${i}`} check={c} />
              ))}
          </ul>
        )}
      </section>

      <section className="ticket-section">
        <h3>
          Reviewers <span className="count">{d.reviewers.length}</span>
        </h3>
        {d.reviewers.length === 0 ? (
          <Nobody>Nobody has been asked</Nobody>
        ) : (
          <ul className="pull-reviewers">
            {d.reviewers.map((r, i) => (
              <li key={`${r.who.name}:${i}`}>
                <Who person={r.who} />
                <VerdictWord verdict={r.verdict} />
                {r.required && <span className="tag">required</span>}
              </li>
            ))}
          </ul>
        )}
      </section>

      {d.offers.length > 0 && (
        <ReviewBox detail={d} working={working !== null} onVote={onVote} />
      )}

      {d.merging && (
        <MergeBox
          detail={d}
          working={working}
          onMerge={onMerge}
          onAutoMerge={onAutoMerge}
        />
      )}
    </>
  );
}

/// What each forge calls merging: GitHub merges and auto-merges, Azure
/// DevOps completes and auto-completes.
function mergeWords(kind: PullDetail["kind"]) {
  const azure = kind === "azure-dev-ops";
  return {
    section: azure ? "Complete" : "Merge",
    now: azure ? "Complete" : "Merge",
    auto: azure ? "Set Auto-Complete" : "Enable Auto-Merge",
    isSet: azure ? "Auto-complete is set" : "Auto-merge is on",
    cancel: azure ? "Cancel Auto-Complete" : "Disable Auto-Merge",
    method: (m: PullMerge): string =>
      ({
        merge: azure ? "Merge (no fast forward)" : "Create a merge commit",
        squash: azure ? "Squash commit" : "Squash and merge",
        rebase: azure ? "Rebase and fast-forward" : "Rebase and merge",
        "rebase-merge": "Semi-linear merge",
      })[m],
  };
}

/// Merging it now, or once its checks and reviews allow: which way, and on
/// Azure DevOps whether the branch goes with it.
function MergeBox({
  detail: d,
  working,
  onMerge,
  onAutoMerge,
}: {
  detail: PullDetail;
  working: string | null;
  onMerge: (how: PullMerge, deleteBranch: boolean) => void;
  onAutoMerge: (how: PullMerge | null, deleteBranch: boolean) => Promise<boolean>;
}) {
  const m = d.merging!;
  const words = mergeWords(d.kind);
  const [how, setHow] = useState<PullMerge>(m.auto?.method ?? m.methods[0] ?? "merge");
  const [deleteBranch, setDeleteBranch] = useState(true);
  const busy = working !== null;
  const auto = m.auto;

  return (
    <section className="ticket-section pull-merge">
      <h3>{words.section}</h3>
      {auto && (
        <p className="pull-merge-auto">
          <span className="ok">{words.isSet}</span>
          {[
            auto.by && `by ${auto.by.me ? "you" : auto.by.name}`,
            auto.method && words.method(auto.method),
            auto.delete_branch && "deletes the branch",
          ]
            .filter(Boolean)
            .map((part) => (
              <span key={String(part)} className="hint">
                · {part}
              </span>
            ))}
          <button className="quiet" disabled={busy} onClick={() => void onAutoMerge(null, false)}>
            {words.cancel}
          </button>
        </p>
      )}
      {d.draft ? (
        <Nobody>A draft can't be merged until it's published</Nobody>
      ) : m.methods.length === 0 ? (
        <Nobody>This account can't merge it</Nobody>
      ) : (
        <div className="pull-merge-actions">
          {m.methods.length > 1 ? (
            <Select
              aria-label="Merge type"
              value={how}
              onChange={(v) => setHow(v as PullMerge)}
              options={m.methods.map((v) => ({ value: v, label: words.method(v) }))}
            />
          ) : (
            <span className="hint">{words.method(m.methods[0])}</span>
          )}
          {m.deletes_branch == null ? (
            <label className="tick">
              <input
                type="checkbox"
                checked={deleteBranch}
                onChange={(e) => setDeleteBranch(e.target.checked)}
              />
              <span>Delete the branch</span>
            </label>
          ) : (
            <span className="hint" title="The repository's own setting">
              {m.deletes_branch ? "The branch is deleted after" : "The branch is kept"}
            </span>
          )}
          <span className="pull-merge-go">
            {!auto && m.can_auto && (
              <button
                className="quiet"
                disabled={busy}
                title="Merges by itself once its checks and required reviews pass"
                onClick={() => void onAutoMerge(how, deleteBranch)}
              >
                {words.auto}
              </button>
            )}
            <button
              className="go"
              disabled={busy}
              title={d.conflicts ? "It conflicts with its base, so the forge will refuse" : undefined}
              onClick={() => onMerge(how, deleteBranch)}
            >
              {working === "merge" ? "…" : words.now}
            </button>
          </span>
        </div>
      )}
    </section>
  );
}

const CHECK_ORDER: Record<PullCheck["state"], number> = {
  failing: 0,
  pending: 1,
  passing: 2,
  neutral: 3,
  skipped: 4,
};

function CheckRow({ check: c }: { check: PullCheck }) {
  const Mark =
    c.state === "passing"
      ? Passing
      : c.state === "failing"
        ? Failing
        : c.state === "pending"
          ? Pending
          : Minus;
  const tone =
    c.state === "passing" ? "ok" : c.state === "failing" ? "bad" : c.state === "pending" ? "running" : "";
  return (
    <li>
      <Mark className={`inbox-checks ${tone}`} aria-label={c.state} />
      <span className="pull-check-name" title={c.name}>
        {c.name}
      </span>
      {c.required && <span className="tag">required</span>}
      {c.detail && <span className="hint pull-check-detail">{c.detail}</span>}
      {c.url && (
        <button
          className="quiet-icon"
          title="Open Its Log in the Browser"
          onClick={() => openExternal(c.url!)}
        >
          <Elsewhere aria-label="Open" />
        </button>
      )}
    </li>
  );
}

const VERDICT: Record<PullVerdict, { said: string; tone: string; give: string }> = {
  approved: { said: "approved", tone: "ok", give: "Approve" },
  suggestions: { said: "approved with suggestions", tone: "ok", give: "Approve with Suggestions" },
  "changes-requested": { said: "asked for changes", tone: "bad", give: "Request Changes" },
  waiting: { said: "waiting for the author", tone: "bad", give: "Wait for Author" },
  rejected: { said: "rejected", tone: "bad", give: "Reject" },
  commented: { said: "commented", tone: "", give: "Comment" },
  dismissed: { said: "dismissed", tone: "", give: "Dismiss" },
  pending: { said: "not yet", tone: "", give: "Reset My Vote" },
};

function VerdictWord({ verdict }: { verdict: PullVerdict }) {
  const v = VERDICT[verdict];
  return <span className={`pull-verdict ${v.tone}`}>{v.said}</span>;
}

/// Your review: a comment to go with it, and the verdicts this forge has.
///
/// GitHub's two are buttons, the way its own review box has them. Azure
/// DevOps has five steps, which are a list and a button rather than five
/// buttons in a row.
function ReviewBox({
  detail: d,
  working,
  onVote,
}: {
  detail: PullDetail;
  working: boolean;
  onVote: (verdict: PullVerdict, body: string) => Promise<boolean>;
}) {
  const [body, setBody] = useState("");
  const offers = d.offers.filter((v) => v !== "pending" || (d.my_vote && d.my_vote !== "pending"));
  const [vote, setVote] = useState<PullVerdict>(offers[0] ?? "approved");
  const give = (verdict: PullVerdict) =>
    void onVote(verdict, body).then((ok) => ok && setBody(""));
  const github = d.kind === "git-hub";

  return (
    <section className="ticket-section pull-review">
      <h3>Your review</h3>
      {d.my_vote && d.my_vote !== "pending" && (
        <p className="hint">
          You have <VerdictWord verdict={d.my_vote} />. A new one replaces it.
        </p>
      )}
      <div className="comment-compose">
        <MarkdownBox
          rows={3}
          placeholder={
            github
              ? "What to say with it, in Markdown. A request for changes needs this."
              : "What to say with it, in Markdown. Posted as a comment beside the vote."
          }
          value={{ text: body, lost: [] }}
          onChange={setBody}
        />
        <div className="comment-compose-actions">
          {github ? (
            offers.map((v) => (
              <button
                key={v}
                className={v === "approved" ? "go" : "quiet"}
                disabled={working || (v === "changes-requested" && body.trim().length === 0)}
                title={
                  v === "changes-requested" && body.trim().length === 0
                    ? "Say what should change first"
                    : undefined
                }
                onClick={() => give(v)}
              >
                {VERDICT[v].give}
              </button>
            ))
          ) : (
            <>
              <Select
                aria-label="Your vote"
                value={vote}
                onChange={(v) => setVote(v as PullVerdict)}
                options={offers.map((v) => ({ value: v, label: VERDICT[v].give }))}
              />
              <button className="go" disabled={working} onClick={() => give(vote)}>
                Vote
              </button>
            </>
          )}
        </div>
      </div>
    </section>
  );
}

// ------------------------------------------------------------ conversation

function Conversation({
  detail: d,
  forge,
  talk,
  onComment,
  onShow,
}: {
  detail: PullDetail;
  forge: string;
  talk: Talk;
  onComment: (body: string) => Promise<boolean>;
  onShow: (path: string, line: number | null) => void;
}) {
  const [draft, setDraft] = useState("");
  // Settled threads are most of a long review, and what is read for is
  // what is still open.
  const [hide, setHide] = useState(false);
  const compose = useRef<HTMLDivElement>(null);
  const send = () => void onComment(draft).then((ok) => ok && setDraft(""));
  const threads = d.conversation.filter(isThread);
  const resolved = threads.filter((t) => t.resolved).length;
  const shown = hide ? d.conversation.filter((t) => !t.resolved) : d.conversation;

  /// GitHub has no replies to a comment on the pull request itself, so the
  /// way to answer one is the forge's own: quote it in a new one.
  const quote = (body: string) => {
    const quoted = body
      .trim()
      .split("\n")
      .map((l) => (l ? `> ${l}` : ">"))
      .join("\n");
    setDraft((now) => `${now.trim() ? `${now.trimEnd()}\n\n` : ""}${quoted}\n\n`);
    const box = compose.current?.querySelector("textarea");
    box?.focus();
    box?.scrollIntoView({ block: "nearest" });
  };

  return (
    <section className="ticket-section">
      {d.older > 0 && <p className="hint">{d.older} older ones are only on {forge}.</p>}
      {threads.length > 0 && (
        <div className="pull-conversation-bar">
          <span className="hint">
            {threads.length - resolved} open {threads.length - resolved === 1 ? "thread" : "threads"}
            {resolved > 0 && `, ${resolved} resolved`}
          </span>
          {resolved > 0 && (
            <label className="tick">
              <input type="checkbox" checked={hide} onChange={(e) => setHide(e.target.checked)} />
              <span>Hide resolved</span>
            </label>
          )}
        </div>
      )}
      {d.conversation.length === 0 && <Nobody>Nothing said yet</Nobody>}
      {d.conversation.length > 0 && shown.length === 0 && <Nobody>Every thread is resolved</Nobody>}
      <ol className="ticket-comments-list pull-conversation">
        {shown.map((t, i) => (
          <Entry
            key={`${t.id}:${t.at}:${i}`}
            thread={t}
            talk={talk}
            onQuote={quote}
            onShow={onShow}
          />
        ))}
      </ol>
      <div
        ref={compose}
        className="comment-compose"
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && draft.trim() && !talk.working) {
            e.preventDefault();
            send();
          }
        }}
      >
        <MarkdownBox
          rows={3}
          placeholder="Comment on the pull request, in Markdown. Ctrl+Enter sends it."
          value={{ text: draft, lost: [] }}
          onChange={setDraft}
        />
        <div className="comment-compose-actions">
          <button
            className="go"
            disabled={talk.working !== null || draft.trim().length === 0}
            onClick={send}
          >
            Comment
          </button>
        </div>
      </div>
    </section>
  );
}

/// One entry: a review's verdict, a comment, or a thread, on a line or on
/// the pull request.
///
/// A resolved thread starts shut, showing where it was and who started it:
/// it was settled, and a long review is mostly settled threads.
function Entry({
  thread: t,
  talk,
  onQuote,
  onShow,
}: {
  thread: PullThread;
  talk: Talk;
  /// Only where there is a composer to quote into.
  onQuote?: (body: string) => void;
  /// Only where the file is not already what is shown.
  onShow?: (path: string, line: number | null) => void;
}) {
  const [open, setOpen] = useState(!t.resolved);
  const [replying, setReplying] = useState(false);
  const [draft, setDraft] = useState("");
  // Resolved from here, it folds away as it would have on opening; opened
  // again, it opens.
  useEffect(() => setOpen(!t.resolved), [t.resolved]);

  if (!isThread(t)) {
    // A review's verdict, with what was written with it, or a comment.
    return (
      <li className={t.verdict ? "pull-verdict-entry" : undefined}>
        {t.comments.length === 0 ? (
          <div className="comment-head">
            {t.author ? <Who person={t.author} /> : <Nobody>Someone</Nobody>}
            {t.verdict && <VerdictWord verdict={t.verdict} />}
            <span className="comment-when" title={t.at ?? undefined}>
              {ago(t.at)}
            </span>
          </div>
        ) : (
          t.comments.map((c, i) => (
            <Said key={c.id || i} comment={c} verdict={t.verdict} talk={talk} onQuote={onQuote} />
          ))
        )}
      </li>
    );
  }

  // A thread on the pull request rather than a line has nothing to say
  // over it until it is resolved, when it folds like the rest.
  const head = t.path != null || t.resolved;
  const shown = !head || open;
  const sendReply = () =>
    void talk.reply(t.id, draft).then((ok) => ok && (setDraft(""), setReplying(false)));
  const resolving = t.resolve !== null && talk.working === t.resolve;

  return (
    <li className={`pull-thread${t.resolved ? " resolved" : ""}`}>
      {head && (
        <div className="pull-thread-top">
          <button className="pull-thread-head" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
            {t.path != null ? (
              <code className="pull-thread-at" title={t.path}>
                {bare(t.path)}
                {t.line != null && `:${t.line}`}
              </code>
            ) : (
              <span className="pull-thread-at">On the pull request</span>
            )}
            {t.resolved && <span className="tag">resolved</span>}
            {t.outdated && <span className="tag">outdated</span>}
            {!open && t.comments[0]?.author && (
              <span className="hint">
                {t.comments[0].author.name}
                {t.comments.length > 1 && ` and ${t.comments.length - 1} more`}
              </span>
            )}
          </button>
          {t.path != null && onShow && (
            <button
              className="quiet-icon"
              title="Show It in the File"
              onClick={() => onShow(t.path!, t.line)}
            >
              <Diff aria-label="Show in the file" />
            </button>
          )}
        </div>
      )}
      {shown && t.comments.map((c, i) => <Said key={c.id || i} comment={c} talk={talk} />)}
      {shown && !replying && (t.can_reply || t.resolve !== null) && (
        <div className="pull-thread-actions">
          {t.can_reply && (
            <button className="pull-reply" onClick={() => setReplying(true)}>
              Reply
            </button>
          )}
          {t.resolve !== null && (
            <button
              className="pull-reply"
              disabled={talk.working !== null}
              onClick={() => void talk.resolve(t.resolve!, !t.resolved)}
            >
              {resolving ? "…" : t.resolved ? "Reopen" : "Resolve"}
            </button>
          )}
        </div>
      )}
      {shown && replying && (
        <div
          className="comment-compose"
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && draft.trim() && !talk.working) {
              e.preventDefault();
              sendReply();
            }
          }}
        >
          <MarkdownBox
            rows={2}
            autoFocus
            placeholder="Reply, in Markdown. Ctrl+Enter sends it."
            value={{ text: draft, lost: [] }}
            onChange={setDraft}
          />
          <div className="comment-compose-actions">
            <button className="quiet" onClick={() => setReplying(false)}>
              Cancel
            </button>
            {t.resolve !== null && !t.resolved && (
              <button
                className="quiet"
                disabled={talk.working !== null || draft.trim().length === 0}
                title="Reply, then mark the thread resolved"
                onClick={() =>
                  void talk
                    .reply(t.id, draft)
                    .then((ok) => ok && talk.resolve(t.resolve!, true))
                    .then((ok) => ok && (setDraft(""), setReplying(false)))
                }
              >
                Reply and Resolve
              </button>
            )}
            <button
              className="go"
              disabled={talk.working !== null || draft.trim().length === 0}
              onClick={sendReply}
            >
              Reply
            </button>
          </div>
        </div>
      )}
    </li>
  );
}

/// One comment: who and when, what they said, and for your own, rewriting
/// or deleting it in place.
function Said({
  comment: c,
  verdict,
  talk,
  onQuote,
}: {
  comment: PullComment;
  /// The review this was said with.
  verdict?: PullVerdict | null;
  talk: Talk;
  onQuote?: (body: string) => void;
}) {
  const [rewriting, setRewriting] = useState<string | null>(null);
  const busy = talk.working !== null;
  const tools = rewriting === null && (onQuote || c.written !== null || c.deletable);

  return (
    <div className={`pull-comment${c.author?.me ? " mine" : ""}`}>
      <div className="comment-head">
        {c.author ? <Who person={c.author} /> : <Nobody>Someone</Nobody>}
        {verdict && <VerdictWord verdict={verdict} />}
        <span className="comment-when" title={c.created ?? undefined}>
          {talk.working === c.id ? "…" : ago(c.created)}
          {c.edited && <span title={`Edited ${c.edited}`}> · edited</span>}
        </span>
        {tools && (
          <span className="comment-tools">
            {onQuote && (
              <button
                className="quiet-icon"
                title="Quote It in a Comment"
                onClick={() => onQuote(c.body)}
              >
                <Quote aria-label="Quote" />
              </button>
            )}
            {c.written !== null && (
              <button
                className="quiet-icon"
                title="Edit Your Comment"
                disabled={busy}
                onClick={() => setRewriting(c.written)}
              >
                <Edit aria-label="Edit" />
              </button>
            )}
            {c.deletable && (
              <button
                className="quiet-icon danger"
                title="Delete Your Comment"
                disabled={busy}
                onClick={() => talk.remove(c)}
              >
                <Forget aria-label="Delete" />
              </button>
            )}
          </span>
        )}
      </div>
      {rewriting !== null ? (
        <div className="comment-compose">
          <MarkdownBox
            rows={4}
            autoFocus
            value={{ text: rewriting, lost: [] }}
            onChange={setRewriting}
          />
          <div className="comment-compose-actions">
            <button className="quiet" disabled={busy} onClick={() => setRewriting(null)}>
              Cancel
            </button>
            <button
              className="go"
              disabled={busy || rewriting.trim().length === 0}
              onClick={() =>
                void talk.edit(c.id, rewriting).then((ok) => ok && setRewriting(null))
              }
            >
              Save
            </button>
          </div>
        </div>
      ) : (
        <Markdown text={c.body} forge={talk.tracker} />
      )}
    </div>
  );
}

// ------------------------------------------------------------------- files

/// The files each pull request changes, as last read: drawn at once when it
/// is opened again, and read again behind that.
const filesSeen = new Remembered<PullFiles>(20);
/// Which pull request a list of files is remembered as.
const filesKey = (pull: Pick<Pull, "tracker" | "repo" | "id">) => [pull.tracker, pull.repo, pull.id].join("\n");
/// Each file's two sides, by the commits they were read at, which never
/// change: a file read once is not read again.
const sidesSeen = new Remembered<FileDiff>(200);
const sidesKey = (files: PullFiles, file: PullFile) => [files.repo, files.base, files.head, file.path].join("\n");

/// The files it changes: a tree of them on the left, and on the right every
/// file's diff, one after another in one scroll, with the threads and the
/// review's drafts at their lines. Over the first file, the review as a
/// whole, when there is one: what it says, its verdict and publishing it, and
/// the drafts that are about no line.
///
/// Read when the tab is first opened rather than with the pull request: the
/// list is a request of its own, and most of the time it is not looked at.
/// Each file's two sides are read as it comes near enough to be scrolled to,
/// and kept once read, so a pull request of forty files costs forty reads
/// only when all forty are looked at.
function Files({
  pull,
  detail,
  focus,
  talk,
  drafts,
  onPublished,
  onLineComment,
}: {
  pull: Pull;
  /// For the threads on each file; null until the pull request is read.
  detail: PullDetail | null;
  /// A file to open, from a thread in the conversation.
  focus: { path: string; line: number | null } | null;
  talk: Talk;
  /// A review session's drafts, drawn at their lines.
  drafts: Drafts;
  onPublished: () => void;
  onLineComment: (body: string, on: PullLine) => Promise<boolean>;
}) {
  const seenAs = filesKey(pull);
  const [files, setFiles] = useState<PullFiles | null>(() => filesSeen.get(seenAs) ?? null);
  const [error, setError] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  /// The file at the top of the scroll, which the tree marks.
  const [current, setCurrent] = useState<string | null>(null);
  /// A file, and a line in it, to bring into view. `n` makes asking for the
  /// same one twice a second ask.
  const [jump, setJump] = useState<{ path: string; line: number | null; n: number } | null>(null);

  useEffect(() => {
    let live = true;
    api.pullFiles(pull.tracker, pull.repo, pull.id).then(
      (f) => {
        filesSeen.set(seenAs, f);
        // The same commits are the same files: nothing to draw again.
        if (live) setFiles((had) => (had && had.head === f.head && had.base === f.base ? had : f));
      },
      (e) => live && setError(messageOf(e)),
    );
    return () => {
      live = false;
    };
  }, [pull.tracker, pull.repo, pull.id, seenAs]);

  useEffect(() => {
    if (focus) setJump({ path: bare(focus.path), line: focus.line, n: Date.now() });
  }, [focus]);

  const threadsOn = (path: string) =>
    detail?.conversation.filter((t) => t.path != null && bare(t.path) === bare(path)) ?? [];
  const draftsOn = (path: string) =>
    drafts.review?.drafts.filter((x) => x.path != null && x.path === bare(path) && x.state !== "published") ?? [];

  if (error && !files) return <p className="error pull-files-alone">{error}</p>;
  if (!files) {
    return (
      <div className="pull-files-alone">
        <Waiting />
      </div>
    );
  }
  if (files.files.length === 0) {
    return (
      <div className="pull-files-alone">
        <Empty icon={PullRequest} note="It changes no files" />
      </div>
    );
  }

  return (
    <div className="pull-files-view">
      <aside className="pull-file-tree" aria-label="Its files">
        <PullFileTree
          files={files.files}
          current={current}
          talk={(path) => threadsOn(path).filter((t) => !t.resolved).length}
          filed={(path) => draftsOn(path).filter((x) => x.state === "draft").length}
          onOpen={(path) => setJump({ path: bare(path), line: null, n: Date.now() })}
        />
      </aside>
      <div className="pull-diffs" ref={scroller}>
        {detail && <ReviewBar pull={pull} detail={detail} drafts={drafts} onPublished={onPublished} />}
        <WholeDrafts pull={pull} drafts={drafts} />
        {files.truncated && (
          <p className="hint">The forge lists only the first {files.files.length}; the rest are on its page.</p>
        )}
        {files.files.map((f, i) => (
          <FileSection
            key={`${f.path}:${i}`}
            tracker={pull.tracker}
            files={files}
            file={f}
            threads={threadsOn(f.path)}
            fileDrafts={draftsOn(f.path)}
            drafts={drafts}
            talk={talk}
            scroller={scroller}
            jump={jump && jump.path === bare(f.path) ? jump : null}
            onTop={() => setCurrent(bare(f.path))}
            onLineComment={onLineComment}
          />
        ))}
      </div>
    </div>
  );
}

/// A path's folders, folded where a folder holds only one other, as the git
/// pane draws its changes.
type FileNode = { name: string; path: string; children: FileNode[]; file?: PullFile };

function fileTree(files: PullFile[]): FileNode[] {
  const root: FileNode = { name: "", path: "", children: [] };
  for (const file of files) {
    const parts = bare(file.path).split("/");
    let at = root;
    parts.forEach((part, i) => {
      const path = parts.slice(0, i + 1).join("/");
      if (i === parts.length - 1) {
        at.children.push({ name: part, path, children: [], file });
        return;
      }
      let dir = at.children.find((c) => !c.file && c.name === part);
      if (!dir) {
        dir = { name: part, path, children: [] };
        at.children.push(dir);
      }
      at = dir;
    });
  }
  const fold = (n: FileNode): FileNode => {
    let node = n;
    while (!node.file && node.children.length === 1 && !node.children[0]!.file) {
      const only = node.children[0]!;
      node = { ...only, name: `${node.name}/${only.name}` };
    }
    return { ...node, children: node.children.map(fold) };
  };
  return fold(root).children;
}

/// The files as a tree, in the order the forge lists them, each with how it
/// changed and how many open threads and kept drafts are on it.
function PullFileTree({
  files,
  current,
  talk,
  filed,
  onOpen,
}: {
  files: PullFile[];
  current: string | null;
  talk: (path: string) => number;
  filed: (path: string) => number;
  onOpen: (path: string) => void;
}) {
  const nodes = useMemo(() => fileTree(files), [files]);
  const [closed, setClosed] = useState<Set<string>>(new Set());
  const row = (n: FileNode, depth: number): React.ReactNode => {
    const open = !closed.has(n.path);
    const f = n.file;
    const threads = f ? talk(f.path) : 0;
    const kept = f ? filed(f.path) : 0;
    return (
      <div key={n.path}>
        <button
          className={`pull-tree-row${f ? ` ${f.change}` : " dir"}${f && current === bare(f.path) ? " on" : ""}`}
          style={{ paddingLeft: depth * 12 + 6 }}
          title={f?.old_path ? `${f.old_path} → ${f.path}` : n.path}
          onClick={() =>
            f
              ? onOpen(f.path)
              : setClosed((s) => {
                  const next = new Set(s);
                  next.has(n.path) ? next.delete(n.path) : next.add(n.path);
                  return next;
                })
          }
        >
          <span className="twist">{!f && <Chevron open={open} />}</span>
          {f ? <FileIcon name={n.name} /> : <Folder name={n.name.split("/").pop()!} open={open} />}
          <span className="label">{n.name}</span>
          {kept > 0 && <span className="pull-file-drafts">{kept}</span>}
          {threads > 0 && (
            <span className="pull-file-talk open">
              <Comments aria-hidden />
              {threads}
            </span>
          )}
          {f && f.additions != null && f.deletions != null && (
            <span className="pull-size">
              <span className="added">+{f.additions}</span> <span className="removed">−{f.deletions}</span>
            </span>
          )}
        </button>
        {!f && open && n.children.map((c) => row(c, depth + 1))}
      </div>
    );
  };
  return <div className="pull-tree">{nodes.map((n) => row(n, 0))}</div>;
}

/// One file in the scroll of them: its head, and its diff once it has come
/// near enough to be read. Folds shut from its head.
function FileSection({
  tracker,
  files,
  file,
  threads,
  fileDrafts,
  drafts,
  talk,
  scroller,
  jump,
  onTop,
  onLineComment,
}: {
  tracker: string;
  files: PullFiles;
  file: PullFile;
  threads: PullThread[];
  fileDrafts: ReviewDraft[];
  drafts: Drafts;
  talk: Talk;
  scroller: React.RefObject<HTMLDivElement | null>;
  jump: { path: string; line: number | null; n: number } | null;
  onTop: () => void;
  onLineComment: (body: string, on: PullLine) => Promise<boolean>;
}) {
  const section = useRef<HTMLElement>(null);
  const [near, setNear] = useState(false);
  const [shut, setShut] = useState(false);

  // Read once it is within a screen or two of being seen, and kept.
  useEffect(() => {
    const el = section.current;
    if (!el || near) return;
    const seen = new IntersectionObserver((e) => e.some((x) => x.isIntersecting) && setNear(true), {
      root: scroller.current,
      rootMargin: "1200px 0px",
    });
    seen.observe(el);
    return () => seen.disconnect();
  }, [near, scroller]);

  // The file at the top of the scroll, for the tree.
  useEffect(() => {
    const el = section.current;
    if (!el) return;
    const top = new IntersectionObserver((e) => e.some((x) => x.isIntersecting) && onTop(), {
      root: scroller.current,
      rootMargin: "0px 0px -85% 0px",
    });
    top.observe(el);
    return () => top.disconnect();
    // `onTop` is a new function every render and says the same thing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scroller]);

  useEffect(() => {
    if (!jump) return;
    setNear(true);
    setShut(false);
    if (jump.line == null) section.current?.scrollIntoView({ block: "start" });
  }, [jump]);

  const estimate = Math.min(4000, ((file.additions ?? 10) + (file.deletions ?? 0)) * 19 + 120);
  const unresolved = threads.filter((t) => !t.resolved).length;
  const kept = fileDrafts.filter((x) => x.state === "draft").length;

  return (
    <section ref={section} className="pull-file-section">
      <header className="pull-file-head">
        <button className="quiet-icon" title={shut ? "Show It" : "Fold It"} onClick={() => setShut((s) => !s)}>
          <Chevron open={!shut} />
        </button>
        <span className={`pull-file-change ${file.change}`} aria-label={file.change}>
          {file.change[0]!.toUpperCase()}
        </span>
        <code className="pull-file-path" title={file.path}>
          {file.old_path ? `${bare(file.old_path)} → ` : ""}
          {bare(file.path)}
        </code>
        {kept > 0 && (
          <span className="pull-file-drafts">
            {kept} {kept === 1 ? "draft" : "drafts"}
          </span>
        )}
        {unresolved > 0 && (
          <span className="pull-file-talk open">
            <Comments aria-hidden />
            {unresolved}
          </span>
        )}
        {file.additions != null && file.deletions != null && (
          <span className="pull-size">
            <span className="added">+{file.additions}</span> <span className="removed">−{file.deletions}</span>
          </span>
        )}
      </header>
      {!shut &&
        (near ? (
          <FileSides
            tracker={tracker}
            files={files}
            file={file}
            threads={threads}
            line={jump?.line ?? null}
            jumpAt={jump?.n ?? 0}
            talk={talk}
            drafts={drafts}
            fileDrafts={fileDrafts}
            onLineComment={onLineComment}
          />
        ) : (
          <div className="pull-file-waiting" style={{ height: estimate }} />
        ))}
    </section>
  );
}

/// A line number in either margin, which is what is clicked to comment on a
/// line: a click in the text is for selecting it.
const GUTTER = new Set([
  monaco.editor.MouseTargetType.GUTTER_LINE_NUMBERS,
  monaco.editor.MouseTargetType.GUTTER_GLYPH_MARGIN,
  monaco.editor.MouseTargetType.GUTTER_LINE_DECORATIONS,
]);

function FileSides({
  tracker,
  files,
  file,
  threads,
  line,
  jumpAt,
  talk,
  drafts,
  fileDrafts,
  onLineComment,
}: {
  tracker: string;
  files: PullFiles;
  file: PullFile;
  threads: PullThread[];
  /// One to scroll to once it is shown, and when it was asked for.
  line: number | null;
  jumpAt: number;
  talk: Talk;
  drafts: Drafts;
  /// The review's drafts on this file.
  fileDrafts: ReviewDraft[];
  onLineComment: (body: string, on: PullLine) => Promise<boolean>;
}) {
  const [sides, setSides] = useState<FileDiff | null>(() => sidesSeen.get(sidesKey(files, file)) ?? null);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState<monaco.editor.ICodeEditor | null>(null);
  // The side as it was, for a draft on a line the pull request removes.
  const [was, setWas] = useState<monaco.editor.ICodeEditor | null>(null);
  const [writing, setWriting] = useState<{ line: number; old: boolean; excerpt: string } | null>(
    null,
  );
  const [draft, setDraft] = useState("");
  const host = useRef<HTMLDivElement>(null);
  const compose = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const key = sidesKey(files, file);
    if (sidesSeen.get(key)) return;
    let live = true;
    api.pullFile(tracker, files, file).then(
      (s) => {
        sidesSeen.set(key, s);
        if (live) setSides(s);
      },
      (e) => live && setError(messageOf(e)),
    );
    return () => {
      live = false;
    };
  }, [tracker, files, file]);

  // A draft can be on a line the pull request does not change, which folding
  // the unchanged stretches would hide; a file the review talks about is
  // shown whole.
  const unfold = fileDrafts.some((x) => x.line != null);

  useEffect(() => {
    const element = host.current;
    if (!element || !sides || sides.binary) return;
    const shown = showSides(element, sides, file.path, {
      // Two columns when the panel is wide enough for them, and Monaco's one
      // column of removed-then-added lines when it is not.
      useInlineViewWhenSpaceIsLimited: true,
      // A review reads the changes. Unchanged stretches fold away, and open
      // when clicked.
      hideUnchangedRegions: { enabled: !unfold },
      // Where a thread's mark is drawn, and a wider place to click to start
      // one than the line numbers alone.
      glyphMargin: true,
      // As tall as what it shows, in a scroll of every file: the wheel is
      // the page's, not the editor's.
      scrollbar: { vertical: "hidden", handleMouseWheel: false, alwaysConsumeMouseWheel: false },
    });
    // Its height follows its content: the lines, the folds opened and shut,
    // and the drafts drawn between the lines.
    const editors = [shown.now, shown.was].filter((x): x is monaco.editor.ICodeEditor => x !== null);
    const fit = () => {
      const h = Math.max(...editors.map((x) => x.getContentHeight()));
      const px = `${Math.ceil(h) + 2}px`;
      if (element.style.height !== px) element.style.height = px;
    };
    const sizes = editors.map((x) => x.onDidContentSizeChange(fit));
    fit();
    const clicks = (
      [
        [shown.now, false],
        [shown.was, true],
      ] as const
    ).flatMap(([editor, old]) =>
      editor
        ? [
            editor.onMouseDown((e) => {
              const at = e.target.position?.lineNumber;
              const model = editor.getModel();
              if (!at || !model || !GUTTER.has(e.target.type)) return;
              setWriting({ line: at, old, excerpt: model.getLineContent(at) });
            }),
          ]
        : [],
    );
    setNow(shown.now ?? shown.was);
    setWas(shown.now ? shown.was : null);
    return () => {
      clicks.forEach((c) => c.dispose());
      sizes.forEach((c) => c.dispose());
      setNow(null);
      setWas(null);
      shown.dispose();
    };
  }, [sides, file.path, unfold]);

  // The threads, in the margin of the side they are counted on: the file as
  // it is now, which is where both forges put a thread unless it is on a
  // line the pull request removes.
  useEffect(() => {
    if (!now) return;
    const marked = threads.filter((t) => t.line != null && t.line > 0);
    const collection = now.createDecorationsCollection(
      marked.map((t) => ({
        range: new monaco.Range(t.line!, 1, t.line!, 1),
        options: {
          isWholeLine: true,
          className: t.resolved ? undefined : "commented-line",
          glyphMarginClassName: "commented-glyph",
          glyphMarginHoverMessage: {
            value: t.comments.map((c) => `**${c.author?.name ?? "Someone"}**: ${c.body}`).join("\n\n"),
          },
        },
      })),
    );
    return () => collection.clear();
  }, [now, threads]);

  // A draft's lines, marked in the margin as a thread's are.
  useEffect(() => {
    if (!now) return;
    const collection = now.createDecorationsCollection(
      fileDrafts
        .filter((x) => x.line != null && x.side === "new" && x.state === "draft")
        .map((x) => ({
          range: new monaco.Range(x.line!, 1, x.end_line ?? x.line!, 1),
          options: { isWholeLine: true, className: `drafted-line ${x.severity}`, glyphMarginClassName: `drafted-glyph ${x.severity}` },
        })),
    );
    return () => collection.clear();
  }, [now, fileDrafts]);

  // The page scrolls, not the editor: to the line, a little below the top.
  useEffect(() => {
    const element = host.current;
    const scroll = element?.closest(".pull-diffs");
    if (!now || !line || !element || !scroll) return;
    const at = now.getTopForLineNumber(line);
    const offset = element.getBoundingClientRect().top - scroll.getBoundingClientRect().top;
    scroll.scrollTo({ top: scroll.scrollTop + offset + at - 120 });
  }, [now, line, jumpAt]);

  // Under an editor as tall as the panel, so brought up to be seen.
  useEffect(() => {
    if (writing) compose.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [writing]);

  /// The line being written about, as a draft of your own in the review
  /// rather than a comment straight onto the pull request.
  const keep = () => {
    if (!writing) return;
    void drafts
      .change({ do: "add", path: bare(file.path), line: writing.line, side: writing.old ? "old" : "new", body: draft })
      .then((ok) => ok && (setWriting(null), setDraft("")));
  };

  const send = () => {
    if (!writing) return;
    void onLineComment(draft, { path: file.path, line: writing.line, old: writing.old }).then(
      (ok) => ok && (setWriting(null), setDraft("")),
    );
  };

  if (error) return <p className="error">{error}</p>;
  if (!sides) return <Waiting />;
  if (sides.binary) {
    return <Empty icon={NotText} note="Binary, or too large to show here; it is on the forge's page" />;
  }
  return (
    <>
      <div className="monaco pull-monaco" ref={host} />
      {now && fileDrafts.length > 0 && (
        <DraftZones
          editor={now}
          drafts={fileDrafts.filter((x) => x.side === "new" || !was)}
          forge={tracker}
          working={drafts.working}
          change={drafts.change}
        />
      )}
      {was && fileDrafts.some((x) => x.side === "old") && (
        <DraftZones
          editor={was}
          drafts={fileDrafts.filter((x) => x.side === "old")}
          forge={tracker}
          working={drafts.working}
          change={drafts.change}
        />
      )}
      {writing && (
        <div
          ref={compose}
          className="comment-compose pull-line-compose"
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && draft.trim() && !talk.working) {
              e.preventDefault();
              send();
            }
            if (e.key === "Escape") {
              e.preventDefault();
              setWriting(null);
            }
          }}
        >
          <p className="pull-line-at">
            <span className="hint">
              Line {writing.line}
              {writing.old && " as it was"}
            </span>
            <code>{writing.excerpt.trim()}</code>
          </p>
          <MarkdownBox
            rows={3}
            autoFocus
            placeholder="Comment on this line, in Markdown. Ctrl+Enter sends it."
            value={{ text: draft, lost: [] }}
            onChange={setDraft}
          />
          <div className="comment-compose-actions">
            <button className="quiet" onClick={() => setWriting(null)}>
              Cancel
            </button>
            {drafts.review && (
              <button
                className="quiet"
                disabled={drafts.working !== null || draft.trim().length === 0}
                title="Kept with the review's drafts, and published with them"
                onClick={keep}
              >
                {drafts.working === "add" ? "…" : "Add to the Review"}
              </button>
            )}
            <button
              className="go"
              disabled={talk.working !== null || draft.trim().length === 0}
              onClick={send}
            >
              {talk.working === "line" ? "…" : "Comment"}
            </button>
          </div>
        </div>
      )}
      {threads.length > 0 && (
        <ol className="ticket-comments-list pull-conversation pull-file-threads">
          {[...threads]
            .sort((a, b) => (a.line ?? 0) - (b.line ?? 0))
            .map((t, i) => (
              <Entry key={`${t.id}:${t.at}:${i}`} thread={t} talk={talk} />
            ))}
        </ol>
      )}
    </>
  );
}
