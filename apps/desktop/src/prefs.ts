// What this window remembers about itself.
//
// The other half of the settings screen, and the line between the two is not
// where the code happens to live -- it is who the answer belongs to. A branch
// prefix decides what every session on the server is called, including the ones
// `hura new` starts, so it lives in the server's config file and this window
// only edits it. How wide the sidebars are is nobody's business but this
// window's, and putting it on the server would mean two people looking at the
// same sessions from two machines fighting over one number.
//
// `localStorage`, which for a Tauri window is a file in its own data directory
// -- so this survives the window closing without a request, a round trip or a
// file format. Every value is read through a validator on the way out: the
// store is on disk, an old build may have written something else into it, and a
// width of `null` is a sidebar with no width at all.

import { useCallback, useEffect, useState } from "react";

import { CODE_SIZE, type CustomTheme, sanitizeTheme, ZOOM } from "./look";
import { PULL_SORTS, TICKET_SORTS, type PullSort, type TicketSort } from "./inboxSort";
import type { Appearance } from "./theme";

/// One key, so a stray `hura.theme` from some future build cannot be mistaken
/// for part of this object.
const KEY = "hura.prefs";

export type Prefs = {
  /// The sidebars, in pixels: what dragging their edges writes, and what
  /// double-clicking one puts back to the default.
  treeWidth: number;
  dockWidth: number;
  /// The sidebar of your tickets and pull requests, on the far right.
  inboxWidth: number;
  /// The ticket and the pull request read beside that sidebar, which float
  /// over the workspace rather than taking a column of it. Two widths, because
  /// a pull request has a diff in it and a ticket is mostly prose: one number
  /// would be too narrow for the one or too wide for the other.
  ticketWidth: number;
  pullWidth: number;
  /// Whether the OS is told when an agent starts waiting.
  ///
  /// On by default, because it is the largest thing this window has over a
  /// terminal. Off is for somebody who keeps it on screen anyway and does not
  /// want their notification centre to hold a record of it.
  notify: boolean;
  /// Whether the OS is told when one of your tickets or pull requests changes:
  /// a status moved, somebody else's comment, a ticket newly yours, a review
  /// asked of you, your checks failing or your review coming back.
  ///
  /// On by default. Off silences the notifications and not the reading: the
  /// sidebar is read on its timer either way, because it is on screen.
  notifyTickets: boolean;
  /// Whether what reviewers say on one of your pull requests goes to the
  /// agent of the worktree that owns it without asking, each time the
  /// sidebar is read. The pull request's own panel has a button for it
  /// either way.
  ///
  /// Off by default: it types into an agent that may be in the middle of
  /// something else, which is for somebody to choose.
  pullCommentsToAgent: boolean;
  /// Whether the sidebar is open, or folded to its rail of counts.
  inboxOpen: boolean;
  /// Whether the dock -- files, git and the rest -- is open, or folded to its
  /// rail of pane glyphs, which gives its width to the middle.
  dockOpen: boolean;
  /// Whether the sidebar of projects and worktrees is showing, or collapsed
  /// out of the way by its toggle.
  treeOpen: boolean;
  /// The sidebar's groups that are shut, by key: `tickets:created`, say.
  /// Remembered because the one somebody shuts is the one they never read.
  inboxShut: string[];
  /// Which of the two the sidebar shows: your tickets or your pull requests.
  /// One at a time, so neither is scrolled past to reach the other.
  inboxView: InboxView;
  /// The orders the tickets and pull requests pages are read in.
  ticketSort: TicketSort;
  pullSort: PullSort;
  /// Light, dark, or the system's. See `theme.ts`.
  appearance: Appearance;
  /// Terminals dark even when the window is light. See `theme.ts`.
  terminalsDark: boolean;
  /// A VS Code theme taken in as the palette, over `appearance` while it is
  /// set. See `look.ts`.
  theme: CustomTheme | null;
  /// The faces for text and for code, ahead of the window's own; empty is
  /// the window's own.
  uiFont: string;
  monoFont: string;
  /// The size, in pixels, the terminals and the editors draw code at.
  codeSize: number;
  /// The whole window's scale, 1 as it was drawn.
  zoom: number;
  /// Shortcuts changed from their defaults, by command. See `keys.ts`.
  keys: Record<string, string>;
  /// Diffs one column above the other rather than side by side.
  diffStacked: boolean;
  /// Diffs leaving out changes that are only whitespace.
  diffHideWhitespace: boolean;
};

