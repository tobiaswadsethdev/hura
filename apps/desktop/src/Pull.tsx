// One pull request, read in full and reviewed, in the middle of the window.
//
// Laid out as GitHub's new pull request page lays one out, in this window's
// own parts: a bar along the top naming it, with where its merge stands and
// your review; a large title, its state, whose it is and which branch goes
// where; then Overview, Commits, Checks and Files Changed. The overview is a
// summary of whether it can merge (its checks, its comments, its approvals,
// each opening to the detail), the description, and the conversation, newest
// first, filtered to what is unresolved or yours when that is what is wanted.
// Beside it, the worktree on it and the people on it.
//
// It also does what a reviewer does without the forge's page: comment on it
// or on a line of a file, reply to a thread and resolve it, rewrite or delete
// what you said, approve, ask for changes, and merge it, now or once it can
// (GitHub's auto-merge, Azure DevOps' auto-complete). And what only hura
// does: start a worktree on its branch, to carry on with it or to review it,
// and send what its reviewers said to the agent working on it.
//
// One scroll for the whole page, as on the web: the title and the tabs go up
// out of the way while the files are read, and each tab keeps its place.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import * as monaco from "monaco-editor/editor/editor.api";

import { api, messageOf } from "./api";
import { Avatar, PeopleFrom } from "./Avatar";
import { Remembered } from "./cache";
import { useConfirm } from "./Confirm";
import type { MenuItem } from "./ContextMenu";
import { ChatPane } from "./panes/Chat";
import { type Drafts, DraftZones, ReviewBar, useDrafts, visible, WholeDrafts } from "./Drafts";
import { Empty, Waiting } from "./Empty";
import { FileIcon, Folder } from "./fileIcons";
import type { FileDiff } from "./gen/FileDiff";
import type { Project } from "./gen/Project";
import type { PullCheck } from "./gen/PullCheck";
import type { PullCheckRun } from "./gen/PullCheckRun";
import type { PullCommit } from "./gen/PullCommit";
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
  Blocked,
  Chevron,
  Close,
  Commit,
  Comments,
  Diff,
  Disclosure,
  Earlier,
  Edit,
  Elsewhere,
  Failing,
  Checklist,
  Chosen,
  FilterList,
  Forget,
  JumpTo,
  Later,
  Minus,
  NotText,
  Overview,
  Passing,
  Pending,
  PullClosed,
  PullDraft,
  PullMerged,
  PullRequest,
  Quote,
  Refresh,
  Review,
  Send,
  SidebarToggle,
  Start,
  StateDot,
} from "./icons";
import { samePull } from "./Inbox";
import { pullName } from "./inboxNotify";
import { onLook } from "./look";
import { Markdown } from "./Markdown";
import { openExternal } from "./open";
import {
  Bar,
  BranchChip,
  Composer,
  CopyButton,
  DiffStat,
  OrderButton,
  Segmented,
  SideSection,
  SplitButton,
  Steady,
  useOrder,
} from "./Page";
import { GUTTER, PickedButton } from "./panes/Picked";
import { showSides } from "./panes/sides";
import { ago, Nobody, when, Who } from "./Ticket";
import { MarkdownBox } from "./TicketEdit";

/// How a worktree on it starts: to work on it, to review it in the form, or
/// to review it in the background without leaving what you are doing.
export type PullStart = "work" | "review" | "background";

type Tab = "overview" | "commits" | "checks" | "files" | "agent";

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

/// Whether you said anything in it.
const isMine = (t: PullThread) => t.author?.me === true || t.comments.some((c) => c.author?.me);

/// The verdicts that let it merge, and the ones that hold it back.
const APPROVING: PullVerdict[] = ["approved", "suggestions"];
const HOLDING: PullVerdict[] = ["changes-requested", "waiting", "rejected"];

