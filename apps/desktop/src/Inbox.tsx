// Your tickets and your pull requests, in a column at the window's right
// edge, so they are read beside the agent rather than in its place. Opened and
// folded by its toggle in the header over the conversation, beside the
// panel's (`shell/WorkspaceHeader.tsx`), by the sidebar's foot, where each has
// its count, or by the shortcut; folded, it takes no room. A ticket or pull
// request opened from here is read in the middle of the window, where a
// worktree would be (`TicketPanel`, `PullPanel` in App).
//
// Always there when open, whatever worktree is selected and whatever screen is
// showing, because the question it answers ("what is mine right now?") is not
// about the worktree in front of you. Its top is T3 Code's right panel: a tab
// for each of the two, with its count, level with the headers beside it.
//
// Every tracker is asked the same thing, what is assigned to you or created by
// you, so that part means the same thing whichever tracker it reads.
//
// **Two views, two groups each.** Tickets assigned to you and tickets you
// created; pull requests waiting on you (a review asked of you, or assigned
// to you) and pull requests you opened. A row in both groups is in the first,
// because that is the half that asks something of you. Under yours,
// everybody else's open pull requests, where a tracker reads a repository, a
// GitHub host of its own or an Azure DevOps project: not counted in the tab,
// and never a notification, because none of them is yours. A Jira tracker's JQL
// filters are a group each, between the two, holding every ticket they match,
// yours included; and a tracker can leave out what you created, so with none
// showing it the group is gone. The header switches
// between tickets and pull requests rather than stacking them, so neither is
// scrolled past to reach the other.
//
// **A row knows its worktree.** A ticket a session was started from, or a pull
// request whose branch a worktree is working on, shows that worktree and its
// agent's state, and selects it on a click. A row with none has the start
// button instead, and starting is the create form, filled in. A pull request
// starts in a project that is a clone of its repository, on its own branch,
// either to work on it or to review it.

import { Fragment, useMemo, useRef, useState } from "react";

import { messageOf } from "./api";
import { Avatar, PeopleFrom } from "./Avatar";
import { useButtonMenu, useContextMenu, copy, type MenuItem } from "./ContextMenu";
import { Empty } from "./Empty";
import type { ConfiguredTracker } from "./gen/ConfiguredTracker";
import type { Inbox } from "./gen/Inbox";
import type { Project } from "./gen/Project";
import type { PullRequest as Pull } from "./gen/PullRequest";
import type { Relation } from "./gen/Relation";
import type { Session } from "./gen/Session";
import type { Task } from "./gen/Task";
import { cn } from "./lib/cn";
import { useBareTabs } from "./useBareTabs";
import {
  PULL_SORTS,
  TICKET_SORTS,
  sortPulls,
  sortTickets,
  type PullSort,
  type TicketSort,
} from "./inboxSort";
import type { InboxView } from "./prefs";
import type { PullStart } from "./Pull";
import {
  Branch,
  Chevron,
  Comments,
  Conflicts,
  Copy,
  Elsewhere,
  Failing,
  Fork,
  More,
  Passing,
  Pending,
  PullDraft,
  PullRequest,
  Refresh,
  Review,
  Sprout,
  Start,
  Tracker,
} from "./icons";
import { pullName } from "./inboxNotify";
import { openExternal } from "./open";
import { type Stacked, stackOrder, stacks } from "./stacks";
import { statusOf } from "./Tree";
import { ago } from "./Ticket";

/// Pull requests' groups: waiting on you, then what a Jira review queue holds
/// for anybody to pick (when a tracker has one), then yours, then everybody
/// else's (when a tracker read any).
function pullGroups(queue: boolean, others: boolean): { key: string; relation: Relation; label: string }[] {
  return [
    { key: "assigned", relation: "assigned", label: "Waiting on me" },
    ...(queue ? [{ key: "queue", relation: "matched" as Relation, label: "Ready for review" }] : []),
    { key: "created", relation: "created", label: "Created by me" },
    ...(others ? [{ key: "others", relation: "other" as Relation, label: "Everyone else" }] : []),
  ];
}

