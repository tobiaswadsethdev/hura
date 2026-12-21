// Stacked pull requests: one opened from a branch onto another pull request's
// branch, rather than onto the repository's own base, so it is read and
// merged after that one. Nothing on either forge says so outright; it is
// worked out here from each pull request's branch and base, within one
// repository on one tracker.
//
// The list keeps its own order and grouping. A stack only changes where its
// upper pull requests sit: each straight under the one it is on, when both
// are in the same group, so a stack reads top to bottom as it merges.

import type { PullRequest as Pull } from "./gen/PullRequest";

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
  const here = new Set(rows.map(id));
  const under = new Map<string, Pull[]>();
  const tops: Pull[] = [];
  for (const p of rows) {
    const parent = info.get(id(p))?.parent;
    if (parent && here.has(id(parent))) under.set(id(parent), [...(under.get(id(parent)) ?? []), p]);
    else tops.push(p);
  }
  const out: { pull: Pull; depth: number }[] = [];
  const placed = new Set<string>();
  const walk = (p: Pull, depth: number) => {
    if (placed.has(id(p))) return;
    placed.add(id(p));
    out.push({ pull: p, depth });
    for (const c of under.get(id(p)) ?? []) walk(c, depth + 1);
  };
  for (const p of tops) walk(p, 0);
  // Two opened onto each other have no top to start from; they keep their
  // places rather than vanish.
  for (const p of rows) walk(p, 0);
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
