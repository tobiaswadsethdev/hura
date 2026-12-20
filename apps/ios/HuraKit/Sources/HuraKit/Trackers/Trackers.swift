import Foundation

// Tickets and pull requests: what is yours on each tracker. Read by hura
// cloud, which keeps the account's trackers and their tokens and runs
// hura-core's own tracker code on them, exactly as for the desktop. Signed
// out, there are no trackers.

/// What hura-core's tracker code answered, or why it couldn't.
public struct TrackerError: Error, LocalizedError, Equatable {
    public var message: String

    public init(message: String) {
        self.message = message
    }

    public var errorDescription: String? { Plain.sentence(message) }
}

/// hura-core's tracker functions, one JSON request at a time, run by hura
/// cloud on the account's trackers (`POST /v1/tracker`). A request names its
/// tracker; the service has the rest.
public enum TrackerCore {
    /// Where requests go. A task-local so a test can point it at a service
    /// of its own.
    @TaskLocal public static var cloud: Cloud = .shared

    /// Runs `op` with `args` on hura cloud.
    public static func call(_ op: String, _ args: [String: JSONValue] = [:]) async throws -> JSONValue {
        var request = args
        request["op"] = .string(op)
        guard await cloud.isSignedIn else {
            throw TrackerError(message: "Sign in to hura cloud to use trackers.")
        }
        return try answer(try await cloud.tracker(request))
    }

    /// `{"ok": ...}` or `{"error": ...}`.
    private static func answer(_ v: JSONValue) throws -> JSONValue {
        if let e = v["error"]?.string { throw TrackerError(message: e) }
        return v["ok"] ?? .null
    }

    static func decode<T: Decodable>(_ v: JSONValue, as: T.Type) throws -> T {
        try JSONDecoder().decode(T.self, from: JSONEncoder().encode(v))
    }

    static func json<T: Encodable>(_ value: T) throws -> JSONValue {
        try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(value))
    }
}

// MARK: Trackers

/// A tracker this phone reads (`Source` in hura-core's tracker module).
public struct TrackerSource: Codable, Equatable, Hashable, Sendable {
    /// `git-hub`, `azure-dev-ops`, `jira` or `fizzy`.
    public var kind: String
    public var name: String
    /// GitHub: `owner/name`, or nil for every repository the token sees.
    public var repo: String?
    /// Azure DevOps organisation and project. On Fizzy, `org` is the one
    /// account to read, or nil for every account the token belongs to.
    public var org: String?
    public var project: String?
    /// Jira site and the account the token belongs to. On Fizzy, a site of
    /// your own, or nil for `app.fizzy.do`.
    public var site: String?
    public var email: String?
    /// Leave out the tickets you created that nobody assigned you.
    public var hideCreated: Bool
    /// Jira only: named JQL queries read beside your own tickets, each a
    /// section of its own.
    public var jqlFilters: [JqlFilter]
    /// Jira only: pull requests handed out for review on the board, or nil.
    /// Kept through an edit made here even where it is not shown.
    public var review: ReviewQueue?

    enum CodingKeys: String, CodingKey {
        case kind, name, repo, org, project, site, email, review
        case hideCreated = "hide_created"
        case jqlFilters = "jql_filters"
    }

    public init(kind: String, name: String = "", repo: String? = nil, org: String? = nil, project: String? = nil,
                site: String? = nil, email: String? = nil, hideCreated: Bool = false, jqlFilters: [JqlFilter] = [],
                review: ReviewQueue? = nil) {
        self.kind = kind
        self.name = name
        self.repo = repo
        self.org = org
        self.project = project
        self.site = site
        self.email = email
        self.hideCreated = hideCreated
        self.jqlFilters = jqlFilters
        self.review = review
    }

    /// A tracker kept before there were filters has neither field.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        kind = try c.decode(String.self, forKey: .kind)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        repo = try c.decodeIfPresent(String.self, forKey: .repo)
        org = try c.decodeIfPresent(String.self, forKey: .org)
        project = try c.decodeIfPresent(String.self, forKey: .project)
        site = try c.decodeIfPresent(String.self, forKey: .site)
        email = try c.decodeIfPresent(String.self, forKey: .email)
        hideCreated = try c.decodeIfPresent(Bool.self, forKey: .hideCreated) ?? false
        jqlFilters = try c.decodeIfPresent([JqlFilter].self, forKey: .jqlFilters) ?? []
        review = try c.decodeIfPresent(ReviewQueue.self, forKey: .review)
    }

    public var kindLabel: String {
        switch kind {
        case "git-hub": "GitHub"
        case "azure-dev-ops": "Azure DevOps"
        case "jira": "Jira"
        case "fizzy": "Fizzy"
        default: kind
        }
    }
}

/// How a Jira board hands out pull requests for review (`ReviewQueue`): a
/// ticket waits in `ready` with the pull request linked in a comment, and
/// whoever picks it moves it to `picked` and is put in the `reviewer` field.
public struct ReviewQueue: Codable, Equatable, Hashable, Sendable {
    public var ready: String
    public var picked: String
    public var reviewer: String
    /// JQL that narrows both, or empty.
    public var scope: String

