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

    private func ticket(_ id: String, parent: String? = nil, tracker: String = "work") throws -> TrackerTask {
        let up = parent.map { "\"\($0)\"" } ?? "null"
        return try JSONDecoder().decode(TrackerTask.self, from: Data("""
        {"tracker":"\(tracker)","kind":"jira","id":"\(id)","key":"\(id)","title":"t","url":"u","status":"To Do",
         "item_type":"Task","session_name":"s","branch":"b","repo":null,"relation":"assigned","filters":[],
         "updated":null,"comments":null,"last_commenter":null,"last_comment_mine":false,"parent":\(up)}
        """.utf8))
    }

    @Test func aSubTaskIsUnderItsParentWhenItsParentIsInTheList() throws {
        let epic = try ticket("P-1")
        let story = try ticket("P-2", parent: "P-1")
        let sub = try ticket("P-3", parent: "P-2")
        let orphan = try ticket("P-4", parent: "P-9")
        let elsewhere = try ticket("P-5", parent: "P-1", tracker: "other")
        let ordered = Stacks.tickets([sub, orphan, story, elsewhere, epic])
        #expect(ordered.map(\.task.id) == ["P-4", "P-5", "P-1", "P-2", "P-3"])
        #expect(ordered.map(\.depth) == [0, 0, 0, 1, 2])
    }

    @Test func aTicketFromBeforeThereWereParentsHasNone() throws {
        let old = try JSONDecoder().decode(TrackerTask.self, from: Data("""
        {"tracker":"w","kind":"jira","id":"P-1","key":"P-1","title":"t","url":"u","status":"s","item_type":"",
         "session_name":"s","branch":"b","repo":null,"relation":"assigned","filters":[],"updated":null,
         "comments":null,"last_commenter":null,"last_comment_mine":false}
        """.utf8))
        #expect(old.parent == nil)
    }
}
