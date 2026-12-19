import Foundation

// A review session's drafts (`hura_core::chat::Review`), and publishing them
// (`tracker::pull_review`). The drafts are the session's host's, read and
// changed through its server; publishing goes to the forge through hura
// cloud, with the tracker's token, as every other write to a pull request.

/// A review session's drafts as its host keeps them. `pull` is nil for a
/// session that is not a review. What a host from before limits leaves out
/// reads as none.
public struct Review: Codable, Equatable, Sendable {
    public var pull: PullOrigin?
    public var drafts: [ReviewDraft]
    public var summary: ReviewSummary?
    public var limits: ReviewLimits?
    /// Dollars its agent has spent on it, all told; an estimate.
    public var spent: Double
    /// The limit its agent last ran into, until a turn finishes without one.
    public var ended: ReviewEnded?

    enum CodingKeys: String, CodingKey { case pull, drafts, summary, limits, spent, ended }

    public init(pull: PullOrigin? = nil, drafts: [ReviewDraft] = [], summary: ReviewSummary? = nil) {
        self.pull = pull
        self.drafts = drafts
        self.summary = summary
        self.limits = nil
        self.spent = 0
        self.ended = nil
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        pull = try c.decodeIfPresent(PullOrigin.self, forKey: .pull)
        drafts = try c.decodeIfPresent([ReviewDraft].self, forKey: .drafts) ?? []
        summary = try c.decodeIfPresent(ReviewSummary.self, forKey: .summary)
        limits = try c.decodeIfPresent(ReviewLimits.self, forKey: .limits)
        spent = try c.decodeIfPresent(Double.self, forKey: .spent) ?? 0
        ended = try c.decodeIfPresent(ReviewEnded.self, forKey: .ended)
    }
}

public struct ReviewLimits: Codable, Equatable, Sendable {
    public var turns: Int
    public var budget: Double
}

public struct ReviewEnded: Codable, Equatable, Sendable {
    /// `turns` or `budget`.
    public var reason: String
    public var turns: Int?
}

/// One draft: a comment on lines of the diff, or on the whole pull request.
public struct ReviewDraft: Codable, Equatable, Identifiable, Hashable, Sendable {
    public var id: String
    /// `agent` or `you`.
    public var origin: String
    public var path: String?
    public var line: Int?
    public var endLine: Int?
    /// `new` (the pull request's version) or `old` (lines it removes).
    public var side: String
    /// `blocking`, `risk`, `nit` or `question`.
    public var severity: String
    public var body: String
    /// `draft`, `dismissed` or `published`.
    public var state: String
    public var edited: Bool
    public var excerpt: String?
    /// The commit its lines were read at.
    public var head: String?
    public var thread: [ReviewSaid]

    enum CodingKeys: String, CodingKey {
        case id, origin, path, line, side, severity, body, state, edited, excerpt, head, thread
        case endLine = "end_line"
    }

    /// Who said it, or something on its thread, by `agent` or `you`.
    public func who(_ by: String) -> String { by == "agent" ? "Agent" : "You" }

    /// Where it is, in words.
    public var place: String {
        guard let path, let line else { return "On the whole pull request" }
        let lines = endLine.map { "\(line)–\($0)" } ?? "\(line)"
        return "\(path):\(lines)\(side == "old" ? " (as it was)" : "")"
    }

    /// Written at a commit the pull request has moved on from.
    public func behind(_ head: String?) -> Bool {
        guard let mine = self.head, let head, path != nil else { return false }
        return !head.hasPrefix(mine) && !mine.hasPrefix(head)
    }

    /// The agent is still to answer the last question asked about it.
    public var waiting: Bool { thread.last?.by == "you" }
}

public struct ReviewSaid: Codable, Equatable, Hashable, Sendable {
    /// `agent` or `you`.
    public var by: String
    public var text: String
}

public struct ReviewSummary: Codable, Equatable, Sendable {
    public var body: String
    /// `approve`, `comment` or `request-changes`.
    public var verdict: String
}

/// Something done to the review (`ReviewChange`).
public struct ReviewChange: Encodable, Sendable {
    public var `do`: String
    public var id: String?
    public var path: String?
    public var line: Int?
    public var side: String?
    public var severity: String?
    public var body: String?
    public var state: String?
    public var text: String?
    public var from: String?
    public var to: String?
    public var reference: [String: Int]?

    public static func add(path: String?, line: Int?, side: String = "new", body: String, severity: String? = nil) -> Self {
        Self(do: "add", path: path, line: line, side: side, severity: severity, body: body)
    }
    public static func edit(_ id: String, body: String? = nil, severity: String? = nil, state: String? = nil) -> Self {
        Self(do: "edit", id: id, severity: severity, body: body, state: state)
    }
    public static func ask(_ id: String, _ text: String) -> Self { Self(do: "ask", id: id, text: text) }
    public static func recheck(from: String?, to: String) -> Self { Self(do: "recheck", from: from, to: to) }
    public static func published(_ id: String) -> Self {
        Self(do: "published", id: id, reference: ["at": Int(Date().timeIntervalSince1970 * 1000)])
    }
}

/// A review to publish in one go (`PullSubmission`).
public struct PullSubmission: Encodable, Sendable {
    public var body: String
    /// One of the forge's verdicts, or nil to only comment.
    public var verdict: String?
    public var comments: [PullReviewComment]

    public init(body: String, verdict: String?, comments: [PullReviewComment]) {
        self.body = body
        self.verdict = verdict
        self.comments = comments
    }
}

public struct PullReviewComment: Encodable, Sendable {
    public var key: String
    public var path: String?
    public var line: Int?
    public var endLine: Int?
    public var old: Bool
    public var body: String

    enum CodingKeys: String, CodingKey {
        case key, path, line, old, body
        case endLine = "end_line"
    }

    public init(_ d: ReviewDraft) {
        key = d.id
        path = d.path
        line = d.line
        endLine = d.endLine
        old = d.side == "old"
        body = d.body
    }
}

/// What publishing did (`PullPublished`).
public struct PullPublished: Decodable, Equatable, Sendable {
    public var done: [String]
    public var error: String?
    /// Drafts on lines GitHub does not take, put in the review's text.
    public var folded: [String]

    enum CodingKeys: String, CodingKey { case done, error, folded }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        done = try c.decode([String].self, forKey: .done)
        error = try c.decodeIfPresent(String.self, forKey: .error)
        folded = try c.decodeIfPresent([String].self, forKey: .folded) ?? []
    }
}

extension ServerClient {
    private struct ReviewReply: Decodable { var review: Review }
    private struct DraftReply: Decodable { var draft: ReviewDraft? }
    private struct Change: Encodable { var name: String; var change: ReviewChange }

    /// A review session's drafts.
    public func review(_ name: String) async throws -> Review {
        try await call("review", Named(name: name), as: ReviewReply.self).review
    }

    /// Do something to them; answers with the draft, when it was to one.
    @discardableResult
    public func changeReview(_ name: String, _ change: ReviewChange) async throws -> ReviewDraft? {
        try await call("change-review", Change(name: name, change: change), as: DraftReply.self).draft
    }
}

extension TrackerCore {
    /// Publish a review with its comments, in one go.
    public static func pullReview(_ t: StoredTracker, repo: String, id: String, review: PullSubmission) async throws -> PullPublished {
        try decode(try await call("pull_review", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id),
                                                  "review": json(review)]), as: PullPublished.self)
    }
}