/// The tickets' groups: yours, then each JQL filter by name in the order the
/// trackers list them (two trackers' filters of one name are one group), then
/// what you created -- when a tracker still shows it *and* there is something
/// in it. Hiding it on one tracker left the group on screen, empty, whenever
/// another tracker (a GitHub one with no issues of yours, say) still had it on;
/// an empty "assigned to me" is news, an empty "created by me" is not.
function ticketGroups(
  trackers: ConfiguredTracker[] | null,
  tasks: Task[],
): { key: string; label: string; holds: (t: Task) => boolean }[] {
  const filters = [
    ...new Set((trackers ?? []).flatMap((t) => t.source.jql_filters.map((f) => f.name))),
  ];
  const created =
    (trackers === null || trackers.some((t) => !t.source.hide_created)) &&
    tasks.some((t) => t.relation === "created");
  return [
    { key: "assigned", label: "Assigned to me", holds: (t) => t.relation === "assigned" },
    ...filters.map((name) => ({
      key: `filter:${name}`,
      label: name,
      holds: (t: Task) => t.filters.includes(name),
    })),
    ...(created
      ? [{ key: "created", label: "Created by me", holds: (t: Task) => t.relation === "created" }]
      : []),
  ];
}

export function InboxBar({
  width,
  shut,
  view,
  inbox,
  reading,
  error,
  trackers,
  signedIn,
  sessions,
  projects,
  currentProject,
  showing,
  showingPull,
  ticketSort,
  pullSort,
  onSort,
  onShut,
  onView,
  onRefresh,
  onSetup,
  onSelect,
  onShow,
  onShowPull,
  onStart,
  onStartPull,
  onPick,
}: {
  /// How wide, in pixels. From the window's own preferences and written by
  /// the handle on the column's left edge.
  width: number;
  /// The groups that are shut, by `tickets:assigned`-style key.
  shut: string[];
  /// Tickets or pull requests: the one being shown.
  view: InboxView;
  /// The last read. `null` before the first one has answered.
  inbox: Inbox | null;
  /// A read is in flight.
  reading: boolean;
  /// Why the last read could not be made at all: hura cloud did not answer,
  /// say. A tracker that could not be read is a warning in `inbox`.
  error: string | null;
  /// The hura cloud account's trackers. `null` until they have been read.
  trackers: ConfiguredTracker[] | null;
  /// Whether this computer is signed in to hura cloud, which trackers need.
  /// `null` until that is known.
  signedIn: boolean | null;
  sessions: Session[];
  projects: Project[];
  /// The selected worktree's project, which is the likeliest answer to where
  /// a ticket should be started, so it is first on the start menu.
  currentProject: string | null;
  /// The ticket or pull request open beside the column, if any.
  showing: Task | null;
  showingPull: Pull | null;
  /// The order each page's groups are read in.
  ticketSort: TicketSort;
  pullSort: PullSort;
  onSort: (sort: { ticketSort: TicketSort } | { pullSort: PullSort }) => void;
  onShut: (shut: string[]) => void;
  /// Show the other one.
  onView: (view: InboxView) => void;
  onRefresh: () => void;
  onSetup: () => void;
  onSelect: (session: string) => void;
  /// Read a Jira ticket beside the column.
  onShow: (task: Task) => void;
  /// Read a pull request beside the column.
  onShowPull: (pull: Pull) => void;
  onStart: (project: Project, task: Task) => void;
  onStartPull: (project: Project, pull: Pull, mode: PullStart) => void;
  /// Pick one waiting in a review queue, by its ticket. Rejects with why.
  onPick: (pull: Pull) => Promise<void>;
}) {
  const tasks = useMemo(() => sortTickets(inbox?.tasks ?? [], ticketSort), [inbox, ticketSort]);
  const pulls = useMemo(() => sortPulls(inbox?.pulls ?? [], pullSort), [inbox, pullSort]);
  // Missing from a hura cloud from before there were any.
  const others = useMemo(() => sortPulls(inbox?.others ?? [], pullSort), [inbox, pullSort]);
  // Which are stacked on which, across every group: see `stacks.ts`.
  const stacked = useMemo(() => stacks([...(inbox?.pulls ?? []), ...(inbox?.others ?? [])]), [inbox]);
  const moreMenu = useButtonMenu();
  // The tabs' names, until they do not fit: then each is its glyph and its
  // count. On Windows and Linux the column's top loses the window's buttons'
  // width, and at its usual width the names no longer fit beside them.
  const strip = useRef<HTMLDivElement>(null);
  const bare = useBareTabs(strip, `${inbox === null}:${tasks.length}:${pulls.length}`);

  const none = trackers !== null && trackers.length === 0;
  // Pull requests come from GitHub and Azure DevOps. With only Jira or Fizzy
  // set up, their view says where they would come from rather than sitting
  // empty.
  const forges =
    trackers?.some((t) => t.source.kind === "git-hub" || t.source.kind === "azure-dev-ops") ?? false;
  const queue =
    (trackers?.some((t) => t.source.review) ?? false) || pulls.some((p) => p.relation === "matched");
  const isShut = (key: string) => shut.includes(key);
  const toggle = (key: string) =>
    onShut(isShut(key) ? shut.filter((k) => k !== key) : [...shut, key]);

  return (
    // T3 Code's right panel: the canvas, a hairline down its left edge, and
    // the tabs as its top, level with the headers beside it.
    <aside className="inbox" style={{ width }} aria-label="Your tickets and pull requests">
      <header className="inbox-head" data-tauri-drag-region="deep">
        <div
          ref={strip}
          data-tw
          role="tablist"
          aria-label="Mine"
          // All the room up to the buttons, so that it can be told the names
          // fit again when the column is widened.
          className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          {(
            [
              ["tickets", Tracker, "Tickets", tasks.length],
              ["pulls", PullRequest, "Pull Requests", pulls.length],
            ] as const
          ).map(([v, Mark, label, count]) => (
            <button
              key={v}
              role="tab"
              aria-selected={view === v}
              aria-label={inbox === null ? label : `${label}, ${count}`}
              title={bare ? label : undefined}
              className={cn(
                "inline-flex h-6 shrink-0 cursor-pointer items-center gap-1.5 rounded-md pl-1.5 text-xs whitespace-nowrap",
                bare ? "pr-1.5" : "pr-2",
                view === v
                  ? "bg-accent text-foreground"
                  : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
              )}
              onClick={() => onView(v)}
            >
              <Mark className="size-3 shrink-0" />
              {!bare && <span>{label}</span>}
              {inbox !== null && <span className="text-muted-foreground tabular-nums">{count}</span>}
            </button>
          ))}
        </div>
        {/* The neutral spinner every pane fetching its own contents shows, not
            the agent's: the trackers being re-read is not an agent working.
            Always in the row and only hidden, so a read does not take its
            width from the tabs and turn their names off and on each time. */}
        <Sprout
          className="spin inbox-reading"
          role="status"
          aria-label="Loading"
          style={reading ? undefined : { visibility: "hidden" }}
        />
        {/* The order and a fresh read share a menu, so the tabs keep their
            names a little longer beside the window's buttons. No fold button:
            the column's toggle is in the header, beside the panel's. */}
        <span className="inbox-tools">
          <button
            className="quiet-icon"
            title="Sort, or Read Them Again"
            disabled={none}
            onClick={moreMenu(() => [
              { heading: "Sort By" },
              ...(view === "tickets"
                ? TICKET_SORTS.map((o) => ({
                    label: o.label,
                    checked: o.value === ticketSort,
                    run: () => onSort({ ticketSort: o.value }),
                  }))
                : PULL_SORTS.map((o) => ({
                    label: o.label,
                    checked: o.value === pullSort,
                    run: () => onSort({ pullSort: o.value }),
                  }))),
              "separator",
              { label: "Read Them Again", icon: Refresh, disabled: reading, run: onRefresh },
            ])}
          >
            <More aria-label="More" />
          </button>
        </span>
      </header>

      <div className="inbox-body">
        {(error || (inbox?.warnings.length ?? 0) > 0) && (
          <div className="inbox-notes">
            {error && <p className="error">{error}</p>}
            {/* A tracker that could not be read is said out loud rather than
                leaving its rows quietly missing, which looks exactly like
                having nothing assigned. */}
            {inbox?.warnings.map((w) => (
              <p key={w} className="warn">
                {w}
              </p>
            ))}
          </div>
        )}

        {signedIn === false ? (
          <Empty icon={Tracker} note="Trackers need a hura cloud account">
            <button className="go" onClick={onSetup}>
              Sign In
            </button>
          </Empty>
        ) : none ? (
          <Empty icon={Tracker} note="No trackers yet">
            <button className="go" onClick={onSetup}>
              Add a Tracker
            </button>
          </Empty>
        ) : view === "tickets" ? (
          ticketGroups(trackers, tasks).map((g) => {
            const key = `tickets:${g.key}`;
            const rows = tasks.filter(g.holds);
            return (
              <Group
                key={key}
                label={g.label}
                count={rows.length}
                open={!isShut(key)}
                loading={inbox === null}
                onToggle={() => toggle(key)}
              >
                {rows.map((t) => (
                  <TicketRow
                    key={`${t.tracker}:${t.id}`}
                    task={t}
                    session={ticketSession(t, sessions)}
                    projects={projects}
                    currentProject={currentProject}
                    on={showing?.tracker === t.tracker && showing.key === t.key}
                    onSelect={onSelect}
                    onShow={onShow}
                    onStart={onStart}
                  />
                ))}
              </Group>
            );
          })
        ) : !forges && trackers !== null ? (
          <p className="inbox-hint">
            Pull requests come from GitHub and Azure DevOps trackers.{" "}
            <button className="link" onClick={onSetup}>
              Add One
            </button>
          </p>
        ) : (
          pullGroups(queue, others.length > 0).map((g) => {
            const key = `pulls:${g.key}`;
            const rows = g.relation === "other" ? others : pulls.filter((p) => p.relation === g.relation);
            return (
              <Group
                key={key}
                label={g.label}
                count={rows.length}
                open={!isShut(key)}
                loading={inbox === null}
                onToggle={() => toggle(key)}
              >
                {stackOrder(rows, stacked).map(({ pull: p, depth }) => (
                  <PullRow
                    key={`${p.tracker}:${p.repo}:${p.id}`}
                    pull={p}
                    depth={depth}
                    stack={stacked.get(`${p.tracker}:${p.repo}:${p.id}`) ?? null}
                    session={pullSession(p, sessions)}
                    projects={pullProjects(p, projects)}
                    on={samePull(showingPull, p)}
                    onSelect={onSelect}
                    onShow={onShowPull}
                    onStart={onStartPull}
                    onPick={onPick}
                  />
                ))}
              </Group>
            );
          })
        )}
      </div>
    </aside>
  );
}

