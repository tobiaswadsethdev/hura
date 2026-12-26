import Foundation

// The messages behind the workspace: projects, the create form, and what runs
// in a session beside its agent. Each mirrors a type in `hura-proto` or
// `hura-core`, whose TypeScript twins are in `apps/desktop/src/gen`.

/// A repository someone is working on, which worktrees are grouped under.
public struct Project: Codable, Equatable, Hashable, Identifiable, Sendable {
    /// Unique, and what a session records to say where it belongs.
    public var name: String
    /// Clone URL. Every worktree in the project starts from this.
    public var repo: String
    /// The checkout on the server this was named from.
    public var path: String
    public var createdAt: Int64
    /// What a new worktree in it starts with, over the server's own; empty
    /// from a server that keeps none.
    public var defaults: ProjectDefaults
    /// Its groups of worktrees, in the order they were made; empty from a
    /// server that keeps none.
    public var groups: [WorktreeGroup]

    public var id: String { name }

    enum CodingKeys: String, CodingKey {
        case name, repo, path, defaults, groups
        case createdAt = "created_at"
    }

    public init(name: String, repo: String, path: String, createdAt: Int64 = 0, defaults: ProjectDefaults = .init(),
                groups: [WorktreeGroup] = []) {
        self.name = name
        self.repo = repo
        self.path = path
        self.createdAt = createdAt
        self.defaults = defaults
        self.groups = groups
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        repo = try c.decode(String.self, forKey: .repo)
        path = try c.decode(String.self, forKey: .path)
        createdAt = try c.decodeIfPresent(Int64.self, forKey: .createdAt) ?? 0
        defaults = try c.decodeIfPresent(ProjectDefaults.self, forKey: .defaults) ?? .init()
        groups = try c.decodeIfPresent([WorktreeGroup].self, forKey: .groups) ?? []
    }
}

/// What a new worktree in a project starts with, over the server's config
/// (`hura_core::projects::ProjectDefaults`). Each one unset is the server's.
/// Kept with the project on the server, so the phone and the desktop agree.
public struct ProjectDefaults: Codable, Equatable, Hashable, Sendable {
    /// `chat` or `terminal`.
    public var interface: String?
    /// A git worktree on the server, as its user, rather than a sandbox.
    public var worktree: Bool?
    public var policy: String?
    public var base: String?
    public var toolchains: [String]?
    public var providers: [String]?

    public init(interface: String? = nil, worktree: Bool? = nil, policy: String? = nil, base: String? = nil,
                toolchains: [String]? = nil, providers: [String]? = nil) {
        self.interface = interface
        self.worktree = worktree
        self.policy = policy
        self.base = base
        self.toolchains = toolchains
        self.providers = providers
    }

    public var isEmpty: Bool { self == ProjectDefaults() }

    // Unset is left out rather than sent as null, as the server writes it.
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(interface, forKey: .interface)
        try c.encodeIfPresent(worktree, forKey: .worktree)
        try c.encodeIfPresent(policy, forKey: .policy)
        try c.encodeIfPresent(base, forKey: .base)
        try c.encodeIfPresent(toolchains, forKey: .toolchains)
        try c.encodeIfPresent(providers, forKey: .providers)
    }
}

/// A checkout on the server's disk, from a scan of its `repo_roots`.
public struct LocalRepo: Codable, Equatable, Identifiable, Sendable {
    public var path: String
    /// The path as a person would write it, `~` and all.
    public var display: String
    public var name: String
    /// `origin`'s URL. A checkout without one can't be cloned into a sandbox.
    public var origin: String?
    public var branch: String?

    public var id: String { path }
}

/// What a scan found, and where it looked.
public struct Listing: Codable, Equatable, Sendable {
    public var repos: [LocalRepo]
    public var roots: [String]
}

/// Git facts about a checkout.
public struct Facts: Codable, Equatable, Sendable {
    public var uncommitted: Int
    public var unpushed: Int?
    public var baseOnRemote: Bool
    /// The toolchains the checkout points at.
    public var toolchains: [String]

    enum CodingKeys: String, CodingKey {
        case uncommitted, unpushed, toolchains
        case baseOnRemote = "base_on_remote"
    }
}

