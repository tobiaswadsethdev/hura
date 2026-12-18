// Find in the view you are in, on Ctrl+F (⌘F): what a browser's find does for
// a page, for the window's own views, beside Search Conversations' across
// all of them.
//
// Which view: the one the keyboard is in, or else the one last clicked, or
// else the pull request, ticket or conversation on screen. A view says it can
// be searched with `data-find`, and where its text is with `data-find-root`
// inside it, when that is not all of it:
//
// - `page` (a pull request, a ticket), `chat` (a conversation) and `pane`
//   (the panel's): its text, as drawn, marked with the CSS Custom Highlight
//   API, which colours ranges of the page without changing it, so React's
//   elements are left as they are. Enter and Shift+Enter step through them.
//   A pull request's files are Monaco editors as tall as their files, and
//   those are searched as Monaco's own find searches them, in the file's
//   text, and marked as it marks them, with decorations: Monaco redraws its
//   lines as it likes, and what it draws is not text the highlights can
//   always reach. The lines a file lost, which an inline diff draws as text
//   between its lines, are searched as text.
// - `editor`: a file or diff tab, an editor that scrolls rather than growing
//   to its file, so the whole file is searched, not only the lines on screen.
//   The same bar, and not Monaco's own find: the window loads only Monaco's
//   core, and its find widget is drawn in Monaco's icon font, which the
//   window's chrome does not use (`icons.tsx`).
//
// What is not drawn is not found: a tool call folded shut, the lines a pull
// request's diff folds away. A terminal keeps Ctrl+F, readline's forward a
// character.

import * as monaco from "monaco-editor/editor/editor.api";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { Close, FindNext, FindPrevious } from "./icons";
import { pressed } from "./keys";

const ALL = "hura-find";
const NOW = "hura-find-now";
/// More than anyone steps through; a word in a long conversation stops here.
const MOST = 5000;
/// Text that is not the view's to find: what is typed into, the terminal's
/// rows, and this bar.
const SKIP = "script, style, textarea, input, select, .xterm, [data-find-skip]";
/// Where one run of text ends and the next begins, so a match cannot start
/// in one paragraph, or one line of code, and end in the next.
const BLOCK = "p, li, pre, td, th, h1, h2, h3, h4, h5, h6, div, section, article, header, footer, tr";

/// One match: a range of the page's text, or of a file in an editor.
type Hit = { range: Range } | { editor: monaco.editor.ICodeEditor; at: monaco.IRange };

const marks = typeof CSS !== "undefined" && "highlights" in CSS ? CSS.highlights : null;

const visible = (el: Element) => el.getClientRects().length > 0;

/// The view `el` is in, if it can be searched and is on screen.
function scopeOf(el: Element | null | undefined): HTMLElement | null {
  const scope = el?.closest?.<HTMLElement>("[data-find]") ?? null;
  return scope && visible(scope) ? scope : null;
}

/// The view on screen when the keyboard and the pointer are in none: a
/// pull request or ticket, then a conversation, then the panel.
function onScreen(): HTMLElement | null {
  const all = [...document.querySelectorAll<HTMLElement>("[data-find]")].filter(visible);
  for (const kind of ["page", "chat", "pane"]) {
    const scope = all.find((s) => s.dataset.find === kind);
    if (scope) return scope;
  }
  return null;
}

/// Where a view's text is: its own `data-find-root`, not one of a view
/// inside it (a pull request's conversation tab holds a conversation).
function rootOf(scope: HTMLElement): HTMLElement {
  for (const root of scope.querySelectorAll<HTMLElement>("[data-find-root]")) {
    if (root.closest("[data-find]") === scope) return root;
  }
  return scope;
}

/// The editors under `root` that show their text: not the one an inline diff
/// keeps for the old file's line numbers, a strip with no room for text.
function editorsUnder(root: HTMLElement): monaco.editor.ICodeEditor[] {
  return monaco.editor.getEditors().filter((editor) => {
    const node = editor.getDomNode();
    return node != null && root.contains(node) && visible(node) && editor.getLayoutInfo().contentWidth > 0;
  });
}