/// One group, shut by a click on its name.
function Group({
  label,
  count,
  open,
  loading,
  onToggle,
  children,
}: {
  label: string;
  count: number;
  open: boolean;
  /// Nothing has been read yet, which is not the same as nothing there.
  loading: boolean;
  onToggle: () => void;
  children: React.ReactNode;
}) {
  return (
    <section className="inbox-group">
      <button className="inbox-group-head" aria-expanded={open} onClick={onToggle}>
        <Chevron open={open} />
        <span>{label}</span>
        <span className="inbox-count">{loading ? "" : count}</span>
      </button>
      {open && count > 0 && <ul className="inbox-rows">{children}</ul>}
      {open && count === 0 && !loading && <p className="inbox-none">Nothing</p>}
    </section>
  );
}

function TicketRow({
  task,
  session,
  projects,
  currentProject,
  on,
  onSelect,
  onShow,
  onStart,
}: {
  task: Task;
  session: Session | null;
  projects: Project[];
  currentProject: string | null;
  on: boolean;
  onSelect: (session: string) => void;
  onShow: (task: Task) => void;
  onStart: (project: Project, task: Task) => void;
}) {
  const menu = useContextMenu();
  const startMenu = useButtonMenu();
  // A Jira ticket or a Fizzy card is read here; the others are still read in
  // the browser.
  const readsHere = task.kind === "jira" || task.kind === "fizzy";
  const open = () => (readsHere ? onShow(task) : openExternal(task.url));
  // The selected worktree's project first: that is where a ticket picked
  // while looking at it most likely belongs.
  const ordered = [...projects].sort(
    (a, b) => Number(b.name === currentProject) - Number(a.name === currentProject),
  );
  const starts: MenuItem[] = ordered.map((p) => ({
    label: `Start in ${p.name}`,
    icon: Start,
    run: () => onStart(p, task),
  }));
  const menuProps = menu(() => [
    ...(readsHere ? [{ label: "Open", run: () => onShow(task) }] : []),
    { label: "Open in the Browser", icon: Elsewhere, run: () => openExternal(task.url) },
    ...(session ? [{ label: `Go to ${session.title ?? session.name}`, run: () => onSelect(session.name) }] : []),
    ...(starts.length > 0 ? (["separator", ...starts] as MenuItem[]) : []),
    "separator",
    { label: "Copy Key", icon: Copy, hint: task.key, run: () => copy(task.key) },
    { label: "Copy Link", icon: Copy, run: () => copy(task.url) },
  ]);
  const updated = ago(task.updated);
  const comments = task.comments ?? 0;

  return (
    <li
      className={`inbox-row${on ? " on" : ""}`}
      tabIndex={0}
      aria-current={on ? "true" : undefined}
      title={`${task.key} ${task.title}\n${task.tracker}`}
      onClick={(e) => {
        if ((e.target as HTMLElement).closest("button")) return;
        open();
      }}
      onContextMenu={menuProps.onContextMenu}
      onKeyDown={(e) => {
        if (e.key === "Enter" && e.target === e.currentTarget) open();
        else menuProps.onKeyDown(e);
      }}
    >
      {/* Layout 3 of docs/design/inbox.html: what it is, ringed in the
          colour of where it stands; the title on one line and its age; and
          under them one sentence, where a state is a word in its colour
          rather than a pill. */}
      <span className={`inbox-lead ticket ${statusTone(task.status)}`} aria-hidden>
        <Tracker />
      </span>
      <p className="inbox-row-title">{task.title}</p>
      {updated && (
        <span className="inbox-age" title={`Updated ${task.updated ?? ""}`}>
          {short(updated)}
        </span>
      )}
      <div className="inbox-line">
        <Said
          parts={[
            <span key="key" className="inbox-key">
              {task.key}
            </span>,
            <b key="status" className={statusTone(task.status)}>
              {task.status}
            </b>,
            task.item_type && (
              <span key="type" className="inbox-gives">
                {task.item_type}
              </span>
            ),
          ]}
        />
        {/* The rest as marks against the right edge, in the same order on
            every row: the worktree on it (or, under the pointer, starting
            one), what is rarer, then the comments. */}
        <span className="inbox-marks ticket">
          <span className="inbox-slot extra">
            {!readsHere && (
              <span title="Opens in the browser">
                <Elsewhere aria-label="Opens in the browser" />
              </span>
            )}
          </span>
          <span className="inbox-slot work">
            {session ? (
              <Worktree session={session} onSelect={onSelect} />
            ) : (
            <button
              className="quiet-icon inbox-start"
              disabled={projects.length === 0}
              title={
                projects.length === 0
                  ? "Make a project first"
                  : projects.length === 1
                    ? `Start a Worktree for It in ${projects[0]!.name}`
                    : "Start a Worktree for It"
              }
              onClick={(e) => {
                if (projects.length === 1) onStart(projects[0]!, task);
                else startMenu(() => starts)(e);
              }}
            >
              <Start aria-label="Start" />
            </button>
            )}
          </span>
          <span className="inbox-slot count">
            {comments > 0 && (
              <span
                className="inbox-count"
                title={`${comments} ${comments === 1 ? "comment" : "comments"}${task.last_commenter ? `, the last by ${task.last_commenter}` : ""}`}
              >
                <Comments aria-hidden />
                {comments}
              </span>
            )}
          </span>
        </span>
      </div>
    </li>
  );
}