    public init(ready: String = "Ready for Review", picked: String = "Review",
                reviewer: String = "Responsible Reviewer", scope: String = "") {
        self.ready = ready
        self.picked = picked
        self.reviewer = reviewer
        self.scope = scope
    }
}

/// One named JQL query on a Jira tracker (`JqlFilter`).
public struct JqlFilter: Codable, Equatable, Hashable, Sendable {
    public var name: String
    public var jql: String

    public init(name: String, jql: String) {
        self.name = name
        self.jql = jql
    }
}

/// One of the account's trackers. hura cloud keeps its token and never
/// sends it back: `hasToken` says whether there is one.
public struct StoredTracker: Equatable, Sendable {
    public var source: TrackerSource
    public var hasToken: Bool
    /// One hura cloud connected through the tracker's own sign-in: who as
    /// (`@octocat`, or a Jira site). Its token is renewed there, and
    /// there is none to paste.
    public var connected: String?
    /// Whether hura cloud hears of a change on it at once, in words
    /// (`webhooks on 3 boards`), or why it reads on its timer. Fizzy's only.
    public var webhooks: String?

    public init(source: TrackerSource, hasToken: Bool = false, connected: String? = nil, webhooks: String? = nil) {
        self.source = source
        self.hasToken = hasToken
        self.connected = connected
        self.webhooks = webhooks
    }
}

// MARK: The inbox

/// A ticket that is yours (`Task`).
public struct TrackerTask: Codable, Equatable, Identifiable, Hashable, Sendable {
    public var tracker: String
    public var kind: String
    public var id: String
    public var key: String
    public var title: String
    public var url: String
    public var status: String
    public var itemType: String
    /// The session name it suggests.
    public var sessionName: String
    /// The branch it suggests, under the prefix the inbox was read with.
    public var branch: String
    public var repo: String?
    /// `assigned`, `created`, or `matched`: not yours, there for a filter.
    public var relation: String
    /// The JQL filters it is in, by name.
    public var filters: [String]
    public var updated: String?
    public var comments: Int?
    public var lastCommenter: String?
    public var lastCommentMine: Bool

    enum CodingKeys: String, CodingKey {
        case tracker, kind, id, key, title, url, status, branch, repo, relation, filters, updated, comments
        case itemType = "item_type"
        case sessionName = "session_name"
        case lastCommenter = "last_commenter"
        case lastCommentMine = "last_comment_mine"
    }
}

/// An open pull request that is yours or waits on you.
public struct PullRequestSummary: Codable, Equatable, Identifiable, Hashable, Sendable {
    public var tracker: String
    public var kind: String
    public var id: String
    public var key: String
    public var title: String
    public var url: String
    /// `owner/name` on GitHub; the repository's name on Azure DevOps.
    public var repo: String
    public var repoURL: String
    public var relation: String
    public var reviewRequested: Bool
    public var author: String
    /// Their picture's address, for hura cloud to read: never loaded from
    /// the phone. Missing from a hura cloud from before there was one.
    public var authorAvatar: String? = nil
    public var branch: String
    public var base: String
    public var draft: Bool
    public var fork: Bool
    public var conflicts: Bool
    /// `passing`, `failing` or `pending`.
    public var checks: String?
    /// `approved`, `changes-requested` or `pending`.
    public var review: String?
    public var comments: Int?
    public var updated: String?
    /// The Jira ticket that handed it out, for one read through a review
    /// queue. Its relation is `matched` until somebody picks it.
    public var ticket: PullTicket? = nil

    enum CodingKeys: String, CodingKey {
        case tracker, kind, id, key, title, url, repo, relation, author, branch, base, draft, fork, conflicts, checks,
             review, comments, updated, ticket
        case repoURL = "repo_url"
        case reviewRequested = "review_requested"
        case authorAvatar = "author_avatar"
    }
}

/// The ticket a pull request was handed out by (`Ticket`, in part).
public struct PullTicket: Codable, Equatable, Hashable, Sendable {
    public var tracker: String
    public var key: String
    public var url: String
}

public struct Inbox: Codable, Equatable, Sendable {
    public var tasks: [TrackerTask]
    public var pulls: [PullRequestSummary]
    /// Everybody else's open pull requests, where a tracker reads one
    /// repository, a GitHub host of its own or an Azure DevOps project.
    /// Never one in `pulls`, never counted and never a notification: none of
    /// them is yours. Missing from a hura cloud from before there were any.
    public var others: [PullRequestSummary]
    public var warnings: [String]
    /// The trackers whose tickets were read.
    public var read: [String]
    public var pullsRead: [String]
    /// The JQL filters that answered.
    public var filtersRead: [FilterRead]

    enum CodingKeys: String, CodingKey {
        case tasks, pulls, others, warnings, read
        case pullsRead = "pulls_read"
        case filtersRead = "filters_read"
    }

