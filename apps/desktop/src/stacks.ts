// Stacked pull requests: one opened from a branch onto another pull request's
// branch, rather than onto the repository's own base, so it is read and
// merged after that one. Nothing on either forge says so outright; it is
// worked out here from each pull request's branch and base, within one
// repository on one tracker.
//
// The list keeps its own order and grouping. A stack only changes where its
// upper pull requests sit: each straight under the one it is on, when both
// are in the same group, so a stack reads top to bottom as it merges.
//
// Tickets nest the same way, a sub-task under its parent, from the parent
// each tracker names (`Task.parent`).

import type { PullRequest as Pull } from "./gen/PullRequest";
import type { Task } from "./gen/Task";

const id = (p: Pull) => `${p.tracker}:${p.repo}:${p.id}`;
const branchKey = (p: Pull, branch: string) => `${p.tracker}:${p.repo}:${branch}`;

export type Stacked = {
  /// The pull request this one is opened onto, if it is one.
  parent: Pull | null;
  /// How many are opened onto it, all the way up.
  above: number;
};

/// Where each pull request in a stack sits in it, by `tracker:repo:id`. One
/// that is in no stack is not in the map.
export function stacks(all: Pull[]): Map<string, Stacked> {
  const byBranch = new Map<string, Pull>();
  for (const p of all) byBranch.set(branchKey(p, p.branch), p);
  const parentOf = (p: Pull): Pull | null => {
    const up = byBranch.get(branchKey(p, p.base));
    return up && up !== p ? up : null;
  };
  const children = new Map<string, Pull[]>();
  for (const p of all) {
    const up = parentOf(p);
    if (up) children.set(id(up), [...(children.get(id(up)) ?? []), p]);
  }
  // Counted with a guard, since two branches opened onto each other would
  // otherwise go round for ever.
  const above = (p: Pull, seen: Set<string>): number => {
    if (seen.has(id(p))) return 0;
    seen.add(id(p));
    return (children.get(id(p)) ?? []).reduce((n, c) => n + 1 + above(c, seen), 0);
  };
  const out = new Map<string, Stacked>();
  for (const p of all) {
    const parent = parentOf(p);
    const n = above(p, new Set());
    if (parent || n > 0) out.set(id(p), { parent, above: n });
  }
  return out;
}

/// `rows` in their order, with each pull request in a stack moved to straight
/// under the one it is opened onto when that one is in `rows` too, and how
/// deep under it is. One whose parent is elsewhere keeps its place.
export function stackOrder(rows: Pull[], info: Map<string, Stacked>): { pull: Pull; depth: number }[] {
  return nest(rows, id, (p) => {
    const parent = info.get(id(p))?.parent;
    return parent ? id(parent) : null;
  }).map(({ row, depth }) => ({ pull: row, depth }));
}

const ticketId = (t: Task, of = t.id) => `${t.tracker}:${t.repo ?? ""}:${of}`;

/// `rows` in their order, with each sub-task moved to straight under its
/// parent when that is in `rows` too, and how deep under it is. One whose
/// parent is elsewhere, or not in the list at all, keeps its place.
export function ticketOrder(rows: Task[]): { task: Task; depth: number }[] {
  return nest(rows, (t) => ticketId(t), (t) => (t.parent ? ticketId(t, t.parent) : null)).map(
    ({ row, depth }) => ({ task: row, depth }),
  );
}

/// `rows` in their order, each moved to under the one `up` names when that
/// one is in `rows` too.
function nest<T>(rows: T[], key: (row: T) => string, up: (row: T) => string | null): { row: T; depth: number }[] {
  const here = new Set(rows.map(key));
  const under = new Map<string, T[]>();
  const tops: T[] = [];
  for (const r of rows) {
    const parent = up(r);
    if (parent && parent !== key(r) && here.has(parent)) under.set(parent, [...(under.get(parent) ?? []), r]);
    else tops.push(r);
  }
  const out: { row: T; depth: number }[] = [];
  const placed = new Set<string>();
  const walk = (r: T, depth: number) => {
    if (placed.has(key(r))) return;
    placed.add(key(r));
    out.push({ row: r, depth });
    for (const c of under.get(key(r)) ?? []) walk(c, depth + 1);
  };
  for (const r of tops) walk(r, 0);
  // Two under each other have no top to start from; they keep their places
  // rather than vanish.
  for (const r of rows) walk(r, 0);
  return out;
}

/// The whole stack `pull` is in, from its bottom, which merges first, up, in
/// the order the list draws it, with how deep each is; null when it is in no
/// stack. `all` is every pull request there is to know it from.
export function stackAround(pull: Pull, all: Pull[], info: Map<string, Stacked>): { pull: Pull; depth: number }[] | null {
  if (!info.has(id(pull))) return null;
  const order = stackOrder(
    all.filter((p) => p.tracker === pull.tracker && p.repo === pull.repo),
    info,
  );
  const at = order.findIndex((r) => id(r.pull) === id(pull));
  if (at < 0) return null;
  let from = at;
  while (from > 0 && order[from].depth > 0) from--;
  let to = from + 1;
  while (to < order.length && order[to].depth > 0) to++;
  return order.slice(from, to);
}
