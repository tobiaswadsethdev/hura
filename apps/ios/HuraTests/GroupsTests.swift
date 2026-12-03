import Foundation
import HuraKit
import Testing
@testable import Hura

private let one = WorktreeGroup(id: "g1", name: "One")
private let empty = WorktreeGroup(id: "g2", name: "Empty")

@Test func aFolderDrawsItsGroupsFirstThenTheRest() {
    let of = ["a": "g1", "c": "g1", "d": "gone"]
    // One naming a group since removed counts as in none.
    let arranged = Arrangement(["a", "b", "c", "d"], groups: [one, empty]) { of[$0] }
    #expect(arranged.groups.map(\.group.name) == ["One", "Empty"])
    // In the folder's order, not the order they joined in.
    #expect(arranged.groups[0].rows == ["a", "c"])
    #expect(arranged.groups[1].rows.isEmpty)
    #expect(arranged.rest == ["b", "d"])
}

@Test func aFolderWithNoGroupsHasOnlyTheRest() {
    let arranged = Arrangement(["a"], groups: []) { _ in "g1" }
    #expect(arranged.groups.isEmpty)
    #expect(arranged.rest == ["a"])
}

@Test func joiningMovesItAndPickingItAgainTakesItOut() {
    #expect(Grouping.joining("g2", from: "g1") == "g2")
    #expect(Grouping.joining("g2", from: nil) == "g2")
    #expect(Grouping.joining("g2", from: "g2") == nil)
}

@Test func reorderingAGroupKeepsTheRestOfTheFolderInPlace() {
    let all = ["a", "x", "b", "y", "c"]
    // The group is a, b and c; c dragged to the top of it.
    #expect(Grouping.reordered(all, moving: ["a", "b", "c"], from: [2], to: 0) == ["c", "x", "a", "y", "b"])
    // a dragged to the end of it, past c: `to` counts it still in place.
    #expect(Grouping.reordered(all, moving: ["a", "b", "c"], from: [0], to: 3) == ["b", "x", "c", "y", "a"])
    // Among the ungrouped.
    #expect(Grouping.reordered(all, moving: ["x", "y"], from: [1], to: 0) == ["a", "y", "b", "x", "c"])
    // A whole list, as the unfiled are.
    #expect(Grouping.reordered(["a", "b"], moving: ["a", "b"], from: [0], to: 2) == ["b", "a"])
}

@Test func foldedGroupsAreKeptPerServer() throws {
    let defaults = try #require(UserDefaults(suiteName: "hura.tests.\(UUID().uuidString)"))
    let folded = FoldedGroups(defaults: defaults)
    folded.write(["g1"], server: "h_one")
    #expect(folded.read(server: "h_one") == ["g1"])
    #expect(folded.read(server: "h_two").isEmpty)
}