/// What is known about the repository a client picked.
public struct Picked: Codable, Equatable, Sendable {
    public var facts: Facts
    /// The branch the checkout is on; nil on a detached HEAD.
    public var branch: String?
    /// Providers a new session here should start with ticked.
    public var providers: [String]
}

public struct PolicyChoice: Codable, Equatable, Sendable {
    public var spec: String
    public var summary: String
}

public struct ToolchainChoice: Codable, Equatable, Sendable {
    public var name: String
    public var summary: String
}

/// A model a new session can start on: an alias such as `opus`.
public struct ModelChoice: Codable, Equatable, Sendable, Identifiable {
    public var model: String
    public var label: String
    public var summary: String

    public var id: String { model }
}

public struct ProviderChoice: Codable, Equatable, Sendable {
    public var name: String
    public var kind: String
    /// The signed-in account a session gets when it is given none of its
    /// agent's credentials.
    public var isDefault: Bool

    /// Every Claude credential's kind, the config file's and the signed-in
    /// accounts' alike.
    public static let claudeKind = "claude-code-oauth"

    /// The kinds an agent's sign-in can be, the config file's and the
    /// signed-in accounts alike: a Claude token for Claude Code; a ChatGPT
    /// login or an OpenAI API key for Codex. As `session::agent_provider_types`
    /// says.
    public static func kinds(for agent: String) -> [String] {
        switch agent {
        case "claude": [claudeKind]
        case "codex": ["codex-chatgpt", "openai-api-key"]
        default: []
        }
    }

    /// Every kind some agent's account is, which the Account row chooses
    /// rather than the list of credentials.
    public static let accountKinds = kinds(for: "claude") + kinds(for: "codex")

    public init(name: String, kind: String, isDefault: Bool = false) {
        self.name = name
        self.kind = kind
        self.isDefault = isDefault
    }

    enum CodingKeys: String, CodingKey {
        case name, kind
        case isDefault = "default"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        kind = try c.decode(String.self, forKey: .kind)
        // A server from before accounts has no default to name.
        isDefault = try c.decodeIfPresent(Bool.self, forKey: .isDefault) ?? false
    }
}

/// Everything the create form needs that isn't about a repository.
public struct NewOptions: Codable, Equatable, Sendable {
    public var policies: [PolicyChoice]
    public var toolchains: [ToolchainChoice]
    public var providers: [ProviderChoice]
    /// Why `providers` is empty, when listing them failed.
    public var providersError: String?
    public var defaultPolicy: String
    public var defaultProviders: [String]
    public var defaultBase: String?
    /// Named, not chosen: the server's config decides these.
    public var skills: [String]
    public var mcp: [String]
    /// `chat` or `terminal`.
    public var defaultInterface: String
    /// Whether a session may be a worktree on the server instead of a
    /// sandbox. nil from a server too old to say, which means no.
    public var worktrees: Bool?
    /// The models a session can start on. nil or empty from a server too old
    /// to start one on a model, which a form shows no choice for.
    public var models: [ModelChoice]?
    /// The models each signed-in account offers, by its credential
    /// (`claude:work`): Claude Code's own list for it. An account not in here,
    /// or none, is offered `models`.
    public var accountModels: [String: [ModelChoice]]?
    /// Whether files can be sent with the task. nil from a server too old to
    /// keep them, which means no.
    public var taskFiles: Bool?
    /// The agents a session can run, Claude Code first. nil or empty from a
    /// server from before there was a choice, which offers none.
    public var agents: [String]?
    /// The models a Codex session can start on before a chat on its account
    /// has said its own, which `accountModels` then has. Empty with no
    /// `codex` on the server, which leaves Codex's default.
    public var codexModels: [ModelChoice]?
    /// Whether a worktree can run Codex: the server has a `codex` of its own.
    /// nil from a server from before it could, which means no.
    public var codexWorktrees: Bool?

    /// The models a session on the Claude credential `account` can start on.
    public func models(for account: String?) -> [ModelChoice] {
        account.flatMap { accountModels?[$0] } ?? models ?? []
    }

