// The command palette: one box to go anywhere and do anything, opened with
// Command+K (Ctrl+K elsewhere). In the menus' floating material, its rows
// saying where a worktree, a ticket or a pull request stands as the sidebar
// and the inbox do. What is typed narrows a list in
// groups (worktrees, projects, tickets and pull requests, things to do), the
// arrows move through it, Enter does the one lit, and Esc puts it away.
//
// A first character narrows it to one kind: `>` things to do, `@` worktrees,
// `#` tickets and pull requests, `+` something new. What `App` can make of
// the words themselves -- a ticket's key, a pull request's number, a link, a
// prompt for a new worktree -- comes from `lookup`, asked as they are typed,
// and leads the list.
//
// The items are `App`'s to build, since it holds what they act on; this only
// finds and draws them.

import { type ComponentType, useEffect, useMemo, useRef, useState } from "react";

import { Find } from "../icons";
import { MAC } from "../keys";
import { cn } from "../lib/cn";

export type PaletteItem = {
  id: string;
  group: string;
  label: string;
  /// Said after the label, quieter: a branch, a project, a ticket's key.
  hint?: string;
  /// More words it answers to, besides the label and the hint.
  keywords?: string;
  icon?: ComponentType<{ className?: string }>;
  /// Where it stands, as the sidebar and the inbox say it: a word at the
  /// end in its colour, and for a worktree its dot in the icon's place.
  /// `tone` is one of the states: working, attention, ok, bad.
  state?: { word: string; tone?: "working" | "attention" | "ok" | "bad"; dot?: boolean };
  /// A shortcut to show at the end.
  keys?: string;
  run: () => void;
  /// A second thing it does, on Command+Enter (Ctrl+Enter elsewhere): a
  /// ticket's or a pull request's worktree, started from it.
  alt?: { label: string; run: () => void };
};

/// The first characters that narrow the list to one kind, and the groups each
/// keeps.
export const SCOPES = {
  ">": { label: "Things to do", groups: ["Do"] },
  "@": { label: "Worktrees", groups: ["Worktrees"] },
  "#": { label: "Tickets and pull requests", groups: ["Open", "Tickets and Pull Requests"] },
  "+": { label: "Something new", groups: ["New", "Projects"] },
} as const;

export type Scope = keyof typeof SCOPES;

/// The scope `query` is in, if any, and the words after it.
export function scoped(query: string): { scope: Scope | null; words: string } {
  const first = query[0] as Scope | undefined;
  if (first && first in SCOPES) return { scope: first, words: query.slice(1).trim() };
  return { scope: null, words: query.trim() };
}

/// A state's colour, as Tailwind's theme names it.
const TONE = {
  working: "text-info-foreground",
  attention: "text-warning-foreground",
  ok: "text-success-foreground",
  bad: "text-error-foreground",
} as const;

/// How well `q` fits: the label starting with it, a word in it starting with
/// it, it anywhere, then its letters in order. Lower is better; null is no.
function score(item: PaletteItem, q: string): number | null {
  if (!q) return 0;
  const label = item.label.toLowerCase();
  const rest = `${item.hint ?? ""} ${item.keywords ?? ""}`.toLowerCase();
  if (label.startsWith(q)) return 0;
  if (label.split(/[\s/._-]+/).some((w) => w.startsWith(q))) return 1;
  if (label.includes(q)) return 2;
  if (rest.includes(q)) return 3;
  let i = 0;
  for (const c of label) if (c === q[i]) i++;
  return i === q.length ? 4 : null;
}