export function PullPanel({
  server,
  pull,
  projects,
  session,
  onStart,
  onSelect,
  onClose,
  onChanged,
  stack = null,
  onShowPull,
  sidebarOpen = true,
  onSidebar,
}: {
  /// The stack it is in, from the bottom up as the list draws it, when it is
  /// in one: see `stacks.ts`.
  stack?: { pull: Pull; depth: number }[] | null;
  /// Another pull request, from its stack.
  onShowPull?: (pull: Pull) => void;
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
  /// Its commits, oldest first; null until read, and where they could not be.
  const [commits, setCommits] = useState<PullCommit[] | null>(null);
  const [commitsError, setCommitsError] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("overview");
  // Once opened, the files stay drawn under the other tabs, editors and
  // all, so coming back to them is not reading them again.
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
  /// The commits the files tab is narrowed to; null for all of them.
  const [span, setSpan] = useState<Span | null>(null);
  const [where, setWhere] = useState(projects[0]?.name ?? "");
  /// Which of the conversation is shown, and which way round.
  const [filter, setFilter] = useState<Filter>("all");
  const [order, setOrder] = useOrder("pull", "newest");
  // What the review session on it has filed, when the worktree on it is one.
  const drafts = useDrafts(server, session?.name ?? null);
  const kept = drafts.review?.drafts.filter((x) => x.state === "draft").length ?? null;
  const project = projects.find((p) => p.name === where) ?? projects[0];
  const panel = useRef<HTMLElement>(null);
  /// The page's one scroll, and where each tab was left in it.
  const body = useRef<HTMLDivElement>(null);
  const scrolls = useRef<Partial<Record<Tab, number>>>({});
  const commentsAt = useRef<HTMLElement>(null);

  // Focused on opening, so Escape closes this rather than the screen behind.
  useEffect(() => panel.current?.focus({ preventScroll: true }), []);

  const read = useCallback(() => {
    let live = true;
    setError(null);
    api.pull(pull.tracker, pull.repo, pull.id).then(
      (d) => live && setDetail(d),
      (e) => live && setError(messageOf(e)),
    );
    api.pullCommits(pull.tracker, pull.repo, pull.id).then(
      (c) => {
        if (!live) return;
        setCommits(c);
        setCommitsError(null);
      },
      (e) => live && setCommitsError(messageOf(e)),
    );
    return () => {
      live = false;
    };
  }, [pull.tracker, pull.repo, pull.id]);

  useEffect(() => {
    setDetail(null);
    setCommits(null);
    return read();
  }, [read]);

  // How many files it changes. GitHub says so with the pull request and
  // Azure DevOps does not, so there the list is read now rather than when
  // the tab is first opened, which then has it at once.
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

  /// Another tab, where it was left, or at its top the first time.
  const show = (next: Tab) => {
    if (body.current) scrolls.current[tab] = body.current.scrollTop;
    setTab(next);
  };
  useLayoutEffect(() => {
    const el = body.current;
    if (!el) return;
    el.scrollTop = Math.min(scrolls.current[tab] ?? 0, el.scrollHeight);
  }, [tab]);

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
  const state = d?.state ?? "open";
  const draft = d?.draft ?? pull.draft;
  const fork = d?.fork ?? pull.fork;
  const title = d?.title ?? pull.title;
  const ready = d ? readiness(d) : null;
  // What it is stacked on, and where the stack's bottom merges to.
  const base = d?.base ?? pull.base;
  const stackedOn = stack?.find((r) => r.pull.branch === base && !samePull(r.pull, pull))?.pull ?? null;
  const comment = (text: string, thread: string | null) =>
    change(thread ?? "comment", () => api.pullComment(pull.tracker, pull.repo, pull.id, text, thread));
  const { ask, dialog } = useConfirm();
  const talk: Talk = {
    tracker: pull.tracker,
    working,
    reply: (thread, text) => comment(text, thread),
    edit: (id, text) => change(id, () => api.pullEditComment(pull.tracker, pull.repo, pull.id, id, text)),
    remove: (c) =>
      ask({
        title: "Delete this comment?",
        body: (
          <>
            Your comment on <code>{pullName(pull)}</code> goes from {forge}, for everybody. There is no undo.
          </>
        ),
        confirm: "Delete",
        onConfirm: () => void change(c.id, () => api.pullDeleteComment(pull.tracker, pull.repo, pull.id, c.id)),
      }),
    resolve: (thread, resolved) => change(thread, () => api.pullResolve(pull.tracker, pull.id, thread, resolved)),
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
  const canStart = !reviewing && !session && !fork && state === "open" && projects.length > 0 && !!project;

  /// The conversation, from the summary's Comments: what is still open, when
  /// there is anything.
  const showComments = (unresolved: boolean) => {
    if (unresolved) setFilter("unresolved");
    requestAnimationFrame(() => commentsAt.current?.scrollIntoView({ block: "start", behavior: "smooth" }));
  };
  /// One thread, from the summary's list: on a line, that line in the files;
  /// on the pull request, the thread in the conversation, with every thread
  /// shown so a resolved one is there to scroll to.
  const showThread = (t: PullThread) => {
    if (t.path != null) {
      setSpan(null);
      setFocus({ path: t.path, line: t.line });
      show("files");
      return;
    }
    setFilter("all");
    requestAnimationFrame(() =>
      commentsAt.current
        ?.querySelector(`[data-thread="${CSS.escape(t.id)}"]`)
        ?.scrollIntoView({ block: "center", behavior: "smooth" }),
    );
  };

  const merge = (how: PullMerge, deleteBranch: boolean) => {
    if (!d) return;
    const below = d.merging?.stack ?? [];
    // GitHub merges a stack into its base, whatever this one is opened onto.
    const into = below.length > 0 ? (stack?.[0]?.pull.base ?? null) : d.base;
    ask({
      title: `${d.kind === "azure-dev-ops" ? "Complete" : "Merge"} ${pullName(pull)}?`,
      body: (
        <>
          {mergeWords(d.kind).method(how)}: <code>{d.branch}</code> into {into ? <code>{into}</code> : "its stack's base"}
          {d.merging?.head && (
            <>
              {" "}
              at <code>{d.merging.head.slice(0, 7)}</code>
            </>
          )}
          {deleteBranch && d.merging?.deletes_branch == null && ", and the branch deleted"}.
          {below.length > 0 && ` GitHub merges ${below.map((n) => `#${n}`).join(", ")} below it in the stack too.`} If anything was pushed
          since this was read, it is refused.
        </>
      ),
      confirm: d.kind === "azure-dev-ops" ? "Complete" : "Merge",
      onConfirm: () =>
        void change("merge", () =>
          api.pullMerge(pull.tracker, pull.repo, pull.id, how, d.merging?.head ?? null, deleteBranch, below),
        ),
    });
  };

  /// Starting a worktree on it, or going to the one there is: at the
  /// title's end, where GitHub has its Code button, which is the forge's
  /// own way of taking the branch somewhere to work on it.
  const startMenu = (): MenuItem[] => [
    {
      label: "Review It",
      icon: Review,
      hint: "reads it and reports back",
      run: () => project && onStart(project, pull, "review"),
    },
    {
      label: "Review in Background",
      icon: Review,
      hint: "drafts arrive in the files",
      run: () => project && onStart(project, pull, "background"),
    },
    ...(projects.length > 1
      ? ([
          "separator",
          { heading: "Start in" },
          ...projects.map((p) => ({ label: p.name, checked: p.name === project?.name, run: () => setWhere(p.name) })),
        ] as MenuItem[])
      : []),
  ];
  const starts = reviewing ? (
    <button className="quiet" title="The review's conversation with its agent" onClick={() => show("agent")}>
      <StateDot state={reviewing.state} />
      Review
    </button>
  ) : session ? (
    <SplitButton
      label={
        <>
          <StateDot state={session.state} />
          <span className="split-button-name">{session.title ?? session.name}</span>
        </>
      }
      title={`Go to ${session.title ?? session.name}`}
      onClick={() => onSelect(session.name)}
      menuLabel="More for its worktree"
      menu={() => [
        {
          label: working === "tell" ? "Sending…" : "Send Comments to the Agent",
          icon: Send,
          disabled: working !== null || !server,
          run: () => void tell(session),
        },
      ]}
    />
  ) : canStart ? (
    <SplitButton
      tone="go"
      icon={Start}
      label="Work on It"
      title={`A worktree on its branch in ${project.name}, whose pushes update this pull request`}
      onClick={() => onStart(project, pull, "work")}
      menuLabel="Other ways to start"
      menu={startMenu}
    />
  ) : null;

  const tabs: [Tab, string, React.ComponentType<{ "aria-hidden"?: boolean }>, number | null][] = [
    ["overview", "Overview", Overview, null],
    ["commits", "Commits", Commit, commits?.length ?? null],
    ["checks", "Checks", Checklist, d ? d.checks.length : null],
    ["files", "Files Changed", Diff, fileCount],
  ];

  return (
    <PeopleFrom.Provider value={pull.tracker}>
      <section
        ref={panel}
        tabIndex={-1}
        className="screen pull-screen page-screen"
        data-find="page"
        aria-label={`${pullName(pull)} ${pull.title}`}
        onKeyDown={(e) => {
          if (e.key === "Escape" && !e.defaultPrevented) {
            e.preventDefault();
            onClose();
          }
        }}
      >
        {/* GitHub's bar that stays: what this is, your review of it, and the
            window's own tools. */}
        <header className="screen-head page-bar">
          {!sidebarOpen && (
            <button className="quiet-icon" title="Show the Sidebar" onClick={onSidebar}>
              <SidebarToggle aria-label="Show the Sidebar" />
            </button>
          )}
          <span className="page-bar-key">{d?.key ?? pull.key}</span>
          <span className="page-bar-title" title={title}>
            {title}
          </span>
          <CopyButton text={pull.url} title="Copy Its Link" />
          <span className="page-bar-tools">
            {d && d.offers.length > 0 && (
              <ReviewPopover
                detail={d}
                working={working !== null}
                onVote={(verdict, text) => change("vote", () => api.pullVote(pull.tracker, pull.repo, pull.id, verdict, text))}
              />
            )}
            <span className="page-bar-gap" />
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

        <div ref={body} className={`page-body pull-screen-body${tab === "agent" ? " agent" : ""}`} data-find-root>
          <div className="page-hero">
            <div className="page-title-row">
              <h1 className="page-title">
                {title} <span className="page-title-key">{d?.key ?? pull.key}</span>
              </h1>
              {starts && <span className="page-title-actions">{starts}</span>}
            </div>
            <div className="page-meta">
              <StatePill state={state} draft={draft} />
              {(d?.conflicts ?? pull.conflicts) && state === "open" && <span className="detail-chip bad">Conflicts</span>}
              <span className="page-meta-who">
                {d?.author ? <Who person={d.author} /> : <span className="who-name">{pull.author}</span>}
                <span className="hint">
                  {state === "merged" ? "merged" : "opened"}
                  {d?.created && ` ${ago(d.created)}`}
                </span>
              </span>
              <span className="page-branches">
                <BranchChip name={d?.base ?? pull.base} title="The branch it merges into" />
                <span className="page-branches-arrow" aria-label="from">
                  ←
                </span>
                <BranchChip name={d?.branch ?? pull.branch} title="Its branch" copyable />
              </span>
              {d?.additions != null && d.deletions != null && (
                <DiffStat additions={d.additions} deletions={d.deletions} files={fileCount} />
              )}
            </div>
          </div>

          <nav className="page-tabs" role="tablist" aria-label="What to read">
            <span className="page-tabs-inner">
              {tabs.map(([key, label, Icon, count]) => (
                <button
                  key={key}
                  role="tab"
                  aria-selected={tab === key}
                  className={tab === key ? "on" : undefined}
                  onClick={() => show(key)}
                >
                  <Icon aria-hidden />
                  <Steady text={label} />
                  {count != null && <span className="count">{count}</span>}
                  {key === "files" && kept != null && kept > 0 && (
                    <span className="count drafts" title="Drafts in the review, shown at their lines">
                      {kept} {kept === 1 ? "draft" : "drafts"}
                    </span>
                  )}
                </button>
              ))}
              {reviewing && (
                <button
                  role="tab"
                  aria-selected={tab === "agent"}
                  className={tab === "agent" ? "on" : undefined}
                  onClick={() => show("agent")}
                >
                  <StateDot state={reviewing.state} />
                  <Steady text="Review Agent" />
                </button>
              )}
            </span>
          </nav>

          {(error || failed || told || (d?.warnings.length ?? 0) > 0) && (
            <div className="page-notes">
              {error && <p className="error">{error}</p>}
              {failed && <p className="error">{failed}</p>}
              {told && <p className="hint">{told}</p>}
              {d?.warnings.map((w) => (
                <p key={w} className="warn">
                  {w}
                </p>
              ))}
            </div>
          )}

          {tab === "agent" && reviewing && server && (
            <div className="pull-agent">
              <ChatPane
                key={`${reviewing.name}:chat:agent`}
                server={server}
                name={reviewing.name}
                conv="agent"
                agent={reviewing.agent}
                nested
                usage={null}
                onPull={() => {}}
              />
            </div>
          )}
          {!d && !error && tab !== "files" && tab !== "agent" && tab !== "commits" && <Waiting size="page" />}

          {d && tab === "overview" && (
            <div className="page-wrap page-columns">
              <div className="page-main">
                <MergeCard
                  detail={d}
                  ready={ready!}
                  working={working}
                  onMerge={merge}
                  onAutoMerge={(how, deleteBranch) =>
                    change("merge", () => api.pullAutoMerge(pull.tracker, pull.repo, pull.id, how, deleteBranch))
                  }
                  onComments={showComments}
                  onThread={showThread}
                  stackedOn={stackedOn}
                  stackBase={stack?.[0]?.pull.base ?? null}
                  onShowPull={onShowPull}
                />
                <section className="page-card">
                  <header className="page-card-head">
                    {d.author ? <Who person={d.author} /> : <Nobody>Someone</Nobody>}
                    <span className="hint">wrote {d.created ? ago(d.created) : ""}</span>
                  </header>
                  <div className="page-card-body">
                    {d.body.trim() ? <Markdown text={d.body} forge={d.tracker} /> : <Nobody>No description</Nobody>}
                  </div>
                </section>
                <Conversation
                  anchor={commentsAt}
                  detail={d}
                  commits={filter === "all" ? (commits ?? []) : []}
                  forge={forge}
                  talk={talk}
                  filter={filter}
                  onFilter={setFilter}
                  order={order}
                  onOrder={setOrder}
                  onComment={(text) => comment(text, null)}
                  onShow={(path, line) => {
                    // A thread is on the whole pull request's lines.
                    setSpan(null);
                    setFocus({ path, line });
                    show("files");
                  }}
                />
              </div>
              <PullSide
                pull={pull}
                detail={d}
                session={session}
                reviewing={reviewing}
                fork={fork}
                projects={projects}
                stack={stack}
                onShowPull={onShowPull}
                working={working}
                canTell={!!server}
                onSelect={onSelect}
                onAgent={() => show("agent")}
                onTell={(s) => void tell(s)}
              />
            </div>
          )}

          {tab === "commits" && (
            <div className="page-wrap page-single">
              <CommitList
                commits={commits}
                error={commitsError}
                onOpen={(sha) => {
                  setSpan({ from: sha, to: sha });
                  show("files");
                }}
              />
            </div>
          )}

          {d && tab === "checks" && (
            <div className="page-wrap page-single">
              {d.checks.length === 0 ? (
                <Empty icon={Passing} note={d.kind === "azure-dev-ops" ? "No policy or status says anything" : "None ran"} />
              ) : (
                <section className="page-card">
                  <CheckGroups detail={d} />
                </section>
              )}
            </div>
          )}

          {(tab === "files" || filesOpened) && (
            <div className="pull-files-host" hidden={tab !== "files"}>
              <Files
                pull={pull}
                detail={d}
                commits={commits}
                span={span}
                onSpan={setSpan}
                focus={focus}
                talk={talk}
                drafts={drafts}
                scroller={body}
                onPublished={() => {
                  read();
                  onChanged?.();
                }}
                onLineComment={(text, on) => change("line", () => api.pullLineComment(pull.tracker, pull.repo, pull.id, text, on))}
              />
            </div>
          )}
        </div>
        {dialog}
      </section>
    </PeopleFrom.Provider>
  );
}

// ------------------------------------------------------------------- header

/// Where it stands, as the forges draw it: a filled pill with its mark.
function StatePill({ state, draft }: { state: PullDetail["state"]; draft: boolean }) {
  const shown = state === "open" && draft ? "draft" : state;
  const Mark = shown === "draft" ? PullDraft : shown === "merged" ? PullMerged : shown === "closed" ? PullClosed : PullRequest;
  return (
    <span className={`state-pill ${shown}`}>
      <Mark aria-hidden />
      {shown.charAt(0).toUpperCase() + shown.slice(1)}
    </span>
  );
}

const VERDICT: Record<PullVerdict, { said: string; tone: string; give: string; means: string }> = {
  approved: { said: "approved", tone: "ok", give: "Approve", means: "Your approval for it to merge." },
  suggestions: {
    said: "approved with suggestions",
    tone: "ok",
    give: "Approve with Suggestions",
    means: "Approve it, with things worth changing.",
  },
  "changes-requested": {
    said: "asked for changes",
    tone: "bad",
    give: "Request Changes",
    means: "What must be addressed before it merges.",
  },
  waiting: { said: "waiting for the author", tone: "bad", give: "Wait for Author", means: "Hold it until the author answers." },
  rejected: { said: "rejected", tone: "bad", give: "Reject", means: "It should not merge." },
  commented: { said: "commented", tone: "", give: "Comment", means: "Say something without approving or holding it." },
  dismissed: { said: "dismissed", tone: "", give: "Dismiss", means: "" },
  pending: { said: "not yet", tone: "", give: "Reset My Vote", means: "Take your vote back." },
};
/// The order the verdicts are offered in: GitHub's, comment first.
const OFFERED: PullVerdict[] = [
  "commented",
  "approved",
  "suggestions",
  "changes-requested",
  "waiting",
  "rejected",
  "pending",
  "dismissed",
];

function VerdictWord({ verdict }: { verdict: PullVerdict }) {
  const v = VERDICT[verdict];
  return <span className={`pull-verdict ${v.tone}`}>{v.said}</span>;
}

/// Your review, from the bar: what to say with it, and which verdict, as
/// GitHub's Submit Review opens it.
function ReviewPopover({
  detail: d,
  working,
  onVote,
}: {
  detail: PullDetail;
  working: boolean;
  onVote: (verdict: PullVerdict, body: string) => Promise<boolean>;
}) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const offers = d.offers
    .filter((v) => v !== "pending" || (d.my_vote && d.my_vote !== "pending"))
    .sort((a, b) => OFFERED.indexOf(a) - OFFERED.indexOf(b));
  const [vote, setVote] = useState<PullVerdict>(offers[0] ?? "commented");
  const anchor = useRef<HTMLSpanElement>(null);
  const github = d.kind === "git-hub";
  const needsWords = github && (vote === "changes-requested" || vote === "commented") && text.trim().length === 0;

  // A click anywhere else puts it away, as a menu goes.
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      if (!anchor.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [open]);

  return (
    <span className="popover-anchor" ref={anchor}>
      <button className="go page-bar-review" aria-expanded={open} aria-haspopup="dialog" onClick={() => setOpen((o) => !o)}>
        {d.my_vote && d.my_vote !== "pending" ? "Review Again" : "Submit Review"}
        <Disclosure aria-hidden />
      </button>
      {open && (
        <div
          className="popover review-popover"
          role="dialog"
          aria-label="Your review"
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.preventDefault();
              setOpen(false);
            }
          }}
        >
          <h3>Finish Your Review</h3>
          {d.my_vote && d.my_vote !== "pending" && (
            <p className="hint">
              You have <VerdictWord verdict={d.my_vote} />. A new one replaces it.
            </p>
          )}
          <MarkdownBox
            rows={4}
            autoFocus
            placeholder={
              github ? "Leave a comment, in Markdown." : "Leave a comment, in Markdown. Posted beside the vote."
            }
            value={{ text, lost: [] }}
            onChange={setText}
          />
          <div className="review-choices" role="radiogroup" aria-label="Verdict">
            {offers.map((v) => (
              <label key={v} className={`review-choice${vote === v ? " on" : ""}`}>
                <input type="radio" name="verdict" checked={vote === v} onChange={() => setVote(v)} />
                <span>
                  <strong>{VERDICT[v].give}</strong>
                  {VERDICT[v].means && <span className="hint">{VERDICT[v].means}</span>}
                </span>
              </label>
            ))}
          </div>
          <div className="comment-compose-actions">
            <button className="quiet" onClick={() => setOpen(false)}>
              Cancel
            </button>
            <button
              className="go"
              disabled={working || needsWords}
              title={needsWords ? "Say something first" : undefined}
              onClick={() =>
                void onVote(vote, text).then((ok) => {
                  if (!ok) return;
                  setText("");
                  setOpen(false);
                })
              }
            >
              {working ? "…" : "Submit Review"}
            </button>
          </div>
        </div>
      )}
    </span>
  );
}

// ---------------------------------------------------------------- overview

type Readiness = {
  tone: "ok" | "bad" | "wait" | "merged" | "closed" | "draft";
  title: string;
  note: string;
  Icon: React.ComponentType<{ "aria-hidden"?: boolean }>;
  /// Nothing this window knows of holds it back. The forge has the last
  /// word: a GitHub rule asking for two approvals is not in what it says.
  ready: boolean;
};

