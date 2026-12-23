// Both sides of one file, in Monaco, for the worktree's diff and a pull
// request's.
//
// A file that is new, or gone, has nothing on one side, and Monaco's diff of
// it is a column of nothing beside the file -- or, in one column, the file
// under an empty red line that "was" there. So such a file is shown on its own,
// in a plain editor, every line coloured as Monaco colours an added or removed
// one.

import * as monaco from "monaco-editor/editor/editor.api";

import type { FileDiff } from "../gen/FileDiff";
import { ensureTheme, THEME } from "./File";
import { languageOf } from "../languages";
import { codeFont, diffOptions } from "../look";

/// The code face and size as chosen in Settings, when an editor is made.
const fonts = () => {
  const { family, size } = codeFont();
  return { fontFamily: family, fontSize: size };
};

const COMMON = {
  theme: THEME,
  readOnly: true,
  domReadOnly: true,
  automaticLayout: true,
  minimap: { enabled: false },
  scrollBeyondLastLine: false,
} as const;

/// Monaco takes typing through a hidden element of its own, which it
/// focuses on a press in its lines -- before it has moved it to where the
/// press was, so it is still at the last place the cursor was, or the top
/// of the file. Focused as it is, the browser scrolls the page to show it,
/// and in a pull request, where an editor is as tall as its file, that took
/// the page up to the top of the file under the pointer.
///
/// Which element depends on the webview. In WebKit (macOS) it is a
/// textarea, and Monaco undoes the scroll it sees, though WebKit can scroll
/// to the field again once it has laid the page out. In WebView2 (Windows),
/// which is Chromium and has `EditContext`, it is a `div` with a textarea
/// beside it for input methods, and Monaco does not undo anything. The
/// editor keeps its own place, so the page is never to move for any of them.
function stayPut(editor: monaco.editor.ICodeEditor) {
  for (const field of editor.getDomNode()?.querySelectorAll<HTMLElement>("textarea, .native-edit-context") ?? []) {
    const focus = HTMLElement.prototype.focus;
    field.focus = (options?: FocusOptions) => focus.call(field, { ...options, preventScroll: true });
  }
}

export type Shown = {
  /// The editor showing the file as it is now, to comment on; none when the
  /// file is gone.
  now: monaco.editor.ICodeEditor | null;
  /// The one showing it as it was, for a pull request's comment on a line it
  /// removes; none when the file is new.
  was: monaco.editor.ICodeEditor | null;
  /// Settled once the lines are what they will be shown as: at once for a
  /// file on its own, and for a diff once the worker has compared the sides,
  /// which is when the unchanged stretches fold away. Until then a diff that
  /// folds them is drawn as both whole files, many times its height.
  ready: Promise<void>;
  dispose: () => void;
};

/// `diff`: the diff editor's own options, for a file that changed. A file
/// shown on its own takes the ones an editor has too -- the scrollbar's, the
/// glyph margin -- so a pull request's file that is new still hands the wheel
/// to the page, as one that changed does; the diff's own are ignored there.
export function showSides(
  element: HTMLElement,
  sides: FileDiff,
  path: string,
  diff: monaco.editor.IDiffEditorConstructionOptions = {},
): Shown {
  ensureTheme();
  const language = languageOf(path);
  const added = sides.original === "" && sides.modified !== "";
  const removed = sides.modified === "" && sides.original !== "";

  if (added || removed) {
    const model = monaco.editor.createModel(added ? sides.modified : sides.original, language);
    const editor = monaco.editor.create(element, { ...COMMON, ...fonts(), ...diff, model });
    stayPut(editor);
    editor.createDecorationsCollection([
      {
        range: model.getFullModelRange(),
        // The gutter too, as the diff editor tints a changed line's.
        options: {
          isWholeLine: true,
          className: added ? "line-insert" : "line-delete",
          marginClassName: added ? "gutter-insert" : "gutter-delete",
        },
      },
    ]);
    return {
      now: added ? editor : null,
      was: added ? null : editor,
      ready: Promise.resolve(),
      // The editor before its model: Monaco objects to a model going while
      // an editor still shows it.
      dispose: () => {
        editor.dispose();
        model.dispose();
      },
    };
  }

  const editor = monaco.editor.createDiffEditor(element, {
    ...COMMON,
    ...fonts(),
    // Side by side unless Settings says stacked; see `look.ts`.
    ...diffOptions(),
    // The + and − beside the lines are drawn in an icon font, which on
    // Windows came out as boxes; the colours already say it.
    renderIndicators: false,
    ...diff,
  });
  const original = monaco.editor.createModel(sides.original, language);
  const modified = monaco.editor.createModel(sides.modified, language);
  editor.setModel({ original, modified });
  stayPut(editor.getModifiedEditor());
  stayPut(editor.getOriginalEditor());
  // A worker that never answers would leave the file waiting for good, so
  // after a while it is shown as it is.
  let diffed: monaco.IDisposable | undefined;
  let late: ReturnType<typeof setTimeout> | undefined;
  const ready = new Promise<void>((settle) => {
    const done = () => {
      diffed?.dispose();
      clearTimeout(late);
      settle();
    };
    diffed = editor.onDidUpdateDiff(() => editor.getLineChanges() !== null && done());
    late = setTimeout(done, 4000);
  });
  return {
    now: editor.getModifiedEditor(),
    was: editor.getOriginalEditor(),
    ready,
    dispose: () => {
      diffed?.dispose();
      clearTimeout(late);
      editor.dispose();
      original.dispose();
      modified.dispose();
    },
  };
}