    public init(tasks: [TrackerTask] = [], pulls: [PullRequestSummary] = [], others: [PullRequestSummary] = [],
                warnings: [String] = [], read: [String] = [], pullsRead: [String] = [], filtersRead: [FilterRead] = []) {
        self.tasks = tasks
        self.pulls = pulls
        self.others = others
        self.warnings = warnings
        self.read = read
        self.pullsRead = pullsRead
        self.filtersRead = filtersRead
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        tasks = try c.decode([TrackerTask].self, forKey: .tasks)
        pulls = try c.decode([PullRequestSummary].self, forKey: .pulls)
        others = try c.decodeIfPresent([PullRequestSummary].self, forKey: .others) ?? []
        warnings = try c.decode([String].self, forKey: .warnings)
        read = try c.decode([String].self, forKey: .read)
        pullsRead = try c.decode([String].self, forKey: .pullsRead)
        filtersRead = try c.decode([FilterRead].self, forKey: .filtersRead)
    }
}

/// A JQL filter that answered: which tracker, and which of its filters.
public struct FilterRead: Codable, Equatable, Hashable, Sendable {
    public var tracker: String
    public var filter: String

    public init(tracker: String, filter: String) {
        self.tracker = tracker
        self.filter = filter
    }
}

// MARK: A ticket

public struct IssuePerson: Codable, Equatable, Hashable, Sendable {
    public var name: String
    public var me: Bool
    /// Their picture, as the tracker names it: an address for
    /// `TrackerCore.avatar` to read, never one to load. Absent where the
    /// tracker has none, or only one it drew from their initials.
    public var avatar: String?
}

public struct IssueComment: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var author: IssuePerson?
    public var created: String?
    public var edited: String?
    /// Document blocks, as hura-core reads Jira's ADF: drawn by the app.
    public var body: JSONValue
    /// The body as Markdown, for editing, with what that would lose.
    public var markdown: MarkdownText?

    public struct MarkdownText: Codable, Equatable, Sendable {
        public var text: String
        /// What converting to Markdown dropped, for a warning beside an edit.
        public var lost: [String]

        public init(text: String, lost: [String]) {
            self.text = text
            self.lost = lost
        }
    }
}

/// A ticket in full.
public struct TrackerIssue: Decodable, Equatable, Sendable {
    public var tracker: String
    public var kind: String
    public var key: String
    public var title: String
    public var url: String
    public var status: String
    /// `todo`, `doing` or `done`.
    public var stage: String
    public var itemType: String
    public var priority: String?
    public var assignee: IssuePerson?
    public var reporter: IssuePerson?
    public var labels: [String]
    public var parent: Parent?
    public var created: String?
    public var updated: String?
    public var due: String?
    public var description: JSONValue
    /// The project's own fields that have a value, by name.
    public var custom: [CustomField]
    public var comments: [IssueComment]
    public var commentsTotal: Int

    public struct Parent: Decodable, Equatable, Sendable {
        public var key: String
        public var title: String
    }

    public struct CustomField: Decodable, Equatable, Identifiable, Sendable {
        public var id: String
        public var name: String
        public var value: String
        /// Rich text, to draw instead of `value`; an empty array otherwise.
        public var doc: JSONValue
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        tracker = try c.decode(String.self, forKey: .tracker)
        kind = try c.decode(String.self, forKey: .kind)
        key = try c.decode(String.self, forKey: .key)
        title = try c.decode(String.self, forKey: .title)
        url = try c.decode(String.self, forKey: .url)
        status = try c.decode(String.self, forKey: .status)
        stage = try c.decode(String.self, forKey: .stage)
        itemType = try c.decode(String.self, forKey: .itemType)
        priority = try c.decodeIfPresent(String.self, forKey: .priority)
        assignee = try c.decodeIfPresent(IssuePerson.self, forKey: .assignee)
        reporter = try c.decodeIfPresent(IssuePerson.self, forKey: .reporter)
        labels = try c.decode([String].self, forKey: .labels)
        parent = try c.decodeIfPresent(Parent.self, forKey: .parent)
        created = try c.decodeIfPresent(String.self, forKey: .created)
        updated = try c.decodeIfPresent(String.self, forKey: .updated)
        due = try c.decodeIfPresent(String.self, forKey: .due)
        description = try c.decode(JSONValue.self, forKey: .description)
        // Absent from a core older than custom fields.
        custom = try c.decodeIfPresent([CustomField].self, forKey: .custom) ?? []
        comments = try c.decode([IssueComment].self, forKey: .comments)
        commentsTotal = try c.decode(Int.self, forKey: .commentsTotal)
    }

    enum CodingKeys: String, CodingKey {
        case tracker, kind, key, title, url, status, stage, priority, assignee, reporter, labels, parent, created, updated,
             due, description, custom, comments
        case itemType = "item_type"
        case commentsTotal = "comments_total"
    }
}

public struct IssueTransition: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var name: String
    public var toID: String
    public var to: String
    public var stage: String

    enum CodingKeys: String, CodingKey {
        case id, name, to, stage
        case toID = "to_id"
    }
}

public struct Choice: Codable, Equatable, Hashable, Identifiable, Sendable {
    public var id: String
    public var name: String
}

public struct UserChoice: Codable, Equatable, Hashable, Sendable {
    public var accountID: String
    public var name: String

    enum CodingKeys: String, CodingKey {
        case name
        case accountID = "account_id"
    }
}