    /// The models a session running `agent` on `account` can start on.
    public func models(agent: String, account: String?) -> [ModelChoice] {
        guard agent == "codex" else { return models(for: account) }
        return account.flatMap { accountModels?[$0] } ?? codexModels ?? []
    }

    /// The credentials that are `agent`'s accounts, the config file's and the
    /// signed-in ones alike.
    public func accounts(of agent: String) -> [ProviderChoice] {
        let kinds = ProviderChoice.kinds(for: agent)
        return providers.filter { kinds.contains($0.kind) }
    }

    /// `ticked` with `agent`'s default account added when none of its
    /// credentials is: the server would give it anyway, and a form should
    /// say so.
    public func withAccount(_ ticked: [String], agent: String) -> [String] {
        let mine = accounts(of: agent)
        if mine.contains(where: { ticked.contains($0.name) }) { return ticked }
        guard let fallback = mine.first(where: \.isDefault) else { return ticked }
        return ticked + [fallback.name]
    }

    enum CodingKeys: String, CodingKey {
        case policies, toolchains, providers, skills, mcp, worktrees, models
        case accountModels = "account_models"
        case taskFiles = "task_files"
        case agents
        case codexModels = "codex_models"
        case codexWorktrees = "codex_worktrees"
        case providersError = "providers_error"
        case defaultPolicy = "default_policy"
        case defaultProviders = "default_providers"
        case defaultBase = "default_base"
        case defaultInterface = "default_interface"
    }
}

/// A session a client asks for (`NewSession` in hura-proto). Started from the
/// phone, never from a ticket or a pull request, so those stay null.
public struct NewSession: Encodable, Equatable, Sendable {
    public var project: String?
    /// nil to have the server derive one from the task.
    public var name: String?
    public var repo: String
    public var task: String
    /// nil for the remote's default branch.
    public var base: String?
    /// nil for `<branch_prefix>/<name>`.
    public var branch: String?
    public var policy: String
    public var providers: [String]
    public var toolchains: [String]
    public var start: Bool
    /// `chat` or `terminal`; nil for the server's default.
    public var interface: String?
    /// The ticket it was started from: a note about where the work came from.
    public var ticket: TicketOrigin?
    /// The pull request it was started from; `branch` is the pull request's,
    /// and `base` what it merges into.
    public var pull: PullOrigin?
    /// A worktree on the server rather than a sandbox. Only where
    /// `NewOptions.worktrees` says the server allows it.
    public var worktree: Bool
    /// The model the agent starts on; nil for its default. Only where
    /// `NewOptions.models` offers any.
    public var model: String?
    /// Sent with the task, as a message's files are. Only where
    /// `NewOptions.taskFiles` says the server keeps them.
    public var files: [ChatUpload]
    /// The agent it runs; nil for Claude Code. Only one of
    /// `NewOptions.agents`.
    public var agent: String?

    public init(project: String?, name: String?, repo: String, task: String, base: String?,
                branch: String? = nil, policy: String, providers: [String], toolchains: [String],
                start: Bool = true, interface: String?, ticket: TicketOrigin? = nil, pull: PullOrigin? = nil,
                worktree: Bool = false, model: String? = nil, files: [ChatUpload] = [],
                agent: String? = nil) {
        self.agent = agent
        self.worktree = worktree
        self.files = files
        self.model = model
        self.project = project
        self.name = name
        self.repo = repo
        self.task = task
        self.base = base
        self.branch = branch
        self.policy = policy
        self.providers = providers
        self.toolchains = toolchains
        self.start = start
        self.interface = interface
        self.ticket = ticket
        self.pull = pull
    }

