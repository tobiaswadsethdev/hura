import Foundation
import Testing
@testable import HuraKit

/// The inbox's orders, the same as the desktop's `inboxSort.ts`.
struct InboxSortTests {
    private func ticket(_ key: String, title: String = "t", status: String = "To Do", updated: String?) throws -> TrackerTask {
        let updated = updated.map { "\"\($0)\"" } ?? "null"
        return try JSONDecoder().decode(TrackerTask.self, from: Data("""
        {"tracker":"j","kind":"jira","id":"\(key)","key":"\(key)","title":"\(title)","url":"u","status":"\(status)",
         "item_type":"Task","session_name":"s","branch":"b","repo":null,"relation":"assigned","filters":[],
         "updated":\(updated),"comments":null,"last_commenter":null,"last_comment_mine":false}
        """.utf8))
    }

    private func pull(_ id: String, title: String = "t", repo: String = "o/r", draft: Bool = false, conflicts: Bool = false,
                      checks: String? = nil, review: String? = nil, updated: String? = nil) throws -> PullRequestSummary {
        let q = { (s: String?) in s.map { "\"\($0)\"" } ?? "null" }
        return try JSONDecoder().decode(PullRequestSummary.self, from: Data("""
        {"tracker":"gh","kind":"git-hub","id":"\(id)","key":"#\(id)","title":"\(title)","url":"u","repo":"\(repo)",
         "repo_url":"u","relation":"assigned","review_requested":true,"author":"a","branch":"b","base":"main",
         "draft":\(draft),"fork":false,"conflicts":\(conflicts),"checks":\(q(checks)),"review":\(q(review)),
         "comments":null,"updated":\(q(updated))}
        """.utf8))
    }

    @Test func ticketsByTimeKeepRowsWithoutOneLast() throws {
        let rows = [try ticket("A-1", updated: "2026-11-01T10:00:00Z"),
                    try ticket("A-2", updated: nil),
                    // Jira's own spelling of a time, an hour ahead.
                    try ticket("A-3", updated: "2026-11-02T10:00:00.000+0100")]
        #expect(TicketSort.updated.sorted(rows).map(\.key) == ["A-3", "A-1", "A-2"])
        #expect(TicketSort.oldest.sorted(rows).map(\.key) == ["A-1", "A-3", "A-2"])
    }

    @Test func ticketKeysSortAsNumbersAndTiesGoNewestFirst() throws {
        let rows = [try ticket("PROJ-10", status: "Done", updated: "2026-11-01T00:00:00Z"),
                    try ticket("PROJ-9", status: "Done", updated: "2026-11-03T00:00:00Z"),
                    try ticket("ABC-2", status: "Backlog", updated: "2026-11-02T00:00:00Z")]
        #expect(TicketSort.key.sorted(rows).map(\.key) == ["ABC-2", "PROJ-9", "PROJ-10"])
        #expect(TicketSort.status.sorted(rows).map(\.key) == ["ABC-2", "PROJ-9", "PROJ-10"])
    }

    @Test func pullsThatNeedSomethingComeFirstAndDraftsLast() throws {
        let rows = [try pull("1", draft: true, checks: "failing"),
                    try pull("2", checks: "passing", review: "approved"),
                    try pull("3", checks: "pending"),
                    try pull("4", conflicts: true),
                    try pull("5", review: "changes-requested")]
        #expect(PullSort.attention.sorted(rows).map(\.id) == ["4", "5", "3", "2", "1"])
        #expect(PullSort.number.sorted(rows).map(\.id) == ["5", "4", "3", "2", "1"])
    }

    @Test func pullsByRepositoryAndTitleIgnoreCase() throws {
        let rows = [try pull("1", title: "beta", repo: "o/zeta"), try pull("2", title: "Alpha", repo: "O/alpha")]
        #expect(PullSort.repo.sorted(rows).map(\.id) == ["2", "1"])
        #expect(PullSort.title.sorted(rows).map(\.id) == ["2", "1"])
    }

    /// Everybody else's pull requests come apart from yours, and a hura cloud
    /// from before them answers without any.
    @Test func everybodyElsesPullsAreTheirOwnListAndMayBeMissing() throws {
        let row = """
        {"tracker":"gh","kind":"git-hub","id":"7","key":"#7","title":"t","url":"u","repo":"o/r","repo_url":"u",
         "relation":"other","review_requested":false,"author":"a","branch":"b","base":"main","draft":false,
         "fork":false,"conflicts":false,"checks":null,"review":null,"comments":null,"updated":null}
        """
        let rest = #""warnings":[],"read":[],"pulls_read":["gh"],"filters_read":[]"#
        let now = try JSONDecoder().decode(Inbox.self, from: Data(#"{"tasks":[],"pulls":[],"others":[\#(row)],\#(rest)}"#.utf8))
        #expect(now.pulls.isEmpty)
        #expect(now.others.map(\.key) == ["#7"])
        let before = try JSONDecoder().decode(Inbox.self, from: Data(#"{"tasks":[],"pulls":[],\#(rest)}"#.utf8))
        #expect(before.others.isEmpty)
    }
}
