// One file's diff, side by side.
//
// Monaco's diff editor rather than the unified text the TUI draws, because this
// is the window and it can afford two columns. The comments are the same
// comments -- `hura_core::comments` stores {file, line, excerpt}, which is
// already per file, so nothing about the review had to change to move it here.
// The review spans files, so it is sent from under this file's remarks or from
// the Git tab, which lists all of them -- see review.ts.
//
// Monaco computes the diff in a **web worker**. Without one it renders two
// panes with no red or green in them, which reads as an empty diff rather than
// a missing worker; see panes/File.tsx, which configures it, and
// docs/desktop.md for how that was found.

import { useCallback, useEffect, useRef, useState } from "react";
import * as monaco from "monaco-editor/editor/editor.api";

import { api, messageOf } from "../api";
import { Empty, Waiting } from "../Empty";
import { Busy, Forget, NotText, Send } from "../icons";
import type { Against } from "../gen/Against";
import type { FileDiff as Sides } from "../gen/FileDiff";
import { useReview } from "../review";
import { GUTTER, PickedButton } from "./Picked";
import { showSides } from "./sides";

export function FileDiffPane({
  server,
  name,
  path,
  against,
}: {
  server: string;
  name: string;
  path: string;
  against: Against;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [sides, setSides] = useState<Sides | null>(null);
  const { comments: review, reload, add: addComment, remove, send } = useReview(server, name);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [editor, setEditor] = useState<monaco.editor.ICodeEditor | null>(null);
  const [writing, setWriting] = useState<{ line: number; excerpt: string } | null>(null);
  // Words picked out on the modified side, which the button beside them
  // would comment on: where they end, for the button, and what they say.
  const [picked, setPicked] = useState<{ line: number; end: number; column: number; text: string } | null>(null);
  const [draft, setDraft] = useState("");

  const load = useCallback(() => {
    Promise.all([api.gitDiff(server, name, path, against), reload()])
      .then(([d]) => setSides(d))
      .catch((e) => setError(messageOf(e)));
  }, [server, name, path, against, reload]);

  useEffect(load, [load]);

  useEffect(() => {
    const element = host.current;
    if (!element || !sides || sides.binary) return;

    const shown = showSides(element, sides, path);

    // A comment is written against the *modified* side: the line you are
    // objecting to is the one that is there now, and it is the one the stored
    // line number means. A file that is gone has no such line.
    //
    // A press on a line number is for that line. A press in the text is for
    // selecting, and leaves the focus where it is; words picked out are
    // commented on from the button beside them, with what they say as the
    // excerpt.
    const right = shown.now;
    const clicked = right?.onMouseDown((e) => {
      const line = e.target.position?.lineNumber;
      const model = right.getModel();
      if (!line || !model || !GUTTER.has(e.target.type)) return;
      setPicked(null);
      setWriting({ line, excerpt: model.getLineContent(line) });
      setDraft("");
    });
    const selected = right?.onDidChangeCursorSelection(({ selection: s }) => {
      const text = s.isEmpty() ? "" : (right.getModel()?.getValueInRange(s) ?? "");
      setPicked(
        text.trim()
          ? { line: s.startLineNumber, end: s.endLineNumber, column: s.endColumn, text }
          : null,
      );
    });

    setEditor(right);
    return () => {
      clicked?.dispose();
      selected?.dispose();
      setPicked(null);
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

  const add = async () => {
    if (!writing || !draft.trim()) return;
    try {
      await addComment({ file: path, line: writing.line, excerpt: writing.excerpt, body: draft });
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
      {editor && picked && !writing && (
        <PickedButton
          editor={editor}
          line={picked.end}
          column={picked.column}
          onComment={() => {
            setWriting({ line: picked.line, excerpt: picked.text });
            setDraft("");
            setPicked(null);
          }}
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
              <div className="comment-head">
                <span className="line">Line {c.line}</span>
                <button
                  className="quiet-icon danger"
                  title={`Remove the comment on line ${c.line}`}
                  onClick={() => remove(c.id).catch((e) => setError(messageOf(e)))}
                >
                  <Forget aria-label="Remove This Comment" />
                </button>
              </div>
              <p className="body">{c.body}</p>
            </li>
          ))}
          <li className="send">
            <span className="body">
              {review.length === mine.length
                ? `${mine.length} ${mine.length === 1 ? "remark" : "remarks"} on this file`
                : `${mine.length} on this file, ${review.length} in the review`}
            </span>
            <button
              className="go"
              disabled={sending}
              onClick={() => {
                setSending(true);
                send()
                  .catch((e) => setError(messageOf(e)))
                  .finally(() => setSending(false));
              }}
            >
              {sending ? <Busy className="turning" /> : <Send />}
              Send Review to the Agent
            </button>
          </li>
        </ul>
      )}
    </div>
  );
}