/// A field's value and the control it takes (`Editable`).
public enum Editable: Codable, Equatable, Sendable {
    case text(String)
    case doc(IssueComment.MarkdownText)
    case number(Double?)
    case date(String?)
    case select(String?, options: [Choice])
    case multi([String], options: [Choice])
    case labels([String])
    case user(UserChoice?, assignable: Bool)
    case readOnly(String)

    private enum Key: String, CodingKey { case kind, value, options, assignable }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Key.self)
        switch try c.decode(String.self, forKey: .kind) {
        case "text": self = .text(try c.decode(String.self, forKey: .value))
        case "doc": self = .doc(try c.decode(IssueComment.MarkdownText.self, forKey: .value))
        case "number": self = .number(try c.decodeIfPresent(Double.self, forKey: .value))
        case "date": self = .date(try c.decodeIfPresent(String.self, forKey: .value))
        case "select": self = .select(try c.decodeIfPresent(String.self, forKey: .value), options: try c.decode([Choice].self, forKey: .options))
        case "multi": self = .multi(try c.decode([String].self, forKey: .value), options: try c.decode([Choice].self, forKey: .options))
        case "labels": self = .labels(try c.decode([String].self, forKey: .value))
        case "user": self = .user(try c.decodeIfPresent(UserChoice.self, forKey: .value), assignable: try c.decode(Bool.self, forKey: .assignable))
        default: self = .readOnly((try? c.decode(String.self, forKey: .value)) ?? "")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case let .text(v): try c.encode("text", forKey: .kind); try c.encode(v, forKey: .value)
        case let .doc(v): try c.encode("doc", forKey: .kind); try c.encode(v, forKey: .value)
        case let .number(v): try c.encode("number", forKey: .kind); try c.encode(v, forKey: .value)
        case let .date(v): try c.encode("date", forKey: .kind); try c.encode(v, forKey: .value)
        case let .select(v, o): try c.encode("select", forKey: .kind); try c.encode(v, forKey: .value); try c.encode(o, forKey: .options)
        case let .multi(v, o): try c.encode("multi", forKey: .kind); try c.encode(v, forKey: .value); try c.encode(o, forKey: .options)
        case let .labels(v): try c.encode("labels", forKey: .kind); try c.encode(v, forKey: .value)
        case let .user(v, a): try c.encode("user", forKey: .kind); try c.encode(v, forKey: .value); try c.encode(a, forKey: .assignable)
        case let .readOnly(v): try c.encode("read-only", forKey: .kind); try c.encode(v, forKey: .value)
        }
    }
}

public struct EditField: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var name: String
    public var required: Bool
    public var edit: Editable
}

public struct EditForm: Decodable, Equatable, Sendable {
    public var tracker: String
    public var key: String
    public var fields: [EditField]
}

public struct FieldChange: Encodable, Equatable, Sendable {
    public var id: String
    public var edit: Editable

    public init(id: String, edit: Editable) {
        self.id = id
        self.edit = edit
    }
}

// MARK: A pull request

public struct PullComment: Decodable, Equatable, Identifiable, Sendable {
    /// The forge's id for it, unique across a pull request's kinds of
    /// comment. Nil from a hura cloud that predates it.
    public var id: String?
    public var author: IssuePerson?
    public var body: String
    public var created: String?
    /// Only when it was changed after it was written.
    public var edited: String?
    /// As its author wrote it, for one that is yours to rewrite: `body` has
    /// its images signed for reading, which is not what to save back. Nil
    /// for anybody else's.
    public var written: String?
    /// Yours, and the forge lets you delete it.
    public var deletable: Bool

    public init(id: String?, author: IssuePerson?, body: String, created: String? = nil, edited: String? = nil,
                written: String? = nil, deletable: Bool = false) {
        self.id = id
        self.author = author
        self.body = body
        self.created = created
        self.edited = edited
        self.written = written
        self.deletable = deletable
    }

    enum CodingKeys: String, CodingKey {
        case id, author, body, created, edited, written, deletable
    }

    /// `deletable` is missing from a hura cloud that predates it.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id)
        author = try c.decodeIfPresent(IssuePerson.self, forKey: .author)
        body = try c.decode(String.self, forKey: .body)
        created = try c.decodeIfPresent(String.self, forKey: .created)
        edited = try c.decodeIfPresent(String.self, forKey: .edited)
        written = try c.decodeIfPresent(String.self, forKey: .written)
        deletable = try c.decodeIfPresent(Bool.self, forKey: .deletable) ?? false
    }
}

/// A line of one of a pull request's files, for a comment that starts a
/// thread there.
public struct PullLine: Encodable, Equatable, Sendable {
    public var path: String
    /// Counted from one, on the side `old` names.
    public var line: Int
    /// On the file as it was: a line the pull request removes.
    public var old: Bool

    public init(path: String, line: Int, old: Bool) {
        self.path = path
        self.line = line
        self.old = old
    }
}

