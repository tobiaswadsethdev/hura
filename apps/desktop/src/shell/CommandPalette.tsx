// The command palette: one box to go anywhere and do anything, opened with
// Command+K (Ctrl+K elsewhere). In the menus' floating material, its rows
// saying where a worktree, a ticket or a pull request stands as the sidebar
// and the inbox do. What is typed narrows a list in
// groups (worktrees, projects, tickets and pull requests, things to do), the
// arrows move through it, Enter does the one lit, and Esc puts it away.
//
// The items are `App`'s to build, since it holds what they act on; this only
// finds and draws them.

import { type ComponentType, useEffect, useMemo, useRef, useState } from "react";

import { Find } from "../icons";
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
};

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

export function CommandPalette({ items, onClose }: { items: PaletteItem[]; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => input.current?.focus(), []);

  // Best first within each group, the groups in the order they were given.
  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    const groups = [...new Set(items.map((i) => i.group))];
    return groups.flatMap((g) =>
      items
        .filter((i) => i.group === g)
        .map((i) => ({ i, s: score(i, q) }))
        .filter((x): x is { i: PaletteItem; s: number } => x.s !== null)
        .sort((a, b) => a.s - b.s)
        .slice(0, q ? 8 : 6)
        .map((x) => x.i),
    );
  }, [items, query]);
  useEffect(() => setActive(0), [query]);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const run = (item: PaletteItem | undefined) => {
    if (!item) return;
    onClose();
    item.run();
  };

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
            placeholder="Go to a worktree, a ticket, or do something…"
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
                run(shown[active]);
              } else if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              }
            }}
          />
        </label>
        <div ref={list} className="min-h-0 flex-1 overflow-y-auto p-1.5 [&::-webkit-scrollbar-track]:my-3" role="listbox" aria-label="Results">
          {shown.length === 0 && <p className="px-3 py-6 text-center text-muted-foreground">Nothing fits that.</p>}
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
