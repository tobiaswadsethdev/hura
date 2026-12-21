// A review session's drafts, in the pull request's view.
//
// The agent of a session started to review a pull request files what it
// finds as drafts, through its host's review tools: comments on lines of the
// diff, or on the pull request as a whole, and a summary with a verdict. Here
// they are read and worked on before anything reaches the forge: each one
// rewritten, given another severity, dismissed (and restored), or asked about,
// in which case the question goes to the agent and its answer comes back on
// the draft. Your own go beside the agent's. The ones kept are published as
// one review, with the summary as what it says and the verdict you choose.
//
// The drafts are the host's, in the sandbox, read through the session's
// server. Read on a timer while the view is open, since the agent keeps
// filing them while you read.

import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import * as monaco from "monaco-editor/editor/editor.api";

import { api, messageOf } from "./api";
import type { DraftSeverity } from "./gen/DraftSeverity";
import type { PullDetail } from "./gen/PullDetail";
import type { PullRequest as Pull } from "./gen/PullRequest";
import type { PullReviewComment } from "./gen/PullReviewComment";
import type { PullVerdict } from "./gen/PullVerdict";
import type { Review } from "./gen/Review";
import type { ReviewChange } from "./gen/ReviewChange";
import type { ReviewDraft } from "./gen/ReviewDraft";
import type { ReviewVerdict } from "./gen/ReviewVerdict";
import { Edit, Forget, Publish, Send, Undo } from "./icons";
import { Markdown } from "./Markdown";
import { Select } from "./Select";
import { MarkdownBox } from "./TicketEdit";

/// How often the drafts are read while the view is open.
const POLL_MS = 4000;
/// How often they are read in a session that has no review: one may start,
/// from another window, but it is not worth an exec every few seconds.
const IDLE_POLL_MS = 30000;