/// Whether it can merge, in a headline and a line, as GitHub's summary says
/// it: the first thing holding it back, or that nothing is.
function readiness(d: PullDetail): Readiness {
  const r = (tone: Readiness["tone"], title: string, note: string, Icon: Readiness["Icon"], ready = false) => ({
    tone,
    title,
    note,
    Icon,
    ready,
  });
  if (d.state === "merged") return r("merged", "Merged", `Its changes are in ${d.base}.`, PullMerged);
  if (d.state === "closed") return r("closed", "Closed", "It was closed without merging.", PullClosed);
  if (d.draft) return r("draft", "Draft", "A draft can't be merged until it is marked ready for review.", PullDraft);
  if (d.conflicts) return r("bad", "Conflicts", `It conflicts with ${d.base}, so it cannot merge as it stands.`, Failing);
  const failing = d.checks.filter((c) => c.state === "failing" && c.required).length;
  if (failing > 0) {
    return r("bad", "Checks failing", `${failing} required ${failing === 1 ? "check is" : "checks are"} failing.`, Failing);
  }
  const holding = d.reviewers.filter((x) => HOLDING.includes(x.verdict));
  if (holding.length > 0) {
    const who = holding.map((x) => (x.who.me ? "You" : x.who.name)).join(", ");
    return r("bad", "Changes requested", `${who} ${holding.length === 1 ? "has" : "have"} asked for changes.`, Failing);
  }
  const required = d.reviewers.filter((x) => x.required && !APPROVING.includes(x.verdict)).length;
  if (required > 0) {
    return r("wait", "Approval required", `${required} required ${required === 1 ? "review is" : "reviews are"} still to come.`, Blocked);
  }
  const running = d.checks.filter((c) => c.state === "pending" && c.required).length;
  if (running > 0) {
    return r("wait", "Checks running", `Waiting for ${running} required ${running === 1 ? "check" : "checks"}.`, Blocked);
  }
  const approved = d.reviewers.filter((x) => APPROVING.includes(x.verdict)).length;
  if (approved === 0 && d.reviewers.some((x) => !x.group)) {
    return r("wait", "Review required", "Nobody has approved it yet.", Blocked);
  }
  const optional = d.checks.filter((c) => c.state === "failing").length;
  return r(
    "ok",
    "Ready to merge",
    optional > 0 ? "Only optional checks are failing." : "Its checks and reviews let it merge.",
    Passing,
    true,
  );
}

/// What each forge calls merging: GitHub merges and auto-merges, Azure
/// DevOps completes and auto-completes.
function mergeWords(kind: PullDetail["kind"]) {
  const azure = kind === "azure-dev-ops";
  return {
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
    /// The button, which says which way it merges.
    button: (m: PullMerge): string =>
      azure
        ? "Complete"
        : ({ merge: "Merge Pull Request", squash: "Squash and Merge", rebase: "Rebase and Merge", "rebase-merge": "Merge" })[m],
    short: (m: PullMerge): string =>
      ({ merge: "Merge", squash: "Squash", rebase: "Rebase", "rebase-merge": "Semi-Linear" })[m],
  };
}

/// Whether it can merge, and merging it: GitHub's summary at the top of the
/// overview. A headline and a line, the ways to merge it, and the three
/// things that decide it, each a bar of its parts that opens to the list.
function MergeCard({
  detail: d,
  ready,
  working,
  onMerge,
  onAutoMerge,
  onComments,
  onThread,
  stackedOn,
  stackBase,
  onShowPull,
}: {
  detail: PullDetail;
  ready: Readiness;
  /// The open pull request it is opened onto, which merges first, and
  /// where the bottom of its stack merges to.
  stackedOn: Pull | null;
  stackBase: string | null;
  onShowPull?: (pull: Pull) => void;
  working: string | null;
  onMerge: (how: PullMerge, deleteBranch: boolean) => void;
  /// `how` null takes it back.
  onAutoMerge: (how: PullMerge | null, deleteBranch: boolean) => Promise<boolean>;
  onComments: (unresolved: boolean) => void;
  /// One of its threads: its line in the files, or its place in the
  /// conversation.
  onThread: (thread: PullThread) => void;
}) {
  const [opened, setOpened] = useState<"checks" | "comments" | "approvals" | null>(null);
  const m = d.merging;
  const words = mergeWords(d.kind);
  const [how, setHow] = useState<PullMerge>(m?.auto?.method ?? m?.methods[0] ?? "merge");
  const [deleteBranch, setDeleteBranch] = useState(true);
  const busy = working !== null;
  const auto = m?.auto ?? null;

  const count = (s: PullCheck["state"]) => d.checks.filter((c) => c.state === s).length;
  const passing = count("passing");
  const failing = count("failing");
  const pending = count("pending");
  const quiet = count("neutral") + count("skipped");
  const checksSaid =
    d.checks.length === 0
      ? "none ran"
      : failing > 0
        ? `${failing} failing`
        : pending > 0
          ? `${pending} running`
          : passing > 0
            ? "all passed"
            : `${quiet} skipped`;

  const threads = d.conversation.filter(isThread);
  const unresolved = threads.filter((t) => !t.resolved).length;
  const commentsSaid =
    unresolved > 0 ? `${unresolved} unresolved` : threads.length > 0 ? "all resolved" : d.conversation.length > 0 ? "" : "none yet";

  const approved = d.reviewers.filter((x) => APPROVING.includes(x.verdict)).length;
  const holding = d.reviewers.filter((x) => HOLDING.includes(x.verdict)).length;
  const required = d.reviewers.filter((x) => x.required && !APPROVING.includes(x.verdict) && !HOLDING.includes(x.verdict)).length;
  const others = d.reviewers.length - approved - holding - required;
  const approvalsSaid =
    holding > 0
      ? "changes requested"
      : required > 0
        ? `${required} still required`
        : approved > 0
          ? `${approved} of ${d.reviewers.length}`
          : d.reviewers.length === 0
            ? "nobody asked"
            : "waiting";

  const canMerge = d.state === "open" && m !== null && !d.draft && m.methods.length > 0;
  const menu = (): MenuItem[] => [
    { heading: d.kind === "azure-dev-ops" ? "Complete with" : "Merge with" },
    ...(m?.methods ?? []).map((v) => ({ label: words.method(v), checked: how === v, run: () => setHow(v) })),
    ...(m?.deletes_branch == null
      ? (["separator", { label: "Delete the Branch After", checked: deleteBranch, run: () => setDeleteBranch((b) => !b) }] as MenuItem[])
      : []),
    ...(ready.ready && m?.can_auto && !auto
      ? (["separator", { label: `${words.auto} (${words.short(how)})`, run: () => void onAutoMerge(how, deleteBranch) }] as MenuItem[])
      : []),
  ];

  return (
    <section className="page-card merge-card" aria-label="Whether it can merge">
      <div className="merge-card-head">
        <span className={`merge-card-mark ${ready.tone}`}>
          <ready.Icon aria-hidden />
        </span>
        <div className="merge-card-words">
          <strong>{ready.title}</strong>
          <span>{ready.note}</span>
          {auto && (
            <span className="merge-card-auto">
              <span className="ok">{words.isSet}</span>
              {[auto.by && `by ${auto.by.me ? "you" : auto.by.name}`, auto.method && words.method(auto.method), auto.delete_branch && "deletes the branch"]
                .filter(Boolean)
                .map((part) => (
                  <span key={String(part)}> · {part}</span>
                ))}
            </span>
          )}
          {stackedOn && d.state === "open" && (
            <span className="merge-card-stack">
              Stacked on{" "}
              <button className="merge-card-stack-link" title={stackedOn.title} onClick={() => onShowPull?.(stackedOn)}>
                {stackedOn.key}
              </button>
              {m?.stack?.length ? (
                <>, which GitHub merges with it</>
              ) : (
                <>
                  , which merges first. Merged now, it goes into <code>{stackedOn.branch}</code>
                  {stackBase && stackBase !== stackedOn.branch && (
                    <>
                      , not <code>{stackBase}</code>
                    </>
                  )}
                </>
              )}
              .
            </span>
          )}
        </div>
        {d.state === "open" && m && (
          <div className="merge-card-actions">
            {auto ? (
              <button className="quiet" disabled={busy} onClick={() => void onAutoMerge(null, false)}>
                {words.cancel}
              </button>
            ) : (
              !ready.ready &&
              canMerge &&
              m.can_auto && (
                <button
                  className="quiet"
                  disabled={busy}
                  title="Merges by itself once its checks and required reviews pass"
                  onClick={() => void onAutoMerge(how, deleteBranch)}
                >
                  {words.auto} ({words.short(how)})
                </button>
              )
            )}
            {!auto && !ready.ready && canMerge && m.stack != null && <span className="hint">GitHub has no auto-merge for a stack</span>}
            {canMerge ? (
              <SplitButton
                tone={ready.ready ? "go" : "quiet"}
                label={working === "merge" ? "…" : words.button(how)}
                disabled={busy}
                title={ready.ready ? undefined : `${ready.title}: the forge may refuse`}
                onClick={() => onMerge(how, deleteBranch)}
                menuLabel="Ways to merge"
                menu={menu}
              />
            ) : (
              !d.draft && <span className="hint">This account can't merge it</span>
            )}
          </div>
        )}
      </div>
      <div className="merge-card-parts">
        <button
          className="merge-part"
          aria-expanded={opened === "checks"}
          onClick={() => setOpened((o) => (o === "checks" ? null : "checks"))}
        >
          <span className="merge-part-label">
            <strong>Checks</strong> <span className="hint">{checksSaid}</span>
            <Chevron open={opened === "checks"} />
          </span>
          <Bar
            parts={[
              { n: passing, tone: "ok" },
              { n: failing, tone: "bad" },
              { n: pending, tone: "wait" },
              { n: quiet, tone: "rest" },
            ]}
          />
        </button>
        <button
          className="merge-part"
          aria-expanded={opened === "comments"}
          onClick={() => setOpened((o) => (o === "comments" ? null : "comments"))}
        >
          <span className="merge-part-label">
            <strong>Comments</strong> <span className="hint">{commentsSaid}</span>
            <Chevron open={opened === "comments"} />
          </span>
          <Bar
            parts={[
              { n: threads.length - unresolved, tone: "ok" },
              { n: unresolved, tone: "wait" },
            ]}
          />
        </button>
        <button
          className="merge-part"
          aria-expanded={opened === "approvals"}
          onClick={() => setOpened((o) => (o === "approvals" ? null : "approvals"))}
        >
          <span className="merge-part-label">
            <strong>Approvals</strong> <span className="hint">{approvalsSaid}</span>
            <Chevron open={opened === "approvals"} />
          </span>
          <Bar
            parts={[
              { n: approved, tone: "ok" },
              { n: holding, tone: "bad" },
              { n: required, tone: "wait" },
              { n: others, tone: "rest" },
            ]}
          />
        </button>
      </div>
      {opened === "checks" && (
        <div className="merge-card-more">
          {d.checks.length === 0 ? (
            <Nobody>{d.kind === "azure-dev-ops" ? "No policy or status says anything" : "None ran"}</Nobody>
          ) : (
            <CheckGroups detail={d} />
          )}
        </div>
      )}
      {opened === "comments" && (
        <div className="merge-card-more">
          <ThreadList threads={threads} onThread={onThread} />
          {d.conversation.length > 0 && (
            <button className="merge-card-jump" onClick={() => onComments(unresolved > 0)}>
              {unresolved > 0 ? "Show the Unresolved in the Conversation" : "Show the Conversation"}
              <JumpTo aria-hidden />
            </button>
          )}
        </div>
      )}
      {opened === "approvals" && (
        <div className="merge-card-more">
          <ReviewerList detail={d} />
        </div>
      )}
    </section>
  );
}

const CHECK_GROUPS: { state: PullCheck["state"][]; say: (n: number) => string }[] = [
  { state: ["failing"], say: (n) => `${n} failing ${n === 1 ? "check" : "checks"}` },
  { state: ["pending"], say: (n) => `${n} ${n === 1 ? "check" : "checks"} running` },
  { state: ["passing"], say: (n) => `${n} successful ${n === 1 ? "check" : "checks"}` },
  { state: ["neutral", "skipped"], say: (n) => `${n} skipped or neutral` },
];

/// The checks by how they came out, failing first: that is what the list is
/// read for. Each group folds.
function CheckGroups({ detail: d }: { detail: PullDetail }) {
  const [shut, setShut] = useState<Set<number>>(new Set());
  return (
    <div className="check-groups">
      {CHECK_GROUPS.map((g, i) => {
        const these = d.checks.filter((c) => g.state.includes(c.state));
        if (these.length === 0) return null;
        const open = !shut.has(i);
        return (
          <div key={i} className="check-group">
            <button
              className="check-group-head"
              aria-expanded={open}
              onClick={() =>
                setShut((s) => {
                  const next = new Set(s);
                  if (next.has(i)) next.delete(i);
                  else next.add(i);
                  return next;
                })
              }
            >
              {g.say(these.length)}
              <Chevron open={open} />
            </button>
            {open && (
              <ul className="pull-checks">
                {these.map((c, j) => (
                  <CheckRow key={`${c.name}:${j}`} check={c} detail={d} />
                ))}
              </ul>
            )}
          </div>
        );
      })}
    </div>
  );
}

