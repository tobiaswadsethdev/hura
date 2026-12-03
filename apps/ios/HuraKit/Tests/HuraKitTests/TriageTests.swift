import Foundation
import Testing
@testable import HuraKit

/// Triage and groups as hurad keeps them (`hura_core::triage`,
/// `hura_core::projects::Group`): read from the lists, asked for in its
/// requests, and drawn before it answers by its own rules.
struct TriageTests {
    private func json<T: Encodable>(_ value: T) throws -> JSONValue {
        try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(value))
    }

    @MainActor private func studio(_ host: String = "box") -> Server {
        Server(record: ServerRecord(serverID: "h_aaaabbbbccccdddd", name: "studio", host: host, port: "1",
                                    fingerprint: String(repeating: "ab", count: 32), token: "t"))
    }

    @Test func readsASessionsTriageGroupAndSleep() throws {
        let raw = #"""
        {"name":"a","state":"idle","triage":{"pinned":true,"snoozed_until":1764000000},
         "group":"g1","hibernated":1764000100}
        """#
        let s = try JSONDecoder().decode(Session.self, from: Data(raw.utf8))
        #expect(s.triage == Triage(pinned: true, snoozedUntil: Date(timeIntervalSince1970: 1_764_000_000)))
        #expect(s.group == "g1")
        #expect(s.hibernated == Date(timeIntervalSince1970: 1_764_000_100))
        // Left out when empty, and by a server from before it kept them.
        let old = try JSONDecoder().decode(Session.self, from: Data(#"{"name":"b","state":"idle","group":null}"#.utf8))
        #expect(old.triage.isEmpty && old.group == nil && old.hibernated == nil)
    }

    @Test func readsAProjectsGroups() throws {
        let raw = #"{"name":"hura","repo":"r","path":"/p","groups":[{"id":"g1","name":"Phone"}]}"#
        let p = try JSONDecoder().decode(Project.self, from: Data(raw.utf8))
        #expect(p.groups == [WorktreeGroup(id: "g1", name: "Phone")])
        let old = try JSONDecoder().decode(Project.self, from: Data(#"{"name":"a","repo":"r","path":"/p"}"#.utf8))
        #expect(old.groups.isEmpty)
    }

    @Test func asksAsHuraProtoReadsIt() throws {
        #expect(try json(Triage.Change.settle) == .object(["do": .string("settle")]))
        #expect(try json(Triage.Change.unsnooze) == .object(["do": .string("unsnooze")]))
        // Whole seconds, which is what the server reads.
        let snooze = try JSONEncoder().encode(Triage.Change.snooze(until: Date(timeIntervalSince1970: 1_764_000_000.7)))
        #expect(String(decoding: snooze, as: UTF8.self).contains(#""until":1764000000"#))
        #expect(String(decoding: snooze, as: UTF8.self).contains(#""do":"snooze""#))
        #expect(try json(WorktreeGroup.Change.create(id: "g1", name: "Phone"))
            == .object(["do": .string("create"), "id": .string("g1"), "name": .string("Phone")]))
        #expect(try json(WorktreeGroup.Change.remove(id: "g1")) == .object(["do": .string("remove"), "id": .string("g1")]))
    }

    @Test func triageFollowsTheServersRules() {
        let then = Date(timeIntervalSince1970: 100)
        var t = Triage()
        t.apply(.pin)
        t.apply(.snooze(until: Date(timeIntervalSince1970: 999)))
        #expect(t.pinned)
        t.apply(.settle, now: then)
        #expect(t == Triage(settled: then))
        // Settled again, it keeps when it was.
        t.apply(.settle, now: Date(timeIntervalSince1970: 200))
        #expect(t.settled == then)
        t.apply(.snooze(until: Date(timeIntervalSince1970: 999)))
        #expect(t.settled == nil)
        t.apply(.pin)
        #expect(t == Triage(pinned: true))
    }

    @Test func groupsFollowTheServersRules() {
        var p = Project(name: "hura", repo: "r", path: "/p")
        p.apply(.create(id: "g1", name: "  Phone "))
        p.apply(.create(id: "g2", name: " "))
        // Making one already there does nothing.
        p.apply(.create(id: "g1", name: "Again"))
        #expect(p.groups == [WorktreeGroup(id: "g1", name: "Phone"), WorktreeGroup(id: "g2", name: "New group")])
        p.apply(.rename(id: "g2", name: "  "))
        #expect(p.groups[1].name == "New group")
        p.apply(.rename(id: "g2", name: "Desktop"))
        p.apply(.remove(id: "g1"))
        #expect(p.groups == [WorktreeGroup(id: "g2", name: "Desktop")])
    }

    /// One kept for a group since removed, or of another project, is in none.
    @Test @MainActor func aWorktreeIsOnlyInItsOwnProjectsGroups() {
        let server = studio()
        server.load(projects: [Project(name: "hura", repo: "r", path: "/p", groups: [WorktreeGroup(id: "g1", name: "One")]),
                               Project(name: "other", repo: "r", path: "/q")],
                    sessions: [Session(name: "a", state: "idle", project: "hura", group: "g1"),
                               Session(name: "b", state: "idle", project: "hura", group: "gone"),
                               Session(name: "c", state: "idle", project: "other", group: "g1"),
                               Session(name: "d", state: "idle", group: "g1")])
        #expect(server.sessions.map { server.group(of: $0)?.name } == ["One", nil, nil, nil])
    }

    /// Drawn before the server answers. Here it never does, and the refresh
    /// that would put back what it has cannot reach it either, so what was
    /// asked for is still drawn.
    @Test @MainActor func aChangeIsShownBeforeTheServerAnswers() async throws {
        // Nothing listens on 127.0.0.1:1, so each request fails.
        let server = studio("127.0.0.1")
        server.load(projects: [Project(name: "hura", repo: "r", path: "/p")],
                    sessions: [Session(name: "a", state: "idle", project: "hura")])
        await #expect(throws: (any Error).self) { try await server.triage("a", .pin) }
        #expect(server.sessions[0].triage.pinned)
        await #expect(throws: (any Error).self) { try await server.changeGroup(in: "hura", .create(id: "g1", name: "One")) }
        #expect(server.projects[0].groups.map(\.id) == ["g1"])
        await #expect(throws: (any Error).self) { try await server.setGroup(["a"], to: "g1") }
        #expect(server.sessions[0].group == "g1")
    }
}
