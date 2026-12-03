import Foundation
import HuraKit

// MARK: Arranging a project's worktrees

/// A project's worktrees as its folder draws them: its groups first, each
/// with the worktrees in it, then the ones in none.
///
/// The groups are the server's (`Project.groups`, `Session.group`), as the
/// desktop draws them (`apps/desktop/src/groups.ts`), so a worktree is in the
/// same group on every device. Only whether one is folded is this phone's:
/// see `FoldedGroups`.
struct Arrangement<Row> {
    struct Grouped: Identifiable {
        let group: WorktreeGroup
        let rows: [Row]
        var id: String { group.id }
    }

    let groups: [Grouped]
    let rest: [Row]

    /// Sorts the rows a folder holds into its project's `groups`, keeping
    /// their order within each. `group` says which group a row names; one
    /// naming a group that is not among them is in none, as on the server.
    /// The rows are the ones the folder draws: a pinned or settled worktree is
    /// on its shelf rather than in its group, as on the desktop, so it is left
    /// out before this is asked.
    init(_ rows: [Row], groups: [WorktreeGroup], group: (Row) -> String?) {
        let ids = Set(groups.map(\.id))
        let of = rows.map { group($0).flatMap { ids.contains($0) ? $0 : nil } }
        self.groups = groups.map { g in
            Grouped(group: g, rows: zip(rows, of).filter { $0.1 == g.id }.map(\.0))
        }
        rest = zip(rows, of).filter { $0.1 == nil }.map(\.0)
    }
}

enum Grouping {
    /// The order to send the server after a drag within one group, or among
    /// the ungrouped: `part` is the rows dragged among, a subsequence of
    /// `all`, the folder's worktrees in order. The part is moved within the
    /// places it already holds, so the rest of the project keeps its order
    /// and the server is told the whole folder rather than a piece of it.
    static func reordered(_ all: [String], moving part: [String], from: IndexSet, to: Int) -> [String] {
        // A list's move, as `onMove` means it: `to` is a place in the part
        // before the moved rows were taken out of it.
        var moved = part.indices.filter { !from.contains($0) }.map { part[$0] }
        moved.insert(contentsOf: from.map { part[$0] }, at: to - from.count(in: 0..<to))
        let members = Set(part)
        var next = moved.makeIterator()
        return all.map { members.contains($0) ? (next.next() ?? $0) : $0 }
    }

    /// The group to put a worktree in when one is picked from its menu:
    /// picking the group it is already in takes it out again, as the
    /// desktop's menu does.
    static func joining(_ picked: String, from current: String?) -> String? {
        current == picked ? nil : picked
    }
}

/// The groups folded shut on this phone, by id, per server. Not the
/// server's: how much of the list to show is a matter of how much room this
/// screen has, so folding one here leaves it open on the desktop.
struct FoldedGroups {
    var defaults: UserDefaults = .standard

    static func key(_ server: String) -> String { "hura.foldedGroups.\(server)" }

    func read(server: String) -> Set<String> {
        Set(defaults.stringArray(forKey: Self.key(server)) ?? [])
    }

    func write(_ ids: Set<String>, server: String) {
        defaults.set(ids.sorted(), forKey: Self.key(server))
    }
}
