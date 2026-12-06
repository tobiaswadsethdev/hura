import Foundation

// A review session's drafts (`hura_core::chat::Review`), and publishing them
// (`tracker::pull_review`). The drafts are the session's host's, read and
// changed through its server; publishing goes to the forge through hura
// cloud, with the tracker's token, as every other write to a pull request.

/// A review session's drafts as its host keeps them. `pull` is set for a
/// pull request's review and `local` for one of the session's own work, by a
/// second agent in its host, round by round; both are nil for a session that
/// is not a review. What a host from before limits, rounds and loops leaves
/// out reads as none.
public struct Review: Codable, Equatable, Sendable {
    public var pull: PullOrigin?
    public var drafts: [ReviewDraft]
    public var summary: ReviewSummary?
    public var local: LocalReview?
    public var limits: ReviewLimits?
    /// Dollars its agent has spent on it, all told; an estimate.
    public var spent: Double
    /// The limit its agent last ran into, until a turn finishes without one.
    public var ended: ReviewEnded?
    public var rounds: [ReviewRound]
    /// The loop of rounds last started, going on or ended.
    public var loop: ReviewLoop?

    enum CodingKeys: String, CodingKey { case pull, drafts, summary, local, limits, spent, ended, rounds, loop }

    public init(pull: PullOrigin? = nil, drafts: [ReviewDraft] = [], summary: ReviewSummary? = nil,
                local: LocalReview? = nil, rounds: [ReviewRound] = [], loop: ReviewLoop? = nil) {
        self.pull = pull
        self.drafts = drafts
        self.summary = summary
        self.local = local
        self.limits = nil
        self.spent = 0
        self.ended = nil
        self.rounds = rounds
        self.loop = loop
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        pull = try c.decodeIfPresent(PullOrigin.self, forKey: .pull)
        drafts = try c.decodeIfPresent([ReviewDraft].self, forKey: .drafts) ?? []
        summary = try c.decodeIfPresent(ReviewSummary.self, forKey: .summary)
        local = try c.decodeIfPresent(LocalReview.self, forKey: .local)
        limits = try c.decodeIfPresent(ReviewLimits.self, forKey: .limits)
        spent = try c.decodeIfPresent(Double.self, forKey: .spent) ?? 0
        ended = try c.decodeIfPresent(ReviewEnded.self, forKey: .ended)
        rounds = try c.decodeIfPresent([ReviewRound].self, forKey: .rounds) ?? []
        loop = try c.decodeIfPresent(ReviewLoop.self, forKey: .loop)
    }

    /// The round last begun.
    public var last: ReviewRound? { rounds.last }
    /// A round under way.
    public var going: Bool { last.map { $0.ended == nil } ?? false }
    /// A loop that has not ended.
    public var looping: Bool { loop.map { $0.stopped == nil } ?? false }

    /// Kept and not yet fixed.
    public var kept: [ReviewDraft] { drafts.filter { $0.state == "draft" && $0.resolved == nil } }
    /// What "Fix These" hands over: kept, and not with the agent, or with it
    /// since before the last round, which found it still there.
    public var toHandOver: [ReviewDraft] {
        kept.filter { d in d.handed == nil || last.map { d.handed! < $0.started } ?? false }
    }
}

/// What a review of the session's own work is against.
public struct LocalReview: Codable, Equatable, Sendable {
    /// The branch it left from; nil for the remote's default.
    public var base: String?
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

/// One round of reviewing the session's own work: what changed from `from`
/// to `snap`, the working copy as a commit when it began.
public struct ReviewRound: Codable, Equatable, Sendable {
    public var n: Int
    public var from: String
    public var snap: String
    /// What the reviewer ran on, as asked for.
    public var model: String?
    /// Milliseconds since the epoch.
    public var started: Double
    public var cost: Double
    public var turns: Int?
    /// nil while it runs; `done`, `turns`, `budget` or `interrupted`.
    public var ended: String?

