// The orders the tickets and pull requests pages can be read in. The same
// choices, worded the same, as the phone's (`InboxSort.swift` in HuraKit).
//
// Each order is within a group: what waits on you stays above what you
// opened, whichever way both are sorted. A tie falls back to the newest
// change, which is the order the pages had before there was a choice.

import type { PullRequest as Pull } from "./gen/PullRequest";
import type { Task } from "./gen/Task";

/// A tracker's timestamp as milliseconds, as `when` in Ticket.tsx reads it:
/// here too because the preferences read this module, and they load before
/// anything a ticket needs.
function when(stamp: string | null): number | null {
  if (!stamp) return null;
  const at = Date.parse(stamp.replace(/([+-]\d\d)(\d\d)$/, "$1:$2"));
  return Number.isNaN(at) ? null : at;
}

export type TicketSort = "updated" | "oldest" | "key" | "title" | "status";
export type PullSort = "updated" | "oldest" | "attention" | "number" | "title" | "repo";

export const TICKET_SORTS: { value: TicketSort; label: string }[] = [
  { value: "updated", label: "Recently Updated" },
  { value: "oldest", label: "Least Recently Updated" },
  { value: "key", label: "Key" },
  { value: "title", label: "Title" },
  { value: "status", label: "Status" },
];

export const PULL_SORTS: { value: PullSort; label: string }[] = [
  { value: "updated", label: "Recently Updated" },
  { value: "oldest", label: "Least Recently Updated" },
  { value: "attention", label: "Needs Attention" },
  { value: "number", label: "Number" },
  { value: "title", label: "Title" },
  { value: "repo", label: "Repository" },
];

/// Newest first. Rows with no time go last.
const byNewest = (a: { updated: string | null }, b: { updated: string | null }) =>
  (when(b.updated) ?? 0) - (when(a.updated) ?? 0);

/// Oldest first, and rows with no time still last: not knowing when is not
/// the same as long ago.
const byOldest = (a: { updated: string | null }, b: { updated: string | null }) =>
  (when(a.updated) ?? Infinity) - (when(b.updated) ?? Infinity);

/// Words as a person sorts them: case aside, and `PROJ-9` before `PROJ-10`.
const words = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });

export function sortTickets(rows: Task[], by: TicketSort): Task[] {
  const order: Record<TicketSort, (a: Task, b: Task) => number> = {
    updated: byNewest,
    oldest: byOldest,
    key: (a, b) => words(a.key, b.key),
    title: (a, b) => words(a.title, b.title),
    status: (a, b) => words(a.status, b.status),
  };
  return [...rows].sort((a, b) => order[by](a, b) || byNewest(a, b));
}

/// How much a pull request asks of somebody now: something is wrong with it,
/// then it is waiting on checks or reviews, then it is ready; a draft is not
/// asking yet, whatever state it is in.
export function attention(p: Pull): number {
  if (p.draft) return 3;
  if (p.conflicts || p.checks === "failing" || p.review === "changes-requested") return 0;
  if (p.checks === "pending" || p.review === "pending") return 1;
  return 2;
}

export function sortPulls(rows: Pull[], by: PullSort): Pull[] {
  const order: Record<PullSort, (a: Pull, b: Pull) => number> = {
    updated: byNewest,
    oldest: byOldest,
    attention: (a, b) => attention(a) - attention(b),
    // Newest first, as the forge numbers them.
    number: (a, b) => Number(b.id) - Number(a.id) || 0,
    title: (a, b) => words(a.title, b.title),
    repo: (a, b) => words(a.repo, b.repo),
  };
  return [...rows].sort((a, b) => order[by](a, b) || byNewest(a, b));
}
