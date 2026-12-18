// One file's diff, side by side.
//
// Monaco's diff editor rather than the unified text the TUI draws, because this
// is the window and it can afford two columns. The comments are the same
// comments -- `hura_core::comments` stores {file, line, excerpt}, which is
// already per file, so nothing about the review had to change to move it here.
//
// Monaco computes the diff in a **web worker**. Without one it renders two
// panes with no red or green in them, which reads as an empty diff rather than
// a missing worker; see panes/File.tsx, which configures it, and
// docs/desktop.md for how that was found.

import { useCallback, useEffect, useRef, useState } from "react";
import * as monaco from "monaco-editor/editor/editor.api";

import { api, messageOf } from "../api";
import { DraftZones, useDrafts } from "../Drafts";
import { Empty, Waiting } from "../Empty";
import { Forget, NotText } from "../icons";
import type { Against } from "../gen/Against";
import type { Comment } from "../gen/Comment";
import type { FileDiff as Sides } from "../gen/FileDiff";
import { showSides } from "./sides";

export function FileDiffPane({
  server,
  name,
  path,
  against,
  reveal = null,
}: {
  server: string;
  name: string;
  path: string;
  against: Against;
  /// A line to show, from a review draft; `at` says when it was asked for.
  reveal?: { line: number; at: number } | null;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [sides, setSides] = useState<Sides | null>(null);
  const [review, setReview] = useState<Comment[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [editor, setEditor] = useState<monaco.editor.ICodeEditor | null>(null);
  const [writing, setWriting] = useState<{ line: number; excerpt: string } | null>(null);
  const [draft, setDraft] = useState("");
  // The reviewer's drafts on this file, when the session reviews its own work.
  const drafts = useDrafts(server, name);

  const load = useCallback(() => {
    Promise.all([api.gitDiff(server, name, path, against), api.comments(server, name)])
      .then(([d, c]) => {
        setSides(d);
        setReview(c);
      })
      .catch((e) => setError(messageOf(e)));
  }, [server, name, path, against]);

  useEffect(load, [load]);

  useEffect(() => {
    const element = host.current;
    if (!element || !sides || sides.binary) return;

    const shown = showSides(element, sides, path);

    // A comment is written against the *modified* side: the line you are
    // objecting to is the one that is there now, and it is the one the stored
    // line number means. A file that is gone has no such line.
    const right = shown.now;
    const clicked = right?.onMouseDown((e) => {
      const line = e.target.position?.lineNumber;
      const model = right.getModel();
      if (!line || !model) return;
      setWriting({ line, excerpt: model.getLineContent(line) });
      setDraft("");
    });

    setEditor(right);
    return () => {
      clicked?.dispose();
      shown.dispose();
      setEditor(null);
    };
  }, [sides, path]);

  // The comments that exist for this file, drawn in the margin.
  //
  // Against *this* editor, held in state rather than fished out of
  // `monaco.editor.getDiffEditors()`: two diff tabs are the normal case, and
  // "the last one created" is whichever was opened most recently, not this one.
  useEffect(() => {
    if (!editor) return;
    const mine = review.filter((c) => c.file === path);
    if (mine.length === 0) return;
    const collection = editor.createDecorationsCollection(
      mine.map((c) => ({
        range: new monaco.Range(Math.max(1, c.line), 1, Math.max(1, c.line), 1),
        options: {
          isWholeLine: true,
          className: "commented-line",
          glyphMarginClassName: "commented-glyph",
          glyphMarginHoverMessage: { value: c.body },
        },
      })),
    );
    return () => collection.clear();
  }, [editor, review, path]);

  // The line a draft is on, in the middle and with the cursor on it, once
  // the file is drawn: the draft's card is in a zone after it, so it shows.
  useEffect(() => {
    if (!editor || !reveal) return;
    const line = Math.min(reveal.line, editor.getModel()?.getLineCount() ?? reveal.line);
    editor.revealLineInCenter(line);
    editor.setPosition({ lineNumber: line, column: 1 });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editor, reveal?.line, reveal?.at]);

  const add = async () => {
    if (!writing || !draft.trim()) return;
    try {
      setReview(
        await api.comment(server, name, {
          file: path,
          line: writing.line,
          excerpt: writing.excerpt,
          body: draft,
        }),
      );
      setWriting(null);
      setDraft("");
    } catch (e) {
      setError(messageOf(e));
    }
  };

  if (error && !sides) return <p className="error">{error}</p>;
  if (!sides) return <Waiting />;
  // The path is on the tab above this pane, so the sentence loses it.
  if (sides.binary) return <Empty icon={NotText} note="Binary file, so there is no diff to show" />;

  const mine = review.filter((c) => c.file === path);

  return (
    <div className="filediff" data-find="editor">
      <header>
        <span className="path">{path}</span>
        <span className="sides">
          {sides.original_label} → {sides.modified_label}
        </span>
      </header>
      {error && <p className="error">{error}</p>}
      <div className="monaco" ref={host} />
      {editor && drafts.review?.local && (
        <DraftZones
          editor={editor}
          // What is still open: a fixed one, or one thrown away, is counted in
          // the Git pane and would only be in the way between the lines.
          drafts={drafts.review.drafts.filter(
            (d) => d.path === path && d.side === "new" && d.state === "draft" && d.resolved == null,
          )}
          forge={null}
          working={drafts.working}
          change={drafts.change}
        />
      )}

      {writing && (
        <div className="composer">
          <textarea
            autoFocus
            rows={2}
            value={draft}
            placeholder={`Comment on ${path}:${writing.line}`}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void add();
              }
              if (e.key === "Escape") setWriting(null);
            }}
          />
          <button className="quiet" onClick={() => void add()}>
            Add
          </button>
          <button className="quiet" onClick={() => setWriting(null)}>
            Cancel
          </button>
        </div>
      )}

      {mine.length > 0 && (
        <ul className="comments">
          {mine.map((c) => (
            <li key={c.id}>
              <span className="at">Line {c.line}</span>
              <span className="body">{c.body}</span>
              <button
                className="quiet-icon danger"
                title={`Remove the comment on line ${c.line}`}
                onClick={() =>
                  api
                    .uncomment(server, name, c.id)
                    .then(setReview)
                    .catch((e) => setError(messageOf(e)))
                }
              >
                <Forget aria-label="Remove This Comment" />
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
