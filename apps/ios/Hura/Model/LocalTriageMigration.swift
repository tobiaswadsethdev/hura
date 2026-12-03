import Foundation
import HuraKit

/// Moves the triage and groups this phone kept for itself onto the server,
/// once per server, so they are not lost now that the server keeps them.
///
/// Before the server kept them, the phone did, in its defaults: each server's
/// triage by session name under `hura.triage.<server>`, and its groups and
/// who was in them under `hura.groups.<server>`. What the server already has
/// wins: a worktree another client has triaged, or a project another client
/// has grouped, is left as it is. The local copy is forgotten only once the
/// server has taken everything, so a failure tries again next time; a server
/// too old to keep them refuses with `unsupported`, and is left alone until
/// the app is next started.
@MainActor
enum LocalTriageMigration {
    /// One request to send the server.
    enum Step: Equatable {
        case triage(String, Triage.Change)
        case createGroup(project: String, id: String, name: String)
        case setGroup([String], id: String)
    }

    /// The triage as it was kept, with `JSONEncoder`'s own dates.
    struct KeptTriage: Decodable, Equatable {
        var pinned: Bool?
        var settled: Date?
        var snoozedUntil: Date?
    }

    /// The groups as they were kept: each project's, and each worktree's
    /// group by session name.
    struct KeptGroups: Decodable, Equatable {
        struct Group: Decodable, Equatable {
            var id: String
            var name: String
            var folded: Bool?
        }

        var groups: [String: [Group]] = [:]
        var of: [String: String] = [:]
    }

    static func triageKey(_ server: String) -> String { "hura.triage.\(server)" }
    static func groupsKey(_ server: String) -> String { "hura.groups.\(server)" }

    /// Servers being moved now, and ones too old to take it.
    private static var busy: Set<String> = []
    private static var refused: Set<String> = []

    /// The groups folded here before, by id, so folding survives the move.
    static func keptFolded(server: String, defaults: UserDefaults = .standard) -> Set<String> {
        guard let kept = keptGroups(server: server, defaults: defaults) else { return [] }
        return Set(kept.groups.values.joined().filter { $0.folded == true }.map(\.id))
    }

    /// Moves what this phone kept for `server` onto it, if it kept anything.
    /// For a server whose sessions and projects have been listed.
    static func run(on server: Server, defaults: UserDefaults = .standard) async {
        let id = server.id
        guard server.state == .online, !busy.contains(id), !refused.contains(id) else { return }
        let triage = defaults.data(forKey: triageKey(id))
        let groups = defaults.data(forKey: groupsKey(id))
        guard triage != nil || groups != nil else { return }
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            if let triage {
                // A copy that cannot be read has nothing in it to move.
                let kept = (try? JSONDecoder().decode([String: KeptTriage].self, from: triage)) ?? [:]
                for step in plan(triage: kept, sessions: server.sessions, now: Date()) { try await send(step, to: server) }
                defaults.removeObject(forKey: triageKey(id))
            }
            if groups != nil {
                let kept = keptGroups(server: id, defaults: defaults) ?? KeptGroups()
                for step in plan(groups: kept, sessions: server.sessions, projects: server.projects) {
                    try await send(step, to: server)
                }
                // A project the server does not list may yet come back --
                // its projects may not have been read this time -- so what
                // was kept for it is kept until it does.
                let known = Set(server.projects.map(\.name))
                guard kept.groups.keys.allSatisfy(known.contains) else { return }
                let folded = FoldedGroups(defaults: defaults)
                folded.write(folded.read(server: id).union(keptFolded(server: id, defaults: defaults)), server: id)
                defaults.removeObject(forKey: groupsKey(id))
            }
        } catch {
            if error.isUnsupported { refused.insert(id) }
        }
    }

    /// What to ask so the server has the triage kept here, for each worktree
    /// it lists that has none of its own. A snooze whose time has passed has
    /// nothing left to say.
    static func plan(triage kept: [String: KeptTriage], sessions: [Session], now: Date) -> [Step] {
        let listed = Dictionary(sessions.map { ($0.name, $0) }, uniquingKeysWith: { a, _ in a })
        return kept.keys.sorted().flatMap { name -> [Step] in
            guard let t = kept[name], listed[name]?.triage.isEmpty == true else { return [] }
            var steps: [Step] = []
            // Pinned first, since pinning wakes: a pinned worktree that was
            // snoozed as well is snoozed after.
            if t.pinned == true { steps.append(.triage(name, .pin)) }
            if t.settled != nil { steps.append(.triage(name, .settle)) }
            if let until = t.snoozedUntil, until > now { steps.append(.triage(name, .snooze(until: until))) }
            return steps
        }
    }

    /// What to ask so the server has the groups kept here, with the same ids
    /// and names, for each project it lists that has no groups of its own,
    /// and then the worktrees in each that it lists in that project.
    static func plan(groups kept: KeptGroups, sessions: [Session], projects: [Project]) -> [Step] {
        kept.groups.keys.sorted().flatMap { project -> [Step] in
            guard let p = projects.first(where: { $0.name == project }), p.groups.isEmpty,
                  let groups = kept.groups[project] else { return [] }
            let mine = Set(sessions.filter { $0.project == project }.map(\.name))
            return groups.map { .createGroup(project: project, id: $0.id, name: $0.name) }
                + groups.compactMap { g in
                    let members = kept.of.filter { $0.value == g.id && mine.contains($0.key) }.keys.sorted()
                    return members.isEmpty ? nil : .setGroup(members, id: g.id)
                }
        }
    }

    private static func keptGroups(server: String, defaults: UserDefaults) -> KeptGroups? {
        defaults.data(forKey: groupsKey(server)).flatMap { try? JSONDecoder().decode(KeptGroups.self, from: $0) }
    }

    private static func send(_ step: Step, to server: Server) async throws {
        switch step {
        case let .triage(name, change): try await server.triage(name, change)
        case let .createGroup(project, id, name): try await server.changeGroup(in: project, .create(id: id, name: name))
        case let .setGroup(names, id): try await server.setGroup(names, to: id)
        }
    }
}