    enum CodingKeys: String, CodingKey {
        case project, name, repo, task, base, branch, policy, providers, toolchains, start, interface
        case ticket, pull, worktree, model, files, agent
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        // Every optional is sent as null rather than left out: hurad's serde
        // reads a missing `Option` as None anyway, and this way the body says
        // what it means.
        try c.encode(project, forKey: .project)
        try c.encode(name, forKey: .name)
        try c.encode(repo, forKey: .repo)
        try c.encode(task, forKey: .task)
        try c.encode(base, forKey: .base)
        try c.encode(branch, forKey: .branch)
        try c.encode(policy, forKey: .policy)
        try c.encode(providers, forKey: .providers)
        try c.encode(toolchains, forKey: .toolchains)
        try c.encode(start, forKey: .start)
        try c.encode(interface, forKey: .interface)
        try c.encode(ticket, forKey: .ticket)
        try c.encode(pull, forKey: .pull)
        try c.encode(worktree, forKey: .worktree)
        try c.encode(model, forKey: .model)
        try c.encode(files, forKey: .files)
        // Left out for Claude Code, unlike the rest, so a server from before
        // the choice gets the request it knows.
        try c.encodeIfPresent(agent, forKey: .agent)
    }
}

/// The ticket a session was started from (`Ticket` in hura-core).
public struct TicketOrigin: Codable, Equatable, Sendable {
    public var tracker: String
    public var kind: String
    public var id: String
    public var key: String
    public var url: String
    public var repo: String?

    public init(tracker: String, kind: String, id: String, key: String, url: String, repo: String?) {
        self.tracker = tracker
        self.kind = kind
        self.id = id
        self.key = key
        self.url = url
        self.repo = repo
    }
}

/// The pull request a session was started from.
public struct PullOrigin: Codable, Equatable, Sendable {
    public var tracker: String
    public var kind: String
    public var id: String
    public var key: String
    public var url: String
    public var repo: String
    /// Started to review it: its agent files drafts through the host's
    /// review tools. Left off the wire when false, as hura-core leaves it.
    public var review: Bool?

    public init(tracker: String, kind: String, id: String, key: String, url: String, repo: String, review: Bool = false) {
        self.tracker = tracker
        self.kind = kind
        self.id = id
        self.key = key
        self.url = url
        self.repo = repo
        self.review = review ? true : nil
    }
}

/// The answer to one permission request, question or plan (`ChatDecision`).
public struct ChatDecision: Codable, Equatable, Sendable {
    public var allow: Bool
    /// Don't ask again for calls like this one, as the SDK suggests the rule.
    public var always: Bool
    /// Said to the agent with a refusal: what to do instead.
    public var message: String?
    /// For a question: the label chosen, keyed by the question it answers.
    public var answers: [String: String]?
    /// For a plan: the permission mode to carry on in once approved.
    public var mode: String?

    public init(allow: Bool, always: Bool = false, message: String? = nil, answers: [String: String]? = nil,
                mode: String? = nil) {
        self.allow = allow
        self.always = always
        self.message = message
        self.answers = answers
        self.mode = mode
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(allow, forKey: .allow)
        try c.encode(always, forKey: .always)
        try c.encode(message, forKey: .message)
        try c.encode(answers, forKey: .answers)
        try c.encode(mode, forKey: .mode)
    }
}

/// A conversation's list, and the one just opened when that is what was asked.
public struct Chats: Decodable, Equatable, Sendable {
    public var chats: [String]
    public var opened: String?
}

/// A request body: `op` beside the fields of `body`, which is how hura-proto's
/// internally tagged `Request` reads.
struct Op<Body: Encodable>: Encodable {
    var op: String
    var body: Body

    private enum Key: String, CodingKey { case op }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        try c.encode(op, forKey: .op)
        try body.encode(to: encoder)
    }
}

/// A body with no fields.
struct Nothing: Encodable {
    func encode(to encoder: Encoder) throws {}
}

struct Named: Encodable {
    var name: String
}

struct ProjectsReply: Decodable {
    var projects: [Project]
}

/// A session's shells, and whether its agent is running beside them. A
/// terminal session's agent can be closed, and started again.
public struct Shells: Decodable, Equatable, Sendable {
    public var shells: [String]
    public var agent: Bool

    public init(shells: [String], agent: Bool) {
        self.shells = shells
        self.agent = agent
    }

    private enum Key: String, CodingKey { case shells, agent }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Key.self)
        shells = try c.decode([String].self, forKey: .shells)
        // A server from before an agent could be closed always had one.
        agent = try c.decodeIfPresent(Bool.self, forKey: .agent) ?? true
    }
}

struct CreatedReply: Decodable {
    var name: String
}
