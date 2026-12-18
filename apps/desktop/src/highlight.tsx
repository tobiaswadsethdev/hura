// Code in a reply, a ticket or a pull request, coloured as the window's files
// and diffs are: by Monaco's own tokenizers and the editor theme, which are
// loaded for those already, so a block in the chat and the same lines in the
// diff beside it come out in the same colours.
//
// Monaco hands its colouring back as HTML, and nothing in this window puts
// HTML into the page (see the top of `Markdown.tsx`). So it is read in a
// detached document, never the window's, and rebuilt as React elements: a
// span per run of text, carrying only Monaco's own colour classes (`mtk5`,
// `mtki` for italic), with the text as text. Whatever else the HTML held
// goes nowhere.

import * as monaco from "monaco-editor/editor/editor.api";
import { useEffect, useState, useSyncExternalStore } from "react";

import { languageNamed } from "./languages";
import { onLook } from "./look";
import { ensureTheme, THEME } from "./panes/File";
import { onScheme } from "./theme";

/// One run of text and the colour classes it is drawn with.
type Run = { text: string; className: string };

// Coloured once per text, language and theme. A reply is drawn again on every
// frame of its stream, and its finished blocks with it.
const coloured = new Map<string, Run[]>();
const KEPT = 300;
const keyOf = (text: string, language: string) => `${language}\u0000${text}`;

// The theme's colour classes are numbered by its palette, and a change of
// palette renumbers them: what was coloured before is coloured again.
let generation = 0;
const told = new Set<() => void>();
const renumbered = () => {
  generation += 1;
  coloured.clear();
  for (const tell of told) tell();
};
onScheme(renumbered);
onLook(renumbered);
const subscribe = (tell: () => void) => {
  told.add(tell);
  return () => told.delete(tell);
};

async function colour(text: string, language: string): Promise<Run[]> {
  // The window's theme, not Monaco's default light one, even when no editor
  // has been opened yet to set it.
  ensureTheme();
  monaco.editor.setTheme(THEME);
  const html = await monaco.editor.colorize(text, language, { tabSize: 4 });
  const runs: Run[] = [];
  const walk = (node: Node, className: string) => {
    if (node.nodeType === Node.TEXT_NODE) {
      // Monaco writes every space as a no-break space, for its own layout.
      runs.push({ text: (node.textContent ?? "").replace(/ /g, " "), className });
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const element = node as Element;
    if (element.tagName === "BR") {
      runs.push({ text: "\n", className: "" });
      return;
    }
    const own = [...element.classList].filter((c) => /^mtk(\d+|[ibus])$/.test(c)).join(" ");
    for (const child of element.childNodes) walk(child, own || className);
  };
  walk(new DOMParser().parseFromString(html, "text/html").body, "");
  // Every line ends in a break, the last one too.
  if (runs.at(-1)?.text === "\n") runs.pop();
  return runs;
}

/// `text` in `language`'s colours, as the runs of a `<code>`: plain until
/// they are ready, and plain for good when the language is not one Monaco
/// knows.
export function Highlighted({ text, language }: { text: string; language: string | null | undefined }) {
  const id = languageNamed(language);
  const now = useSyncExternalStore(subscribe, () => generation);
  const key = id ? keyOf(text, id) : null;
  const [shown, setShown] = useState<{ key: string; generation: number; runs: Run[] } | null>(null);
  useEffect(() => {
    if (!id || !key) return;
    const had = coloured.get(key);
    if (had) {
      setShown({ key, generation: now, runs: had });
      return;
    }
    let live = true;
    colour(text, id).then(
      (runs) => {
        if (coloured.size >= KEPT) coloured.delete(coloured.keys().next().value!);
        coloured.set(key, runs);
        if (live) setShown({ key, generation: now, runs });
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [text, id, key, now]);
  // Only the runs of this text: a block still being written changes under
  // them, and the last colouring is of fewer lines than are there now.
  if (!shown || shown.key !== key || shown.generation !== now) return <>{text}</>;
  return (
    <>
      {shown.runs.map((r, i) => (
        <span key={i} className={r.className || undefined}>
          {r.text}
        </span>
      ))}
    </>
  );
}
