import Foundation
import Testing
@testable import HuraKit

/// What the phone works out for itself about trackers, and the shapes it
/// reads from and sends to hura-core through hura cloud.
struct TrackerCoreTests {
    /// The same names as hura-core's `tracker::branch`.
    @Test func namesATicketsBranchUnderAServersPrefix() {
        #expect(ticketBranch(prefix: "tobias", key: "PROJ-12", title: "Add the changelog") == "tobias/PROJ-12-add-the-changelog")
        #expect(ticketBranch(prefix: "", key: "PROJ-1", title: "Fix it") == "PROJ-1-fix-it")
        #expect(ticketBranch(prefix: "/tobias/", key: "PROJ-1", title: "Fix it") == "tobias/PROJ-1-fix-it")
        #expect(ticketBranch(prefix: "t", key: "PROJ-9", title: "  ") == "t/PROJ-9")
        #expect(ticketBranch(prefix: "", key: " #61 ", title: "Ünïcode & more!") == "61-n-code-more")
        let long = "Make the nightly reconciliation job cope with a partial batch from upstream"
        #expect(ticketBranch(prefix: "", key: "PROJ-123", title: long) == "PROJ-123-make-the-nightly-reconciliation-job")
    }

    @Test func signedOutThereAreNoTrackersToAsk() async throws {
        let cloud = Cloud(store: InMemoryCloudSessionStore())
        await #expect(throws: TrackerError.self) {
            try await TrackerCore.$cloud.withValue(cloud) { _ = try await TrackerCore.inbox(prefix: "hura") }
        }
    }

    /// A Jira tracker's review queue comes and goes through an edit here
    /// unchanged, and a pull request it brought carries its ticket.
    @Test func keepsAReviewQueueAndReadsTheTicketItHandedOut() throws {
        let json = #"""
        {"kind":"jira","name":"work","site":"https://acme.atlassian.net","email":"you@example.com",
         "hide_created":false,"jql_filters":[],
         "review":{"ready":"Ready for Review","picked":"Review","reviewer":"Responsible Reviewer","scope":"project = WEB"}}
        """#
        let source = try JSONDecoder().decode(TrackerSource.self, from: Data(json.utf8))
        #expect(source.review == ReviewQueue(scope: "project = WEB"))
        let again = try JSONDecoder().decode(TrackerSource.self, from: JSONEncoder().encode(source))
        #expect(again == source)
        let old = try JSONDecoder().decode(TrackerSource.self, from: Data(#"{"kind":"jira"}"#.utf8))
        #expect(old.review == nil)

        let pull = #"""
        {"tracker":"ado","kind":"azure-dev-ops","id":"7","key":"!7","title":"T","url":"u","repo":"web",
         "repo_url":"r","relation":"matched","review_requested":false,"author":"Ada","branch":"b","base":"main",
         "draft":false,"fork":false,"conflicts":false,"checks":null,"review":null,"comments":null,"updated":null,
         "ticket":{"tracker":"work","kind":"jira","id":"WEB-7","key":"WEB-7","url":"https://acme.atlassian.net/browse/WEB-7","repo":null}}
        """#
        let p = try JSONDecoder().decode(PullRequestSummary.self, from: Data(pull.utf8))
        #expect(p.ticket?.key == "WEB-7")
        #expect(p.relation == "matched")
    }

    @Test func comparesRepositoriesWhateverTheirSpelling() {
        #expect(bareRepo("git@github.com:Tobias/Hura.git") == bareRepo("https://github.com/tobias/hura"))
        #expect(bareRepo("https://org@dev.azure.com/org/p/_git/r") == "dev.azure.com/org/p/_git/r")
    }

    @Test func findsTheSessionsPullRequest() throws {
        func pull(_ id: String, branch: String) throws -> PullRequestSummary {
            try JSONDecoder().decode(PullRequestSummary.self, from: Data("""
            {"tracker":"gh","kind":"git-hub","id":"\(id)","key":"#\(id)","title":"t","url":"u","repo":"tobias/hura",
             "repo_url":"https://github.com/tobias/hura","relation":"created","review_requested":false,"author":"me",
             "branch":"\(branch)","base":"main","draft":false,"fork":false,"conflicts":false}
            """.utf8))
        }
        let pulls = [try pull("1", branch: "fix"), try pull("2", branch: "other")]
        var s = Session(name: "s", state: "ready", workBranch: "fix", repo: "git@github.com:Tobias/Hura.git")
        #expect(sessionPull(s, in: pulls)?.id == "1")
        // Started from one wins over the branch.
        s.pull = PullOrigin(tracker: "gh", kind: "git-hub", id: "2", key: "#2", url: "u", repo: "tobias/hura")
        #expect(sessionPull(s, in: pulls)?.id == "2")
        // The same branch in another repository is someone else's.
        let elsewhere = Session(name: "e", state: "ready", workBranch: "fix", repo: "https://github.com/other/hura")
        #expect(sessionPull(elsewhere, in: pulls) == nil)
    }

    /// A pull request's commits as hura-core writes them.
    @Test func readsAPullRequestsCommits() throws {
        let json = #"""
        [{"sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","title":"Blocket as a channel","body":"DATA-482",
          "author":"anton","avatar":"https://avatars.githubusercontent.com/u/7?v=4&s=64","at":"2026-12-15T10:00:00Z","url":"https://github.com/o/r/commit/a"},
         {"sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","title":"Fix it","body":"","author":null,"at":null,"url":null}]
        """#
        let commits = try JSONDecoder().decode([PullCommit].self, from: Data(json.utf8))
        #expect(commits.map(\.title) == ["Blocket as a channel", "Fix it"])
        #expect(commits[0].id == commits[0].sha)
        #expect(commits[1].author == nil)
        #expect(commits[0].avatar == "https://avatars.githubusercontent.com/u/7?v=4&s=64")
        #expect(commits[1].avatar == nil)
    }

    /// A person's picture comes with them where the tracker has one, and is
    /// kept by its address less the signature GHE.com changes on every read.
    @Test func readsAPersonsPictureAndKeepsItByItsAddress() throws {
        let people = try JSONDecoder().decode([IssuePerson].self, from: Data(#"""
        [{"name":"Ada","me":false,"avatar":"https://avatars.githubusercontent.com/u/2?s=64&v=4"},{"name":"Sam","me":true}]
        """#.utf8))
        #expect(people[0].avatar == "https://avatars.githubusercontent.com/u/2?s=64&v=4")
        #expect(people[1].avatar == nil)
        #expect(TrackerCore.avatarKey("https://octo.ghe.com/avatars/u/12?s=64&token=MTc5&u=ea9b") == "https://octo.ghe.com/avatars/u/12?s=64&u=ea9b")
        #expect(TrackerCore.avatarKey("https://octo.ghe.com/avatars/u/12?token=MTc5") == "https://octo.ghe.com/avatars/u/12")
        #expect(TrackerCore.avatarKey("https://avatars.githubusercontent.com/u/2?s=64&v=4") == "https://avatars.githubusercontent.com/u/2?s=64&v=4")
    }

    /// A pull request as hura-core writes one, yours unless `mine` says not,
    /// with `conversation` as its threads.
    private func pullDetail(_ conversation: String, mine: Bool = true, author: String = "Tobias") throws -> PullDetail {
        try JSONDecoder().decode(PullDetail.self, from: Data("""
        {"tracker":"gh","kind":"git-hub","id":"58","key":"#58","repo":"o/r","title":"","url":"","state":"open",
         "draft":false,"conflicts":false,"fork":false,"author":{"name":"\(author)","me":\(mine)},"branch":"b","base":"main",
         "created":null,"updated":null,"body":"","additions":null,"deletions":null,"changed_files":null,"checks":[],
         "reviewers":[],"conversation":\(conversation),"older":0,"offers":[],"my_vote":null,"mine":\(mine),
         "merging":null,"warnings":[]}
        """.utf8))
    }

    private func thread(path: String? = nil, line: Int? = nil, resolved: Bool = false, verdict: String? = nil,
                        _ comments: [(id: String, name: String, me: Bool, body: String)]) -> String {
        let said = comments.map { c in
            #"{"id":"\#(c.id)","author":{"name":"\#(c.name)","me":\#(c.me)},"body":"\#(c.body)","created":null}"#
        }
        let path = path.map { "\"\($0)\"" } ?? "null"
        let verdict = verdict.map { "\"\($0)\"" } ?? "null"
        return #"{"id":"","path":\#(path),"line":\#(line.map(String.init) ?? "null"),"resolved":\#(resolved),"outdated":false,"verdict":\#(verdict),"author":null,"at":null,"comments":[\#(said.joined(separator: ","))],"can_reply":true}"#
    }

    /// The same choices as hura-core's `pull_remarks`, with the same ids, or
    /// the server's record of what was sent would differ between the phone
    /// and the desktop and an agent would hear a remark twice.
    @Test func sendsOnlyWhatReviewersSaidThatIsStillOpen() throws {
        let d = try pullDetail("[" + [
            thread(path: "a.rs", line: 1, resolved: true, [("t1", "Ada", false, "fixed already")]),
            thread([("c1", "Tobias", true, "note to self")]),
            thread(verdict: "approved", []),
            thread(path: "/src/b.rs", line: 7, [("t2", "Ada", false, "Why three?"), ("t3", "Tobias", true, "Measured.")]),
            thread(verdict: "changes-requested", [("r1", "Ada", false, "One thing first.")]),
        ].joined(separator: ",") + "]")

        let remarks = pullRemarks(d)

        #expect(remarks.count == 2)
        #expect(remarks[0].file == "src/b.rs")
        #expect(remarks[0].line == 7)
        #expect(remarks[0].said.map(\.id) == ["gh/o/r/58/t2", "gh/o/r/58/t3"])
        #expect(remarks[1].file == "")
        #expect(remarks[1].said.first?.who == "Ada, asking for changes")
    }

    /// On somebody else's pull request the author is them, by name.
    @Test func onSomebodyElsesPullRequestTheirWordsAreTheAuthors() throws {
        let d = try pullDetail("[" + [
            thread([("c1", "Sam", false, "ready")]),
            thread([("c2", "Tobias", true, "not yet")]),
        ].joined(separator: ",") + "]", mine: false, author: "Sam")

        #expect(pullRemarks(d).map { $0.said[0].body } == ["not yet"])
    }

    /// What is yours to change, and which threads can be resolved, as
    /// hura-core writes them -- and nothing of either from a hura cloud
    /// that predates them, the shape `thread` above writes.
    @Test func readsWhatIsYoursToChangeAndWhatCanBeResolved() throws {
        let fresh = #"{"id":"5","path":"/a.rs","line":3,"resolved":false,"outdated":false,"verdict":null,"author":null,"at":null,"comments":[{"id":"5/1","author":{"name":"Tobias","me":true},"body":"![x](signed)","created":null,"edited":"2026-11-02T10:00:00Z","written":"![x](raw)","deletable":true}],"can_reply":true,"resolve":"5"}"#
        let d = try pullDetail("[\(fresh),\(thread([("c1", "Ada", false, "old cloud")]))]")
        let t = d.conversation[0]
        #expect(t.resolve == "5")
        #expect(t.comments[0].written == "![x](raw)")
        #expect(t.comments[0].deletable)
        #expect(t.comments[0].edited != nil)
        let old = d.conversation[1]
        #expect(old.resolve == nil)
        #expect(old.comments[0].written == nil)
        #expect(!old.comments[0].deletable)
        #expect(old.isThread, "it can be replied to")
    }

    @Test func sendsALineAsHuraCoreReadsIt() throws {
        let v = try TrackerCore.json(PullLine(path: "src/a.rs", line: 12, old: true))
        #expect(v["path"]?.string == "src/a.rs")
        #expect(v["line"] == .number(12))
        #expect(v["old"] == .bool(true))
    }

    @Test func sendsAnEditableAsHuraCoreReadsIt() throws {
        let v = try TrackerCore.json(FieldChange(id: "assignee", edit: .user(UserChoice(accountID: "a1", name: "Ann"), assignable: true)))
        #expect(v["edit"]?["kind"]?.string == "user")
        #expect(v["edit"]?["value"]?["account_id"]?.string == "a1")
        let back = try TrackerCore.decode(.object(["kind": .string("read-only"), "value": .string("x")]), as: Editable.self)
        #expect(back == .readOnly("x"))
    }

    @Test func readsHowAPullRequestMergesAsHuraCoreWritesIt() throws {
        let v: JSONValue = .object([
            "methods": .array([.string("squash"), .string("rebase-merge")]),
            "auto": .object(["by": .object(["name": .string("Ann"), "me": .bool(false)]),
                             "method": .string("squash"), "delete_branch": .bool(true)]),
            "can_auto": .bool(true), "deletes_branch": .null, "head": .string("abc1234"),
        ])
        let m = try TrackerCore.decode(v, as: PullMerging.self)
        #expect(m.methods == ["squash", "rebase-merge"])
        #expect(m.auto?.deleteBranch == true && m.auto?.by?.name == "Ann")
        #expect(m.canAuto && m.deletesBranch == nil && m.head == "abc1234")
    }
}
