import Foundation
import Testing
@testable import HuraKit

/// A link to a ticket or a pull request, matched against the trackers as
/// hura-core's `tracker::link` matches it.
struct TrackerLinkTests {
    /// `crates/hura-core/src/tracker/link-cases.json`: the cases both copies
    /// are held to.
    static func cases() throws -> (trackers: [TrackerSource], cases: [[String: Any]]) {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // HuraKitTests
            .deletingLastPathComponent() // Tests
            .deletingLastPathComponent() // HuraKit
            .deletingLastPathComponent() // ios
            .deletingLastPathComponent() // apps
            .deletingLastPathComponent() // repository root
            .appendingPathComponent("crates/hura-core/src/tracker/link-cases.json")
        let data = try Data(contentsOf: url)
        let all = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        let trackers = try JSONDecoder().decode(
            [TrackerSource].self, from: JSONSerialization.data(withJSONObject: all["trackers"]!))
        return (trackers, try #require(all["cases"] as? [[String: Any]]))
    }

    @Test func agreesWithHuraCore() throws {
        let (trackers, cases) = try Self.cases()
        #expect(cases.count >= 20)
        for c in cases {
            let url = c["url"] as! String
            let want: TrackerLink? = (c["opens"] as? [String: String]).map { o in
                o["to"] == "ticket"
                    ? .ticket(tracker: o["tracker"]!, kind: o["kind"]!, key: o["key"]!)
                    : .pull(tracker: o["tracker"]!, kind: o["kind"]!, repo: o["repo"]!, id: o["id"]!)
            }
            #expect(TrackerLink.resolve(url, trackers: trackers) == want, "\(url)")
        }
    }

    /// One opened from a link and on no row is drawn as a row would be.
    @Test func aPullRequestReadInFullIsARow() throws {
        let json = #"""
        {"tracker":"shop","kind":"azure-dev-ops","id":"7","key":"!7","repo":"Store","title":"Retry",
         "url":"https://dev.azure.com/contoso/Shop/_git/Store/pullrequest/7","state":"open","draft":false,
         "conflicts":false,"fork":false,"author":{"name":"Ada","me":false},"branch":"ada/retry","base":"main",
         "body":"","checks":[],"reviewers":[{"who":{"name":"Me","me":true},"verdict":"none","required":true,
         "group":false}],"conversation":[],"older":0,"offers":[],"mine":false,"warnings":[]}
        """#
        let d = try JSONDecoder().decode(PullDetail.self, from: Data(json.utf8))
        let row = TrackerLink.summary(of: d)
        #expect(row.repoURL == "https://dev.azure.com/contoso/Shop/_git/Store")
        #expect(row.relation == "assigned")
        #expect(row.reviewRequested)
        #expect(row.author == "Ada")
        #expect(row.branch == "ada/retry")
    }
}