public struct PullThread: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var path: String?
    public var line: Int?
    public var resolved: Bool
    public var outdated: Bool
    public var verdict: String?
    public var author: IssuePerson?
    public var at: String?
    public var comments: [PullComment]
    public var canReply: Bool
    /// What resolving it, or opening it again, is addressed to, when this
    /// account may. Nil for an entry that is not a thread.
    public var resolve: String?

    enum CodingKeys: String, CodingKey {
        case id, path, line, resolved, outdated, verdict, author, at, comments, resolve
        case canReply = "can_reply"
    }

    /// Said on a line, or on the pull request but with replies: a comment
    /// on GitHub's conversation has neither, and is answered by quoting it.
    public var isThread: Bool { path != nil || canReply || resolve != nil }
}

public struct PullCheck: Decodable, Equatable, Sendable {
    public var name: String
    /// `passing`, `failing`, `pending`, `neutral` or `skipped`.
    public var state: String
    public var url: String?
    public var detail: String?
    public var required: Bool
    /// What `TrackerCore.pullCheck` reads its steps from: a GitHub check run,
    /// or an Azure Pipelines build a GitHub status links to.
    public var run: String?
}

/// One check run as it stands now, and its steps (`PullCheckRun`).
public struct PullCheckRun: Decodable, Equatable, Sendable {
    public var state: String
    public var started: String?
    public var completed: String?
    public var summary: String?
    /// An Actions job's steps, in order, or an Azure Pipelines job's tasks.
    /// Other apps' check runs have none.
    public var steps: [PullCheckStep]
    /// Why there are no steps when there could have been: an Azure Pipelines
    /// build with no Azure DevOps tracker to read it with, or one that failed.
    public var note: String?
}

public struct PullCheckStep: Decodable, Equatable, Sendable {
    public var number: Int
    public var name: String
    public var state: String
    public var started: String?
    public var completed: String?
}

public struct PullReviewer: Decodable, Equatable, Sendable {
    public var who: IssuePerson
    public var verdict: String
    public var required: Bool
    public var group: Bool
}

public struct PullDetail: Decodable, Equatable, Sendable {
    public var tracker: String
    public var kind: String
    public var id: String
    public var key: String
    public var repo: String
    public var title: String
    public var url: String
    /// `open`, `merged` or `closed`.
    public var state: String
    public var draft: Bool
    public var conflicts: Bool
    public var fork: Bool
    public var author: IssuePerson?
    public var branch: String
    public var base: String
    public var created: String?
    public var updated: String?
    /// Markdown.
    public var body: String
    public var additions: Int?
    public var deletions: Int?
    public var changedFiles: Int?
    public var checks: [PullCheck]
    public var reviewers: [PullReviewer]
    public var conversation: [PullThread]
    /// Threads older than the ones shown.
    public var older: Int
    /// The verdicts this account may give.
    public var offers: [String]
    public var myVote: String?
    /// The pull request is this account's own.
    public var mine: Bool
    /// How it can be merged from here; nil once it is no longer open.
    public var merging: PullMerging?
    public var warnings: [String]

    enum CodingKeys: String, CodingKey {
        case tracker, kind, id, key, repo, title, url, state, draft, conflicts, fork, author, branch, base, created,
             updated, body, additions, deletions, checks, reviewers, conversation, older, offers, mine, merging, warnings
        case changedFiles = "changed_files"
        case myVote = "my_vote"
    }
}

/// How an open pull request can go into its base (`PullMerging` in
/// hura-core's tracker module).
public struct PullMerging: Decodable, Equatable, Sendable {
    /// `merge`, `squash`, `rebase` or `rebase-merge`, in the forge's order.
    /// Empty when this account cannot merge it.
    public var methods: [String]
    /// Set to merge itself once its checks and reviews allow.
    public var auto: PullAutoMerge?
    /// Whether it can be set to merge itself.
    public var canAuto: Bool
    /// Whether the repository deletes the branch once merged (GitHub); nil
    /// when that is chosen with each merge (Azure DevOps).
    public var deletesBranch: Bool?
    /// The commit that would be merged, which the merge is checked against.
    public var head: String?

    enum CodingKeys: String, CodingKey {
        case methods, auto, head
        case canAuto = "can_auto"
        case deletesBranch = "deletes_branch"
    }
}

public struct PullAutoMerge: Decodable, Equatable, Sendable {
    public var by: IssuePerson?
    public var method: String?
    public var deleteBranch: Bool

    enum CodingKeys: String, CodingKey {
        case by, method
        case deleteBranch = "delete_branch"
    }
}

public struct PullFile: Codable, Equatable, Hashable, Identifiable, Sendable {
    public var path: String
    public var oldPath: String?
    public var change: String
    public var additions: Int?
    public var deletions: Int?
    public var id: String { path }

    enum CodingKeys: String, CodingKey {
        case path, change, additions, deletions
        case oldPath = "old_path"
    }
}

public struct PullFiles: Codable, Equatable, Sendable {
    public var repo: String
    public var base: String
    public var head: String
    public var files: [PullFile]
    public var truncated: Bool
}

/// One commit on a pull request's branch (`PullCommit`).
public struct PullCommit: Codable, Hashable, Identifiable, Sendable {
    public var sha: String
    /// The message's first line.
    public var title: String
    /// The rest of it: empty for a one-line message.
    public var body: String
    public var author: String?
    /// Their picture, as `IssuePerson.avatar` has one: where the forge knows
    /// the account.
    public var avatar: String?
    public var at: String?
    /// The commit's page on the forge.
    public var url: String?
    public var id: String { sha }
}

