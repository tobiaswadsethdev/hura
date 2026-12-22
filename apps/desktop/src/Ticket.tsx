// One ticket, read in full, in the middle of the window as a pull request is.
//
// The card says what a ticket is called and where it stands; this says what it
// is. Description, conversation, who asked for it and who has it: the reasons
// to open a ticket at all, which used to mean leaving the window for a browser.
// A Jira ticket or a Fizzy card is also changed here: its status from the
// pill under its title, which lists the workflow's ways out of it (a card's,
// every place it can go), its fields behind Edit, and its comments where they
// are read, a new one at the top, your own ones edited or deleted in place. The
// browser is still one click away in the bar, for what only the tracker does:
// attach, link, log work.
//
// Laid out as the pull request is (see `Page.tsx`): a bar naming it, a large
// title with Start at its end, where it stands under that, then the
// description and the comments, with its fields in the column beside them.

import { Fragment, useCallback, useEffect, useRef, useState } from "react";

import { api, messageOf } from "./api";
import { Avatar, PeopleFrom } from "./Avatar";
import { Doc } from "./Doc";
import { Waiting } from "./Empty";
import type { Issue } from "./gen/Issue";
import type { IssuePerson } from "./gen/IssuePerson";
import type { Project } from "./gen/Project";
import type { Session } from "./gen/Session";
import type { Task } from "./gen/Task";
import type { Transition } from "./gen/Transition";
import { useConfirm } from "./Confirm";
import { Close, Edit, Elsewhere, Forget, Refresh, SidebarToggle, Start, StateDot, Tracker } from "./icons";
import { Composer, CopyButton, OrderButton, SideSection, SplitButton, useOrder } from "./Page";
import { Select } from "./Select";
import { MarkdownBox, TicketEditor } from "./TicketEdit";

