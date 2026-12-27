// A file, in Monaco.
//
// Read-only: the agent owns the working copy. The editor is here for what it is
// good at -- syntax, folding, find, and a diff view that reads like the one in
// the editor you already use -- not so this becomes a second editor of the same
// files.
//
// Monaco needs a web worker, and this is the one thing about it that fails
// quietly: without one it still renders, and the diff editor shows two panes
// with no red or green in them, which looks like an empty diff rather than a
// missing worker. Measured in WebKitGTK before any of this was built on it --
// see docs/desktop.md, and the terminal above for why that was worth doing.

import { useEffect, useRef, useState } from "react";
// The editor API and the *tokenisers*, not the language services. Importing
// `monaco-editor` whole pulls in IntelliSense for TypeScript, CSS, HTML and
// JSON -- four web workers and about nine megabytes -- to power completions in
// a viewer that cannot be typed into. `basic-languages` is the highlighting on
// its own, which is the part a reader wants; `languages.ts` loads it, with the
// two grammars it lacks.
import * as monaco from "monaco-editor/editor/editor.api";
// Still one worker: it is what computes a diff, and the diff view is half the
// reason for an editor here at all.
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
// What `editor.api` leaves out and a reader wants: the cursor on a name, or a
// name selected, marks the name everywhere else it is in the file. By its
// text, with no language service, so it is every word spelt the same and
// not only the same symbol. Without `multicursor`, whose selection highlight
// would bring Monaco's own find along to answer the window's ⌘F.
import "monaco-editor/editor/contrib/wordHighlighter/browser/wordHighlighter";

import { api, messageOf } from "../api";
import { download } from "../Download";
import { Empty, Waiting } from "../Empty";
import { NotText } from "../icons";
import { palette } from "../palette";
import { onScheme, scheme } from "../theme";
import { codeFont, diffOptions, onLook } from "../look";
import { languageOf } from "../languages";
import type { FileText } from "../gen/FileText";

(self as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
  getWorker: () => new EditorWorker(),
};

/// Matching style.css, so the editor is not a white rectangle in a dark pane,
/// nor a dark one in a light window. One name for both palettes: Monaco's
/// theme is global, so redefining it and setting it again repaints every
/// editor open.
export const THEME = "hura";

/// Define it, once, against the palette the window is actually using.
///
/// Called before creating an editor rather than at module scope, and that is
/// not a style preference: `main.tsx` imports `App` -- and so this file --
/// before it imports `style.css`, so at module scope there are no custom
/// properties to read yet and every colour would come back a fallback. By the
/// time a pane renders, the stylesheet is in.
///
/// `vs-dark` or `vs` underneath supplies the syntax rules, which are a palette
/// of their own and not this window's business. What is overridden is only the
/// surface: the editor and its gutter, which are the two that sit against the
/// pane and so the two that showed the seam. And a diff's lines, which neither
/// has a colour for (`languages.ts`): VS Code's own for a file added and one
/// deleted.
let defined = false;
function define(): void {
  const { surface, accent } = palette({ surface: ["--sunken", "#0a0a0a"], accent: ["--accent", "#e9d6b0"] });
  const dark = scheme() === "dark";
  // The other uses of the name under the cursor, in the window's accent: the
  // base themes' grey is lost on a diff's green and red lines. Alpha appended
  // by hand, since `--accent` is opaque and Monaco takes only hex.
  const mark = /^#[0-9a-f]{6}$/i.test(accent) ? { fill: `${accent}38`, edge: `${accent}99` } : null;
  const marks = mark
    ? Object.fromEntries(
        ["editor.wordHighlight", "editor.wordHighlightStrong", "editor.wordHighlightText"].flatMap((key) => [
          [`${key}Background`, mark.fill],
          [`${key}Border`, mark.edge],
        ]),
      )
    : {};
  monaco.editor.defineTheme(THEME, {
    base: dark ? "vs-dark" : "vs",
    inherit: true,
    rules: [
      { token: "inserted.diff", foreground: dark ? "81B88B" : "587C0C" },
      { token: "deleted.diff", foreground: dark ? "C74E39" : "AD0707" },
      { token: "meta.diff", fontStyle: "bold" },
    ],
    colors: { "editor.background": surface, "editorGutter.background": surface, ...marks },
  });
}
export function ensureTheme(): void {
  if (defined) return;
  define();
  defined = true;
}

// Again when the window changes palette, if there is an editor to repaint.
// Before then there is nothing to do: the first editor defines it.
onScheme(() => {
  if (!defined) return;
  define();
  monaco.editor.setTheme(THEME);
});
// And when a theme is taken in or the code font changes, which every editor
// open takes too.
onLook(() => {
  if (!defined) return;
  define();
  monaco.editor.setTheme(THEME);
  const { family, size } = codeFont();
  for (const editor of [...monaco.editor.getEditors(), ...monaco.editor.getDiffEditors()]) {
    editor.updateOptions({ fontFamily: family, fontSize: size });
  }
  for (const editor of monaco.editor.getDiffEditors()) editor.updateOptions(diffOptions());
});

export function FilePane({
  server,
  name,
  path,
}: {
  server: string;
  name: string;
  path: string;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [file, setFile] = useState<FileText | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setFile(null);
    setError(null);
    api
      .file(server, name, path)
      .then((f) => live && setFile(f))
      .catch((e) => live && setError(messageOf(e)));
    return () => {
      live = false;
    };
  }, [server, name, path]);

  useEffect(() => {
    const element = host.current;
    if (!element || !file || file.binary) return;

    ensureTheme();
    const editor = monaco.editor.create(element, {
      value: file.text,
      language: languageOf(path),
      theme: THEME,
      readOnly: true,
      // The working copy is the agent's, and an editor that looks editable is
      // an invitation to type into it and lose the keystrokes.
      domReadOnly: true,
      automaticLayout: true,
      minimap: { enabled: false },
      scrollBeyondLastLine: false,
      fontFamily: codeFont().family,
      fontSize: codeFont().size,
    });
    return () => {
      editor.getModel()?.dispose();
      editor.dispose();
    };
  }, [file, path]);

  if (error) return <p className="error">{error}</p>;
  if (!file) return <Waiting />;
  if (file.image) {
    return (
      <div className="file picture">
        <img src={`data:${file.image.mime};base64,${file.image.data}`} alt={path} />
        <p className="notice">
          {size(file.bytes)} · <Save server={server} name={name} path={path} />
        </p>
      </div>
    );
  }
  // The path is already on the tab this pane is under, so it goes from the
  // sentence: what is worth saying is that there is nothing to show and how
  // big the thing being withheld is.
  if (file.binary) {
    return (
      <Empty icon={NotText} note={`Binary file, ${size(file.bytes)}`}>
        <Save server={server} name={name} path={path} />
      </Empty>
    );
  }

  return (
    <div className="file" data-find="editor">
      {file.truncated && (
        <p className="notice">
          Showing the first part of {path}; it is {size(file.bytes)} ·{" "}
          <Save server={server} name={name} path={path} />
        </p>
      )}
      <div className="monaco" ref={host} />
    </div>
  );
}

/// The whole file, out of the sandbox and into Downloads: what a viewer
/// cannot show, or shows only the start of.
function Save({ server, name, path }: { server: string; name: string; path: string }) {
  return (
    <button className="file-download" onClick={() => void download(server, name, path)}>
      Download
    </button>
  );
}

/// A size the way a person says it.
function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