/// Every place `pattern` is in some text nodes, as ranges.
function inText(nodes: Text[], pattern: RegExp, out: Hit[]): void {
  const starts: number[] = [];
  let text = "";
  let last: Element | null = null;
  for (const n of nodes) {
    const block = n.parentElement?.closest(BLOCK) ?? null;
    // A line break between blocks: what is typed into the bar has none, so
    // no match crosses one.
    if (starts.length && block !== last) text += "\n";
    last = block;
    starts.push(text.length);
    text += n.data;
  }
  // Monaco draws every space as a no-break space; one for one, so every
  // offset stays where it was.
  text = text.replace(/ /g, " ");
  const nodeAt = (offset: number) => {
    let lo = 0;
    let hi = starts.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (starts[mid] <= offset) lo = mid;
      else hi = mid - 1;
    }
    return lo;
  };
  pattern.lastIndex = 0;
  for (let m = pattern.exec(text); m && out.length < MOST; m = pattern.exec(text)) {
    const start = m.index;
    const end = start + m[0].length;
    const a = nodeAt(start);
    const b = nodeAt(end - 1);
    const range = document.createRange();
    range.setStart(nodes[a], start - starts[a]);
    range.setEnd(nodes[b], end - starts[b]);
    out.push({ range });
  }
}

/// The text nodes under `root` that are drawn, in order, leaving out what
/// `skip` says to.
function textUnder(root: Element, skip: (el: Element) => boolean): Text[] {
  const nodes: Text[] = [];
  const shown = new Map<Element, boolean>();
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
    acceptNode: (node) => {
      if (node.nodeType === Node.ELEMENT_NODE) {
        return skip(node as Element) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_SKIP;
      }
      const el = node.parentElement;
      if (!el || !(node as Text).data) return NodeFilter.FILTER_SKIP;
      let yes = shown.get(el);
      if (yes === undefined) {
        yes = visible(el);
        shown.set(el, yes);
      }
      return yes ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
    },
  });
  for (let n = walker.nextNode(); n; n = walker.nextNode()) nodes.push(n as Text);
  return nodes;
}

/// Where a match is on screen now.
function rectOf(hit: Hit): DOMRect {
  if ("range" in hit) return hit.range.getBoundingClientRect();
  const { editor, at } = hit;
  const box = editor.getDomNode()?.getBoundingClientRect();
  const top = editor.getTopForPosition(at.startLineNumber, at.startColumn) - editor.getScrollTop();
  const left = editor.getOffsetForColumn(at.startLineNumber, at.startColumn) + editor.getLayoutInfo().contentLeft - editor.getScrollLeft();
  const height = editor.getOption(monaco.editor.EditorOption.lineHeight);
  return new DOMRect((box?.left ?? 0) + left, (box?.top ?? 0) + top, 1, height);
}

/// Every match of a file shown in `editor`, in its text and in the lines an
/// inline diff draws between its lines, top to bottom. `whole` for an editor
/// that scrolls; one as tall as its file draws every line it has not folded
/// away, and the folded ones are not searched.
function inEditor(editor: monaco.editor.ICodeEditor, query: string, pattern: RegExp, out: Hit[], whole: boolean): void {
  const model = editor.getModel();
  const node = editor.getDomNode();
  if (!model || !node) return;
  const drawn = whole ? null : editor.getVisibleRanges();
  const hits: Hit[] = model
    .findMatches(query, false, false, false, null, false, MOST)
    .filter((m) => !drawn || drawn.some((r) => m.range.startLineNumber >= r.startLineNumber && m.range.startLineNumber <= r.endLineNumber))
    .map((m) => ({ editor, at: m.range }));
  for (const zone of node.querySelectorAll(".view-zones .view-lines")) {
    inText(textUnder(zone, (el) => el.matches(SKIP)), pattern, hits);
  }
  const tops = new Map(hits.map((h) => [h, rectOf(h)] as const));
  hits.sort((a, b) => tops.get(a)!.top - tops.get(b)!.top || tops.get(a)!.left - tops.get(b)!.left);
  for (const h of hits) if (out.length < MOST) out.push(h);
}

