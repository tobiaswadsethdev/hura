import Foundation

// Keeping a server's list to what needs you, and arranging it: a worktree's
// triage and its group, and a project's groups. Each mirrors a type in
// `hura_core::triage` or `hura_core::projects`, whose TypeScript twins are in
// `apps/desktop/src/gen`.
//
// On the server, not on each device: the phone and the desktop kept their own
// until a worktree settled on one was still in the way on the other. Every
// client now reads them from the lists it already refreshes, so they are the
// same everywhere.

/// Where a worktree is kept in the list, T3 Code's way: pinned to the top,
/// settled onto a shelf at the bottom once its work is done, or snoozed until
/// a time, when it comes back by itself.
public struct Triage: Decodable, Equatable, Sendable {
    public var pinned = false
    /// When it was settled, by the server's clock.
    public var settled: Date?
    /// When it comes back. Left on the record once that time has passed, so
    /// whether it is snoozed is a comparison with this phone's clock.
    public var snoozedUntil: Date?

    public init(pinned: Bool = false, settled: Date? = nil, snoozedUntil: Date? = nil) {
        self.pinned = pinned
        self.settled = settled
        self.snoozedUntil = snoozedUntil
    }

    public var isEmpty: Bool { !pinned && settled == nil && snoozedUntil == nil }

    enum CodingKeys: String, CodingKey {
        case pinned, settled
        case snoozedUntil = "snoozed_until"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        pinned = try c.decodeIfPresent(Bool.self, forKey: .pinned) ?? false
        settled = try c.decodeIfPresent(Double.self, forKey: .settled).map(Date.init(timeIntervalSince1970:))
        snoozedUntil = try c.decodeIfPresent(Double.self, forKey: .snoozedUntil).map(Date.init(timeIntervalSince1970:))
    }

    /// What can be done to a worktree's triage, as the server is asked it.
    public enum Change: Equatable, Sendable, Encodable {
        case pin, unpin
        /// Settled now, by the server's clock.
        case settle, unsettle
        case snooze(until: Date)
        /// Back before its time.
        case unsnooze

        enum CodingKeys: String, CodingKey { case `do`, until }

        public func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: CodingKeys.self)
            switch self {
            case .pin: try c.encode("pin", forKey: .do)
            case .unpin: try c.encode("unpin", forKey: .do)
            case .settle: try c.encode("settle", forKey: .do)
            case .unsettle: try c.encode("unsettle", forKey: .do)
            case let .snooze(until):
                try c.encode("snooze", forKey: .do)
                // Whole seconds: the server reads an integer.
                try c.encode(Int64(until.timeIntervalSince1970), forKey: .until)
            case .unsnooze: try c.encode("unsnooze", forKey: .do)
            }
        }
    }

    /// Settling unpins and wakes it, since it is done; snoozing unsettles it,
    /// since it is coming back; pinning wakes and unsettles it, since it is
    /// wanted now. The server's rules, so what is drawn before its answer is
    /// what the answer will say.
    public mutating func apply(_ change: Change, now: Date = Date()) {
        switch change {
        case .pin:
            pinned = true
            settled = nil
            snoozedUntil = nil
        case .unpin:
            pinned = false
        case .settle:
            // One already settled keeps when it was, as on the server.
            settled = settled ?? now
            pinned = false
            snoozedUntil = nil
        case .unsettle:
            settled = nil
        case let .snooze(until):
            snoozedUntil = until
            settled = nil
        case .unsnooze:
            snoozedUntil = nil
        }
    }
}

/// A group of related worktrees within a project: a feature split across
/// several, or a batch of tickets worked together. Named, and only a way of
/// arranging the list; a worktree says which it is in by `Session.group`.
///
/// Whether one is folded is not here: that is how much of the list one
/// screen has room for, which is that screen's.
public struct WorktreeGroup: Codable, Equatable, Hashable, Identifiable, Sendable {
    /// Made by the client that made the group, so it can put worktrees in it
    /// before the server answers.
    public let id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    /// What can be done to a project's groups, as the server is asked it.
    public enum Change: Equatable, Sendable, Encodable {
        /// Making one that is already there does nothing.
        case create(id: String, name: String)
        /// A name left empty keeps the old one.
        case rename(id: String, name: String)
        /// Its worktrees stay, among the project's own.
        case remove(id: String)

        enum CodingKeys: String, CodingKey { case `do`, id, name }

        public func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: CodingKeys.self)
            switch self {
            case let .create(id, name):
                try c.encode("create", forKey: .do)
                try c.encode(id, forKey: .id)
                try c.encode(name, forKey: .name)
            case let .rename(id, name):
                try c.encode("rename", forKey: .do)
                try c.encode(id, forKey: .id)
                try c.encode(name, forKey: .name)
            case let .remove(id):
                try c.encode("remove", forKey: .do)
                try c.encode(id, forKey: .id)
            }
        }
    }
}

extension Project {
    /// A change to its groups, by the server's rules, so what is drawn
    /// before its answer is what the answer will say.
    public mutating func apply(_ change: WorktreeGroup.Change) {
        let tidy = { (name: String) in name.trimmingCharacters(in: .whitespacesAndNewlines) }
        switch change {
        case let .create(id, name):
            guard !groups.contains(where: { $0.id == id }) else { return }
            // A header with no name has nothing to read.
            groups.append(WorktreeGroup(id: id, name: tidy(name).isEmpty ? "New group" : tidy(name)))
        case let .rename(id, name):
            guard !tidy(name).isEmpty, let i = groups.firstIndex(where: { $0.id == id }) else { return }
            groups[i].name = tidy(name)
        case let .remove(id):
            groups.removeAll { $0.id == id }
        }
    }
}