// MARK: Branches

/// The branch a ticket's worktree gets under `prefix`: `prefix/KEY-the-title`,
/// the key keeping its case (commit hooks and people both look for
/// `PROJ-123`) and the title cut at a dash to forty characters. hura-core's
/// `tracker::branch`, which names the branches in an inbox, in Swift, so
/// the phone can name one for a server's prefix without asking.
public func ticketBranch(prefix: String, key: String, title: String) -> String {
    var key = Substring(key.trimmingCharacters(in: .whitespacesAndNewlines))
    while key.first == "#" { key = key.dropFirst() }
    let bare = key.replacingOccurrences(of: " ", with: "")
    let rest = branchSlug(title)
    let stem = rest.isEmpty ? bare : "\(bare)-\(truncateAtDash(rest, 40))"
    let p = prefix.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
    return p.isEmpty ? stem : "\(p)/\(stem)"
}

/// Lowercase ASCII letters and digits, a dash for each run of anything else.
private func branchSlug(_ s: String) -> String {
    var out = ""
    for c in s.unicodeScalars {
        if c.isASCII, CharacterSet.alphanumerics.contains(c) {
            out.unicodeScalars.append(contentsOf: String(c).lowercased().unicodeScalars)
        } else if !out.hasSuffix("-") {
            out.append("-")
        }
    }
    return out.trimmingCharacters(in: CharacterSet(charactersIn: "-"))
}

/// Cut to `max` characters, back to the last dash before it. The slug is
/// ASCII, so characters are bytes, as in hura-core.
private func truncateAtDash(_ s: String, _ max: Int) -> String {
    guard s.count > max else { return s }
    let cut = String(s.prefix(max))
    if let i = cut.lastIndex(of: "-"), i > cut.startIndex {
        return String(cut[..<i])
    }
    return cut.trimmingCharacters(in: CharacterSet(charactersIn: "-"))
}

// MARK: Calls

extension TrackerCore {
    /// Every one of the account's trackers' tickets and pull requests.
    public static func inbox(prefix: String) async throws -> Inbox {
        try decode(try await call("inbox", ["prefix": .string(prefix)]), as: Inbox.self)
    }

    public static func issue(_ t: StoredTracker, key: String) async throws -> TrackerIssue {
        try decode(try await call("issue", ["tracker": .string(t.source.name), "key": .string(key)]), as: TrackerIssue.self)
    }

    /// One of a ticket's images, by the attachment id its document block
    /// carries: fetched with the tracker's token, which Jira wants for it.
    public static func image(_ t: StoredTracker, id: String) async throws -> Data {
        struct Image: Decodable { var mime: String; var data: String }
        let image = try decode(try await call("attachment", ["tracker": .string(t.source.name), "id": .string(id)]), as: Image.self)
        guard let data = Data(base64Encoded: image.data) else {
            throw TrackerError(message: "the image did not come back whole")
        }
        return data
    }

    /// An image in a pull request's text, by the URL it names there: fetched
    /// through the tracker, and only from the forge's own image hosts.
    public static func pullImage(_ t: StoredTracker, url: String) async throws -> Picture {
        try decode(try await call("pull_image", ["tracker": .string(t.source.name), "url": .string(url)]), as: Picture.self)
    }

    /// A person's picture, by the address their `avatar` names: fetched
    /// through the tracker by hura cloud, and only from where that tracker
    /// keeps people's pictures.
    public static func avatar(_ t: StoredTracker, url: String) async throws -> Picture {
        try decode(try await call("avatar", ["tracker": .string(t.source.name), "url": .string(url)]), as: Picture.self)
    }

    /// A picture's address as the same picture, to keep it by: GHE.com signs
    /// each one afresh on every read (`token=`), which is not a new face.
    public static func avatarKey(_ url: String) -> String {
        guard var parts = URLComponents(string: url), let items = parts.queryItems else { return url }
        let kept = items.filter { $0.name != "token" }
        parts.queryItems = kept.isEmpty ? nil : kept
        return parts.string ?? url
    }

    public static func editForm(_ t: StoredTracker, key: String) async throws -> EditForm {
        try decode(try await call("edit_form", ["tracker": .string(t.source.name), "key": .string(key)]), as: EditForm.self)
    }

    public static func save(_ t: StoredTracker, key: String, changes: [FieldChange]) async throws {
        _ = try await call("save", ["tracker": .string(t.source.name), "key": .string(key), "changes": json(changes)])
    }

    public static func transitions(_ t: StoredTracker, key: String) async throws -> [IssueTransition] {
        try decode(try await call("transitions", ["tracker": .string(t.source.name), "key": .string(key)]), as: [IssueTransition].self)
    }

    public static func transition(_ t: StoredTracker, key: String, id: String) async throws {
        _ = try await call("transition", ["tracker": .string(t.source.name), "key": .string(key), "id": .string(id)])
    }