/// Every place `query` is in what `root` draws, in order, ignoring case;
/// `whole` as for `inEditor`.
function search(root: HTMLElement, query: string, whole: boolean): Hit[] {
  const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
  const editors = new Map<Element, monaco.editor.ICodeEditor>(editorsUnder(root).map((e) => [e.getDomNode()!, e]));
  const out: Hit[] = [];
  let run: Text[] = [];
  // The page's text a run at a time, between the editors, so the matches come
  // in the order they are read.
  const skip = (el: Element) => {
    if (el.matches(SKIP)) return true;
    if (!el.classList.contains("monaco-editor")) return false;
    inText(run, pattern, out);
    run = [];
    const editor = editors.get(el);
    if (editor) inEditor(editor, query, pattern, out, whole);
    return true;
  };
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
    acceptNode: (node) =>
      node.nodeType === Node.ELEMENT_NODE
        ? skip(node as Element)
          ? NodeFilter.FILTER_REJECT
          : NodeFilter.FILTER_SKIP
        : NodeFilter.FILTER_ACCEPT,
  });
  const shown = new Map<Element, boolean>();
  for (let n = walker.nextNode(); n && out.length < MOST; n = walker.nextNode()) {
    const el = n.parentElement;
    if (!el || !(n as Text).data) continue;
    let yes = shown.get(el);
    if (yes === undefined) {
      yes = visible(el);
      shown.set(el, yes);
    }
    if (yes) run.push(n as Text);
  }
  inText(run, pattern, out);
  return out;
}

/// The first match at or below the top of what `root` shows, so finding
/// starts where you are reading rather than back at the top.
function firstShown(hits: Hit[], root: HTMLElement): number {
  const top = root.getBoundingClientRect().top;
  const at = hits.findIndex((h) => rectOf(h).bottom >= top);
  return at < 0 ? 0 : at;
}

/// Scroll a match into the middle of what shows it, when it is out of view.
/// By hand rather than `scrollIntoView`, which also scrolls what only hides
/// its overflow: a pull request's file editors, which keep their own place.
function reveal(hit: Hit): void {
  let from: Element | null;
  if ("range" in hit) {
    from = hit.range.startContainer.parentElement;
  } else {
    // An editor that scrolls brings it into its own view first.
    hit.editor.revealRangeInCenterIfOutsideViewport(hit.at);
    from = hit.editor.getDomNode();
  }
  for (let el = from; el; el = el.parentElement) {
    const style = getComputedStyle(el);
    const box = el.getBoundingClientRect();
    if (/auto|scroll/.test(style.overflowY) && el.scrollHeight > el.clientHeight) {
      const r = rectOf(hit);
      if (r.top < box.top + 24 || r.bottom > box.top + el.clientHeight - 24) {
        el.scrollTop += r.top - (box.top + el.clientHeight / 2);
      }
    }
    if (/auto|scroll/.test(style.overflowX) && el.scrollWidth > el.clientWidth) {
      const r = rectOf(hit);
      if (r.left < box.left || r.right > box.left + el.clientWidth) {
        el.scrollLeft += r.left - (box.left + el.clientWidth / 2);
      }
    }
  }
}

/// The editors marked now, to take the marks off again.
const marked = new Map<monaco.editor.ICodeEditor, monaco.editor.IEditorDecorationsCollection>();

/// Take an editor's marks off; one closed since, with a file folded shut, has
/// none left to take.
function unmark(collection: monaco.editor.IEditorDecorationsCollection): void {
  try {
    collection.clear();
  } catch {
    // Gone with its editor.
  }
}

