import Foundation

/// The orders the inbox's tickets and pull requests can be read in: the same
/// choices, worded the same, as the desktop's (`inboxSort.ts`).
///
/// Each order is within a section: what waits on you stays above what you
/// opened, whichever way both are sorted. A tie falls back to the newest
/// change, which is the order the inbox had before there was a choice.
public enum TicketSort: String, CaseIterable, Identifiable, Sendable {
    case updated, oldest, key, title, status

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .updated: "Recently Updated"
        case .oldest: "Least Recently Updated"
        case .key: "Key"
        case .title: "Title"
        case .status: "Status"
        }
    }

    public func sorted(_ rows: [TrackerTask]) -> [TrackerTask] {
        rows.sorted { a, b in
            let order: ComparisonResult = switch self {
            case .updated: newestFirst(a.updated, b.updated)
            case .oldest: oldestFirst(a.updated, b.updated)
            case .key: a.key.localizedStandardCompare(b.key)
            case .title: a.title.localizedStandardCompare(b.title)
            case .status: a.status.localizedStandardCompare(b.status)
            }
            return (order == .orderedSame ? newestFirst(a.updated, b.updated) : order) == .orderedAscending
        }
    }
}

public enum PullSort: String, CaseIterable, Identifiable, Sendable {
    case updated, oldest, attention, number, title, repo

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .updated: "Recently Updated"
        case .oldest: "Least Recently Updated"
        case .attention: "Needs Attention"
        case .number: "Number"
        case .title: "Title"
        case .repo: "Repository"
        }
    }

    /// How much a pull request asks of somebody now: something is wrong with
    /// it, then it is waiting on checks or reviews, then it is ready; a draft
    /// is not asking yet, whatever state it is in.
    public static func attention(_ p: PullRequestSummary) -> Int {
        if p.draft { return 3 }
        if p.conflicts || p.checks == "failing" || p.review == "changes-requested" { return 0 }
        if p.checks == "pending" || p.review == "pending" { return 1 }
        return 2
    }

    public func sorted(_ rows: [PullRequestSummary]) -> [PullRequestSummary] {
        rows.sorted { a, b in
            let order: ComparisonResult = switch self {
            case .updated: newestFirst(a.updated, b.updated)
            case .oldest: oldestFirst(a.updated, b.updated)
            case .attention: compare(Self.attention(a), Self.attention(b))
            // Newest first, as the forge numbers them.
            case .number: compare(Int(b.id) ?? 0, Int(a.id) ?? 0)
            case .title: a.title.localizedStandardCompare(b.title)
            case .repo: a.repo.localizedStandardCompare(b.repo)
            }
            return (order == .orderedSame ? newestFirst(a.updated, b.updated) : order) == .orderedAscending
        }
    }
}

private func compare<T: Comparable>(_ a: T, _ b: T) -> ComparisonResult {
    a < b ? .orderedAscending : a > b ? .orderedDescending : .orderedSame
}

/// Newest first; rows with no time last.
private func newestFirst(_ a: String?, _ b: String?) -> ComparisonResult {
    compare(b.flatMap(ISO8601DateFormatter.lenient) ?? .distantPast, a.flatMap(ISO8601DateFormatter.lenient) ?? .distantPast)
}

/// Oldest first, and rows with no time still last: not knowing when is not
/// the same as long ago.
private func oldestFirst(_ a: String?, _ b: String?) -> ComparisonResult {
    compare(a.flatMap(ISO8601DateFormatter.lenient) ?? .distantFuture, b.flatMap(ISO8601DateFormatter.lenient) ?? .distantFuture)
}

extension ISO8601DateFormatter {
    /// Trackers write their times with and without fractions of a second.
    public static func lenient(_ s: String) -> Date? {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: s) { return d }
        f.formatOptions = [.withInternetDateTime]
        if let d = f.date(from: s) { return d }
        // Jira: 2026-10-30T21:00:00.000+0100
        let j = DateFormatter()
        j.locale = Locale(identifier: "en_US_POSIX")
        j.dateFormat = "yyyy-MM-dd'T'HH:mm:ss.SSSZ"
        return j.date(from: s)
    }
}
