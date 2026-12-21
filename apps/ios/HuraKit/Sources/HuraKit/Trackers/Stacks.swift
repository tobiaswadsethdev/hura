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
        let here = Set(rows.map(\.stackID))
        var under: [String: [PullRequestSummary]] = [:]
        var tops: [PullRequestSummary] = []
        for p in rows {
            if let parent = info[p.stackID]?.parent, here.contains(parent.stackID) {
                under[parent.stackID, default: []].append(p)
            } else {
                tops.append(p)
            }
        }
        var out: [StackRow] = []
        var placed = Set<String>()
        func walk(_ p: PullRequestSummary, _ depth: Int) {
            guard placed.insert(p.stackID).inserted else { return }
            out.append(StackRow(pull: p, depth: depth))
            for c in under[p.stackID] ?? [] { walk(c, depth + 1) }
        }
        for p in tops { walk(p, 0) }
        // Two opened onto each other have no top to start from; they keep
        // their places rather than vanish.
        for p in rows { walk(p, 0) }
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