    /// How it went, in a line.
    public func line(_ review: Review) -> String {
        let filed = review.drafts.filter { $0.round == n }.count
        let found = filed == 0 ? "nothing filed" : filed == 1 ? "one draft" : "\(filed) drafts"
        let extra = (cost > 0 ? ", \(dollars(cost))" : "") + (model.map { ", on \($0)" } ?? "")
        switch ended {
        case nil: return "Round \(n): reviewing \(snap.prefix(7))…"
        case "done": return "Round \(n): \(found)\(extra)"
        case "turns": return "Round \(n) stopped after \(turns ?? review.limits?.turns ?? 0) turns: \(found)\(extra)"
        case "budget": return "Round \(n) stopped at its \(review.limits.map { dollars($0.budget) } ?? "") budget: \(found)\(extra)"
        default: return "Round \(n) was interrupted: \(found)"
        }
    }
}

/// Rounds one after another, each once the session's agent has done with
/// what it was handed, until one of the ways it ends.
public struct ReviewLoop: Codable, Equatable, Sendable {
    public var rounds: Int
    public var budget: Double
    /// A draft this bad or worse keeps it going.
    public var severity: String
    /// Hands the drafts over by itself.
    public var auto: Bool
    public var model: String?
    /// How many rounds there were before it, and what had been spent.
    public var from: Int
    public var spentFrom: Double
    /// `you` or `agent`, while it waits.
    public var waiting: String?
    /// Why it ended; nil while it goes on.
    public var stopped: String?
    /// What the session's agent spent fixing what it was handed.
    public var work: Double?
    /// Once it has ended: its rounds and what it spent all told.
    public var done: Int?
    public var spent: Double?

    /// How it is going, or why it ended, in a line.
    public func line(_ review: Review) -> String {
        let count = done ?? review.rounds.count - from
        let total = "\(dollars(spent ?? review.spent - spentFrom + (work ?? 0))) of \(dollars(budget))"
        if let stopped {
            return "Loop ended after \(count) \(count == 1 ? "round" : "rounds"), \(total): \(ReviewLoop.why(stopped))"
        }
        let now = switch waiting {
        case "you": "keep or dismiss the drafts, then hand them over"
        case "agent": "the agent is fixing what it was handed"
        default: "reviewing"
        }
        return "Loop, \(count) of \(rounds) rounds, \(total): \(now)"
    }

    /// Said while it is the latest thing: an ended loop gives way to a round
    /// after it. A server from before `done` gets it said always.
    public func shown(_ review: Review) -> Bool {
        stopped == nil || done == nil || review.rounds.count <= from + done!
    }

    static func why(_ stopped: String) -> String {
        switch stopped {
        case "clean": "nothing left open that matters"
        case "rounds": "as many rounds as it was allowed"
        case "budget": "its budget is spent"
        case "unchanged": "nothing changed since the last round"
        case "repeating": "it raised only what was dismissed"
        case "cut": "a round ran into its limits"
        case "interrupted": "a round did not finish"
        default: "you stopped it"
        }
    }
}

func dollars(_ n: Double) -> String { String(format: "$%.2f", n) }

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
    /// The round that filed it, in a review of the session's own work.
    public var round: Int?
    /// When it went to the session's agent to fix, and when the reviewer
    /// found it fixed; milliseconds.
    public var handed: Double?
    public var resolved: Double?

    enum CodingKeys: String, CodingKey {
        case id, origin, path, line, side, severity, body, state, edited, excerpt, head, thread, round, handed, resolved
        case endLine = "end_line"
    }

    /// Filed by the reviewer of the session's own work, a second agent, not
    /// the session's.
    public var byReviewer: Bool { round != nil && origin == "agent" }
    /// Who said it, or something on its thread, by `agent` or `you`.
    public func who(_ by: String) -> String { by == "agent" ? (round != nil ? "Reviewer" : "Agent") : "You" }

    /// Where it is, in words.
    public var place: String {
        guard let path, let line else { return round != nil ? "On the whole change" : "On the whole pull request" }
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
    /// What the reviewer of a round or a loop runs on; nil for the session's.
    public var model: String?
    public var rounds: Int?
    public var budget: Int?
    public var auto: Bool?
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
    /// A round of reviewing the session's own work.
    public static func round(model: String? = nil) -> Self { Self(do: "round", model: model) }
    /// A loop of rounds; the host's defaults for what is left out.
    public static func loop(auto: Bool, model: String? = nil) -> Self { Self(do: "loop", model: model, auto: auto) }
    /// The kept drafts to the session's agent, to fix.
    public static let handover = Self(do: "handover")
    /// Stop the loop, and the round under way.
    public static let stop = Self(do: "stop")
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