export function CommandPalette({
  items,
  lookup,
  initial = "",
  onClose,
}: {
  items: PaletteItem[];
  /// What the words typed open or start, beyond the list: shown first, as
  /// they are, unfiltered.
  lookup?: (query: string) => PaletteItem[];
  /// What is typed when it opens: a scope's character, from its shortcut.
  initial?: string;
  onClose: () => void;
}) {
  const [query, setQuery] = useState(initial);
  const [active, setActive] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => input.current?.focus(), []);

  // What the words open first, then the best of the rest within each group,
  // the groups in the order they were given.
  const { scope, words } = scoped(query);
  const found = useMemo(() => lookup?.(query) ?? [], [lookup, query]);
  const shown = useMemo(() => {
    const q = words.toLowerCase();
    const keep = scope ? (SCOPES[scope].groups as readonly string[]) : null;
    const listed = items.filter((i) => !keep || keep.includes(i.group));
    const groups = [...new Set(listed.map((i) => i.group))];
    return [
      ...found,
      ...groups.flatMap((g) =>
        listed
          .filter((i) => i.group === g)
        .map((i) => ({ i, s: score(i, q) }))
        .filter((x): x is { i: PaletteItem; s: number } => x.s !== null)
        .sort((a, b) => a.s - b.s)
          // A scope has the room to list all of its kind.
          .slice(0, scope ? 50 : q ? 8 : 6)
          .map((x) => x.i),
      ),
    ];
  }, [items, found, scope, words]);
  useEffect(() => setActive(0), [query]);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const run = (item: PaletteItem | undefined, alt = false) => {
    if (!item || (alt && !item.alt)) return;
    onClose();
    if (alt) item.alt?.run();
    else item.run();
  };
  const lit = shown[active];

  return (
    <div
      data-tw
      className="fixed inset-0 z-[1500] flex items-start justify-center bg-(--scrim) pt-[14vh] backdrop-blur-[2px]"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        role="dialog"
        aria-label="Command palette"
        className="flex max-h-[60vh] w-[min(620px,calc(100vw-48px))] flex-col overflow-hidden rounded-(--r-lg) bg-(--menu) text-[13.5px] shadow-(--float-shadow) backdrop-blur-xl"
      >
        <label className="flex h-[52px] shrink-0 items-center gap-3 border-b border-border px-4">
          <Find className="size-4 shrink-0 text-muted-foreground" />
          <input
            ref={input}
            className="h-full min-w-0 flex-1 bg-transparent text-[15px] text-foreground outline-none placeholder:text-muted-foreground"
            placeholder={
              scope
                ? `${SCOPES[scope].label}…`
                : "Go to a worktree, open a ticket by key or link, or do something…"
            }
            aria-label="Search"
            spellCheck={false}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                const n = shown.length;
                if (n) setActive((a) => (a + (e.key === "ArrowDown" ? 1 : -1) + n) % n);
              } else if (e.key === "Enter") {
                e.preventDefault();
                run(lit, MAC ? e.metaKey : e.ctrlKey);
              } else if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              } else if (e.key === "Backspace" && scope && query.length === 1) {
                // Out of the scope, back to everything.
                e.preventDefault();
                setQuery("");
              }
            }}
          />
        </label>
        <div ref={list} className="min-h-0 flex-1 overflow-y-auto p-1.5 [&::-webkit-scrollbar-track]:my-3" role="listbox" aria-label="Results">
          {shown.length === 0 && <p className="px-3 py-6 text-center text-muted-foreground">Nothing fits that.</p>}
          {!query && (
            <p className="px-2.5 pt-2 pb-1 text-xs text-muted-foreground">
              {(Object.keys(SCOPES) as Scope[]).map((s) => (
                <button
                  key={s}
                  className="mr-3 cursor-pointer hover:text-foreground"
                  onClick={() => {
                    setQuery(s);
                    input.current?.focus();
                  }}
                >
                  <Key>{s}</Key>
                  {SCOPES[s].label.toLowerCase()}
                </button>
              ))}
            </p>
          )}
          {shown.map((item, index) => (
            <div key={item.id}>
              {(index === 0 || shown[index - 1].group !== item.group) && (
                <div className="px-2.5 pt-3 pb-1 text-[11.5px] font-semibold text-muted-foreground">{item.group}</div>
              )}
              <button
                data-index={index}
                role="option"
                aria-selected={index === active}
                className={cn(
                  "flex h-9 w-full cursor-pointer items-center gap-3 rounded-(--r-md) px-2.5 text-left",
                  index === active ? "bg-foreground/8 text-foreground" : "text-foreground/90",
                )}
                onMouseMove={() => index !== active && setActive(index)}
                onClick={() => run(item)}
              >
                {item.state?.dot ? (
                  // A worktree's state as the sidebar's dot, in the icon's place.
                  <span aria-hidden className={cn("grid size-4 shrink-0 place-items-center", item.state.tone && TONE[item.state.tone])}>
                    <span
                      className={cn(
                        "size-2 rounded-full",
                        item.state.tone
                          ? "bg-current shadow-[0_0_0_3px_color-mix(in_srgb,currentColor_22%,transparent)]"
                          : "border-[1.5px] border-muted-foreground/60",
                      )}
                    />
                  </span>
                ) : (
                  item.icon && <item.icon className="size-4 shrink-0 text-muted-foreground" />
                )}
                <span className="min-w-0 shrink truncate">{item.label}</span>
                {item.hint && <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">{item.hint}</span>}
                {!item.hint && <span className="flex-1" />}
                {item.state && item.state.word && (
                  <span className={cn("shrink-0 text-xs font-semibold", item.state.tone ? TONE[item.state.tone] : "text-muted-foreground")}>
                    {item.state.word}
                  </span>
                )}
                {item.keys && (
                  <kbd className="shrink-0 rounded-[5px] bg-foreground/8 px-1.5 font-sans text-xs leading-[18px] font-medium text-muted-foreground ring-1 ring-foreground/8 ring-inset">
                    {item.keys}
                  </kbd>
                )}
              </button>
            </div>
          ))}
        </div>
        {/* How it is driven, said once at its foot. */}
        <div className="flex h-9 shrink-0 items-center gap-4 border-t border-border px-4 text-xs text-muted-foreground">
          <span><Key>↑↓</Key> move</span>
          <span><Key>↵</Key> open</span>
          {lit?.alt && (
            <span>
              <Key>{MAC ? "⌘↵" : "Ctrl+↵"}</Key> {lit.alt.label.toLowerCase()}
            </span>
          )}
          <span><Key>esc</Key> close</span>
        </div>
      </div>
    </div>
  );
}

function Key({ children }: { children: string }) {
  return (
    <kbd className="mr-1 rounded-[4px] bg-foreground/8 px-1 font-sans text-[11px] leading-4 font-medium text-muted-foreground">
      {children}
    </kbd>
  );
}
