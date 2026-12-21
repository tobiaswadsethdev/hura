import Foundation
import Testing
@testable import HuraKit

/// Stacked pull requests, worked out as the desktop's `stacks.ts` does.
struct StacksTests {
    private func pull(_ id: String, branch: String, base: String = "main", repo: String = "o/r") throws -> PullRequestSummary {
        try JSONDecoder().decode(PullRequestSummary.self, from: Data("""
        {"tracker":"gh","kind":"git-hub","id":"\(id)","key":"#\(id)","title":"t","url":"u","repo":"\(repo)",
         "repo_url":"u","relation":"assigned","review_requested":false,"author":"a","branch":"\(branch)",
         "base":"\(base)","draft":false,"fork":false,"conflicts":false,"checks":null,"review":null,
         "comments":null,"updated":null}
        """.utf8))
    }

    @Test func aStackOfThreeIsCountedAndOrderedUnderItsBottom() throws {
        let bottom = try pull("1", branch: "a")
        let middle = try pull("2", branch: "b", base: "a")
        let top = try pull("3", branch: "c", base: "b")
        let alone = try pull("4", branch: "d")
        // Sorted with the top first, as a sort by time might have it.
        let rows = [top, alone, middle, bottom]
        let info = Stacks.of(rows)
        #expect(info[bottom.stackID] == Stacked(parent: nil, above: 2))
        #expect(info[middle.stackID] == Stacked(parent: bottom, above: 1))
        #expect(info[top.stackID] == Stacked(parent: middle, above: 0))
        #expect(info[alone.stackID] == nil)
        let ordered = Stacks.order(rows, info)
        #expect(ordered.map(\.pull.id) == ["4", "1", "2", "3"])
        #expect(ordered.map(\.depth) == [0, 0, 1, 2])
        #expect(Stacks.around(top, rows, info)?.map(\.pull.id) == ["1", "2", "3"])
        #expect(Stacks.around(alone, rows, info) == nil)
    }

    @Test func aBranchOfTheSameNameInAnotherRepositoryIsNoStack() throws {
        let rows = [try pull("1", branch: "a"), try pull("2", branch: "b", base: "a", repo: "o/other")]
        #expect(Stacks.of(rows).isEmpty)
    }

    @Test func twoOpenedOntoEachOtherKeepTheirPlaces() throws {
        let rows = [try pull("1", branch: "a", base: "b"), try pull("2", branch: "b", base: "a")]
        let ordered = Stacks.order(rows, Stacks.of(rows))
        #expect(Set(ordered.map(\.pull.id)) == ["1", "2"])
    }
}