    /// Pick a ticket's review off a Jira tracker's review queue: you in its
    /// reviewer field, and the ticket moved on.
    public static func reviewPick(_ t: StoredTracker, key: String) async throws {
        _ = try await call("review_pick", ["tracker": .string(t.source.name), "key": .string(key)])
    }

    public static func comment(_ t: StoredTracker, key: String, markdown: String) async throws {
        _ = try await call("comment", ["tracker": .string(t.source.name), "key": .string(key), "markdown": .string(markdown)])
    }

    public static func editComment(_ t: StoredTracker, key: String, id: String, markdown: String) async throws {
        _ = try await call("edit_comment", ["tracker": .string(t.source.name), "key": .string(key), "id": .string(id), "markdown": .string(markdown)])
    }

    public static func deleteComment(_ t: StoredTracker, key: String, id: String) async throws {
        _ = try await call("delete_comment", ["tracker": .string(t.source.name), "key": .string(key), "id": .string(id)])
    }

    public static func users(_ t: StoredTracker, key: String, query: String, assignable: Bool) async throws -> [UserChoice] {
        try decode(try await call("users", ["tracker": .string(t.source.name), "key": .string(key), "query": .string(query),
                                            "assignable": .bool(assignable)]), as: [UserChoice].self)
    }

    public static func pull(_ t: StoredTracker, repo: String, id: String) async throws -> PullDetail {
        try decode(try await call("pull", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id)]), as: PullDetail.self)
    }

    /// One of its checks, by its `run`, and that run's steps: GitHub only.
    public static func pullCheck(_ t: StoredTracker, id: String, run: String) async throws -> PullCheckRun {
        try decode(try await call("pull_check", ["tracker": .string(t.source.name), "id": .string(id), "run": .string(run)]),
                   as: PullCheckRun.self)
    }

    public static func pullFiles(_ t: StoredTracker, repo: String, id: String) async throws -> PullFiles {
        try decode(try await call("pull_files", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id)]), as: PullFiles.self)
    }

    /// What a run of its commits changes, `from` to `to` (the same one for a
    /// single commit), measured from the commit before `from`.
    public static func pullCommitFiles(_ t: StoredTracker, repo: String, id: String, from: String, to: String) async throws -> PullFiles {
        try decode(try await call("pull_commit_files", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id),
                                                        "from": .string(from), "to": .string(to)]), as: PullFiles.self)
    }

    /// Its commits, oldest first.
    public static func pullCommits(_ t: StoredTracker, repo: String, id: String) async throws -> [PullCommit] {
        try decode(try await call("pull_commits", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id)]), as: [PullCommit].self)
    }

    public static func pullFile(_ t: StoredTracker, files: PullFiles, file: PullFile) async throws -> FileDiff {
        try decode(try await call("pull_file", ["tracker": .string(t.source.name), "repo": .string(files.repo), "base": .string(files.base),
                                                "head": .string(files.head), "file": json(file)]), as: FileDiff.self)
    }

    public static func pullComment(_ t: StoredTracker, repo: String, id: String, body: String, thread: String?) async throws {
        var args: [String: JSONValue] = ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id), "body": .string(body)]
        if let thread { args["thread"] = .string(thread) }
        _ = try await call("pull_comment", args)
    }

    /// A comment that starts a thread on a line of one of its files.
    public static func pullLineComment(_ t: StoredTracker, repo: String, id: String, body: String, on: PullLine) async throws {
        _ = try await call("pull_line_comment", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id),
                                                 "body": .string(body), "on": json(on)])
    }

    /// A comment of yours, rewritten. `comment` is its `PullComment.id`.
    public static func pullEditComment(_ t: StoredTracker, repo: String, id: String, comment: String, body: String) async throws {
        _ = try await call("pull_edit_comment", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id),
                                                 "comment": .string(comment), "body": .string(body)])
    }

    public static func pullDeleteComment(_ t: StoredTracker, repo: String, id: String, comment: String) async throws {
        _ = try await call("pull_delete_comment", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id),
                                                   "comment": .string(comment)])
    }

    /// Resolve a thread, or with `resolved` false, open it again. `thread`
    /// is its `PullThread.resolve`.
    public static func pullResolve(_ t: StoredTracker, id: String, thread: String, resolved: Bool) async throws {
        _ = try await call("pull_resolve", ["tracker": .string(t.source.name), "id": .string(id), "thread": .string(thread),
                                            "resolved": .bool(resolved)])
    }

    /// `approved`, `suggestions`, `changes-requested`, `waiting`, `rejected`
    /// or `commented`, as `offers` allows.
    public static func pullVote(_ t: StoredTracker, repo: String, id: String, verdict: String, body: String) async throws {
        _ = try await call("pull_vote", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id), "verdict": .string(verdict),
                                         "body": .string(body)])
    }

    /// Merge it now (Azure DevOps: complete it) with one of
    /// `PullMerging.methods`. `head` is `PullMerging.head`: the forge refuses
    /// when the branch has moved since. `deleteBranch` is Azure DevOps' to
    /// act on; GitHub does as the repository says.
    public static func pullMerge(_ t: StoredTracker, repo: String, id: String, how: String, head: String?,
                                 deleteBranch: Bool) async throws {
        _ = try await call("pull_merge", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id), "how": .string(how),
                                          "head": .string(head ?? ""), "delete_branch": .bool(deleteBranch)])
    }

    /// Set it to merge itself once it can (GitHub's auto-merge, Azure DevOps'
    /// auto-complete), or with `how` nil, take that back.
    public static func pullAutoMerge(_ t: StoredTracker, repo: String, id: String, how: String?,
                                     deleteBranch: Bool) async throws {
        _ = try await call("pull_auto_merge", ["tracker": .string(t.source.name), "repo": .string(repo), "id": .string(id),
                                               "how": how.map(JSONValue.string) ?? .null,
                                               "delete_branch": .bool(deleteBranch)])
    }
}