function CheckMark({ state }: { state: PullCheck["state"] }) {
  const Mark = state === "passing" ? Passing : state === "failing" ? Failing : state === "pending" ? Pending : Minus;
  const tone = state === "passing" ? "ok" : state === "failing" ? "bad" : state === "pending" ? "running" : "";
  return <Mark className={`inbox-checks ${tone}`} aria-label={state} />;
}

/// A check, and for a GitHub check run, its steps a click away.
function CheckRow({ check: c, detail: d }: { check: PullCheck; detail: PullDetail }) {
  const [open, setOpen] = useState(false);
  const said = (
    <>
      <CheckMark state={c.state} />
      <span className="pull-check-name" title={c.name}>
        {c.name}
      </span>
      {c.detail && <span className="hint pull-check-detail">{c.detail}</span>}
    </>
  );
  return (
    <li>
      {c.run ? (
        <button className="pull-check-open" aria-expanded={open} title="Show Its Steps" onClick={() => setOpen((o) => !o)}>
          {said}
          <Chevron open={open} />
        </button>
      ) : (
        said
      )}
      <span className="pull-check-end">
        {c.required && <span className="tag">Required</span>}
        {c.url && (
          <button className="quiet-icon" title="Open Its Log in the Browser" onClick={() => openExternal(c.url!)}>
            <Elsewhere aria-label="Open" />
          </button>
        )}
      </span>
      {open && c.run && <CheckSteps tracker={d.tracker} id={d.id} run={c.run} />}
    </li>
  );
}

/// How often a running check's steps are asked for again.
const CHECK_POLL_MS = 5000;

/// A check run's steps, read when it is opened and again while it runs.
function CheckSteps({ tracker, id, run }: { tracker: string; id: string; run: string }) {
  const [got, setGot] = useState<PullCheckRun | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    let again: ReturnType<typeof setTimeout> | undefined;
    const ask = () =>
      api.pullCheck(tracker, id, run).then(
        (r) => {
          if (!live) return;
          setGot(r);
          setError(null);
          if (r.state === "pending") again = setTimeout(ask, CHECK_POLL_MS);
        },
        (e) => live && setError(messageOf(e)),
      );
    ask();
    return () => {
      live = false;
      clearTimeout(again);
    };
  }, [tracker, id, run]);
  let body;
  if (error && !got) body = <p className="error">{error}</p>;
  else if (!got) body = <Waiting size="row" />;
  else if (got.steps.length === 0)
    body = <p className="hint pull-check-summary">{got.note ?? got.summary ?? "It has no steps; its page says more"}</p>;
  else
    body = (
      <ol className="pull-check-steps">
        {got.steps.map((s) => (
          <li key={s.number}>
            <CheckMark state={s.state} />
            <span className="pull-check-name" title={s.name}>
              {s.name}
            </span>
            <span className="hint pull-check-took">{took(s.started, s.completed)}</span>
          </li>
        ))}
      </ol>
    );
  return <div className="pull-check-more">{body}</div>;
}

/// How long a step took, `4s` or `1m 12s`; nothing until it is done.
function took(started: string | null, completed: string | null): string {
  const from = when(started);
  const to = when(completed);
  if (from === null || to === null) return "";
  const s = Math.max(0, Math.round((to - from) / 1000));
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`;
}

/// Who has been asked, and what each said: a mark at the line's end, as
/// GitHub's sidebar has it.
/// The threads that are resolved or still open, the open ones first, each a
/// line: where it is, who started it and what they said. A click goes to it.
function ThreadList({ threads, onThread }: { threads: PullThread[]; onThread: (thread: PullThread) => void }) {
  if (threads.length === 0) return <Nobody>No conversations to resolve</Nobody>;
  const sorted = [...threads.filter((t) => !t.resolved), ...threads.filter((t) => t.resolved)];
  return (
    <ul className="merge-threads">
      {sorted.map((t) => {
        const first = t.comments[0];
        const who = first?.author ?? t.author;
        const said = (first?.body ?? "").replace(/\s+/g, " ").trim();
        return (
          <li key={t.id}>
            <button
              className={`merge-thread${t.resolved ? " resolved" : ""}`}
              title={t.path != null ? "Show It in the File" : "Show It in the Conversation"}
              onClick={() => onThread(t)}
            >
              <span className={`verdict-mark ${t.resolved ? "ok" : "wait"}`}>
                {t.resolved ? <Passing aria-label="Resolved" /> : <Pending aria-label="Unresolved" />}
              </span>
              {who && <Avatar className="small" name={who.name} url={who.avatar} />}
              <span className="merge-thread-words">
                <span className="merge-thread-at">
                  {t.path != null ? (
                    <code>
                      {bare(t.path)}
                      {t.line != null && `:${t.line}`}
                    </code>
                  ) : (
                    "On the pull request"
                  )}
                  {t.outdated && <span className="tag">Outdated</span>}
                </span>
                <span className="merge-thread-said">
                  {who && <strong>{who.me ? "You" : who.name}</strong>} {said || "said nothing"}
                </span>
              </span>
              {t.comments.length > 1 && (
                <span className="merge-thread-count">
                  <Comments aria-hidden />
                  {t.comments.length}
                </span>
              )}
            </button>
          </li>
        );
      })}
    </ul>
  );
}

function ReviewerList({ detail: d }: { detail: PullDetail }) {
  if (d.reviewers.length === 0) return <Nobody>Nobody has been asked</Nobody>;
  return (
    <ul className="pull-reviewers">
      {d.reviewers.map((r, i) => (
        <li key={`${r.who.name}:${i}`}>
          <Who person={r.who} />
          {r.required && <span className="tag">Required</span>}
          <VerdictMark verdict={r.verdict} />
        </li>
      ))}
    </ul>
  );
}

function VerdictMark({ verdict }: { verdict: PullVerdict }) {
  const v = VERDICT[verdict];
  const Mark = APPROVING.includes(verdict)
    ? Passing
    : HOLDING.includes(verdict)
      ? Failing
      : verdict === "commented"
        ? Comments
        : Pending;
  return (
    <span className={`verdict-mark ${v.tone || (verdict === "pending" ? "wait" : "")}`} title={v.said}>
      <Mark aria-label={v.said} />
    </span>
  );
}

/// The column beside the overview: the worktree on it, who is reviewing
/// it, the ticket that handed it over, and who has taken part.
function PullSide({
  pull,
  detail: d,
  session,
  reviewing,
  fork,
  projects,
  stack,
  onShowPull,
  working,
  canTell,
  onSelect,
  onAgent,
  onTell,
}: {
  pull: Pull;
  detail: PullDetail;
  session: Session | null;
  reviewing: Session | null;
  fork: boolean;
  projects: Project[];
  stack: { pull: Pull; depth: number }[] | null;
  onShowPull?: (pull: Pull) => void;
  working: string | null;
  canTell: boolean;
  onSelect: (name: string) => void;
  onAgent: () => void;
  onTell: (session: Session) => void;
}) {
  const people = useMemo(() => {
    const seen = new Map<string, PullThread["author"]>();
    if (d.author) seen.set(d.author.name, d.author);
    for (const t of d.conversation) {
      if (t.author) seen.set(t.author.name, t.author);
      for (const c of t.comments) if (c.author) seen.set(c.author.name, c.author);
    }
    return [...seen.values()].filter((p): p is NonNullable<typeof p> => p !== null);
  }, [d]);

  return (
    <aside className="page-side" aria-label="About it">
      <SideSection title="Worktree">
        {reviewing ? (
          <>
            <button className="side-row" title="The review's conversation with its agent" onClick={onAgent}>
              <StateDot state={reviewing.state} />
              <span>Review Conversation</span>
            </button>
            <button className="side-row" title={`Go to ${reviewing.title ?? reviewing.name}`} onClick={() => onSelect(reviewing.name)}>
              <Review aria-hidden />
              <span>{reviewing.title ?? reviewing.name}</span>
            </button>
          </>
        ) : session ? (
          <>
            <button className="side-row" title={`Go to ${session.title ?? session.name}`} onClick={() => onSelect(session.name)}>
              <StateDot state={session.state} />
              <span>{session.title ?? session.name}</span>
            </button>
            <button
              className="side-link"
              disabled={working !== null || !canTell}
              title="Its open review comments, in one message, leaving out the ones the agent has been sent"
              onClick={() => onTell(session)}
            >
              <Send aria-hidden />
              {working === "tell" ? "Sending…" : "Send Comments to the Agent"}
            </button>
          </>
        ) : fork ? (
          <p className="side-none">Opened from a fork, so its branch is not in this repository to start one on.</p>
        ) : d.state !== "open" ? (
          <p className="side-none">None. It is {d.state}.</p>
        ) : projects.length === 0 ? (
          <p className="side-none">
            No project is a clone of <code>{pull.repo}</code>. Make one to start a worktree here.
          </p>
        ) : (
          <p className="side-none">None yet. Work on It starts one on its branch.</p>
        )}
      </SideSection>
      {stack && (
        <SideSection title={`Stack of ${stack.length}`}>
          <ol className="side-stack" aria-label="The stack, merging from the top down">
            {stack.map(({ pull: p, depth }) => {
              const here = samePull(p, pull);
              const Mark = p.draft ? PullDraft : PullRequest;
              return (
                <li
                  key={`${p.tracker}:${p.repo}:${p.id}`}
                  className={depth > 0 ? "stacked" : undefined}
                  style={{ "--depth": Math.min(depth, 3) } as React.CSSProperties}
                >
                  <button
                    className={`side-row${here ? " on" : ""}`}
                    aria-current={here ? "true" : undefined}
                    disabled={here}
                    title={`${pullName(p)} ${p.title}\n${p.branch} → ${p.base}`}
                    onClick={() => onShowPull?.(p)}
                  >
                    <Mark aria-hidden />
                    <span className="side-stack-key">{p.key}</span>
                    <span>{p.title}</span>
                  </button>
                </li>
              );
            })}
          </ol>
        </SideSection>
      )}
      <SideSection title="Reviewers">
        <ReviewerList detail={d} />
      </SideSection>
      <SideSection title={`${people.length} ${people.length === 1 ? "Participant" : "Participants"}`}>
        <span className="side-people">
          {people.map((p) => (
            <Avatar key={p.name} name={p.name} url={p.avatar} title={p.name} />
          ))}
        </span>
      </SideSection>
    </aside>
  );
}

// ------------------------------------------------------------ conversation

type Filter = "all" | "unresolved" | "mine";

/// One line of the timeline: something said, or a commit pushed.
type Item = { key: string; at: number; thread?: PullThread; commit?: PullCommit };

/// What was said on it, and when its commits came, in one timeline: newest
/// first, as GitHub's new overview reads it, or oldest first. Filtered to
/// the threads still open, or to the ones you are in. The box to write in
/// is at the end you read from.
function Conversation({
  anchor,
  detail: d,
  commits,
  forge,
  talk,
  filter,
  onFilter,
  order,
  onOrder,
  onComment,
  onShow,
}: {
  anchor: React.Ref<HTMLElement>;
  detail: PullDetail;
  /// Only on All: a filter is about what was said.
  commits: PullCommit[];
  forge: string;
  talk: Talk;
  filter: Filter;
  onFilter: (f: Filter) => void;
  order: "newest" | "oldest";
  onOrder: (o: "newest" | "oldest") => void;
  onComment: (body: string) => Promise<boolean>;
  onShow: (path: string, line: number | null) => void;
}) {
  const [draft, setDraft] = useState("");
  const send = () => void onComment(draft).then((ok) => ok && setDraft(""));
  const unresolved = d.conversation.filter((t) => isThread(t) && !t.resolved).length;

  /// GitHub has no replies to a comment on the pull request itself, so the
  /// way to answer one is the forge's own: quote it in a new one.
  const quote = (text: string) => {
    const quoted = text
      .trim()
      .split("\n")
      .map((l) => (l ? `> ${l}` : ">"))
      .join("\n");
    setDraft((now) => `${now.trim() ? `${now.trimEnd()}\n\n` : ""}${quoted}\n\n`);
    const box = document.querySelector<HTMLTextAreaElement>(".pull-conversation-compose textarea");
    box?.focus();
    box?.scrollIntoView({ block: "nearest" });
  };

  const items = useMemo(() => {
    const said = d.conversation.filter((t) =>
      filter === "unresolved" ? isThread(t) && !t.resolved : filter === "mine" ? isMine(t) : true,
    );
    const list: Item[] = [];
    // An entry the forge gave no time keeps its place after the one before.
    let last = 0;
    said.forEach((t, i) => {
      last = when(t.at ?? t.comments[0]?.created ?? null) ?? last;
      list.push({ key: `t:${t.id}:${t.at}:${i}`, at: last, thread: t });
    });
    commits.forEach((c) => list.push({ key: `c:${c.sha}`, at: when(c.at) ?? 0, commit: c }));
    list.sort((a, b) => a.at - b.at);
    return order === "newest" ? list.reverse() : list;
  }, [d.conversation, commits, filter, order]);

  const composer = (
    <div className="pull-conversation-compose">
      <Composer
        value={draft}
        onChange={setDraft}
        forge={talk.tracker}
        placeholder="Leave a comment"
        onSend={draft.trim() && !talk.working ? send : null}
      >
        <button className="go" disabled={talk.working !== null || draft.trim().length === 0} onClick={send}>
          {talk.working === "comment" ? "…" : "Comment"}
        </button>
      </Composer>
    </div>
  );

  return (
    <section ref={anchor} className="page-section pull-conversation-section" aria-label="Comments">
      <div className="page-section-head">
        <h2>Comments</h2>
        <Segmented
          label="Which comments"
          value={filter}
          onChange={onFilter}
          options={[
            { value: "all", label: "All" },
            { value: "unresolved", label: "Unresolved", count: unresolved },
            { value: "mine", label: "Mine" },
          ]}
        />
        <OrderButton order={order} onOrder={onOrder} />
      </div>
      {d.older > 0 && <p className="hint">{d.older} older ones are only on {forge}.</p>}
      {order === "newest" && composer}
      {items.length === 0 && (
        <p className="page-empty">
          {filter === "unresolved" ? "Nothing is unresolved" : filter === "mine" ? "You haven't said anything on it" : "Nothing said yet"}
        </p>
      )}
      <ol className="timeline">
        {items.map((it) =>
          it.commit ? (
            <CommitEvent key={it.key} commit={it.commit} />
          ) : (
            <Entry key={it.key} thread={it.thread!} talk={talk} onQuote={quote} onShow={onShow} />
          ),
        )}
      </ol>
      {order === "oldest" && composer}
    </section>
  );
}

/// A commit in the timeline: one quiet line, as GitHub draws them between
/// what was said.
function CommitEvent({ commit: c }: { commit: PullCommit }) {
  return (
    <li className="timeline-event timeline-commit">
      <Commit className="timeline-glyph" aria-hidden />
      {c.author && <Avatar className="small" name={c.author} url={c.avatar} />}
      <span className="timeline-commit-title" title={c.body ? `${c.title}\n\n${c.body}` : c.title}>
        {c.title}
      </span>
      {c.at && <span className="hint">· {ago(c.at)}</span>}
      <code className="timeline-sha">{c.sha.slice(0, 7)}</code>
      <CopyButton text={c.sha} title="Copy the Commit's Id" />
    </li>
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
    // A verdict with nothing written: an event, a line in the timeline.
    if (t.comments.length === 0) {
      const Mark = t.verdict && APPROVING.includes(t.verdict) ? Passing : t.verdict && HOLDING.includes(t.verdict) ? Failing : Comments;
      return (
        <li className={`timeline-event ${t.verdict ? VERDICT[t.verdict].tone : ""}`}>
          <Mark className="timeline-glyph" aria-hidden />
          {t.author ? <Who person={t.author} /> : <Nobody>Someone</Nobody>}
          <span className="hint">{t.verdict ? VERDICT[t.verdict].said : "commented"}</span>
          <span className="hint" title={t.at ?? undefined}>
            {ago(t.at)}
          </span>
        </li>
      );
    }
    // A comment, or a review with what was written with it: a card.
    return (
      <li className="timeline-card single">
        {t.comments.map((c, i) => (
          <Said key={c.id || i} comment={c} verdict={t.verdict} talk={talk} onQuote={onQuote} />
        ))}
      </li>
    );
  }

  // A thread on the pull request rather than a line has nothing to say over
  // it until it is resolved, when it folds like the rest.
  const head = t.path != null || t.resolved;
  const shown = !head || open;
  const sendReply = () => void talk.reply(t.id, draft).then((ok) => ok && (setDraft(""), setReplying(false)));
  const resolving = t.resolve !== null && talk.working === t.resolve;

  return (
    <li className={`timeline-card pull-thread${t.resolved ? " resolved" : ""}`} data-thread={t.id}>
      {head && (
        <div className="pull-thread-top">
          <button className="pull-thread-head" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
            <Chevron open={open} />
            {t.path != null ? (
              <code className="pull-thread-at" title={t.path}>
                {bare(t.path)}
                {t.line != null && `:${t.line}`}
              </code>
            ) : (
              <span className="pull-thread-at">On the pull request</span>
            )}
            {t.resolved && <span className="tag">Resolved</span>}
            {t.outdated && <span className="tag">Outdated</span>}
            {!open && t.comments[0]?.author && (
              <span className="hint">
                {t.comments[0].author.name}
                {t.comments.length > 1 && ` and ${t.comments.length - 1} more`}
              </span>
            )}
          </button>
          {t.path != null && onShow && (
            <button className="quiet-icon" title="Show It in the File" onClick={() => onShow(t.path!, t.line)}>
              <Diff aria-label="Show in the file" />
            </button>
          )}
        </div>
      )}
      {shown && (
        <div className="pull-thread-body">
          {t.comments.map((c, i) => (
            <Said key={c.id || i} comment={c} talk={talk} />
          ))}
        </div>
      )}
      {shown && !replying && (t.can_reply || t.resolve !== null) && (
        <div className="pull-thread-actions">
          {t.can_reply && (
            <button className="pull-reply-box" onClick={() => setReplying(true)}>
              Reply…
            </button>
          )}
          {t.resolve !== null && (
            <button
              className="quiet"
              disabled={talk.working !== null}
              onClick={() => void talk.resolve(t.resolve!, !t.resolved)}
            >
              {resolving ? "…" : t.resolved ? "Unresolve Conversation" : "Resolve Conversation"}
            </button>
          )}
        </div>
      )}
      {shown && replying && (
        <div
          className="comment-compose pull-thread-reply"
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
            <button className="go" disabled={talk.working !== null || draft.trim().length === 0} onClick={sendReply}>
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
        <span className={`comment-verb${verdict ? ` ${VERDICT[verdict].tone}` : ""}`}>
          {verdict ? VERDICT[verdict].said : "commented"}
        </span>
        <span className="comment-when" title={c.created ?? undefined}>
          {talk.working === c.id ? "…" : ago(c.created)}
          {c.edited && <span title={`Edited ${c.edited}`}> · edited</span>}
        </span>
        {tools && (
          <span className="comment-tools">
            {onQuote && (
              <button className="quiet-icon" title="Quote It in a Comment" onClick={() => onQuote(c.body)}>
                <Quote aria-label="Quote" />
              </button>
            )}
            {c.written !== null && (
              <button className="quiet-icon" title="Edit Your Comment" disabled={busy} onClick={() => setRewriting(c.written)}>
                <Edit aria-label="Edit" />
              </button>
            )}
            {c.deletable && (
              <button className="quiet-icon danger" title="Delete Your Comment" disabled={busy} onClick={() => talk.remove(c)}>
                <Forget aria-label="Delete" />
              </button>
            )}
          </span>
        )}
      </div>
      <div className="comment-body">
        {rewriting !== null ? (
          <div className="comment-compose">
            <MarkdownBox rows={4} autoFocus value={{ text: rewriting, lost: [] }} onChange={setRewriting} />
            <div className="comment-compose-actions">
              <button className="quiet" disabled={busy} onClick={() => setRewriting(null)}>
                Cancel
              </button>
              <button
                className="go"
                disabled={busy || rewriting.trim().length === 0}
                onClick={() => void talk.edit(c.id, rewriting).then((ok) => ok && setRewriting(null))}
              >
                Save
              </button>
            </div>
          </div>
        ) : c.body.trim() ? (
          <Markdown text={c.body} forge={talk.tracker} />
        ) : (
          <Nobody>No text</Nobody>
        )}
      </div>
    </div>
  );
}

// ----------------------------------------------------------------- commits

/// Its commits by the day they were written, oldest first, as the forge's
/// Commits tab lists them.
function CommitList({
  commits,
  error,
  onOpen,
}: {
  commits: PullCommit[] | null;
  error: string | null;
  /// Its changes, in the files tab.
  onOpen: (sha: string) => void;
}) {
  if (error && !commits) return <p className="error">{error}</p>;
  if (!commits) return <Waiting size="page" />;
  if (commits.length === 0) return <Empty icon={Commit} note="No commits" />;
  const days: { label: string; commits: PullCommit[] }[] = [];
  for (const c of commits) {
    const at = when(c.at);
    const label =
      at === null
        ? "Commits"
        : `Commits on ${new Date(at).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" })}`;
    const last = days[days.length - 1];
    if (last && last.label === label) last.commits.push(c);
    else days.push({ label, commits: [c] });
  }
  return (
    <ol className="commit-days">
      {days.map((day) => (
        <li key={day.label} className="commit-day">
          <div className="commit-day-head">
            <Commit aria-hidden />
            {day.label}
          </div>
          <ul className="page-card commit-list">
            {day.commits.map((c) => (
              <CommitRow key={c.sha} commit={c} onOpen={() => onOpen(c.sha)} />
            ))}
          </ul>
        </li>
      ))}
    </ol>
  );
}