function PullRow({
  pull,
  depth,
  stack,
  session,
  projects,
  on,
  onSelect,
  onShow,
  onStart,
  onPick,
}: {
  pull: Pull;
  /// How far under the pull request it is stacked on it is drawn, when that
  /// one is just above it in the same group.
  depth: number;
  stack: Stacked | null;
  session: Session | null;
  /// The projects that are clones of its repository.
  projects: Project[];
  on: boolean;
  onSelect: (session: string) => void;
  onShow: (pull: Pull) => void;
  onStart: (project: Project, pull: Pull, mode: PullStart) => void;
  onPick: (pull: Pull) => Promise<void>;
}) {
  const menu = useContextMenu();
  const startMenu = useButtonMenu();
  const ticket = pull.ticket;
  // Waiting in a review queue for anybody: picking it is the first thing.
  const pickable = pull.relation === "matched" && ticket !== undefined;
  const [picking, setPicking] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const pick = () => {
    setPicking(true);
    setRefused(null);
    onPick(pull)
      .catch((e: unknown) => setRefused(messageOf(e)))
      .finally(() => setPicking(false));
  };
  // Two ways in each project: work on it, or review it.
  const starts: MenuItem[] = pull.fork
    ? []
    : projects.flatMap((p) => [
        {
          label: projects.length > 1 ? `Work on It in ${p.name}` : "Work on It",
          icon: Start,
          run: () => onStart(p, pull, "work"),
        },
        {
          label: projects.length > 1 ? `Review It in ${p.name}` : "Review It",
          icon: Review,
          run: () => onStart(p, pull, "review"),
        },
        {
          label: projects.length > 1 ? `Review in Background in ${p.name}` : "Review in Background",
          icon: Review,
          run: () => onStart(p, pull, "background"),
        },
      ]);
  const menuProps = menu(() => [
    { label: "Open", run: () => onShow(pull) },
    ...(pickable ? [{ label: `Pick It (${ticket.key})`, icon: Review, run: pick }] : []),
    { label: "Open in the Browser", icon: Elsewhere, run: () => openExternal(pull.url) },
    ...(ticket
      ? [{ label: `Open ${ticket.key} in the Browser`, icon: Elsewhere, run: () => openExternal(ticket.url) }]
      : []),
    ...(session ? [{ label: `Go to ${session.title ?? session.name}`, run: () => onSelect(session.name) }] : []),
    ...(starts.length > 0 && !session ? (["separator", ...starts] as MenuItem[]) : []),
    "separator",
    { label: "Copy Branch", icon: Copy, hint: pull.branch, run: () => copy(pull.branch) },
    { label: "Copy Link", icon: Copy, run: () => copy(pull.url) },
  ]);
  const updated = ago(pull.updated);
  const Mark = pull.draft ? PullDraft : PullRequest;
  const open = () => onShow(pull);
  const review = reviewOf(pull);

  return (
    <li
      className={`inbox-row pull${on ? " on" : ""}${depth > 0 ? " stacked" : ""}`}
      style={depth > 0 ? ({ "--depth": Math.min(depth, 3) } as React.CSSProperties) : undefined}
      tabIndex={0}
      aria-current={on ? "true" : undefined}
      title={`${pullName(pull)} ${pull.title}\n${pull.branch} → ${pull.base}${pull.author ? `\nby ${pull.author}` : ""}`}
      onClick={(e) => {
        if ((e.target as HTMLElement).closest("button")) return;
        open();
      }}
      onContextMenu={menuProps.onContextMenu}
      onKeyDown={(e) => {
        if (e.key === "Enter" && e.target === e.currentTarget) open();
        else menuProps.onKeyDown(e);
      }}
    >
      {/* Layout 3 of docs/design/inbox.html: who it is from, with the
          forge's mark on their picture in the colour of where it stands;
          the title on one line and its age; and under them one sentence,
          where a state is a word in its colour rather than a pill. */}
      <span className="inbox-lead person" aria-hidden>
        <PeopleFrom.Provider value={pull.tracker}>
          <Avatar
            name={pull.author || "?"}
            url={pull.author_avatar}
            title={pull.author ? `By ${pull.author}` : undefined}
          />
        </PeopleFrom.Provider>
        <Mark className={`inbox-lead-mark ${pull.draft ? "is-dim" : "is-ok"}`} />
      </span>
      <p className="inbox-row-title">{pull.title}</p>
      {updated && (
        <span
          className="inbox-age"
          title={`${pull.kind === "azure-dev-ops" ? "Opened" : "Updated"} ${pull.updated ?? ""}`}
        >
          {short(updated)}
        </span>
      )}
      <div className="inbox-line">
        <Said
          parts={[
            // Who it is from is the picture leading the row, named by its
            // tooltip: a login like `tobias-wadseth` left no room on the line.
            <span key="key" className="inbox-key">
              {pull.key}
            </span>,
            review && (
              <b key="review" className={review.tone} title={review.said}>
                {review.word}
              </b>
            ),
            // Where it is in a stack: what it is opened onto, a click away,
            // or for the bottom of one, how many are waiting on it.
            stack?.parent ? (
              <button
                key="stack"
                className="inbox-stack"
                title={`Stacked on ${pullName(stack.parent)} ${stack.parent.title}: merges after it`}
                onClick={() => onShow(stack.parent!)}
              >
                on {stack.parent.key}
              </button>
            ) : stack && stack.above > 0 ? (
              <span key="stack" className="inbox-stack-base" title="Opened onto by others, which merge after it">
                {stack.above} stacked on it
              </span>
            ) : null,
          ]}
        />
        {/* The rest as marks against the right edge, in the same order on
            every row, in their colours and named by their tooltips: the
            worktree on it (or, under the pointer, starting one), a fork and
            the ticket that handed it out, conflicts, the checks, the
            comments. */}
        <span className="inbox-marks pull">
          <span className="inbox-slot extra">
            {pull.fork && (
              <span title="Opened from a fork">
                <Fork aria-label="Fork" />
              </span>
            )}
            {ticket && (
              <button className="inbox-mark-button" title={`${ticket.key} in the browser`} onClick={() => openExternal(ticket.url)}>
                <Tracker aria-label={ticket.key} />
              </button>
            )}
          </span>
          <span className="inbox-slot work">
            {session ? (
              <Worktree session={session} onSelect={onSelect} />
            ) : (
              !pull.fork && (
                <button
                  className="quiet-icon inbox-start"
                  disabled={projects.length === 0}
                  title={projects.length === 0 ? `No project is a clone of ${pull.repo}` : "Start a Worktree on Its Branch"}
                  onClick={(e) => startMenu(() => starts)(e)}
                >
                  <Start aria-label="Start" />
                </button>
              )
            )}
          </span>
          <span className="inbox-slot">
            {pull.conflicts && (
              <span className="is-bad" title="Conflicts with its base">
                <Conflicts aria-label="Conflicts" />
              </span>
            )}
          </span>
          <span className="inbox-slot">
            <ChecksMark checks={pull.checks} />
          </span>
          <span className="inbox-slot count">
            {(pull.comments ?? 0) > 0 && (
              <span className="inbox-count" title={`${pull.comments} ${pull.comments === 1 ? "comment" : "comments"}`}>
                <Comments aria-hidden />
                {pull.comments}
              </span>
            )}
          </span>
        </span>
        {pickable && (
          <button
            className="quiet inbox-pick"
            disabled={picking}
            title={`Make ${ticket.key} yours to review: you as its reviewer, and the ticket moved on`}
            onClick={pick}
          >
            {picking ? "Picking…" : "Pick"}
          </button>
        )}
      </div>
      {refused && <p className="inbox-refused">{refused}</p>}
    </li>
  );
}