function paint(hits: Hit[], now: number): void {
  const ranges: Range[] = [];
  const decorations = new Map<monaco.editor.ICodeEditor, monaco.editor.IModelDeltaDecoration[]>();
  hits.forEach((hit, i) => {
    if ("range" in hit) {
      ranges.push(hit.range);
      return;
    }
    const list = decorations.get(hit.editor) ?? [];
    list.push({
      range: hit.at,
      options: {
        className: i === now ? "find-match-now" : "find-match",
        stickiness: monaco.editor.TrackedRangeStickiness.NeverGrowsWhenTypingAtEdges,
        zIndex: 10,
      },
    });
    decorations.set(hit.editor, list);
  });
  if (marks) {
    if (ranges.length) marks.set(ALL, new Highlight(...ranges));
    else marks.delete(ALL);
    const current = hits[now];
    if (current && "range" in current) marks.set(NOW, new Highlight(current.range));
    else marks.delete(NOW);
  }
  for (const [editor, collection] of marked) {
    if (!decorations.has(editor)) {
      unmark(collection);
      marked.delete(editor);
    }
  }
  for (const [editor, list] of decorations) {
    let collection = marked.get(editor);
    if (!collection) {
      collection = editor.createDecorationsCollection();
      marked.set(editor, collection);
    }
    collection.set(list);
  }
}

function unpaint(): void {
  marks?.delete(ALL);
  marks?.delete(NOW);
  for (const collection of marked.values()) unmark(collection);
  marked.clear();
}

type Found = { hits: Hit[]; now: number };