export function TicketPanel({
  task,
  projects,
  currentProject,
  session,
  onStart,
  onSelect,
  onClose,
  onChanged,
  sidebarOpen = true,
  onSidebar,
}: {
  task: Task;
  projects: Project[];
  currentProject: string | null;
  /// The worktree started from it, or on a branch named after it.
  session: Session | null;
  onStart: (project: Project, task: Task) => void;
  onSelect: (session: string) => void;
  onClose: () => void;
  /// Something about the ticket was changed from here, so whatever the
  /// sidebar says about it is out of date.
  onChanged?: () => void;
  /// Whether the projects sidebar is showing; when it is not, the bar offers
  /// it back, as a worktree's does.
  sidebarOpen?: boolean;
  onSidebar?: () => void;
}) {
  const [issue, setIssue] = useState<Issue | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Only Jira's tickets and Fizzy's cards are changed here so far.
  const writable = task.kind === "jira" || task.kind === "fizzy";
  const [editing, setEditing] = useState(false);
  // The ways out of the current status, read with the ticket.
  const [moves, setMoves] = useState<Transition[] | null>(null);
  // Which change is in flight (`status`, `comment`, or a comment's id) and
  // what went wrong with the last one.
  const [working, setWorking] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  // A comment of yours being rewritten: its id and the text so far.
  const [rewriting, setRewriting] = useState<{ id: string; text: string } | null>(null);
  const [order, setOrder] = useOrder("ticket", "newest");
  const { ask, dialog } = useConfirm();
  const [where, setWhere] = useState(currentProject ?? projects[0]?.name ?? "");
  const project = projects.find((p) => p.name === where) ?? projects[0];
  const panel = useRef<HTMLElement>(null);
  const tracker = task.kind === "jira" ? "Jira" : task.kind === "fizzy" ? "Fizzy" : "the Browser";

  // Focused on opening, so the keyboard is where the eyes are: Escape closes
  // it and the arrows scroll it, rather than either going to what is behind.
  useEffect(() => panel.current?.focus({ preventScroll: true }), []);

  const read = useCallback(() => {
    let live = true;
    setError(null);
    api.ticket(task.tracker, task.key).then(
      (v) => live && setIssue(v),
      (e) => live && setError(messageOf(e)),
    );
    if (writable) {
      // No transitions is a status that cannot be changed, not an error worth
      // a banner: a ticket you may read and not move is ordinary.
      api.transitions(task.tracker, task.key).then(
        (v) => live && setMoves(v),
        () => live && setMoves([]),
      );
    }
    return () => {
      live = false;
    };
  }, [task.tracker, task.key, writable]);

  /// One change, then the ticket read again, here and wherever it is on a
  /// board.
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

  useEffect(() => {
    setIssue(null);
    return read();
  }, [read]);

  const send = () =>
    void change("comment", () => api.addComment(task.tracker, task.key, draft)).then((ok) => ok && setDraft(""));

  const title = issue?.title ?? task.title;
  const others = projects.length > 1 ? projects : [];
  /// Starting a worktree on it, at the title's end: the one thing a ticket
  /// read is usually read for.
  const start = session ? (
    <SplitButton
      label={
        <>
          <StateDot state={session.state} />
          <span className="split-button-name">{session.title ?? session.name}</span>
        </>
      }
      title={`Go to ${session.title ?? session.name}`}
      onClick={() => onSelect(session.name)}
      menuLabel="Start another worktree"
      menu={() => [
        ...(project ? [{ label: `Start Another in ${project.name}`, icon: Start, run: () => onStart(project, task) }] : []),
        ...(others.length > 0
          ? [
              "separator" as const,
              { heading: "Start in" },
              ...others.map((p) => ({ label: p.name, checked: p.name === project?.name, run: () => setWhere(p.name) })),
            ]
          : []),
      ]}
    />
  ) : !project ? (
    <button className="go" disabled title="Make a project first">
      <Start /> Start Work
    </button>
  ) : others.length > 0 ? (
    <SplitButton
      tone="go"
      icon={Start}
      label="Start Work"
      title={`Start a Worktree in ${project.name}`}
      onClick={() => onStart(project, task)}
      menuLabel="Which project to start it in"
      menu={() => [
        { heading: "Start in" },
        ...others.map((p) => ({ label: p.name, checked: p.name === project.name, run: () => setWhere(p.name) })),
      ]}
    />
  ) : (
    <button className="go" title={`Start a Worktree in ${project.name}`} onClick={() => onStart(project, task)}>
      <Start /> Start Work
    </button>
  );

  const composer = writable && (
    <Composer
      value={draft}
      onChange={setDraft}
      placeholder="Add a comment"
      onSend={draft.trim() && !working ? send : null}
    >
      <button className="go" disabled={working !== null || draft.trim().length === 0} onClick={send}>
        {working === "comment" ? "…" : "Comment"}
      </button>
    </Composer>
  );
  const comments = issue ? (order === "newest" ? [...issue.comments].reverse() : issue.comments) : [];

  return (
    <PeopleFrom.Provider value={task.tracker}>
      <section
        ref={panel}
        tabIndex={-1}
        className="screen ticket-screen page-screen"
        data-find="page"
        aria-label={`${task.key} ${task.title}`}
        onKeyDown={(e) => {
          if (e.key === "Escape" && !e.defaultPrevented) {
            e.preventDefault();
            onClose();
          }
        }}
      >
        <header className="screen-head page-bar">
          {!sidebarOpen && (
            <button className="quiet-icon" title="Show the Sidebar" onClick={onSidebar}>
              <SidebarToggle aria-label="Show the Sidebar" />
            </button>
          )}
          <Tracker className="page-bar-mark" aria-hidden />
          <span className="page-bar-key">{task.key}</span>
          <span className="page-bar-title" title={title}>
            {title}
          </span>
          <CopyButton text={task.url} title="Copy Its Link" />
          <span className="page-bar-tools">
            {writable && (
              <button
                className={`page-pill-button${editing ? " on" : ""}`}
                aria-pressed={editing}
                onClick={() => setEditing((e) => !e)}
              >
                <Edit aria-hidden />
                {editing ? "Stop Editing" : "Edit Fields"}
              </button>
            )}
            <span className="page-bar-gap" />
            <button className="quiet-icon" title="Read It Again" onClick={() => void read()}>
              <Refresh aria-label="Refresh" />
            </button>
            {/* The window's one mark for "this leaves the window". */}
            <a className="quiet-icon" href={task.url} target="_blank" rel="noreferrer" data-browser title={`Open in ${tracker}`}>
              <Elsewhere aria-label="Open in the Browser" />
            </a>
            <button className="quiet-icon" title="Close" onClick={onClose}>
              <Close aria-label="Close" />
            </button>
          </span>
        </header>

        <div className="page-body" data-find-root>
          <div className="page-hero">
            <div className="page-title-row">
              <h1 className="page-title">
                {title} <span className="page-title-key">{task.key}</span>
              </h1>
              <span className="page-title-actions">{start}</span>
            </div>
            <div className="page-meta">
              {/* Where it stands, under its title, as a pull request's state
                  is: read first, and here the one thing changed most. A status
                  is a transition out of this one, so the choices are the
                  workflow's, named by where each lands. */}
              {issue &&
                (moves && moves.length > 0 ? (
                  <Select
                    className={`stage-select state-pill stage ${issue.stage}`}
                    aria-label="Move it to"
                    disabled={working !== null}
                    value=""
                    onChange={(id) => void change("status", () => api.transition(task.tracker, task.key, id))}
                    options={[
                      { value: "", label: issue.status, hint: "now" },
                      ...moves.map((t) => ({
                        value: t.id,
                        label: t.to,
                        hint: t.name.toLowerCase() !== t.to.toLowerCase() ? t.name : undefined,
                      })),
                    ]}
                  />
                ) : (
                  <span className={`state-pill stage ${issue.stage}`}>{issue.status}</span>
                ))}
              {(issue?.item_type || task.item_type) && <span className="detail-chip">{issue?.item_type || task.item_type}</span>}
              {issue?.priority && <span className="detail-chip">{issue.priority}</span>}
              {issue?.reporter && (
                <span className="page-meta-who">
                  <Who person={issue.reporter} />
                  <span className="hint">reported {ago(issue.created) ?? ""}</span>
                </span>
              )}
              {issue?.updated && (
                <span className="hint" title={issue.updated}>
                  · updated {ago(issue.updated)}
                </span>
              )}
            </div>
          </div>
          <div className="page-rule" />

          {(error || failed) && (
            <div className="page-notes">
              {error && <p className="error">{error}</p>}
              {failed && <p className="error">{failed}</p>}
            </div>
          )}
          {!issue && !error && <Waiting size="page" />}

          {issue && (
            <div className="page-wrap page-columns">
              <div className="page-main">
                {editing ? (
                  <section className="page-card">
                    <header className="page-card-head">
                      <strong>Edit Fields</strong>
                    </header>
                    <div className="page-card-body">
                      <TicketEditor
                        task={task}
                        onCancel={() => setEditing(false)}
                        onSaved={() => {
                          setEditing(false);
                          read();
                          onChanged?.();
                        }}
                      />
                    </div>
                  </section>
                ) : (
                  <>
                    <section className="page-card">
                      <header className="page-card-head">
                        {issue.reporter ? <Who person={issue.reporter} /> : <Nobody>Someone</Nobody>}
                        <span className="hint">wrote {ago(issue.created) ?? ""}</span>
                        {writable && (
                          <button className="quiet-icon page-card-tool" title="Edit Fields" onClick={() => setEditing(true)}>
                            <Edit aria-label="Edit" />
                          </button>
                        )}
                      </header>
                      <div className="page-card-body">
                        {issue.description.length > 0 ? (
                          <Doc blocks={issue.description} tracker={task.tracker} />
                        ) : (
                          <Nobody>No description</Nobody>
                        )}
                      </div>
                    </section>

                    <section className="page-section" aria-label="Comments">
                      <div className="page-section-head">
                        <h2>
                          Comments <span className="count">{issue.comments_total}</span>
                        </h2>
                        <OrderButton order={order} onOrder={setOrder} />
                      </div>
                      {issue.comments_total > issue.comments.length && (
                        <p className="hint">
                          {issue.comments_total - issue.comments.length} older ones are only in the tracker.
                        </p>
                      )}
                      {order === "newest" && composer}
                      {issue.comments.length === 0 && <p className="page-empty">No comments yet</p>}
                      <ol className="timeline">
                        {comments.map((c, i) => (
                          <li key={c.id || i} className="timeline-card single">
                            <div className={`pull-comment${c.author?.me ? " mine" : ""}`}>
                              <div className="comment-head">
                                {c.author ? <Who person={c.author} /> : <Nobody>Someone</Nobody>}
                                <span className="comment-verb">commented</span>
                                <span className="comment-when" title={c.created ?? undefined}>
                                  {working === c.id ? "…" : ago(c.created)}
                                  {c.edited && <span title={`Edited ${c.edited}`}> · edited</span>}
                                </span>
                                {/* Yours to change, and only yours: Jira lets an
                                    admin edit anybody's, and this is not the
                                    place for that. */}
                                {writable && c.markdown && c.id && rewriting?.id !== c.id && (
                                  <span className="comment-tools">
                                    <button
                                      className="quiet-icon"
                                      title="Edit Your Comment"
                                      disabled={working !== null}
                                      onClick={() => setRewriting({ id: c.id, text: c.markdown!.text })}
                                    >
                                      <Edit aria-label="Edit" />
                                    </button>
                                    <button
                                      className="quiet-icon danger"
                                      title="Delete Your Comment"
                                      disabled={working !== null}
                                      onClick={() =>
                                        ask({
                                          title: "Delete this comment?",
                                          body: (
                                            <>
                                              Your comment on <code>{task.key}</code> goes from {tracker}, for everybody.
                                              There is no undo.
                                            </>
                                          ),
                                          confirm: "Delete",
                                          onConfirm: () =>
                                            void change(c.id, () => api.deleteComment(task.tracker, task.key, c.id)),
                                        })
                                      }
                                    >
                                      <Forget aria-label="Delete" />
                                    </button>
                                  </span>
                                )}
                              </div>
                              <div className="comment-body">
                                {rewriting?.id === c.id && c.markdown ? (
                                  <div className="comment-compose">
                                    <MarkdownBox
                                      rows={4}
                                      autoFocus
                                      value={{ text: rewriting.text, lost: c.markdown.lost }}
                                      onChange={(text) => setRewriting({ id: c.id, text })}
                                    />
                                    <div className="comment-compose-actions">
                                      <button className="quiet" disabled={working !== null} onClick={() => setRewriting(null)}>
                                        Cancel
                                      </button>
                                      <button
                                        className="go"
                                        disabled={working !== null || rewriting.text.trim().length === 0}
                                        onClick={() =>
                                          void change(c.id, () =>
                                            api.editComment(task.tracker, task.key, c.id, rewriting.text),
                                          ).then((ok) => ok && setRewriting(null))
                                        }
                                      >
                                        Save
                                      </button>
                                    </div>
                                  </div>
                                ) : (
                                  <Doc blocks={c.body} tracker={task.tracker} />
                                )}
                              </div>
                            </div>
                          </li>
                        ))}
                      </ol>
                      {order === "oldest" && composer}
                    </section>
                  </>
                )}
              </div>

              <aside className="page-side" aria-label="Its fields">
                <SideSection title="Worktree">
                  {session ? (
                    <button className="side-row" title={`Go to ${session.title ?? session.name}`} onClick={() => onSelect(session.name)}>
                      <StateDot state={session.state} />
                      <span>{session.title ?? session.name}</span>
                    </button>
                  ) : (
                    <p className="side-none">
                      {projects.length === 0 ? "None. Make a project to start one." : "None yet. Start Work starts one."}
                    </p>
                  )}
                </SideSection>
                <SideSection title="Assignee">
                  {issue.assignee ? <Who person={issue.assignee} /> : <p className="side-none">Unassigned</p>}
                </SideSection>
                <SideSection title="Reporter">
                  {issue.reporter ? <Who person={issue.reporter} /> : <p className="side-none">Nobody</p>}
                </SideSection>
                {issue.parent && (
                  <SideSection title="Parent">
                    <p className="side-text">
                      <span className="ticket-panel-key">{issue.parent.key}</span> {issue.parent.title}
                    </p>
                  </SideSection>
                )}
                {issue.labels.length > 0 && (
                  <SideSection title="Labels">
                    <span className="ticket-labels">
                      {issue.labels.map((l) => (
                        <span key={l} className="tag">
                          {l}
                        </span>
                      ))}
                    </span>
                  </SideSection>
                )}
                {issue.due && (
                  <SideSection title="Due">
                    <p className="side-text">{issue.due}</p>
                  </SideSection>
                )}
                {issue.custom.map((f) => (
                  <Fragment key={f.id}>
                    <SideSection title={f.name}>
                      <div className="side-text ticket-custom">
                        {f.doc.length > 0 ? <Doc blocks={f.doc} tracker={task.tracker} /> : f.value}
                      </div>
                    </SideSection>
                  </Fragment>
                ))}
                <SideSection title="Dates">
                  <dl className="side-dates">
                    <dt>Created</dt>
                    <dd title={issue.created ?? undefined}>{ago(issue.created) ?? "Unknown"}</dd>
                    {issue.updated && (
                      <>
                        <dt>Updated</dt>
                        <dd title={issue.updated}>{ago(issue.updated)}</dd>
                      </>
                    )}
                  </dl>
                </SideSection>
              </aside>
            </div>
          )}
        </div>
        {dialog}
      </section>
    </PeopleFrom.Provider>
  );
}