/// An age as a row's line says it: `3h`, the "ago" left to the tooltip.
function short(ago: string): string {
  return ago.replace(/ ago$/, "");
}

/// Where a ticket stands, from its status's words, since trackers name their
/// own: under way is the working blue, waiting on a review the attention
/// amber, done green, blocked red, and anything else grey. Prefixed, since
/// a bare `.working` is the spinner's class.
export function statusTone(status: string): string {
  const s = status.toLowerCase();
  if (/block/.test(s)) return "is-bad";
  if (/done|closed|resolved|complete|merged/.test(s)) return "is-ok";
  if (/review|qa|test|verif/.test(s)) return "is-attention";
  if (/progress|doing|develop|active|started|working/.test(s)) return "is-working";
  return "is-dim";
}

/// The checks as one mark. Nothing at all when the forge does not say, rather
/// than a mark that reads as "none ran".
export function ChecksMark({ checks }: { checks: Pull["checks"] }) {
  switch (checks) {
    case "passing":
      return (
        <span title="Checks passed">
          <Passing className="inbox-checks ok" aria-label="Checks passed" />
        </span>
      );
    case "failing":
      return (
        <span title="Checks failing">
          <Failing className="inbox-checks bad" aria-label="Checks failed" />
        </span>
      );
    case "pending":
      return (
        <span title="Checks running">
          <Pending className="inbox-checks running" aria-label="Checks running" />
        </span>
      );
    default:
      return null;
  }
}

