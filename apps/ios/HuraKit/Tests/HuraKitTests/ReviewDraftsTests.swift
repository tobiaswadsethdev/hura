import Foundation
import Testing
@testable import HuraKit

/// The review's shapes as hura-core writes and reads them.
struct ReviewDraftsTests {
    @Test func readsAReviewAsTheHostWritesIt() throws {
        let json = #"""
        {"pull":{"tracker":"ado","kind":"azure-dev-ops","id":"7","key":"!7","url":"u","repo":"web","review":true},
         "drafts":[{"id":"d1","origin":"agent","path":"src/a.rs","line":4,"end_line":6,"side":"new","severity":"blocking",
           "body":"Off by one.","state":"draft","edited":false,"excerpt":"x","head":"abc1234",
           "thread":[{"by":"you","text":"Sure?","at":1}],"created":1,"updated":1,"published":null},
           {"id":"d2","origin":"you","path":null,"line":null,"end_line":null,"side":"new","severity":"question",
           "body":"Tests?","state":"draft","edited":false,"excerpt":null,"head":null,"thread":[],"created":1,"updated":1,"published":null}],
         "summary":{"body":"Two problems.","verdict":"request-changes","at":2}}
        """#
        let r = try JSONDecoder().decode(Review.self, from: Data(json.utf8))
        #expect(r.drafts[0].place == "src/a.rs:4–6")
        #expect(r.drafts[1].place == "On the whole pull request")
        #expect(r.drafts[0].waiting)
        #expect(r.drafts[0].behind("def5678"))
        #expect(!r.drafts[0].behind("abc1234ffff"), "either may be abbreviated")
        #expect(!r.drafts[1].behind("def5678"), "one on the whole has no lines to lose")
        #expect(r.summary?.verdict == "request-changes")
    }

    @Test func sendsAChangeAsHuraCoreReadsIt() throws {
        let edit = try JSONSerialization.jsonObject(with: JSONEncoder().encode(ReviewChange.edit("d1", state: "dismissed"))) as! [String: Any]
        #expect(edit as NSDictionary == ["do": "edit", "id": "d1", "state": "dismissed"] as NSDictionary)
        let add = try JSONSerialization.jsonObject(with: JSONEncoder().encode(ReviewChange.add(path: "a.rs", line: 3, body: "Mine."))) as! [String: Any]
        #expect(add as NSDictionary == ["do": "add", "path": "a.rs", "line": 3, "side": "new", "body": "Mine."] as NSDictionary)
    }

    @Test func readsWhatPublishingDid() throws {
        let p = try JSONDecoder().decode(PullPublished.self, from: Data(#"{"done":["d1"],"error":null,"folded":["d1"]}"#.utf8))
        #expect(p.folded == ["d1"])
        let older = try JSONDecoder().decode(PullPublished.self, from: Data(#"{"done":[],"error":"x"}"#.utf8))
        #expect(older.folded.isEmpty)
    }
}