export type InboxView = "tickets" | "pulls";

/// The bounds, and the reasons.
///
/// Named rather than inlined because both the drag handles and `sanitize`
/// clamp to them, and a stored width a handle could never have reached would be
/// two answers to how narrow a sidebar may be.
export const LIMITS = {
  // 180 is where a worktree card stops being able to show a name and a branch
  // on two lines; past 560 the tree is wider than the diff beside it.
  treeWidth: { min: 180, max: 560 },
  // 280 fits the file tree's deepest realistic path; 900 is where the middle
  // stops being where you work.
  dockWidth: { min: 280, max: 900 },
  // 240 still fits a key, a status and a title's first words; past 520 it is
  // taking the width a diff needs, for rows that are two lines tall.
  inboxWidth: { min: 240, max: 520 },
  // 360 still fits the field grid's label column beside a value; the maxima
  // are a wide monitor, and the window's own width caps them before that --
  // see `flyoutMax`.
  ticketWidth: { min: 360, max: 1400 },
  // 480 is where a diff stops being readable at all.
  pullWidth: { min: 480, max: 1800 },
} as const;

/// How much of the workspace a flyout always leaves showing, so there is still
/// something to click back to.
export const FLYOUT_GAP = 80;

/// The widest a flyout may be dragged in this window: the room left of the
/// sidebar, less the gap. The CSS cap in `App` is the same sum, and is what
/// keeps a width remembered from a wider window from running off this one.
export function flyoutMax(limit: { max: number }, right: number): number {
  return Math.max(0, Math.min(limit.max, window.innerWidth - right - FLYOUT_GAP));
}

export const DEFAULTS: Prefs = {
  // The widths the window shipped with, so an existing install looks the same
  // the first time it runs a build that can change them.
  treeWidth: 260,
  dockWidth: 400,
  inboxWidth: 300,
  ticketWidth: 560,
  pullWidth: 860,
  notify: true,
  notifyTickets: true,
  pullCommentsToAgent: false,
  inboxOpen: true,
  dockOpen: true,
  treeOpen: true,
  inboxShut: [],
  inboxView: "tickets",
  ticketSort: "updated",
  pullSort: "updated",
  // The system's, as on the phone. Somebody who has run this window in dark for
  // as long as it had no other gets the same window unless their Mac is light.
  appearance: "system",
  terminalsDark: false,
  theme: null,
  uiFont: "",
  monoFont: "",
  codeSize: CODE_SIZE.default,
  zoom: ZOOM.default,
  keys: {},
  diffStacked: false,
  // What the diff editor has always done.
  diffHideWhitespace: true,
};

function clamp(value: number, { min, max }: { min: number; max: number }): number {
  return Math.min(max, Math.max(min, Math.round(value)));
}