/// A person, as their picture and their name: the tracker's picture of them,
/// read through it, or their initials (see `Avatar.tsx`).
export function Who({ person }: { person: IssuePerson }) {
  return (
    <span className="who">
      <Avatar name={person.name} url={person.avatar} />
      <span className="who-name">{person.name}</span>
      {person.me && <span className="who-me">you</span>}
    </span>
  );
}

export function Nobody({ children }: { children: React.ReactNode }) {
  return <span className="nobody">{children}</span>;
}

/// A tracker's timestamp as milliseconds, or `null` when it is not one.
///
/// Jira writes `+0000` where the format wants `+00:00`, and WebKit is strict
/// about it.
export function when(stamp: string | null): number | null {
  if (!stamp) return null;
  const at = Date.parse(stamp.replace(/([+-]\d\d)(\d\d)$/, "$1:$2"));
  return Number.isNaN(at) ? null : at;
}

/// How long ago a tracker's timestamp was, in the fewest words: `5m ago`,
/// `3h ago`, `2d ago`. Null for anything it cannot read, which is then left
/// off rather than shown wrong.
export function ago(stamp: string | null): string | null {
  const at = when(stamp);
  if (at === null) return null;
  const secs = Math.max(0, (Date.now() - at) / 1000);
  if (secs < 60) return "just now";
  if (secs < 3600) return `${Math.floor(secs / 60)}m ago`;
  if (secs < 86400) return `${Math.floor(secs / 3600)}h ago`;
  if (secs < 86400 * 60) return `${Math.floor(secs / 86400)}d ago`;
  return `${Math.floor(secs / (86400 * 30))}mo ago`;
}
