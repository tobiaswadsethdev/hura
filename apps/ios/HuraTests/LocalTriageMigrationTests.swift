import Foundation
import HuraKit
import Testing
@testable import Hura

/// What the phone kept for itself, moved onto the server: only where the
/// server has nothing of its own, with the same ids.
@MainActor
struct LocalTriageMigrationTests {
    typealias Kept = LocalTriageMigration.KeptTriage

    private let now = Date(timeIntervalSince1970: 1_764_000_000)

    @Test func movesTheTriageOfWorktreesTheServerHasLeftAlone() {
        let kept: [String: Kept] = [
            "pinned": Kept(pinned: true),
            "settled": Kept(pinned: false, settled: now.addingTimeInterval(-60)),
            "snoozed": Kept(pinned: true, snoozedUntil: now.addingTimeInterval(3600)),
            "woken": Kept(pinned: false, snoozedUntil: now.addingTimeInterval(-60)),
            "theirs": Kept(pinned: true),
            "gone": Kept(pinned: true),
        ]
        let sessions = ["pinned", "settled", "snoozed", "woken"].map { Session(name: $0, state: "idle") }
            + [Session(name: "theirs", state: "idle", triage: Triage(settled: now))]
        let steps = LocalTriageMigration.plan(triage: kept, sessions: sessions, now: now)
        #expect(steps == [
            .triage("pinned", .pin),
            .triage("settled", .settle),
            // Pinned first, since pinning wakes.
            .triage("snoozed", .pin),
            .triage("snoozed", .snooze(until: now.addingTimeInterval(3600))),
        ])
    }

    @Test func movesTheGroupsOfProjectsTheServerHasNoneFor() {
        let kept = LocalTriageMigration.KeptGroups(
            groups: [
                "hura": [.init(id: "g1", name: "Phone"), .init(id: "g2", name: "Empty")],
                "theirs": [.init(id: "g3", name: "Mine")],
                "forgotten": [.init(id: "g4", name: "Old")],
            ],
            of: ["a": "g1", "b": "g1", "elsewhere": "g1", "gone": "g1", "c": "g3"]
        )
        let projects = [
            Project(name: "hura", repo: "r", path: "/p"),
            Project(name: "theirs", repo: "r", path: "/q", groups: [WorktreeGroup(id: "x", name: "Theirs")]),
        ]
        let sessions = [
            Session(name: "a", state: "idle", project: "hura"),
            Session(name: "b", state: "idle", project: "hura"),
            Session(name: "elsewhere", state: "idle", project: "theirs"),
            Session(name: "c", state: "idle", project: "theirs"),
        ]
        let steps = LocalTriageMigration.plan(groups: kept, sessions: sessions, projects: projects)
        #expect(steps == [
            .createGroup(project: "hura", id: "g1", name: "Phone"),
            .createGroup(project: "hura", id: "g2", name: "Empty"),
            .setGroup(["a", "b"], id: "g1"),
        ])
    }

    /// The books as the phone wrote them, with `JSONEncoder`'s own dates and
    /// the fold kept with each group.
    @Test func readsWhatThePhoneKept() throws {
        let defaults = try #require(UserDefaults(suiteName: "hura.tests.\(UUID().uuidString)"))
        let triage = #"{"done":{"pinned":false,"settled":786000000}}"#
        let kept = try JSONDecoder().decode([String: Kept].self, from: Data(triage.utf8))
        #expect(kept["done"]?.settled == Date(timeIntervalSinceReferenceDate: 786_000_000))
        let groups = #"{"groups":{"hura":[{"id":"g1","name":"One","folded":true},{"id":"g2","name":"Two","folded":false}]},"of":{"a":"g1"}}"#
        defaults.set(Data(groups.utf8), forKey: LocalTriageMigration.groupsKey("h_one"))
        #expect(LocalTriageMigration.keptFolded(server: "h_one", defaults: defaults) == ["g1"])
        #expect(LocalTriageMigration.keptFolded(server: "h_two", defaults: defaults).isEmpty)
    }
}