/// Anything on disk, as `Prefs`.
///
/// Field by field rather than a spread over the defaults: a stored `treeWidth`
/// of `"260"` or of `NaN` would survive the spread and reach a CSS width, and
/// the whole reason the store is validated is that this build is not
/// necessarily the one that wrote it.
export function sanitize(stored: unknown): Prefs {
  const raw = (typeof stored === "object" && stored !== null ? stored : {}) as Record<
    string,
    unknown
  >;
  const number = (value: unknown, limit: { min: number; max: number }, fallback: number) =>
    typeof value === "number" && Number.isFinite(value) ? clamp(value, limit) : fallback;
  return {
    treeWidth: number(raw.treeWidth, LIMITS.treeWidth, DEFAULTS.treeWidth),
    dockWidth: number(raw.dockWidth, LIMITS.dockWidth, DEFAULTS.dockWidth),
    inboxWidth: number(raw.inboxWidth, LIMITS.inboxWidth, DEFAULTS.inboxWidth),
    ticketWidth: number(raw.ticketWidth, LIMITS.ticketWidth, DEFAULTS.ticketWidth),
    pullWidth: number(raw.pullWidth, LIMITS.pullWidth, DEFAULTS.pullWidth),
    notify: typeof raw.notify === "boolean" ? raw.notify : DEFAULTS.notify,
    notifyTickets:
      typeof raw.notifyTickets === "boolean" ? raw.notifyTickets : DEFAULTS.notifyTickets,
    pullCommentsToAgent:
      typeof raw.pullCommentsToAgent === "boolean"
        ? raw.pullCommentsToAgent
        : DEFAULTS.pullCommentsToAgent,
    inboxOpen: typeof raw.inboxOpen === "boolean" ? raw.inboxOpen : DEFAULTS.inboxOpen,
    dockOpen: typeof raw.dockOpen === "boolean" ? raw.dockOpen : DEFAULTS.dockOpen,
    treeOpen: typeof raw.treeOpen === "boolean" ? raw.treeOpen : DEFAULTS.treeOpen,
    inboxShut: Array.isArray(raw.inboxShut)
      ? raw.inboxShut.filter((k): k is string => typeof k === "string")
      : DEFAULTS.inboxShut,
    inboxView:
      raw.inboxView === "tickets" || raw.inboxView === "pulls" ? raw.inboxView : DEFAULTS.inboxView,
    ticketSort: TICKET_SORTS.find((o) => o.value === raw.ticketSort)?.value ?? DEFAULTS.ticketSort,
    pullSort: PULL_SORTS.find((o) => o.value === raw.pullSort)?.value ?? DEFAULTS.pullSort,
    appearance:
      raw.appearance === "system" || raw.appearance === "light" || raw.appearance === "dark"
        ? raw.appearance
        : DEFAULTS.appearance,
    terminalsDark:
      typeof raw.terminalsDark === "boolean" ? raw.terminalsDark : DEFAULTS.terminalsDark,
    theme: sanitizeTheme(raw.theme),
    // A face's name, and only that: it goes into a CSS value.
    uiFont: typeof raw.uiFont === "string" ? raw.uiFont.replace(/[;{}<>]/g, "").slice(0, 120) : DEFAULTS.uiFont,
    monoFont:
      typeof raw.monoFont === "string" ? raw.monoFont.replace(/[;{}<>]/g, "").slice(0, 120) : DEFAULTS.monoFont,
    codeSize: number(raw.codeSize, CODE_SIZE, DEFAULTS.codeSize),
    zoom:
      typeof raw.zoom === "number" && Number.isFinite(raw.zoom)
        ? Math.min(ZOOM.max, Math.max(ZOOM.min, Math.round(raw.zoom * 20) / 20))
        : DEFAULTS.zoom,
    diffStacked: typeof raw.diffStacked === "boolean" ? raw.diffStacked : DEFAULTS.diffStacked,
    diffHideWhitespace:
      typeof raw.diffHideWhitespace === "boolean" ? raw.diffHideWhitespace : DEFAULTS.diffHideWhitespace,
    keys:
      typeof raw.keys === "object" && raw.keys !== null
        ? Object.fromEntries(
            Object.entries(raw.keys).filter((e): e is [string, string] => typeof e[1] === "string" && e[1].length < 40),
          )
        : DEFAULTS.keys,
  };
}

export function readPrefs(): Prefs {
  try {
    const stored = window.localStorage.getItem(KEY);
    return sanitize(stored === null ? null : JSON.parse(stored));
  } catch {
    // A quota, a private mode, or a value that is not JSON. The defaults are
    // meant to be good, and a window that will not open because it could not
    // remember how wide a sidebar was would be the worse failure.
    return DEFAULTS;
  }
}

/// The prefs, and a setter that persists.
///
/// One hook used in one place -- `App` -- and passed down, rather than a store
/// each component reads: the widths are laid out by the grid in `App`, and two
/// components holding their own copy is how two of them start disagreeing.
export function usePrefs(): [Prefs, (change: Partial<Prefs>) => void] {
  const [prefs, setPrefs] = useState<Prefs>(readPrefs);

  const update = useCallback((change: Partial<Prefs>) => {
    setPrefs((current) => sanitize({ ...current, ...change }));
  }, []);

  // Written in an effect rather than in the setter, so a drag that fires forty
  // updates a second does forty state changes and one write per frame at most
  // -- and so the write is skipped entirely when React coalesced them.
  useEffect(() => {
    try {
      window.localStorage.setItem(KEY, JSON.stringify(prefs));
    } catch {
      // Nothing to say: the window works, it just will not remember.
    }
  }, [prefs]);

  return [prefs, update];
}