// MARK: A pull request's reviewers, to the agent

/// One entry of a pull request's conversation as it goes to the agent of the
/// session that owns it (`PullRemark` in hura-core's comments module): a
/// thread on a line, a comment on the pull request, or a review that said
/// something.
public struct PullRemark: Encodable, Equatable, Sendable {
    /// Without the `/` Azure DevOps starts a path with; empty for a remark on
    /// the pull request as a whole.
    public var file: String
    /// Zero for one that is not on a line.
    public var line: Int
    public var outdated: Bool
    /// The thread, oldest first.
    public var said: [PullSaid]
}

public struct PullSaid: Encodable, Equatable, Sendable {
    /// `tracker/repo/pull/comment`: what the server remembers once sent.
    public var id: String
    public var who: String
    public var body: String
}

/// What a pull request's reviewers have said that is still for its author
/// (`pull_remarks` in hura-core's comments module, which the desktop uses;
/// the two must choose alike, or the server's record of what was sent would
/// not match between them). Every thread not resolved with something in it
/// from someone other than the author, the author's replies kept under it.
public func pullRemarks(_ pull: PullDetail) -> [PullRemark] {
    func trimmed(_ s: String) -> String { s.trimmingCharacters(in: .whitespacesAndNewlines) }
    func byAuthor(_ p: IssuePerson?) -> Bool {
        guard let p else { return false }
        return pull.mine ? p.me : pull.author?.name == p.name
    }
    return pull.conversation.filter { !$0.resolved }.compactMap { t in
        let written = t.comments.filter { !trimmed($0.body).isEmpty }
        guard written.contains(where: { !byAuthor($0.author) }) else { return nil }
        let said = written.map { c in
            let name = c.author?.name ?? "someone"
            // A cloud from before comments had ids: when, and by whom.
            let own = c.id.flatMap { $0.isEmpty ? nil : $0 } ?? "\(c.created ?? ""):\(name)"
            return PullSaid(id: "\(pull.tracker)/\(pull.repo)/\(pull.id)/\(own)",
                            who: t.verdict.flatMap(reviewDecided).map { "\(name), \($0)" } ?? name,
                            body: trimmed(c.body))
        }
        var file = t.path ?? ""
        while file.hasPrefix("/") { file.removeFirst() }
        return PullRemark(file: file, line: t.line ?? 0, outdated: t.outdated, said: said)
    }
}

/// What a review decided, as the message to the agent says it; nil for
/// the ones that decide nothing.
private func reviewDecided(_ verdict: String) -> String? {
    switch verdict {
    case "approved": "approving"
    case "suggestions": "approving with suggestions"
    case "changes-requested": "asking for changes"
    case "waiting": "waiting for the author"
    case "rejected": "rejecting"
    default: nil
    }
}

/// `repo #12`, as the desktop names a pull request.
public func pullName(_ p: PullRequestSummary) -> String {
    "\(p.repo.split(separator: "/").last.map(String.init) ?? p.repo) \(p.key)"
}

/// The open pull request a session is on, of the ones the inbox knows: the
/// one it was started from, or else one from its branch in its repository
/// (`sessionPull` in the desktop's Inbox.tsx).
public func sessionPull(_ session: Session, in pulls: [PullRequestSummary]) -> PullRequestSummary? {
    pulls.first { session.pull?.tracker == $0.tracker && session.pull?.repo == $0.repo && session.pull?.id == $0.id }
        ?? pulls.first { !session.workBranch.isEmpty && session.workBranch == $0.branch && bareRepo(session.repo) == bareRepo($0.repoURL) }
}

/// A repository's address with what varies between two spellings taken off,
/// so a project cloned over SSH is still the repository its pull requests
/// name over HTTPS (`bare` in the desktop's Inbox.tsx).
public func bareRepo(_ url: String) -> String {
    var s = url.trimmingCharacters(in: .whitespaces).lowercased()
    s = s.replacing(/^[a-z+]+:\/\//, with: "")
    s = s.replacing(/^[^@\/]+@/, with: "")
    while s.hasSuffix("/") { s.removeLast() }
    if s.hasSuffix(".git") { s.removeLast(4) }
    if s.firstMatch(of: /^[a-z0-9.-]+:[^\/\d]/) != nil, let colon = s.firstIndex(of: ":") {
        s.replaceSubrange(colon...colon, with: "/")
    }
    return s
}