/// Where the reviews stand, as a pill at the end of the top line: filled in
/// its colour for the two that decide something, approved and changes
/// requested, and outlined for the rest, so those two are seen down a list
/// at a glance. On the ones waiting on you the answer is you.
/// Where its reviews stand, as a short word in its colour on the row's line,
/// beside the marks' columns, and the whole of it in the tooltip: what you are waiting on, in amber; changes
/// asked for, in red; approved, in green; under way, in the plain grey.
export function reviewOf(pull: Pull): { word: string; said: string; tone: string } | null {
  if (pull.relation === "matched") return { word: "To pick", said: "Ready to be picked for review", tone: "is-attention" };
  if (pull.relation === "assigned")
    return pull.review_requested
      ? { word: "Review", said: "Your review is requested", tone: "is-attention" }
      : { word: "Assigned", said: "Assigned to you", tone: "is-attention" };
  switch (pull.review) {
    case "approved":
      return { word: "Approved", said: "Approved", tone: "is-ok" };
    case "changes-requested":
      return { word: "Changes", said: "Changes requested", tone: "is-bad" };
    case "pending":
      return { word: "In review", said: "Reviews under way", tone: "" };
    default:
      return null;
  }
}

/// A row's second line: its parts as one sentence, a dot between each. A
/// part marked `inbox-gives` (who, which number, a ticket's type) is cut
/// short first, so where it stands, the word in its colour, stays whole.
function Said({ parts }: { parts: React.ReactNode[] }) {
  const shown = parts.filter(Boolean);
  return (
    <span className="inbox-said">
      {shown.map((part, i) => (
        <Fragment key={i}>
          {i > 0 && <span className="inbox-sep">·</span>}
          {part}
        </Fragment>
      ))}
    </span>
  );
}