/// A path as both forges write one, and as a draft does: without the `/`
/// Azure DevOps starts them with.
export const bare = (path: string) => path.replace(/^\//, "");

export const SEVERITIES: { value: DraftSeverity; label: string }[] = [
  { value: "blocking", label: "Blocking" },
  { value: "risk", label: "Risk" },
  { value: "nit", label: "Nit" },
  { value: "question", label: "Question" },
];

/// What the view does to the drafts: one change, answered with whether it
/// took, the reason shown beside the drafts when it did not.
export type ChangeDraft = (change: ReviewChange) => Promise<boolean>;

export type Drafts = {
  /// `null` until read, and for a session that is not a review.
  review: Review | null;
  error: string | null;
  /// Which draft a change is in flight for, `add`, or `publish`.
  working: string | null;
  change: ChangeDraft;
  reload: () => void;
};

/// The session's review, read now and then again every few seconds.
export function useDrafts(server: string | null, name: string | null): Drafts {
  const [review, setReview] = useState<Review | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [working, setWorking] = useState<string | null>(null);

  const reload = useCallback(() => {
    if (!server || !name) return;
    api.review(server, name).then(
      (r) => {
        setReview(r.pull ? r : null);
        setError(null);
      },
      // A session still starting, or one whose host is older than drafts,
      // has none to show; the reason is shown only once there were some.
      (e) => setError((had) => (had === null && review === null ? null : messageOf(e))),
    );
    // `review` is read only to tell a first failure from a later one.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [server, name]);

  useEffect(() => {
    setReview(null);
    if (!server || !name) return;
    reload();
  }, [server, name, reload]);

  const on = review !== null;
  useEffect(() => {
    if (!server || !name) return;
    const timer = setInterval(reload, on ? POLL_MS : IDLE_POLL_MS);
    return () => clearInterval(timer);
  }, [server, name, reload, on]);

  const change: ChangeDraft = async (c) => {
    if (!server || !name) return false;
    setWorking("id" in c ? c.id : c.do);
    try {
      await api.changeReview(server, name, c);
      reload();
      setError(null);
      return true;
    } catch (e) {
      setError(messageOf(e));
      return false;
    } finally {
      setWorking(null);
    }
  };

  return { review, error, working, change, reload };
}

/// Whether a draft was written at a commit the pull request has moved on
/// from: its lines may not be where they were. Either may be abbreviated.
export function behind(d: ReviewDraft, head: string | null | undefined): boolean {
  if (!d.head || !head || !d.path) return false;
  return !head.startsWith(d.head) && !d.head.startsWith(head);
}

/// Where a draft is, in words.
export function draftWhere(d: ReviewDraft): string {
  if (!d.path) return "On the whole pull request";
  const lines = d.end_line ? `${d.line}–${d.end_line}` : `${d.line}`;
  return `${d.path}:${lines}${d.side === "old" ? " (as it was)" : ""}`;
}

/// One draft: what it says, where, how much it matters, and what can be done
/// to it.
export function DraftCard({
  draft: d,
  forge,
  working,
  change,
  onShow,
  inline = false,
  outdated = false,
}: {
  draft: ReviewDraft;
  /// The tracker, for the images in what it says.
  forge: string | null;
  working: string | null;
  change: ChangeDraft;
  /// Open its file at its line, from the list of them.
  onShow?: (d: ReviewDraft) => void;
  /// Drawn at its own lines, where saying which lines is saying it twice.
  inline?: boolean;
  /// Written at a commit the pull request has moved on from.
  outdated?: boolean;
}) {
  const [rewriting, setRewriting] = useState<string | null>(null);
  const [asking, setAsking] = useState<string | null>(null);
  const busy = working !== null;
  const mine = working === d.id;
  const done = d.state === "published";
  const gone = d.state === "dismissed";
  // The agent is still to answer the last question asked.
  const waiting = d.thread.length > 0 && d.thread[d.thread.length - 1]!.by === "you";

  return (
    <div className={`draft-card ${d.severity} ${d.state}`} data-draft={d.id}>
      <div className="comment-head">
        {done || gone || rewriting !== null ? (
          <span className={`draft-severity ${d.severity}`}>{d.severity}</span>
        ) : (
          <Select
            className={`draft-severity ${d.severity}`}
            aria-label="How much it matters"
            value={d.severity}
            onChange={(v) => void change({ do: "edit", id: d.id, severity: v as DraftSeverity })}
            options={SEVERITIES}
          />
        )}
        {d.path && !inline &&
          (onShow ? (
            <button className="link draft-where" title="Show It in the File" onClick={() => onShow(d)}>
              {draftWhere(d).replace(`${d.path}:`, "line ")}
            </button>
          ) : (
            <span className="draft-where">{draftWhere(d)}</span>
          ))}
        {/* Who wrote it, as its thread says who said what. */}
        <span className={`draft-thread-who draft-by ${d.origin}`}>{d.origin === "agent" ? "Agent" : "You"}</span>
        <span className="comment-when">
          {mine && "…"}
          {d.edited && " · edited"}
          {outdated && !done && (
            <span className="draft-outdated" title={`Written at ${d.head?.slice(0, 7)}; the pull request has moved on since`}>
              {" "}
              · older commit
            </span>
          )}
          {done && " · on the pull request"}
          {gone && " · dismissed"}
        </span>
        {!done && rewriting === null && (
          <span className="comment-tools">
            {!gone && (
              <button className="quiet-icon" title="Rewrite It" disabled={busy} onClick={() => setRewriting(d.body)}>
                <Edit aria-label="Edit" />
              </button>
            )}
            <button
              className={`quiet-icon${gone ? "" : " danger"}`}
              title={gone ? "Keep It After All" : "Dismiss It"}
              disabled={busy}
              onClick={() => void change({ do: "edit", id: d.id, state: gone ? "draft" : "dismissed" })}
            >
              {gone ? <Undo aria-label="Restore" /> : <Forget aria-label="Dismiss" />}
            </button>
          </span>
        )}
      </div>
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
              onClick={() =>
                void change({ do: "edit", id: d.id, body: rewriting }).then((ok) => ok && setRewriting(null))
              }
            >
              Save
            </button>
          </div>
        </div>
      ) : (
        !gone && <Markdown text={d.body} forge={forge} />
      )}
      {d.thread.length > 0 && !gone && (
        <ol className="draft-thread">
          {d.thread.map((t, i) => (
            <li key={i} className={t.by}>
              <span className="draft-thread-who">{t.by === "agent" ? "Agent" : "You"}</span>
              <Markdown text={t.text} forge={forge} />
            </li>
          ))}
          {waiting && <li className="agent pending">The agent is answering…</li>}
        </ol>
      )}
      {!done && !gone && rewriting === null && (
        <div className="draft-ask">
          {asking === null ? (
            <button className="quiet" disabled={busy} onClick={() => setAsking("")}>
              Ask About It
            </button>
          ) : (
            <div
              className="comment-compose"
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && asking.trim() && !busy) {
                  e.preventDefault();
                  void change({ do: "ask", id: d.id, text: asking }).then((ok) => ok && setAsking(null));
                }
                if (e.key === "Escape") {
                  e.preventDefault();
                  setAsking(null);
                }
              }}
            >
              <MarkdownBox
                rows={2}
                autoFocus
                placeholder="Ask the agent about this one. Ctrl+Enter sends it."
                value={{ text: asking, lost: [] }}
                onChange={setAsking}
              />
              <div className="comment-compose-actions">
                <button className="quiet" onClick={() => setAsking(null)}>
                  Cancel
                </button>
                <button
                  className="go"
                  disabled={busy || asking.trim().length === 0}
                  onClick={() =>
                    void change({ do: "ask", id: d.id, text: asking }).then((ok) => ok && setAsking(null))
                  }
                >
                  <Send /> Ask
                </button>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/// The verdicts a review can be published with on this forge, and which one
/// the agent's suggestion means.
function verdicts(d: PullDetail): { value: string; label: string; verdict: PullVerdict | null }[] {
  const github = d.kind === "git-hub";
  const out: { value: string; label: string; verdict: PullVerdict | null }[] = [
    { value: "comment", label: "Comment only", verdict: null },
  ];
  const offer = (v: PullVerdict, label: string) => {
    if (d.offers.includes(v)) out.push({ value: v, label, verdict: v });
  };
  offer("approved", "Approve");
  if (github) offer("changes-requested", "Request changes");
  else {
    offer("suggestions", "Approve with suggestions");
    offer("waiting", "Wait for the author");
    offer("rejected", "Reject");
  }
  return out;
}

/// The agent's suggested verdict as one of this forge's.
function suggested(d: PullDetail, v: ReviewVerdict | undefined): string {
  const has = (p: PullVerdict) => d.offers.includes(p);
  switch (v) {
    case "approve":
      return has("approved") ? "approved" : "comment";
    case "request-changes":
      if (has("changes-requested")) return "changes-requested";
      if (has("waiting")) return "waiting";
      return "comment";
    default:
      return "comment";
  }
}

/// A draft as a comment of the review that publishes it.
function commentOf(d: ReviewDraft): PullReviewComment {
  return {
    key: d.id,
    path: d.path,
    line: d.line,
    end_line: d.end_line,
    old: d.side === "old",
    body: d.body,
  };
}

/// The review as a whole, over the files: what it says, its verdict, and
/// publishing every kept draft with it. Shut to a line until opened, so the
/// diffs keep the room; it says how many drafts are kept either way.
export function ReviewBar({
  pull,
  detail,
  drafts: { review, error, working, change, reload },
  onPublished,
}: {
  pull: Pull;
  detail: PullDetail;
  drafts: Drafts;
  /// Something reached the forge, so the pull request is to be read again.
  onPublished: () => void;
}) {
  const options = verdicts(detail);
  const [open, setOpen] = useState(false);
  const [body, setBody] = useState<string | null>(null);
  const [verdict, setVerdict] = useState<string | null>(null);
  const [publishing, setPublishing] = useState(false);
  const [said, setSaid] = useState<string | null>(null);

  if (!review) return null;
  const kept = review.drafts.filter((d) => d.state === "draft");
  const head = detail.merging?.head ?? null;
  const old = kept.filter((d) => behind(d, head));
  const text = body ?? review.summary?.body ?? "";
  const chosen = verdict ?? suggested(detail, review.summary?.verdict);
  const picked = options.find((o) => o.value === chosen) ?? options[0]!;
  const isOpen = detail.state === "open";

  const publish = async () => {
    setPublishing(true);
    setSaid(null);
    try {
      const answer = await api.pullReview(pull.tracker, pull.repo, pull.id, {
        body: text,
        verdict: picked.verdict,
        comments: kept.map(commentOf),
      });
      // Each published one is marked, so publishing again does not post it
      // twice, even when the forge stopped half way.
      for (const id of answer.done) {
        await change({ do: "published", id, reference: { at: Date.now() } });
      }
      const folded =
        answer.folded.length === 0
          ? ""
          : ` ${answer.folded.length === 1 ? "One was" : `${answer.folded.length} were`} on lines outside the diff, which GitHub does not take, so ${answer.folded.length === 1 ? "it is" : "they are"} in the review's text with ${answer.folded.length === 1 ? "its" : "their"} lines named.`;
      setSaid(
        answer.error
          ? `Published ${answer.done.length} of ${kept.length}, then: ${answer.error}`
          : `Published ${answer.done.length} ${answer.done.length === 1 ? "comment" : "comments"}.${folded}`,
      );
      if (!answer.error) setBody("");
      onPublished();
    } catch (e) {
      setSaid(messageOf(e));
    } finally {
      setPublishing(false);
      reload();
    }
  };

  return (
    <section className="review-bar">
      <div className="review-bar-line">
        <button className="section-toggle" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          <span className={`review-bar-twist${open ? " open" : ""}`} aria-hidden>
            ›
          </span>
          Review <span className="count">{kept.length} kept</span>
        </button>
        {said ? (
          <span className="hint review-bar-said">{said}</span>
        ) : review.ended ? (
          <span className="warn review-bar-said" title="The drafts it filed are kept. A message to it, or a question on a draft, goes on with as much again.">
            {stopMessage(review)}
          </span>
        ) : (
          <span className="review-bar-gap" />
        )}
        {review.spent > 0 && (
          <span className="hint" title="What its agent has spent on this review, all told; an estimate">
            {dollars(review.spent)}
          </span>
        )}
        {error && <span className="error review-bar-said">{error}</span>}
        <Select
          aria-label="Its verdict"
          value={picked.value}
          onChange={setVerdict}
          options={options.map(({ value, label }) => ({ value, label }))}
        />
        <button
          className="go"
          disabled={!isOpen || publishing || working !== null || (kept.length === 0 && !text.trim())}
          title={isOpen ? "Every kept draft, and what the review says, as one review" : "It is no longer open"}
          onClick={() => void publish()}
        >
          <Publish /> {publishing ? "Publishing…" : "Publish"}
        </button>
      </div>
      {old.length > 0 && head && (
        <div className="warn draft-behind">
          <span>
            {old.length === 1 ? "One draft was" : `${old.length} drafts were`} written at{" "}
            <code>{old[0]!.head!.slice(0, 7)}</code>, and the pull request is at <code>{head.slice(0, 7)}</code> now:
            {old.length === 1 ? " its lines" : " their lines"} may have moved.
          </span>
          <button
            className="quiet"
            disabled={working !== null}
            title="The agent brings its working copy up to date, moves its drafts to their lines, and reviews what is new"
            onClick={() => void change({ do: "recheck", from: old[0]!.head, to: head })}
          >
            Review What Changed
          </button>
        </div>
      )}
      {open && (
        <MarkdownBox
          rows={3}
          placeholder="What the review says as a whole, in Markdown. The agent's summary, when it has written one."
          value={{ text, lost: [] }}
          onChange={setBody}
        />
      )}
    </section>
  );
}

/// What a review stopped by one of its limits says: which one, and where.
function stopMessage(review: Review): string {
  const { ended, limits } = review;
  if (!ended) return "";
  if (ended.reason === "turns") return `Stopped after ${ended.turns ?? limits?.turns ?? "its"} turns`;
  return limits ? `Stopped at its ${dollars(limits.budget)} budget` : "Stopped at its budget";
}

function dollars(n: number): string {
  return `$${n.toFixed(2)}`;
}

/// The drafts on the pull request as a whole, over the first file, and one
/// of your own.
export function WholeDrafts({ pull, drafts: { review, working, change } }: { pull: Pull; drafts: Drafts }) {
  const [adding, setAdding] = useState<string | null>(null);
  if (!review) return null;
  const general = review.drafts.filter((d) => !d.path && d.state !== "published");
  return (
    <section className="whole-drafts">
      {general.map((d) => (
        <DraftCard key={d.id} draft={d} forge={pull.tracker} working={working} change={change} />
      ))}
      {adding === null ? (
        <button className="quiet" onClick={() => setAdding("")}>
          Add a Comment on the Whole
        </button>
      ) : (
        <div className="comment-compose">
          <MarkdownBox rows={3} autoFocus value={{ text: adding, lost: [] }} onChange={setAdding} />
          <div className="comment-compose-actions">
            <button className="quiet" onClick={() => setAdding(null)}>
              Cancel
            </button>
            <button
              className="go"
              disabled={working !== null || !adding.trim()}
              onClick={() =>
                void change({ do: "add", body: adding, severity: "question" }).then((ok) => ok && setAdding(null))
              }
            >
              Add
            </button>
          </div>
        </div>
      )}
    </section>
  );
}

/// How wide the code an editor shows is, past its margin and scrollbar.
export function visible(editor: monaco.editor.ICodeEditor): number {
  const l = editor.getLayoutInfo();
  return Math.max(200, l.contentWidth - l.verticalScrollbarWidth - 8);
}

/// Each draft on one side of a file, drawn between its lines: a Monaco view
/// zone after the last line it is on, with the card rendered into it. Its
/// height follows the card's, so editing one or a thread growing moves the
/// lines below it rather than spilling over them.
export function DraftZones({
  editor,
  drafts,
  forge,
  working,
  change,
}: {
  editor: monaco.editor.ICodeEditor;
  drafts: ReviewDraft[];
  forge: string | null;
  working: string | null;
  change: ChangeDraft;
}) {
  const [zones, setZones] = useState<{ draft: ReviewDraft; node: HTMLDivElement }[]>([]);
  // The width of the code that can be seen: a zone is as wide as the longest
  // line, and a card that wide would run off the side of the editor.
  const [width, setWidth] = useState(() => visible(editor));
  useEffect(() => {
    setWidth(visible(editor));
    const sub = editor.onDidLayoutChange(() => setWidth(visible(editor)));
    return () => sub.dispose();
  }, [editor]);
  // The zones by draft, kept across reads so a card being edited is not
  // thrown away and made again every few seconds.
  const made = useRef(new Map<string, { id: string; zone: monaco.editor.IViewZone; node: HTMLDivElement; seen: ResizeObserver; after: number }>());

  const placed = drafts
    .filter((d) => d.line != null && d.state !== "published")
    .map((d) => ({ d, after: d.end_line ?? d.line! }));
  const key = placed.map(({ d, after }) => `${d.id}@${after}`).join(",");

  useEffect(() => {
    const have = made.current;
    const want = new Map(placed.map((p) => [p.d.id, p]));
    editor.changeViewZones((acc) => {
      for (const [id, z] of have) {
        if (want.get(id)?.after === z.after) continue;
        acc.removeZone(z.id);
        z.seen.disconnect();
        have.delete(id);
      }
      for (const { d, after } of placed) {
        if (have.has(d.id)) continue;
        const node = document.createElement("div");
        node.className = "draft-zone";
        // Monaco takes a press in its lines for itself: moving the cursor and
        // taking the focus from the card's own fields.
        for (const type of ["mousedown", "pointerdown", "click", "dblclick", "contextmenu"]) {
          node.addEventListener(type, (e) => e.stopPropagation());
        }
        const zone: monaco.editor.IViewZone = { afterLineNumber: after, heightInPx: 120, domNode: node };
        const id = acc.addZone(zone);
        // On the next frame: a zone laid out inside the observer's own
        // callback resizes what it observes, which the browser calls a loop.
        const seen = new ResizeObserver(() =>
          requestAnimationFrame(() => {
            const h = (node.firstElementChild as HTMLElement | null)?.offsetHeight;
            if (!h || Math.abs(h + 8 - (zone.heightInPx ?? 0)) < 2) return;
            zone.heightInPx = h + 8;
            editor.changeViewZones((a) => a.layoutZone(id));
          }),
        );
        have.set(d.id, { id, zone, node, seen, after });
      }
    });
    for (const z of have.values()) {
      if (z.node.firstElementChild) z.seen.observe(z.node.firstElementChild);
    }
    setZones(placed.flatMap(({ d }) => (have.get(d.id) ? [{ draft: d, node: have.get(d.id)!.node }] : [])));
    // `placed` is described by `key`, and the drafts' contents by `drafts`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editor, key, drafts]);

  // The card is rendered after the zone is made, so the observer is given it
  // once it is there.
  useEffect(() => {
    for (const z of made.current.values()) {
      if (z.node.firstElementChild) z.seen.observe(z.node.firstElementChild);
    }
  });

  useEffect(
    () => () => {
      const have = made.current;
      editor.changeViewZones((acc) => {
        for (const z of have.values()) {
          acc.removeZone(z.id);
          z.seen.disconnect();
        }
      });
      have.clear();
    },
    [editor],
  );

  return (
    <>
      {zones.map(({ draft, node }) =>
        createPortal(
          <div className="draft-zone-card" style={{ width }}>
            <DraftCard draft={draft} forge={forge} working={working} change={change} inline />
          </div>,
          node,
          draft.id,
        ),
      )}
    </>
  );
}
