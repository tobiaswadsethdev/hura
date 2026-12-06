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

    @Test func readsAReviewOfTheSessionsOwnWork() throws {
        let json = #"""
        {"pull":null,"local":{"base":"main"},"limits":{"turns":60,"budget":2},"spent":0.3,"ended":null,
         "drafts":[{"id":"d1","origin":"agent","path":"calc.py","line":11,"end_line":null,"side":"new","severity":"blocking",
           "body":"Wrong divisor.","state":"draft","edited":false,"excerpt":"x","head":"abc","thread":[],"created":1,"updated":1,
           "published":null,"round":1,"handed":5,"resolved":null},
           {"id":"d2","origin":"agent","path":null,"line":null,"end_line":null,"side":"new","severity":"nit",
           "body":"Tests?","state":"draft","edited":false,"excerpt":null,"head":null,"thread":[],"created":1,"updated":1,
           "published":null,"round":2,"handed":null,"resolved":9}],
         "summary":null,
         "rounds":[{"n":1,"from":"aaa","snap":"bbbbbbbbb","tree":"t","model":"haiku","started":1,"cost":0.01,"turns":8,"ended":"done"},
                   {"n":2,"from":"bbb","snap":"ccccccccc","tree":"u","model":null,"started":10,"cost":0,"turns":null,"ended":null}],
         "loop":{"rounds":3,"budget":5,"severity":"risk","auto":true,"model":null,"from":0,"spentFrom":0,"started":1,
           "waiting":null,"stopped":null,"work":0.05}}
        """#
        let r = try JSONDecoder().decode(Review.self, from: Data(json.utf8))
        #expect(r.local?.base == "main")
        #expect(r.going && r.looping)
        #expect(r.kept.map(\.id) == ["d1"], "a fixed one is not kept")
        #expect(r.toHandOver.map(\.id) == ["d1"], "handed before round 2 began, and still open")
        #expect(r.drafts[1].place == "On the whole change")
        #expect(r.drafts[0].who("agent") == "Reviewer")
        #expect(r.rounds[0].line(r) == "Round 1: one draft, $0.01, on haiku")
        #expect(r.rounds[1].line(r) == "Round 2: reviewing ccccccc…")
        #expect(r.loop!.line(r) == "Loop, 2 of 3 rounds, $0.35 of $5.00: reviewing")

        var ended = r.loop!
        ended.stopped = "clean"; ended.done = 1; ended.spent = 0.2
        #expect(ended.line(r) == "Loop ended after 1 round, $0.20 of $5.00: nothing left open that matters")
        #expect(!ended.shown(r), "a round after it is newer")

        let older = try JSONDecoder().decode(Review.self, from: Data(#"{"pull":null,"drafts":[],"summary":null}"#.utf8))
        #expect(older.rounds.isEmpty && older.loop == nil && older.spent == 0)
    }

    @Test func asksForRoundsAndLoopsAsHuraCoreReadsThem() throws {
        func sent(_ c: ReviewChange) throws -> NSDictionary {
            try JSONSerialization.jsonObject(with: JSONEncoder().encode(c)) as! NSDictionary
        }
        #expect(try sent(.round()) == ["do": "round"] as NSDictionary)
        #expect(try sent(.round(model: "haiku")) == ["do": "round", "model": "haiku"] as NSDictionary)
        #expect(try sent(.loop(auto: true)) == ["do": "loop", "auto": true] as NSDictionary)
        #expect(try sent(.handover) == ["do": "handover"] as NSDictionary)
        #expect(try sent(.stop) == ["do": "stop"] as NSDictionary)
    }

    @Test func readsWhatPublishingDid() throws {
        let p = try JSONDecoder().decode(PullPublished.self, from: Data(#"{"done":["d1"],"error":null,"folded":["d1"]}"#.utf8))
        #expect(p.folded == ["d1"])
        let older = try JSONDecoder().decode(PullPublished.self, from: Data(#"{"done":[],"error":"x"}"#.utf8))
        #expect(older.folded.isEmpty)
    }
}