/// The bar, once for the window, over the top right of the view it finds in.
export function FindBar() {
  const [scope, setScope] = useState<HTMLElement | null>(null);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<Found>({ hits: [], now: 0 });
  const [place, setPlace] = useState<{ top: number; right: number; width: number } | null>(null);
  const input = useRef<HTMLInputElement>(null);
  // Where the keyboard was, to go back to; and what was last clicked.
  const back = useRef<Element | null>(null);
  const pointed = useRef<Element | null>(null);
  // Whether the next answer should scroll to its match: one asked for, not
  // one the view changing under it brought.
  const show = useRef(false);
  const root = scope ? rootOf(scope) : null;
  const whole = scope?.dataset.find === "editor";

  const close = () => {
    unpaint();
    setScope(null);
    setFound({ hits: [], now: 0 });
    const was = back.current as HTMLElement | null;
    back.current = null;
    if (was?.isConnected) was.focus?.({ preventScroll: true });
  };

  useEffect(() => {
    const down = (e: PointerEvent) => {
      pointed.current = e.target as Element;
    };
    document.addEventListener("pointerdown", down, true);
    return () => document.removeEventListener("pointerdown", down, true);
  }, []);

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (!pressed(e, "find")) return;
      const active = document.activeElement;
      // The shell's own key, and a dialog's business.
      if (active?.closest(".xterm, [role='dialog'], dialog")) return;
      if (active?.closest(".find-bar")) {
        e.preventDefault();
        input.current?.select();
        return;
      }
      const target =
        scopeOf(active === document.body ? null : active) ?? scopeOf(pointed.current) ?? onScreen();
      if (!target) return;
      e.preventDefault();
      e.stopPropagation();
      back.current = active;
      show.current = true;
      setScope(target);
      requestAnimationFrame(() => {
        input.current?.focus();
        input.current?.select();
      });
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, []);

  // Asked again whenever what is typed, or where, changes.
  useEffect(() => {
    if (!root) return;
    if (!query) {
      setFound({ hits: [], now: 0 });
      return;
    }
    const timer = setTimeout(() => {
      const hits = search(root, query, whole);
      show.current = true;
      setFound({ hits, now: firstShown(hits, root) });
    }, 60);
    return () => clearTimeout(timer);
  }, [root, query, whole]);

  // And when the view changes under it, a reply streaming in or a file
  // opened, staying on the same match without scrolling to it. Not for what
  // Monaco does inside an editor, which redraws its lines as it likes, and
  // draws the marks put on them; but for a file in one changing.
  useEffect(() => {
    if (!root || !query) return;
    let timer = 0;
    const again = () => {
      clearTimeout(timer);
      timer = window.setTimeout(() => {
        const hits = search(root, query, whole);
        setFound((f) => ({ hits, now: Math.min(f.now, Math.max(0, hits.length - 1)) }));
      }, 250);
    };
    const inEditor = (n: Node) => (n instanceof Element ? n : n.parentElement)?.closest(".monaco-editor") != null;
    const observer = new MutationObserver((records) => {
      if (!records.every((r) => inEditor(r.target))) again();
    });
    observer.observe(root, { childList: true, subtree: true, characterData: true });
    const files = editorsUnder(root).flatMap((e) => [e.onDidChangeModel(again), e.onDidChangeModelContent(again)]);
    return () => {
      observer.disconnect();
      for (const f of files) f.dispose();
      clearTimeout(timer);
    };
  }, [root, query, whole]);

  useEffect(() => {
    paint(found.hits, found.now);
    const hit = found.hits[found.now];
    if (show.current && hit) reveal(hit);
    show.current = false;
  }, [found]);

  // Over the view's top right, kept there as the window and the view change
  // size; gone with the view, when a pull request is closed or a tab hidden.
  useLayoutEffect(() => {
    if (!root) {
      setPlace(null);
      return;
    }
    const measure = () => {
      if (!root.isConnected || !visible(root)) {
        close();
        return;
      }
      const r = root.getBoundingClientRect();
      setPlace((p) => {
        const next = {
          top: Math.max(r.top, 0) + 8,
          right: Math.max(window.innerWidth - r.right, 0) + 18,
          // Within the view, its input narrower, rather than over the next.
          width: Math.max(r.width - 26, 180),
        };
        return p && p.top === next.top && p.right === next.right && p.width === next.width ? p : next;
      });
    };
    measure();
    const resized = new ResizeObserver(measure);
    resized.observe(root);
    window.addEventListener("resize", measure);
    const timer = setInterval(measure, 500);
    return () => {
      resized.disconnect();
      window.removeEventListener("resize", measure);
      clearInterval(timer);
    };
  }, [root]);

  useEffect(() => unpaint, []);

  const step = (by: number) => {
    show.current = true;
    setFound((f) => (f.hits.length ? { ...f, now: (f.now + by + f.hits.length) % f.hits.length } : f));
  };

  if (!scope || !place) return null;
  const count = found.hits.length;
  const said = !query ? "" : count === 0 ? "No results" : `${found.now + 1} of ${count === MOST ? `${MOST}+` : count}`;
  return createPortal(
    <div className="find-bar" role="search" data-find-skip style={{ top: place.top, right: place.right, maxWidth: place.width }}>
      <input
        ref={input}
        value={query}
        placeholder="Find"
        aria-label="Find in this view"
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            step(e.shiftKey ? -1 : 1);
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            close();
          }
        }}
      />
      <span className={`find-count${query && count === 0 ? " none" : ""}`} aria-live="polite">
        {said}
      </span>
      <button className="quiet-icon" title="Previous Match (Shift+Enter)" disabled={count === 0} onClick={() => step(-1)}>
        <FindPrevious aria-label="Previous match" />
      </button>
      <button className="quiet-icon" title="Next Match (Enter)" disabled={count === 0} onClick={() => step(1)}>
        <FindNext aria-label="Next match" />
      </button>
      <button className="quiet-icon" title="Close (Escape)" onClick={close}>
        <Close aria-label="Close" />
      </button>
    </div>,
    document.body,
  );
}