/// The worktree a row belongs to, as its agent's state and its name. A
/// button, because going there is what you do with it.
function Worktree({ session, onSelect }: { session: Session; onSelect: (name: string) => void }) {
  const name = session.title ?? session.name;
  const doing = statusOf(session.state)?.label;
  return (
    <button
      className={`inbox-mark-button ${sessionTone(session.state)}`}
      title={`On ${name}${doing ? `: ${doing.toLowerCase()}` : ""}. Go to it`}
      onClick={() => onSelect(session.name)}
    >
      <Branch aria-label={`On ${name}`} />
    </button>
  );
}

/// A worktree's name in the colour of what its agent is doing, as the
/// sidebar's dot is.
function sessionTone(state: Session["state"]): string {
  switch (state) {
    case "creating":
    case "seeding":
    case "running":
      return "is-working";
    case "waiting":
      return "is-attention";
    case "failed":
    case "dead":
      return "is-bad";
    default:
      return "";
  }
}

/// A Jira key, which a branch named after a ticket starts its last segment
/// with: `tobias/CODE-123-the-title`.
const JIRA_KEY = /^[A-Z][A-Z0-9_]+-\d+$/;

/// The worktree a ticket was started from, or failing that, one whose branch
/// is named after it. The second is how a branch made outside this window,
/// by the same convention, still finds its ticket.
export function ticketSession(task: Task, sessions: Session[]): Session | null {
  const live = sessions.filter((s) => s.state !== "dead");
  const started = live.find((s) => s.ticket?.tracker === task.tracker && s.ticket.key === task.key);
  if (started) return started;
  if (!JIRA_KEY.test(task.key)) return null;
  return (
    live.find((s) => {
      const last = s.work_branch.split("/").pop() ?? "";
      return last === task.key || last.startsWith(`${task.key}-`);
    }) ?? null
  );
}