function CommitRow({ commit: c, onOpen }: { commit: PullCommit; onOpen: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <li className="commit-row">
      <div className="commit-words">
        <span className="commit-title">
          <button className="commit-open" title="Show Its Changes" onClick={onOpen}>
            {c.title}
          </button>
          {c.body && (
            <button className="commit-more" aria-expanded={open} title={open ? "Hide the Message" : "Show the Whole Message"} onClick={() => setOpen((o) => !o)}>
              …
            </button>
          )}
        </span>
        <span className="commit-by">
          {c.author && (
            <>
              <Avatar className="small" name={c.author} url={c.avatar} />
              <span>{c.author}</span>
            </>
          )}
          {c.at && <span className="hint">committed {ago(c.at)}</span>}
        </span>
        {open && <pre className="commit-body">{c.body}</pre>}
      </div>
      <code className="commit-sha">{c.sha.slice(0, 7)}</code>
      <CopyButton text={c.sha} title="Copy the Commit's Id" />
      {c.url && (
        <a className="quiet-icon" href={c.url} target="_blank" rel="noreferrer" data-browser title="Open It on the Forge">
          <Elsewhere aria-label="Open on the forge" />
        </a>
      )}
    </li>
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
/// A run of its commits, oldest first: `from` to `to` and every commit
/// between, the same one for a single commit.
type Span = { from: string; to: string };
const sameSpan = (a: Span | null, b: Span | null) => a?.from === b?.from && a?.to === b?.to;
/// The commits pushed since your last review, as GitHub's picker offers
/// them: `span` the run from the one after the commit you reviewed at to the
/// newest, null when nothing has come since. No offer at all where you have
/// not reviewed it, or the commit you reviewed at is no longer on the branch.
type SinceReview = { at: string; span: Span | null; count: number };
function sinceReview(commits: PullCommit[] | null, reviewed: string | null | undefined): SinceReview | null {
  if (!commits || !reviewed) return null;
  const at = commits.findIndex((c) => c.sha === reviewed);
  if (at < 0) return null;
  const after = commits.slice(at + 1);
  return {
    at: reviewed,
    span: after.length ? { from: after[0]!.sha, to: after[after.length - 1]!.sha } : null,
    count: after.length,
  };
}
/// What each run of commits changes, which never changes either.
const commitFilesSeen = new Remembered<PullFiles>(50);
const commitFilesKey = (pull: Pick<Pull, "tracker" | "repo">, span: Span) =>
  [pull.tracker, pull.repo, span.from, span.to].join("\n");
const sidesKey = (files: PullFiles, file: PullFile) => [files.repo, files.base, files.head, file.path].join("\n");

/// The nothing a commit's files are shown with: the same nothing every
/// render, so that what is drawn from them is not drawn again.
const NO_THREADS: PullThread[] = [];
const NO_DRAFTS: ReviewDraft[] = [];
const NONE_VIEWED = new Set<string>();

/// Which files of a pull request you have marked as viewed, as GitHub keeps
/// them: per pull request, on this computer, and forgotten when its branch
/// moves, since a new commit can change any of them.
function useViewed(pull: Pick<Pull, "tracker" | "repo" | "id">, head: string | null) {
  const key = `hura.viewed.${pull.tracker}\u0000${pull.repo}\u0000${pull.id}`;
  const [paths, setPaths] = useState<Set<string>>(new Set());
  useEffect(() => {
    if (head === null) return;
    try {
      const had = JSON.parse(localStorage.getItem(key) ?? "null") as { head: string; paths: string[] } | null;
      setPaths(new Set(had && had.head === head ? had.paths : []));
    } catch {
      setPaths(new Set());
    }
  }, [key, head]);
  const toggle = (path: string) =>
    setPaths((now) => {
      const next = new Set(now);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      if (head !== null) localStorage.setItem(key, JSON.stringify({ head, paths: [...next] }));
      return next;
    });
  return { paths, toggle };
}

/// The files it changes: a tree of them on the left, and on the right every
/// file's diff, one after another in the page's scroll, with the threads and the
/// review's drafts at their lines. Over the first file, the review as a
/// whole, when there is one: what it says, its verdict and publishing it, and
/// the drafts that are about no line.
///
/// Read when the tab is first opened rather than with the pull request: the
/// list is a request of its own, and most of the time it is not looked at.
/// Each file's two sides are read as it comes near enough to be scrolled to,
/// and kept once read, so a pull request of forty files costs forty reads
/// only when all forty are looked at.
///
/// Narrowed to one of its commits, or a run of them, as GitHub's commit
/// picker does, it shows what they changed from the commit before them.
/// Threads, drafts and what you have viewed are the whole pull request's,
/// about its lines, so they are left to the whole of it.
function Files({
  pull,
  detail,
  commits,
  span,
  onSpan,
  focus,
  talk,
  drafts,
  scroller,
  onPublished,
  onLineComment,
}: {
  pull: Pull;
  /// Its commits, oldest first, to narrow it to; null until read.
  commits: PullCommit[] | null;
  /// The commits it is narrowed to; null for all of them.
  span: Span | null;
  onSpan: (span: Span | null) => void;
  /// The page's scroll, which the diffs are read in.
  scroller: React.RefObject<HTMLDivElement | null>;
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
  /// What the tree is narrowed to, and whether it is shown at all.
  const [narrow, setNarrow] = useState("");
  const [treeShown, setTreeShown] = useState(true);
  const viewed = useViewed(pull, files?.head ?? null);
  /// The file at the top of the scroll, which the tree marks.
  const [current, setCurrent] = useState<string | null>(null);
  /// A file, and a line in it, to bring into view. `n` makes asking for the
  /// same one twice a second ask.
  const [jump, setJump] = useState<{ path: string; line: number | null; n: number } | null>(null);
  /// What the commits it is narrowed to change, once read.
  const [part, setPart] = useState<{ span: Span; files: PullFiles | null; error: string | null } | null>(null);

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

  const from = span?.from ?? null;
  const to = span?.to ?? null;
  useEffect(() => {
    if (!from || !to) return;
    const run = { from, to };
    const key = commitFilesKey(pull, run);
    const had = commitFilesSeen.get(key);
    setPart({ span: run, files: had ?? null, error: null });
    if (had) return;
    let live = true;
    api.pullCommitFiles(pull.tracker, pull.repo, pull.id, from, to).then(
      (f) => {
        commitFilesSeen.set(key, f);
        if (live) setPart({ span: run, files: f, error: null });
      },
      (e) => live && setPart({ span: run, files: null, error: messageOf(e) }),
    );
    return () => {
      live = false;
    };
    // The pull request's own fields, not the object, which is new on every
    // read of the sidebar.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pull.tracker, pull.repo, pull.id, from, to]);

  useEffect(() => {
    if (focus) setJump({ path: bare(focus.path), line: focus.line, n: Date.now() });
  }, [focus]);

  /// Other commits, or all of them, from the top of the list.
  const choose = (next: Span | null) => {
    if (sameSpan(next, span)) return;
    onSpan(next);
    setCurrent(null);
    const scroll = scroller.current;
    const bar = scroll?.querySelector(".pull-files-view");
    if (scroll && bar) {
      const top = bar.getBoundingClientRect().top - scroll.getBoundingClientRect().top + scroll.scrollTop;
      if (scroll.scrollTop > top) scroll.scrollTo({ top });
    }
  };

  const diffs = useRef<HTMLDivElement>(null);
  useKeptPlace(scroller, diffs, shownFiles(span, part, files));

  const threadsOn = (path: string) =>
    detail?.conversation.filter((t) => t.path != null && bare(t.path) === bare(path)) ?? [];
  const draftsOn = (path: string) =>
    drafts.review?.drafts.filter((x) => x.path != null && x.path === bare(path) && x.state !== "published") ?? [];

  if (!span) {
    if (error && !files) return <p className="error pull-files-alone">{error}</p>;
    if (!files) {
      return (
        <div className="pull-files-alone">
          <Waiting size="page" />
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
  }

  const mine = span && part && sameSpan(part.span, span) ? part : null;
  const shown = shownFiles(span, part, files);
  const listed = shown?.files ?? [];
  const narrowed = narrow.trim()
    ? listed.filter((f) => bare(f.path).toLowerCase().includes(narrow.trim().toLowerCase()))
    : listed;
  const seen = listed.filter((f) => viewed.paths.has(bare(f.path))).length;
  /// Where a single commit is in the list, to step from.
  const single = span && span.from === span.to ? span.from : null;
  const at = single && commits ? commits.findIndex((c) => c.sha === single) : -1;
  const only = (sha: string) => choose({ from: sha, to: sha });

  return (
    <div className="pull-files-view">
      {treeShown && (
      <aside className="pull-file-tree" aria-label="Its files">
        <label className="pull-tree-filter">
          <FilterList aria-hidden />
          <input
            type="search"
            placeholder="Filter files…"
            value={narrow}
            onChange={(e) => setNarrow(e.target.value)}
            aria-label="Filter the files"
          />
        </label>
        {shown && listed.length > 0 && narrowed.length === 0 && <p className="page-empty">No file matches</p>}
        <PullFileTree
          files={narrowed}
          current={current}
          talk={(path) => (span ? 0 : threadsOn(path).filter((t) => !t.resolved).length)}
          filed={(path) => (span ? 0 : draftsOn(path).filter((x) => x.state === "draft").length)}
          viewed={span ? NONE_VIEWED : viewed.paths}
          onOpen={(path) => setJump({ path: bare(path), line: null, n: Date.now() })}
        />
      </aside>
      )}
      <div className="pull-diffs" ref={diffs}>
        <div className="pull-files-bar">
          <button
            className={`page-icon-button${treeShown ? " on" : ""}`}
            title={treeShown ? "Hide the File Tree" : "Show the File Tree"}
            aria-pressed={treeShown}
            onClick={() => setTreeShown((t) => !t)}
          >
            <SidebarToggle aria-hidden />
          </button>
          <CommitPicker commits={commits} chosen={span} since={sinceReview(commits, detail?.reviewed)} onChoose={choose} />
          {single && commits && (
            <span className="pull-commit-steps">
              <button
                className="page-icon-button"
                title="The Commit Before"
                aria-label="The commit before"
                disabled={at <= 0}
                onClick={() => at > 0 && only(commits[at - 1]!.sha)}
              >
                <Earlier aria-hidden />
              </button>
              <button
                className="page-icon-button"
                title="The Commit After"
                aria-label="The commit after"
                disabled={at < 0 || at >= commits.length - 1}
                onClick={() => at >= 0 && at < commits.length - 1 && only(commits[at + 1]!.sha)}
              >
                <Later aria-hidden />
              </button>
            </span>
          )}
          {shown && (
            <span className="hint">
              {listed.length} {listed.length === 1 ? "file" : "files"}
            </span>
          )}
          {!span && (
            <span className="pull-files-viewed" title="Files you have marked as viewed">
              <span className={`viewed-ring${seen === listed.length ? " done" : ""}`} aria-hidden />
              {seen} / {listed.length} viewed
            </span>
          )}
        </div>
        {detail && <ReviewBar pull={pull} detail={detail} drafts={drafts} onPublished={onPublished} />}
        <WholeDrafts pull={pull} drafts={drafts} />
        {span && !shown && (mine?.error ? <p className="error">{mine.error}</p> : <Waiting />)}
        {span && shown && listed.length === 0 && (
          <Empty icon={Commit} note={single ? "It changes no files" : "They change no files"} />
        )}
        {shown?.truncated && (
          <p className="hint">The forge lists only the first {listed.length}; the rest are on its page.</p>
        )}
        {shown &&
          listed.map((f, i) => (
            <FileSection
              // Another commit's files are other diffs, even of the same path.
              key={`${shown.base}:${shown.head}:${f.path}:${i}`}
              tracker={pull.tracker}
              files={shown}
              file={f}
              threads={span ? NO_THREADS : threadsOn(f.path)}
              fileDrafts={span ? NO_DRAFTS : draftsOn(f.path)}
              drafts={drafts}
              talk={talk}
              scroller={scroller}
              jump={jump && jump.path === bare(f.path) ? jump : null}
              viewed={span ? null : viewed.paths.has(bare(f.path))}
              onViewed={() => viewed.toggle(bare(f.path))}
              onTop={() => setCurrent(bare(f.path))}
              onLineComment={span ? null : onLineComment}
            />
          ))}
      </div>
    </div>
  );
}

/// GitHub's commit picker over a pull request's files: all of its commits,
/// one of them, or a run of them, oldest first as the Commits tab lists
/// them, or those since your last review. A click picks one; a shift-click
/// picks every commit from the one picked before to this one.
function CommitPicker({
  commits,
  chosen,
  since,
  onChoose,
}: {
  commits: PullCommit[] | null;
  chosen: Span | null;
  /// What has come since your last review; null where there is no offer.
  since: SinceReview | null;
  onChoose: (span: Span | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLSpanElement>(null);
  const list = useRef<HTMLDivElement>(null);
  /// Where a shift-click's run starts: the commit last picked by itself.
  const startsAt = useRef<string | null>(chosen?.from ?? null);
  const index = (sha: string) => commits?.findIndex((c) => c.sha === sha) ?? -1;
  const first = chosen ? index(chosen.from) : -1;
  const last = chosen ? index(chosen.to) : -1;
  const single = chosen !== null && chosen.from === chosen.to;
  const one = single ? commits?.[first] : undefined;
  const picked = (i: number) => chosen !== null && first >= 0 && last >= 0 && i >= first && i <= last;
  // A commit picked by itself elsewhere, by the arrows or from the Commits
  // tab, is where the next run starts too.
  useEffect(() => {
    if (chosen && chosen.from === chosen.to) startsAt.current = chosen.from;
  }, [chosen?.from, chosen?.to]);

  // A click anywhere else puts it away, as a menu goes.
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      if (!anchor.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [open]);

  // Opened on what is shown, in view.
  useEffect(() => {
    if (!open) return;
    const on = list.current?.querySelector<HTMLElement>("[aria-checked='true']");
    on?.scrollIntoView({ block: "nearest" });
    on?.focus({ preventScroll: true });
  }, [open]);

  const pick = (span: Span | null) => {
    setOpen(false);
    onChoose(span);
  };

  /// One commit, or with Shift every commit from where the run starts to it.
  const click = (sha: string, shift: boolean) => {
    const from = startsAt.current;
    if (shift && from && from !== sha && index(from) >= 0) {
      const [a, b] = index(from) < index(sha) ? [from, sha] : [sha, from];
      pick({ from: a, to: b });
      return;
    }
    startsAt.current = sha;
    pick({ from: sha, to: sha });
  };

  /// Up and down through the choices, as a menu's arrows go.
  const keys = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      setOpen(false);
      anchor.current?.querySelector<HTMLElement>("button")?.focus();
      return;
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const rows = [...(list.current?.querySelectorAll<HTMLElement>(".commit-pick:not(:disabled)") ?? [])];
    const at = rows.indexOf(document.activeElement as HTMLElement);
    const next = e.key === "ArrowDown" ? Math.min(rows.length - 1, at + 1) : Math.max(0, at - 1);
    rows[next]?.focus();
  };

  const count = first >= 0 && last >= 0 ? last - first + 1 : null;
  const sinceChosen = since?.span != null && sameSpan(chosen, since.span);
  return (
    <span className="popover-anchor" ref={anchor}>
      <button
        className="quiet commit-picker-button"
        aria-haspopup="menu"
        aria-expanded={open}
        disabled={!commits || commits.length === 0}
        title={one ? one.title : chosen ? undefined : "Show the Changes of One Commit, or a Run of Them"}
        onClick={() => setOpen((o) => !o)}
      >
        <Commit aria-hidden />
        {chosen === null ? (
          "All Commits"
        ) : sinceChosen ? (
          <span className="commit-picker-title">Since Your Last Review</span>
        ) : single ? (
          <>
            <span className="commit-picker-title">{one?.title ?? "Commit"}</span>
            <code>{chosen.from.slice(0, 7)}</code>
          </>
        ) : (
          <>
            <span className="commit-picker-title">{count ? `${count} Commits` : "Commits"}</span>
            <code>
              {chosen.from.slice(0, 7)}..{chosen.to.slice(0, 7)}
            </code>
          </>
        )}
        <Disclosure aria-hidden />
      </button>
      {open && commits && (
        <div className="popover commit-picker" role="menu" aria-label="Which commits" ref={list} onKeyDown={keys}>
          <button
            role="menuitemradio"
            aria-checked={chosen === null}
            className="commit-pick"
            onClick={() => pick(null)}
          >
            <span className="commit-pick-mark">{chosen === null && <Chosen aria-hidden />}</span>
            <span className="commit-pick-words">
              <strong>All Commits</strong>
              <span className="hint">
                {commits.length} {commits.length === 1 ? "commit" : "commits"}, the whole pull request
              </span>
            </span>
          </button>
          {since && (
            <button
              role="menuitemradio"
              aria-checked={sinceChosen}
              className="commit-pick"
              disabled={!since.span}
              onClick={() => since.span && pick(since.span)}
            >
              <span className="commit-pick-mark">{sinceChosen && <Chosen aria-hidden />}</span>
              <span className="commit-pick-words">
                <strong>Changes Since Your Last Review</strong>
                <span className="hint">
                  {since.span
                    ? `${since.count} ${since.count === 1 ? "commit" : "commits"} since you reviewed it at`
                    : "Nothing new since you reviewed it at"}
                  <code>{since.at.slice(0, 7)}</code>
                </span>
              </span>
            </button>
          )}
          <div className="commit-pick-sep" role="separator" />
          <div className="commit-pick-list">
            {commits.map((c, i) => (
              <button
                key={c.sha}
                role="menuitemcheckbox"
                aria-checked={picked(i)}
                className="commit-pick"
                title={c.title}
                onClick={(e) => click(c.sha, e.shiftKey)}
              >
                <span className="commit-pick-mark">{picked(i) && <Chosen aria-hidden />}</span>
                <span className="commit-pick-words">
                  <span className="commit-pick-title">{c.title}</span>
                  <span className="hint">
                    {c.author && <Avatar className="small" name={c.author} url={c.avatar} />}
                    {[c.author, c.at && ago(c.at)].filter(Boolean).join(" · ")}
                  </span>
                </span>
                <code className="commit-sha">{c.sha.slice(0, 7)}</code>
              </button>
            ))}
          </div>
          {commits.length > 1 && <p className="commit-pick-tip">Shift-click a second commit to show every commit from one to the other.</p>}
        </div>
      )}
    </span>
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
  viewed,
  onOpen,
}: {
  files: PullFile[];
  current: string | null;
  talk: (path: string) => number;
  filed: (path: string) => number;
  viewed: Set<string>;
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
          className={`pull-tree-row${f ? ` ${f.change}` : " dir"}${f && current === bare(f.path) ? " on" : ""}${f && viewed.has(bare(f.path)) ? " viewed" : ""}`}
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
          {f && viewed.has(bare(f.path)) && <Chosen className="pull-tree-viewed" aria-label="Viewed" />}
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
  viewed,
  onViewed,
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
  /// Marked as viewed, which folds it, as GitHub's tick does; null where
  /// there is no tick, on one commit's files.
  viewed: boolean | null;
  onViewed: () => void;
  onTop: () => void;
  /// Null where its lines are not the pull request's to comment on.
  onLineComment: ((body: string, on: PullLine) => Promise<boolean>) | null;
}) {
  const section = useRef<HTMLElement>(null);
  const [near, setNear] = useState(false);
  const [shut, setShut] = useState(viewed === true);
  // Ticked, it folds; unticked, it opens again.
  const wasViewed = useRef(viewed);
  useEffect(() => {
    if (wasViewed.current === viewed) return;
    wasViewed.current = viewed;
    setShut(viewed === true);
  }, [viewed]);

  // Folded from its stuck head, part way down a long diff, it would leave
  // the head far above and the page somewhere in the files after it. Kept
  // where it was instead, with the next file straight under it.
  const pin = useRef(false);
  const pinIfStuck = () => {
    const el = section.current;
    const scroll = scroller.current;
    pin.current =
      !!el && !!scroll && el.getBoundingClientRect().top < scroll.getBoundingClientRect().top + barHeight(el);
  };
  useLayoutEffect(() => {
    if (!pin.current) return;
    pin.current = false;
    const el = section.current;
    const scroll = scroller.current;
    if (!el || !scroll || !shut) return;
    scroll.scrollTop += el.getBoundingClientRect().top - scroll.getBoundingClientRect().top - barHeight(el);
  }, [shut]);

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

  // Whether its head is stuck at the top, part way down the diff, where it
  // draws the card's round top itself; and whether the card's end has come
  // up to the head and is pushing it away, where it draws the whole card,
  // closed (see `.stuck` and `.ending` in style.css).
  const top = useRef<HTMLDivElement>(null);
  const end = useRef<HTMLDivElement>(null);
  const [stuck, setStuck] = useState(false);
  const [ending, setEnding] = useState(false);
  useEffect(() => {
    const start = top.current;
    const finish = end.current;
    const head = section.current?.querySelector<HTMLElement>(".pull-file-head");
    if (!start || !finish || !head) return;
    // Past a line `inset` below the top of the scroll. Everything below the
    // line counts as in, so a fling from below the screen to above it, past
    // being in it, is still a change.
    const past = (el: HTMLElement, inset: number, set: (past: boolean) => void) => {
      const watch = new IntersectionObserver(
        ([e]) => set(!!e && !e.isIntersecting && !!e.rootBounds && e.boundingClientRect.top < e.rootBounds.top),
        { root: scroller.current, rootMargin: `-${inset}px 0px 100000px 0px` },
      );
      watch.observe(el);
      return watch;
    };
    // The head sticks under the bar, and its card's end reaches it at the
    // head's own height below that.
    const watches = [
      past(start, barHeight(start), setStuck),
      past(finish, barHeight(start) + head.offsetHeight, setEnding),
    ];
    return () => watches.forEach((w) => w.disconnect());
  }, [scroller]);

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
    if (jump.line == null) {
      section.current?.scrollIntoView({ block: "start" });
      section.current?.dispatchEvent(new Event(PIN, { bubbles: true }));
    }
  }, [jump]);

  // How tall it is taken to be until it is drawn: near enough, across this
  // repository's own pull requests, that the files under it move little
  // when it is. No taller than a few screens, though: until its unchanged
  // stretches fold, the editor draws as many lines as it is tall.
  const estimate = Math.min(8000, ((file.additions ?? 10) + (file.deletions ?? 0)) * 32 + 150);
  const unresolved = threads.filter((t) => !t.resolved).length;
  const kept = fileDrafts.filter((x) => x.state === "draft").length;

  return (
    <section
      ref={section}
      className={`pull-file-section${viewed ? " viewed" : ""}${stuck ? " stuck" : ""}${stuck && ending ? " ending" : ""}`}
    >
      <div ref={top} className="pull-file-top" aria-hidden />
      <header className="pull-file-head">
        <button
          className="quiet-icon"
          title={shut ? "Show It" : "Fold It"}
          onClick={() => {
            if (!shut) pinIfStuck();
            setShut((s) => !s);
          }}
        >
          <Chevron open={!shut} />
        </button>
        <span className={`pull-file-change ${file.change}`} aria-label={file.change}>
          {file.change[0]!.toUpperCase()}
        </span>
        <code className="pull-file-path" title={file.path}>
          {file.old_path ? `${bare(file.old_path)} → ` : ""}
          {bare(file.path)}
        </code>
        <CopyButton text={bare(file.path)} title="Copy the Path" />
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
          <DiffStat additions={file.additions} deletions={file.deletions} />
        )}
        {viewed !== null && (
          <label className={`viewed-tick${viewed ? " on" : ""}`} title="Mark it as read, which folds it">
            <input
              type="checkbox"
              checked={viewed}
              onChange={() => {
                if (!viewed && !shut) pinIfStuck();
                onViewed();
              }}
            />
            Viewed
          </label>
        )}
      </header>
      {!shut &&
        (near ? (
          <FileSides
            tracker={tracker}
            files={files}
            file={file}
            threads={threads}
            estimate={estimate}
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
      <div ref={end} className="pull-file-end" aria-hidden />
    </section>
  );
}

/// How tall the bar over the files is, which their heads stick under:
/// `--pull-bar` in style.css.
const barHeight = (el: Element) => parseFloat(getComputedStyle(el).getPropertyValue("--pull-bar")) || 0;

/// Sent from a file brought to the top of the page, to be kept there: see
/// `useKeptPlace`.
const PIN = "hura-pin-file";

/// What the files tab shows: the whole pull request's files, or the commits'
/// once read.
function shownFiles(
  span: Span | null,
  part: { span: Span; files: PullFiles | null } | null,
  files: PullFiles | null,
): PullFiles | null {
  if (!span) return files;
  return part && sameSpan(part.span, span) ? part.files : null;
}

/// The file being read stays where it is on the screen when one above it
/// changes height: a file coming near and being drawn, its unchanged
/// stretches folding, a draft or a thread appearing in it.
///
/// Not the browser's own scroll anchoring (`overflow-anchor`), which is off
/// over the files in style.css. It anchors on whatever is at the top of the
/// screen, and here that is one of the lines Monaco draws, and moves and
/// redraws as it likes: WebKit then took a file jumped to from the tree,
/// or one folded from its stuck head, tens of thousands of pixels away.
///
/// The anchor is the first file not wholly above the bar, and where its top
/// was. When something has moved the scroll since, on purpose, that place
/// stands instead: a folded file kept under its head, a jump to a line.
///
/// A file jumped to from the tree is held under the bar until the page is
/// scrolled by hand (`PIN`), however the files around it settle: near the
/// end, the page is too short at first to bring it up there, and the file
/// before it would be the anchor.
///
/// And while the button is down in a file's lines, the page does not move
/// unless the wheel moves it: a press there is for a line or for words, and
/// the page scrolling under the pointer turned a click into a selection of
/// everything between where it was pressed and where the page left it (see
/// `stayPut` in panes/sides.ts for what had scrolled it).
function useKeptPlace(
  scroller: React.RefObject<HTMLDivElement | null>,
  list: React.RefObject<HTMLDivElement | null>,
  shown: unknown,
) {
  useEffect(() => {
    const scroll = scroller.current;
    const root = list.current;
    if (!scroll || !root) return;
    let anchor: { el: Element; top: number; at: number } | null = null;
    let pinned: Element | null = null;
    // Where the page was when the button went down in a file's lines.
    let pressed: number | null = null;
    const line = () => scroll.getBoundingClientRect().top + scroll.clientTop + barHeight(root);
    const mark = () => {
      anchor = null;
      // Under another tab, the files are not laid out.
      if (scroll.clientHeight === 0) return;
      const at = line();
      const files = root.querySelectorAll(":scope > .pull-file-section");
      // In order down the page, so the first one past the line is found by
      // halving. Past it by more than a rounding: a file brought to the top
      // has the one before it ending at the line, or a fraction under it.
      let lo = 0;
      let hi = files.length;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if (files[mid]!.getBoundingClientRect().bottom > at + 2) hi = mid;
        else lo = mid + 1;
      }
      const el = files[lo];
      if (el) anchor = { el, top: el.getBoundingClientRect().top, at: scroll.scrollTop };
    };
    const hold = () => {
      if (pinned?.isConnected && scroll.clientHeight > 0) {
        const off = pinned.getBoundingClientRect().top - line();
        if (Math.abs(off) >= 1) scroll.scrollTop += off;
        return mark();
      }
      if (anchor && anchor.el.isConnected && scroll.scrollTop === anchor.at && scroll.clientHeight > 0) {
        const moved = anchor.el.getBoundingClientRect().top - anchor.top;
        if (Math.abs(moved) >= 1) scroll.scrollTop += moved;
      }
      // Its own correction stands, under a press as well.
      if (pressed !== null) pressed = scroll.scrollTop;
      mark();
    };
    const press = (e: PointerEvent) => {
      pressed = (e.target as Element).closest(".pull-monaco") ? scroll.scrollTop : null;
    };
    const release = () => {
      pressed = null;
    };
    const scrolled = () => {
      if (pressed !== null && Math.abs(scroll.scrollTop - pressed) >= 1) scroll.scrollTop = pressed;
      mark();
    };
    const sized = new ResizeObserver(hold);
    for (const el of root.children) sized.observe(el);
    // A file added later, as the list is read.
    const added = new MutationObserver((changes) => {
      for (const c of changes) for (const n of c.addedNodes) if (n instanceof Element) sized.observe(n);
    });
    added.observe(root, { childList: true });
    scroll.addEventListener("scroll", scrolled, { passive: true });
    scroll.addEventListener("pointerdown", press, { capture: true, passive: true });
    scroll.addEventListener("wheel", release, { passive: true });
    window.addEventListener("pointerup", release, true);
    window.addEventListener("pointercancel", release, true);
    const pin = (e: Event) => {
      pinned = e.target as Element;
    };
    const unpin = () => {
      pinned = null;
    };
    const hands = ["wheel", "pointerdown", "keydown", "touchstart"] as const;
    root.addEventListener(PIN, pin);
    for (const h of hands) scroll.addEventListener(h, unpin, { passive: true });
    mark();
    return () => {
      sized.disconnect();
      added.disconnect();
      scroll.removeEventListener("scroll", scrolled);
      scroll.removeEventListener("pointerdown", press, true);
      scroll.removeEventListener("wheel", release);
      window.removeEventListener("pointerup", release, true);
      window.removeEventListener("pointercancel", release, true);
      root.removeEventListener(PIN, pin);
      for (const h of hands) scroll.removeEventListener(h, unpin);
    };
  }, [scroller, list, shown]);
}

/// A diff's text as GitHub sets it on a pull request: 12px, in 24px rows.
const GITHUB_DIFF = { fontSize: 12, lineHeight: 24 } as const;

/// What a comment being written is on: lines of one side, and the words
/// picked out on them when it is not whole lines.
type Spot = {
  editor: monaco.editor.ICodeEditor;
  line: number;
  end: number;
  old: boolean;
  /// Where the words start on `line` and the column after they end on `end`.
  columns?: [number, number];
  text?: string;
  /// The first line, to show what it is on.
  excerpt: string;
};

/// What a selection in one of the editors is on. One that ends at the start
/// of a line, as dragging down the line numbers does, is of the lines before
/// it; one that takes each line from its start to its end is of those lines.
function spotOf(editor: monaco.editor.ICodeEditor, old: boolean, s: monaco.Selection): Spot | null {
  const model = editor.getModel();
  if (!model || s.isEmpty()) return null;
  const end = s.endColumn === 1 && s.endLineNumber > s.startLineNumber ? s.endLineNumber - 1 : s.endLineNumber;
  const excerpt = model.getLineContent(s.startLineNumber);
  const whole =
    s.startColumn <= model.getLineFirstNonWhitespaceColumn(s.startLineNumber) &&
    (end < s.endLineNumber || s.endColumn >= model.getLineMaxColumn(end));
  if (whole) return { editor, line: s.startLineNumber, end, old, excerpt };
  const text = model.getValueInRange(s);
  if (!text.trim()) return null;
  return { editor, line: s.startLineNumber, end, old, columns: [s.startColumn, s.endColumn], text, excerpt };
}

/// Words as a Markdown quote, for somewhere that only takes whole lines.
const quote = (text: string) =>
  text
    .trim()
    .split("\n")
    .map((l) => `> ${l}`)
    .join("\n");

function spotName(w: Spot): string {
  const lines = w.end > w.line ? `Lines ${w.line}–${w.end}` : `Line ${w.line}`;
  return `${lines}${w.old ? " as it was" : ""}`;
}

/// Something drawn between an editor's lines, after `after`: a Monaco view
/// zone as tall as what is in it, as a draft's card is.
function LineZone({
  editor,
  after,
  children,
}: {
  editor: monaco.editor.ICodeEditor;
  after: number;
  children: React.ReactNode;
}) {
  const [node] = useState(() => {
    const n = document.createElement("div");
    n.className = "draft-zone";
    // Monaco takes a press in its lines for itself, and the focus with it.
    for (const type of ["mousedown", "pointerdown", "click", "dblclick", "contextmenu"]) {
      n.addEventListener(type, (e) => e.stopPropagation());
    }
    return n;
  });
  const [width, setWidth] = useState(() => visible(editor));
  useEffect(() => {
    setWidth(visible(editor));
    const sub = editor.onDidLayoutChange(() => setWidth(visible(editor)));
    return () => sub.dispose();
  }, [editor]);
  useEffect(() => {
    const zone: monaco.editor.IViewZone = { afterLineNumber: after, heightInPx: 160, domNode: node };
    let id = "";
    editor.changeViewZones((acc) => {
      id = acc.addZone(zone);
    });
    // On the next frame, as a draft's zone is: laid out inside the
    // observer's callback, it would resize what it observes.
    const seen = new ResizeObserver(() =>
      requestAnimationFrame(() => {
        const h = (node.firstElementChild as HTMLElement | null)?.offsetHeight;
        if (!h || Math.abs(h + 8 - (zone.heightInPx ?? 0)) < 2) return;
        zone.heightInPx = h + 8;
        editor.changeViewZones((a) => a.layoutZone(id));
      }),
    );
    if (node.firstElementChild) seen.observe(node.firstElementChild);
    return () => {
      seen.disconnect();
      editor.changeViewZones((a) => a.removeZone(id));
    };
  }, [editor, after, node]);
  return createPortal(
    <div className="draft-zone-card" style={{ width }}>
      {children}
    </div>,
    node,
  );
}

function FileSides({
  tracker,
  files,
  file,
  threads,
  estimate,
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
  /// How tall it is taken to be until it is drawn: see `FileSection`.
  estimate: number;
  /// One to scroll to once it is shown, and when it was asked for.
  line: number | null;
  jumpAt: number;
  talk: Talk;
  drafts: Drafts;
  /// The review's drafts on this file.
  fileDrafts: ReviewDraft[];
  /// Null where a line is not to be commented on: a click on its number
  /// then starts nothing.
  onLineComment: ((body: string, on: PullLine) => Promise<boolean>) | null;
}) {
  const [sides, setSides] = useState<FileDiff | null>(() => sidesSeen.get(sidesKey(files, file)) ?? null);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState<monaco.editor.ICodeEditor | null>(null);
  // The side as it was, for a draft on a line the pull request removes.
  const [was, setWas] = useState<monaco.editor.ICodeEditor | null>(null);
  const [writing, setWriting] = useState<Spot | null>(null);
  // Words picked out, which the button beside them would comment on.
  const [picked, setPicked] = useState<Spot | null>(null);
  const [draft, setDraft] = useState("");
  /// Whether its lines are drawn as they will stay: see `Shown::ready`.
  const [settled, setSettled] = useState(false);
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
  const writes = onLineComment !== null;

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
      scrollbar: { vertical: "hidden", horizontal: "hidden", handleMouseWheel: false, alwaysConsumeMouseWheel: false },
      // As GitHub draws a file's diff in its card: a long line wraps rather
      // than running off under a scrollbar, and beside the code there are
      // only its line numbers. No overview strip down the right, no revert
      // arrows or folding column in the gutter, no box round the line the
      // cursor is on, no indent guides.
      wordWrap: "on",
      diffWordWrap: "on",
      renderOverviewRuler: false,
      overviewRulerLanes: 0,
      overviewRulerBorder: false,
      renderGutterMenu: false,
      renderMarginRevertIcon: false,
      folding: false,
      renderLineHighlight: "none",
      guides: { indentation: false },
      lineNumbersMinChars: 3,
      ...GITHUB_DIFF,
    });
    // Its height follows its content: the lines, the folds opened and shut,
    // and the drafts drawn between the lines. Not before the sides are
    // compared, though: until then both whole files are drawn, every line
    // of them, and the card would grow to their height and shrink again
    // when the unchanged stretches fold, moving everything under it.
    const editors = [shown.now, shown.was].filter((x): x is monaco.editor.ICodeEditor => x !== null);
    let ready = false;
    const fit = () => {
      if (!ready) return;
      const h = Math.max(...editors.map((x) => x.getContentHeight()));
      const px = `${Math.ceil(h) + 2}px`;
      if (element.style.height !== px) element.style.height = px;
    };
    const sizes = editors.map((x) => x.onDidContentSizeChange(fit));
    let live = true;
    void shown.ready.then(() => {
      if (!live) return;
      ready = true;
      fit();
      setSettled(true);
    });
    // Settings' code size is handed to every editor when it changes; these
    // keep GitHub's, and only take the face.
    const sized = onLook(() => editors.forEach((x) => x.updateOptions(GITHUB_DIFF)));
    const clicks = (
      [
        [shown.now, false],
        [shown.was, true],
      ] as const
    ).flatMap(([editor, old]) => {
      if (!editor || !writes) return [];
      // A press on the line numbers selects that line, and a drag down them
      // the lines it passes, as Monaco does; let go, a comment starts on
      // them. In the text, a selection offers the button beside it.
      let fromGutter = false;
      return [
        editor.onMouseDown((e) => {
          if (!GUTTER.has(e.target.type) || !e.target.position) return;
          fromGutter = true;
          setPicked(null);
          window.addEventListener(
            "mouseup",
            () =>
              requestAnimationFrame(() => {
                fromGutter = false;
                const at = editor.getSelection();
                const spot = at && spotOf(editor, old, at);
                if (spot) setWriting({ ...spot, columns: undefined, text: undefined });
              }),
            { once: true },
          );
        }),
        editor.onDidChangeCursorSelection((e) => {
          if (fromGutter) return;
          const spot = spotOf(editor, old, e.selection);
          setPicked((p) => (spot ? spot : p?.editor === editor ? null : p));
        }),
      ];
    });
    setNow(shown.now ?? shown.was);
    setWas(shown.now ? shown.was : null);
    return () => {
      live = false;
      setSettled(false);
      clicks.forEach((c) => c.dispose());
      sizes.forEach((c) => c.dispose());
      sized();
      setNow(null);
      setWas(null);
      setWriting(null);
      setPicked(null);
      shown.dispose();
    };
  }, [sides, file.path, unfold, writes, estimate]);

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

  // The page scrolls, not the editor: to the line, a little below the top,
  // once the unchanged stretches above it have folded.
  useEffect(() => {
    const element = host.current;
    const scroll = element?.closest(".pull-screen-body");
    if (!now || !settled || !line || !element || !scroll) return;
    const at = now.getTopForLineNumber(line);
    const offset = element.getBoundingClientRect().top - scroll.getBoundingClientRect().top;
    scroll.scrollTo({ top: scroll.scrollTop + offset + at - 160 });
  }, [now, settled, line, jumpAt]);

  // Under the line it is on, which may be at the bottom of the scroll.
  useEffect(() => {
    if (!writing) return;
    requestAnimationFrame(() => compose.current?.scrollIntoView({ block: "nearest", behavior: "smooth" }));
  }, [writing]);

  const write = (spot: Spot) => {
    setPicked(null);
    setWriting(spot);
  };

  /// The lines being written about, as a draft of your own in the review
  /// rather than a comment straight onto the pull request. A draft is on
  /// lines, so the words picked out go at the top of it, quoted.
  const keep = () => {
    if (!writing) return;
    const body = writing.text ? `${quote(writing.text)}\n\n${draft}` : draft;
    void drafts
      .change({
        do: "add",
        path: bare(file.path),
        line: writing.line,
        ...(writing.end > writing.line ? { end_line: writing.end } : {}),
        side: writing.old ? "old" : "new",
        body,
      })
      .then((ok) => ok && (setWriting(null), setDraft("")));
  };

  const send = () => {
    if (!writing || !onLineComment) return;
    const on: PullLine = { path: file.path, line: writing.line, old: writing.old };
    if (writing.end > writing.line) on.end_line = writing.end;
    if (writing.columns && writing.text) {
      on.columns = writing.columns;
      on.text = writing.text;
    }
    void onLineComment(draft, on).then((ok) => ok && (setWriting(null), setDraft("")));
  };

  if (error) return <p className="error">{error}</p>;
  // As tall as it is guessed to be, as it was before it came near, so that
  // reading it does not move what is under it twice.
  if (!sides) {
    return (
      <div className="pull-file-waiting" style={{ height: estimate }}>
        <Waiting />
      </div>
    );
  }
  if (sides.binary) {
    return <Empty icon={NotText} note="Binary, or too large to show here; it is on the forge's page" />;
  }
  return (
    <>
      {/* The guess until `fit` measures it, which then keeps the height
          it had when the editor is made again. */}
      <div className="monaco pull-monaco" ref={host} style={{ height: estimate }} />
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
      {picked && !writing && (
        <PickedButton
          editor={picked.editor}
          line={picked.end}
          column={picked.columns ? picked.columns[1] : (picked.editor.getModel()?.getLineMaxColumn(picked.end) ?? 1)}
          onComment={() => write(picked)}
        />
      )}
      {writing && (
        <LineZone editor={writing.editor} after={writing.end}>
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
              <span className="hint">{spotName(writing)}</span>
              <code>{(writing.text ?? writing.excerpt).trim()}</code>
            </p>
            <MarkdownBox
              rows={3}
              autoFocus
              placeholder={`Comment on ${writing.text ? "what is selected" : writing.end > writing.line ? "these lines" : "this line"}, in Markdown. Ctrl+Enter sends it.`}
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
        </LineZone>
      )}
      {threads.length > 0 && (
        <ol className="timeline pull-file-threads">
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
