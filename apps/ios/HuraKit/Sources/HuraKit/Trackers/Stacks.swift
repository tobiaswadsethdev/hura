import Foundation

// Stacked pull requests, as the desktop's `stacks.ts` works them out: one
// opened from a branch onto another pull request's branch, rather than onto
// the repository's own base, so it is read and merged after that one.
// Nothing on either forge says so outright; it comes from each pull request's
// branch and base, within one repository on one tracker.
//
// The list keeps its own order and grouping. A stack only changes where its
// upper pull requests sit: each straight under the one it is on, when both
// are in the same group, so a stack reads top to bottom as it merges.
//
// Tickets nest the same way, a sub-task under its parent, from the parent
// each tracker names (`TrackerTask.parent`).

/// Where one pull request sits in a stack.
public struct Stacked: Equatable, Sendable {
    /// The pull request this one is opened onto, if it is one.
    public var parent: PullRequestSummary?
    /// How many are opened onto it, all the way up.
    public var above: Int
}

/// A pull request in a stack's order, and how far under the one it is
/// stacked on it is drawn.
public struct StackRow: Equatable, Identifiable, Sendable {
    public var pull: PullRequestSummary
    public var depth: Int
    public var id: String { pull.stackID }
}

/// A ticket in the list's order, and how far under its parent it is drawn.
public struct TicketNest: Equatable, Identifiable, Sendable {
    public var task: TrackerTask
    public var depth: Int
    public var id: String { task.nestID }
}

extension TrackerTask {
    /// `tracker:repo:id`, which is one ticket across every tracker.
    public var nestID: String { "\(tracker):\(repo ?? ""):\(id)" }
    fileprivate var parentNestID: String? { parent.map { "\(tracker):\(repo ?? ""):\($0)" } }
}

extension PullRequestSummary {
    /// `tracker:repo:id`, which is one pull request across every tracker.
    public var stackID: String { "\(tracker):\(repo):\(id)" }
    fileprivate func branchKey(_ branch: String) -> String { "\(tracker):\(repo):\(branch)" }
}

public enum Stacks {
    /// Where each pull request in a stack sits in it, by `stackID`. One that
    /// is in no stack is not in the map.
    public static func of(_ all: [PullRequestSummary]) -> [String: Stacked] {
        var byBranch: [String: PullRequestSummary] = [:]
        for p in all { byBranch[p.branchKey(p.branch)] = p }
        func parentOf(_ p: PullRequestSummary) -> PullRequestSummary? {
            guard let up = byBranch[p.branchKey(p.base)], up.stackID != p.stackID else { return nil }
            return up
        }
        var children: [String: [PullRequestSummary]] = [:]
        for p in all {
            if let up = parentOf(p) { children[up.stackID, default: []].append(p) }
        }
        // Counted with a guard, since two branches opened onto each other
        // would otherwise go round for ever.
        func above(_ p: PullRequestSummary, _ seen: inout Set<String>) -> Int {
            guard seen.insert(p.stackID).inserted else { return 0 }
            var n = 0
            for c in children[p.stackID] ?? [] { n += 1 + above(c, &seen) }
            return n
        }
        var out: [String: Stacked] = [:]
        for p in all {
            let parent = parentOf(p)
            var seen = Set<String>()
            let n = above(p, &seen)
            if parent != nil || n > 0 { out[p.stackID] = Stacked(parent: parent, above: n) }
        }
        return out
    }

    /// `rows` in their order, with each pull request in a stack moved to
    /// straight under the one it is opened onto when that one is in `rows`
    /// too, and how deep under it is. One whose parent is elsewhere keeps its
    /// place.
    public static func order(_ rows: [PullRequestSummary], _ info: [String: Stacked]) -> [StackRow] {
        nest(rows, key: \.stackID, up: { info[$0.stackID]?.parent?.stackID }).map { StackRow(pull: $0.0, depth: $0.1) }
    }

    /// `rows` in their order, with each sub-task moved to straight under its
    /// parent when that is in `rows` too, and how deep under it is. One whose
    /// parent is elsewhere, or not in the list at all, keeps its place.
    public static func tickets(_ rows: [TrackerTask]) -> [TicketNest] {
        nest(rows, key: \.nestID, up: \.parentNestID).map { TicketNest(task: $0.0, depth: $0.1) }
    }

    /// `rows` in their order, each moved to under the one `up` names when
    /// that one is in `rows` too.
    private static func nest<T>(_ rows: [T], key: (T) -> String, up: (T) -> String?) -> [(T, Int)] {
        let here = Set(rows.map(key))
        var under: [String: [T]] = [:]
        var tops: [T] = []
        for r in rows {
            if let parent = up(r), parent != key(r), here.contains(parent) {
                under[parent, default: []].append(r)
            } else {
                tops.append(r)
            }
        }
        var out: [(T, Int)] = []
        var placed = Set<String>()
        func walk(_ r: T, _ depth: Int) {
            guard placed.insert(key(r)).inserted else { return }
            out.append((r, depth))
            for c in under[key(r)] ?? [] { walk(c, depth + 1) }
        }
        for r in tops { walk(r, 0) }
        // Two under each other have no top to start from; they keep their
        // places rather than vanish.
        for r in rows { walk(r, 0) }
        return out
    }

    /// The whole stack `pull` is in, from its bottom, which merges first,
    /// up, in the order the list draws it; nil when it is in no stack. `all`
    /// is every pull request there is to know it from.
    public static func around(_ pull: PullRequestSummary, _ all: [PullRequestSummary],
                              _ info: [String: Stacked]) -> [StackRow]? {
        guard info[pull.stackID] != nil else { return nil }
        let rows = order(all.filter { $0.tracker == pull.tracker && $0.repo == pull.repo }, info)
        guard let at = rows.firstIndex(where: { $0.pull.stackID == pull.stackID }) else { return nil }
        var from = at
        while from > 0, rows[from].depth > 0 { from -= 1 }
        var to = from + 1
        while to < rows.count, rows[to].depth > 0 { to += 1 }
        return Array(rows[from..<to])
    }
}