/// The worktree a pull request came from: the same branch, in the same
/// repository.
export function pullSession(pull: Pull, sessions: Session[]): Session | null {
  const live = sessions.filter((s) => s.state !== "dead");
  return (
    live.find((s) => startedFrom(s, pull)) ??
    live.find((s) => onBranchOf(s, pull)) ??
    null
  );
}

/// The open pull request a worktree is on: the one it was started from, or
/// one whose branch it is working on in the same repository. Only the ones
/// the sidebar knows of, which are yours and the ones waiting on you.
export function sessionPull(session: Session, pulls: Pull[]): Pull | null {
  return (
    pulls.find((p) => startedFrom(session, p)) ??
    pulls.find((p) => onBranchOf(session, p)) ??
    null
  );
}

/// The projects a pull request can start in: the clones of its repository.
export function pullProjects(pull: Pull, projects: Project[]): Project[] {
  const repo = bare(pull.repo_url);
  return projects.filter((p) => bare(p.repo) === repo);
}

export function samePull(a: Pull | null, b: Pull): boolean {
  return a !== null && a.tracker === b.tracker && a.repo === b.repo && a.id === b.id;
}

function startedFrom(s: Session, p: Pull): boolean {
  return s.pull?.tracker === p.tracker && s.pull.repo === p.repo && s.pull.id === p.id;
}

function onBranchOf(s: Session, p: Pull): boolean {
  return s.work_branch === p.branch && bare(s.repo) === bare(p.repo_url);
}

/// A repository's address with what varies between two spellings of it taken
/// off: the scheme, a user before the host (Azure DevOps puts the organisation
/// there), `.git`, a trailing slash, and case. The scp-like form git uses for
/// SSH, `git@github.com:o/r.git`, has its colon read as the slash it stands
/// for, so a project cloned over SSH is still the repository its pull
/// requests name over HTTPS.
export function bare(url: string): string {
  const plain = url
    .trim()
    .toLowerCase()
    .replace(/^[a-z+]+:\/\//, "")
    .replace(/^[^@/]+@/, "")
    .replace(/\/+$/, "")
    .replace(/\.git$/, "");
  return /^[a-z0-9.-]+:[^/\d]/.test(plain) ? plain.replace(":", "/") : plain;
}
