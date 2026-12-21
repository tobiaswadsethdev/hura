// Starting a comment from a diff in Monaco, the same in a worktree's diff and
// a pull request's: a press on a line number is for the line, and a press in
// the text is for selecting words, which the button beside them then
// comments on.

import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import * as monaco from "monaco-editor/editor/editor.api";

import { Comments } from "../icons";

/// A line number in either margin, which is what is clicked, or dragged
/// down, to comment on lines.
export const GUTTER = new Set([
  monaco.editor.MouseTargetType.GUTTER_LINE_NUMBERS,
  monaco.editor.MouseTargetType.GUTTER_GLYPH_MARGIN,
  monaco.editor.MouseTargetType.GUTTER_LINE_DECORATIONS,
]);

/// The button beside words picked out in an editor, which starts a comment
/// on them: a Monaco content widget under the end of the selection.
export function PickedButton({
  editor,
  line,
  column,
  onComment,
}: {
  editor: monaco.editor.ICodeEditor;
  line: number;
  column: number;
  onComment: () => void;
}) {
  const [node] = useState(() => {
    const n = document.createElement("div");
    n.className = "pull-picked";
    // A press here is not one in the text, which would drop the selection.
    for (const type of ["mousedown", "pointerdown"]) {
      n.addEventListener(type, (e) => {
        e.stopPropagation();
        e.preventDefault();
      });
    }
    return n;
  });
  useEffect(() => {
    const widget: monaco.editor.IContentWidget = {
      getId: () => "hura.picked",
      getDomNode: () => node,
      getPosition: () => ({
        position: { lineNumber: line, column },
        preference: [
          monaco.editor.ContentWidgetPositionPreference.BELOW,
          monaco.editor.ContentWidgetPositionPreference.ABOVE,
        ],
      }),
    };
    editor.addContentWidget(widget);
    return () => editor.removeContentWidget(widget);
  }, [editor, line, column, node]);
  return createPortal(
    <button className="pull-picked-button" title="Comment on what is selected" onClick={onComment}>
      <Comments aria-hidden />
      Comment
    </button>,
    node,
  );
}
