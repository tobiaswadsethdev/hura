import CryptoKit
import Foundation

/// What went wrong talking to an `hurad`.
public enum ServerError: Error, LocalizedError, Equatable {
    /// The token was refused: revoked, or from before the server was reset.
    case unauthorized
    /// The server answered with a failure of its own.
    case failed(kind: String, message: String)
    case http(Int)
    case malformed(String)

    public var errorDescription: String? {
        switch self {
        case .unauthorized: "This server no longer accepts this phone. Pair it again with `hurad pair`."
        case let .failed(_, message): Plain.server(message)
        case let .http(status): Plain.status(status)
        // The detail is a decoder's, kept in the case for a debugger.
        case .malformed: "The server's answer couldn't be read. The app and the server may be different versions."
        }
    }
}

/// One request to an `hurad`: `POST /rpc` over TLS pinned to the server's
/// certificate, with the pairing token as a bearer token
/// (`docs/server.md`). Stateless, so it can be used from a notification action
/// with nothing else of the app's running.
public struct ServerClient: Sendable {
    public var record: ServerRecord

    public init(record: ServerRecord) {
        self.record = record
    }

    /// `GET /version`, which needs no token.
    public func hello() async throws -> Hello {
        let r = try await PinnedHTTP.request(host: record.host, port: record.port, pin: record.fingerprint,
                                             method: "GET", path: "/version")
        guard r.status == 200 else { throw ServerError.http(r.status) }
        do {
            return try JSONDecoder().decode(Hello.self, from: r.body)
        } catch {
            throw ServerError.malformed(error.localizedDescription)
        }
    }

    public func sessions() async throws -> [Session] {
        try await call(["op": .string("ls")], as: Sessions.self).sessions
    }

    public func poll(_ name: String) async throws -> Poll {
        try await call(["op": .string("poll"), "name": .string(name)], as: Poll.self)
    }

    /// Answers the permission request `id` in the session `name`. Refused
    /// once the request has been answered anywhere.
    public func answer(session name: String, ask id: String, allow: Bool) async throws {
        try await answer(session: name, ask: id, decision: ChatDecision(allow: allow))
    }

    // MARK: Projects and worktrees

    public func projects() async throws -> [Project] {
        try await call("projects", Nothing(), as: ProjectsReply.self).projects
    }

    /// Makes a project of a checkout on the server; answers with every project.
    public func newProject(path: String, repo: String, name: String?) async throws -> [Project] {
        struct Body: Encodable {
            var path: String
            var repo: String
            var name: String?
        }
        return try await call("new-project", Body(path: path, repo: repo, name: name), as: ProjectsReply.self).projects
    }

    /// Forgets a project. Its worktrees are left alone.
    public func forgetProject(_ name: String) async throws -> [Project] {
        try await call("forget-project", Named(name: name), as: ProjectsReply.self).projects
    }

    /// Puts the projects in this order, by name; answers with every project.
    public func reorderProjects(_ names: [String]) async throws -> [Project] {
        try await call("reorder-projects", Names(names: names), as: ProjectsReply.self).projects
    }

    /// The checkouts on the server's disk.
    public func repos() async throws -> Listing {
        try await call("repos", Nothing(), as: Listing.self)
    }

    /// Git facts about a checkout, measured against `branch` (nil: its own).
    public func inspect(path: String, branch: String?) async throws -> Picked {
        struct Body: Encodable {
            var path: String
            var branch: String?
        }
        return try await call("inspect", Body(path: path, branch: branch), as: Picked.self)
    }

    public func newOptions() async throws -> NewOptions {
        try await call("new-options", Nothing(), as: NewOptions.self)
    }

    /// Starts a session; answers with the name it got.
    /// A session from a pull request goes as `create-from-pull`, so a server
    /// from before pull requests refuses it rather than making a new branch
    /// with the pull request's name.
    public func create(_ session: NewSession) async throws -> String {
        try await call(session.pull == nil ? "create" : "create-from-pull", session, as: CreatedReply.self).name
    }

    /// Ends a session and deletes its sandbox; answers with what is left.
    public func destroy(_ name: String) async throws -> [Session] {
        try await call("destroy", Named(name: name), as: Sessions.self).sessions
    }

    /// Gives a session a new title; a blank one takes it away. Answers with
    /// the list.
    public func retitle(_ name: String, title: String) async throws -> [Session] {
        try await call("retitle", Retitle(name: name, title: title), as: Sessions.self).sessions
    }

    /// Puts one project's worktrees in this order, by name. Answers with the
    /// list.
    public func reorderSessions(_ names: [String]) async throws -> [Session] {
        try await call("reorder-sessions", Names(names: names), as: Sessions.self).sessions
    }

    /// Pins, settles or snoozes a worktree, or undoes it. Answers with the
    /// list.
    public func triage(_ name: String, _ change: Triage.Change) async throws -> [Session] {
        struct Body: Encodable { var name: String; var change: Triage.Change }
        return try await call("triage", Body(name: name, change: change), as: Sessions.self).sessions
    }

    /// Puts worktrees in one of their project's groups, by its id, or with
    /// nil in none. Answers with the list.
    public func setGroup(_ names: [String], to group: String?) async throws -> [Session] {
        struct Body: Encodable {
            var names: [String]
            var group: String?
            // Null rather than left out: none is what is being asked for.
            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(names, forKey: .names)
                try c.encode(group, forKey: .group)
            }
            enum CodingKeys: String, CodingKey { case names, group }
        }
        return try await call("set-group", Body(names: names, group: group), as: Sessions.self).sessions
    }

    /// Makes, renames or removes one of a project's groups. Answers with the
    /// projects.
    public func changeGroup(in project: String, _ change: WorktreeGroup.Change) async throws -> [Project] {
        struct Body: Encodable { var project: String; var change: WorktreeGroup.Change }
        return try await call("group", Body(project: project, change: change), as: ProjectsReply.self).projects
    }

    // MARK: Beside the agent

    /// A chat session's conversations.
    public func chats(_ name: String) async throws -> Chats {
        try await call("chats", Named(name: name), as: Chats.self)
    }

    /// Opens another conversation; `opened` names it.
    /// Another conversation. With `fork`, it starts from that one's context
    /// (a side chat), and with `at` as well only up to that assistant message
    /// (an earlier message edited). A server or host from before forks
    /// ignores both and opens a plain one.
    public func newChat(_ name: String, fork: String? = nil, at: String? = nil) async throws -> Chats {
        struct Body: Encodable {
            var name: String
            var fork: String?
            var at: String?
        }
        return try await call("new-chat", Body(name: name, fork: fork, at: at), as: Chats.self)
    }

    public func closeChat(_ name: String, conversation: String) async throws -> Chats {
        struct Body: Encodable {
            var name: String
            var conv: String
        }
        return try await call("close-chat", Body(name: name, conv: conversation), as: Chats.self)
    }

    /// The shells running in a session's sandbox, by tmux session name, and
    /// whether its agent is running beside them.
    public func shells(_ name: String) async throws -> Shells {
        try await call("shells", Named(name: name), as: Shells.self)
    }

    /// Another shell; with `run`, a command the server types into it once it
    /// is up (a project's script). An older server opens it and ignores `run`.
    public func newShell(_ name: String, run: String? = nil) async throws -> Shells {
        struct Body: Encodable {
            var name: String
            var run: String?
        }
        return try await call("new-shell", Body(name: name, run: run), as: Shells.self)
    }

    /// Paths in the working copy that match what is typed after `@`, best
    /// first: files, and directories ending in `/`.
    public func findFiles(_ name: String, query: String, limit: Int = 50) async throws -> FoundPaths {
        struct Body: Encodable { var name: String; var query: String; var limit: Int }
        return try await call("find-files", Body(name: name, query: query, limit: limit), as: FoundPaths.self)
    }

    /// The end of a file in the sandbox: a background command's output as it
    /// is written. At most 256 KiB.
    public func tailFile(_ name: String, path: String, bytes: Int = 64 * 1024) async throws -> TailText {
        struct Body: Encodable { var name: String; var path: String; var bytes: Int }
        return try await call("tail-file", Body(name: name, path: path, bytes: bytes), as: TailText.self)
    }

    /// Sets what a project's new worktrees start with. Answers with the
    /// projects.
    public func setProjectDefaults(_ project: String, _ defaults: ProjectDefaults) async throws -> [Project] {
        struct Body: Encodable { var name: String; var defaults: ProjectDefaults }
        return try await call("set-project-defaults", Body(name: project, defaults: defaults),
                              as: ProjectsReply.self).projects
    }

    /// Closes a shell, or the agent's own terminal when `tmux` is the
    /// session's, which stops the agent.
    public func killShell(_ name: String, tmux: String) async throws -> Shells {
        struct Body: Encodable {
            var name: String
            var tmux: String
        }
        return try await call("kill-shell", Body(name: name, tmux: tmux), as: Shells.self)
    }

    /// Starts an agent in a terminal session whose last one was closed.
    public func newAgent(_ name: String) async throws -> Shells {
        try await call("new-agent", Named(name: name), as: Shells.self)
    }

    /// Answers a permission request, question or plan in full.
    public func answer(session name: String, ask id: String, decision: ChatDecision) async throws {
        struct Body: Encodable {
            var name: String
            var id: String
            var decision: ChatDecision
        }
        _ = try await call("answer", Body(name: name, id: id, decision: decision), as: Told.self)
    }

    // MARK: The dock

    /// One directory of the working copy; "" is its root.
    public func files(_ name: String, path: String) async throws -> Dir {
        struct Body: Encodable { var name: String; var path: String }
        return try await call("files", Body(name: name, path: path), as: Dir.self)
    }

    public func file(_ name: String, path: String) async throws -> FileText {
        struct Body: Encodable { var name: String; var path: String }
        return try await call("file", Body(name: name, path: path), as: FileText.self)
    }

    /// An image a reply names, absolute anywhere in the sandbox or relative
    /// to the working copy. Refused for anything that is not an image.
    public func picture(_ name: String, path: String) async throws -> Picture {
        struct Body: Encodable { var name: String; var path: String }
        return try await call("picture", Body(name: name, path: path), as: Picture.self)
    }

    /// A file, whole, to keep: relative to the working copy, or absolute
    /// anywhere in the sandbox, which is where a screenshot lands.
    public func download(_ name: String, path: String) async throws -> Fetched {
        struct Body: Encodable { var name: String; var path: String }
        // Up to 32 MiB, over a phone's connection: longer than a question takes.
        return try await call("download", Body(name: name, path: path), as: Fetched.self, timeout: .seconds(180))
    }

    public func gitStatus(_ name: String) async throws -> GitAnswer {
        try await call("git-status", Named(name: name), as: GitAnswer.self)
    }

    public func git(_ name: String, _ action: GitOp) async throws -> GitAnswer {
        struct Body: Encodable { var name: String; var action: GitOp }
        return try await call("git", Body(name: name, action: action), as: GitAnswer.self)
    }

    public func gitDiff(_ name: String, path: String, against: Against) async throws -> FileDiff {
        struct Body: Encodable { var name: String; var path: String; var against: Against }
        return try await call("git-diff", Body(name: name, path: path, against: against), as: FileDiff.self)
    }

    public func comments(_ name: String) async throws -> [Comment] {
        try await call("comments", Named(name: name), as: CommentsReply.self).comments
    }

    public func comment(_ name: String, _ comment: NewComment) async throws -> [Comment] {
        struct Body: Encodable { var name: String; var comment: NewComment }
        return try await call("comment", Body(name: name, comment: comment), as: CommentsReply.self).comments
    }

    public func uncomment(_ name: String, id: Int64) async throws -> [Comment] {
        struct Body: Encodable { var name: String; var id: Int64 }
        return try await call("uncomment", Body(name: name, id: id), as: CommentsReply.self).comments
    }

    /// Sends the review to the agent as one message, and forgets it.
    public func sendComments(_ name: String) async throws -> String {
        try await call("send-comments", Named(name: name), as: Told.self).message
    }

    /// Sends what a pull request's reviewers said to the session's agent,
    /// leaving out what it has been sent before; the server remembers.
    /// Answers with the message, empty when there was nothing new.
    public func sendPullComments(_ name: String, key: String, remarks: [PullRemark]) async throws -> String {
        struct Body: Encodable { var name: String; var key: String; var remarks: [PullRemark] }
        return try await call("send-pull-comments", Body(name: name, key: key, remarks: remarks), as: Told.self).message
    }

    public func policy(_ name: String) async throws -> PolicyView {
        try await call("policy", Named(name: name), as: PolicyView.self)
    }

    /// The runtime's decisions, newest first.
    public func events(_ name: String) async throws -> [PolicyEvent] {
        try await call("events", Named(name: name), as: EventsReply.self).events
    }

    /// Opens an endpoint to the session; `everywhere` lists it for every new
    /// session too. Answers with the policy re-read.
    public func allow(_ name: String, endpoint: String, everywhere: Bool) async throws -> PolicyView {
        struct Body: Encodable { var name: String; var endpoint: String; var everywhere: Bool }
        return try await call("allow", Body(name: name, endpoint: endpoint, everywhere: everywhere), as: PolicyView.self)
    }

    /// Opens only these methods and paths of the endpoint.
    public func allowPaths(_ name: String, endpoint: String, routes: [PathRoute], everywhere: Bool) async throws -> PolicyView {
        struct Body: Encodable { var name: String; var endpoint: String; var routes: [PathRoute]; var everywhere: Bool }
        return try await call("allow-paths", Body(name: name, endpoint: endpoint, routes: routes, everywhere: everywhere),
                              as: PolicyView.self)
    }

    /// Denies an endpoint to the session, whatever opens it.
    public func block(_ name: String, endpoint: String, everywhere: Bool) async throws -> PolicyView {
        struct Body: Encodable { var name: String; var endpoint: String; var everywhere: Bool }
        return try await call("block", Body(name: name, endpoint: endpoint, everywhere: everywhere), as: PolicyView.self)
    }

    /// Has the runtime read each request to an endpoint, so a refused one
    /// turns up in the events by its path. Lets nothing through;
    /// `removeRule` with the id `watching` names stops it.
    public func watch(_ name: String, endpoint: String) async throws -> PolicyView {
        struct Body: Encodable { var name: String; var endpoint: String }
        return try await call("watch", Body(name: name, endpoint: endpoint), as: PolicyView.self)
    }

    /// Takes an endpoint off the lists new sessions start from.
    public func unlist(_ name: String, endpoint: String) async throws -> PolicyView {
        struct Body: Encodable { var name: String; var endpoint: String }
        return try await call("unlist", Body(name: name, endpoint: endpoint), as: PolicyView.self)
    }

    public func removeRule(_ name: String, id: String) async throws -> PolicyView {
        struct Body: Encodable { var name: String; var id: String }
        return try await call("remove-rule", Body(name: name, id: id), as: PolicyView.self)
    }

    public func configurePush(relayURL: String, pushToken: String, pushKey: String?,
                              prefs: [String: Bool]?) async throws -> PushStatus {
        var body: [String: RequestJSON] = [
            "op": .string("push-configure"),
            "relay_url": .string(relayURL),
            "push_token": .string(pushToken),
            "server_id": .string(record.serverID),
        ]
        if let pushKey { body["push_key"] = .string(pushKey) }
        if let prefs { body["prefs"] = .object(prefs.mapValues(RequestJSON.bool)) }
        return try await call(body, as: PushView.self).status
    }

    public func pushStatus() async throws -> PushStatus {
        try await call(["op": .string("push-status")], as: PushView.self).status
    }

    public func removePush() async throws {
        _ = try await call(["op": .string("push-remove")], as: PushView.self)
    }

    /// What `hurad` answers: `{"ok": {"reply": …}}` or `{"error": {"kind", "message"}}`.
    private struct Envelope<T: Decodable>: Decodable {
        var ok: T?
        var error: Failure?
        struct Failure: Decodable {
            var kind: String
            var message: String
        }
    }

    func call<T: Decodable>(_ request: [String: RequestJSON], as: T.Type) async throws -> T {
        try await post(JSONEncoder().encode(request), as: T.self)
    }

    /// `op` with the fields of `body` beside it.
    func call<B: Encodable, T: Decodable>(_ op: String, _ body: B, as: T.Type,
                                          timeout: Duration = .seconds(30)) async throws -> T {
        try await post(JSONEncoder().encode(Op(op: op, body: body)), as: T.self, timeout: timeout)
    }

    private func post<T: Decodable>(_ body: Data, as: T.Type, timeout: Duration = .seconds(30)) async throws -> T {
        let r = try await PinnedHTTP.request(
            host: record.host, port: record.port, pin: record.fingerprint, method: "POST", path: "/rpc",
            headers: [("Authorization", "Bearer \(record.token)"), ("Content-Type", "application/json")],
            body: body, timeout: timeout)
        if r.status == 401 { throw ServerError.unauthorized }
        guard r.status == 200 else { throw ServerError.http(r.status) }
        let envelope: Envelope<T>
        do {
            envelope = try JSONDecoder().decode(Envelope<T>.self, from: r.body)
        } catch {
            throw ServerError.malformed(error.localizedDescription)
        }
        if let f = envelope.error { throw ServerError.failed(kind: f.kind, message: f.message) }
        guard let ok = envelope.ok else { throw ServerError.malformed("neither ok nor error") }
        return ok
    }
}

/// A JSON value, for request bodies.
enum RequestJSON: Encodable, Sendable {
    case string(String)
    case number(Int)
    case bool(Bool)
    case object([String: RequestJSON])

    func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case let .string(s): try c.encode(s)
        case let .number(n): try c.encode(n)
        case let .bool(b): try c.encode(b)
        case let .object(o): try c.encode(o)
        }
    }
}

public struct Hello: Decodable, Equatable, Sendable {
    public var server: String
    public var `protocol`: Int
    public var version: String
}

/// A session as `hurad` lists it; only the fields the app shows.
public struct Session: Decodable, Equatable, Identifiable, Sendable {
    /// The slug everything about it is keyed by.
    public var name: String
    /// What it is called where a person reads it; nil shows the name.
    public var title: String?
    /// Where it goes among its project's worktrees, lower first; nil for one
    /// nobody has placed. See `Server.byPlace`.
    public var rank: Int?
    /// Pinned, settled or snoozed; empty from a server too old to keep it.
    public var triage: Triage
    /// The group of its project's it is in, by id. One that is not among its
    /// project's groups counts for nothing: see `Server.group(of:)`.
    public var group: String?
    /// When the server put it to sleep: a settled worktree whose agent had
    /// stopped, its sandbox stopped or its processes ended. Opening its
    /// terminal or its chat wakes it, and so does unsettling it.
    public var hibernated: Date?
    /// `creating`, `seeding`, `ready`, `running`, `waiting`, `idle`, `failed`
    /// or `dead`.
    public var state: String
    public var workBranch: String
    public var task: String
    /// `terminal` or `chat`. Only a chat session's requests can be answered
    /// from here.
    public var interface: String
    /// The project it belongs to; nil for one made outside a project.
    public var project: String?
    /// Clone URL.
    public var repo: String
    public var baseBranch: String?
    /// Epoch seconds.
    public var createdAt: Int64
    /// Why it failed, in the words of whatever refused it.
    public var failure: String?
    public var toolchains: [String]
    public var providers: [String]
    /// The Claude credential it runs on (`claude:work`), decided when it was
    /// made; nil for a worktree and one from before it was kept.
    public var account: String?
    public var policy: String?
    public var sandbox: String
    /// `claude`, say.
    public var agent: String
    /// Skills copied in when it was made, by name.
    public var skills: [String]
    /// MCP servers it was given, by name.
    public var mcp: [String]
    /// What it was started from, if anything.
    public var ticket: TicketOrigin?
    public var pull: PullOrigin?
    /// `sandbox`, or `worktree` for one running on the server itself with
    /// the server's own rights: no policy, no events.
    public var backend: String
    /// A worktree session's directory on the server.
    public var workdir: String?
    /// The tmux session its agent runs in: what closing the agent closes.
    public var tmux: String

    public var id: String { name }
    /// What to call it in a list: the title, or the name when it has none.
    public var label: String { title ?? name }
    public var isWorktree: Bool { backend == "worktree" }
    public var isChat: Bool { interface == "chat" }
    /// A session with no repository: a conversation, with no code behind it,
    /// in a sandbox whose working copy starts empty.
    public var isChatOnly: Bool { repo.trimmingCharacters(in: .whitespaces).isEmpty }
    public var isLive: Bool { !["creating", "seeding", "failed", "dead"].contains(state) }

    enum CodingKeys: String, CodingKey {
        case name, title, rank, triage, group, hibernated, state, task, interface, project, repo, failure, toolchains, providers, account, policy, sandbox, agent, skills, mcp,
             ticket, pull, backend, workdir, tmux
        case workBranch = "work_branch"
        case baseBranch = "base_branch"
        case createdAt = "created_at"
    }

    public init(name: String, state: String, workBranch: String = "", task: String = "", interface: String = "terminal",
                project: String? = nil, repo: String = "", baseBranch: String? = nil, createdAt: Int64 = 0,
                failure: String? = nil, toolchains: [String] = [], providers: [String] = [], policy: String? = nil,
                sandbox: String = "", backend: String = "sandbox", workdir: String? = nil, title: String? = nil,
                tmux: String = "agent", rank: Int? = nil, triage: Triage = Triage(), group: String? = nil,
                hibernated: Date? = nil, account: String? = nil) {
        self.account = account
        self.title = title
        self.rank = rank
        self.triage = triage
        self.group = group
        self.hibernated = hibernated
        self.backend = backend
        self.workdir = workdir
        self.tmux = tmux
        self.name = name
        self.state = state
        self.workBranch = workBranch
        self.task = task
        self.interface = interface
        self.project = project
        self.repo = repo
        self.baseBranch = baseBranch
        self.createdAt = createdAt
        self.failure = failure
        self.toolchains = toolchains
        self.providers = providers
        self.policy = policy
        self.sandbox = sandbox
        agent = "claude"
        skills = []
        mcp = []
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        title = try c.decodeIfPresent(String.self, forKey: .title)
        rank = try c.decodeIfPresent(Int.self, forKey: .rank)
        // Left out when empty, and by a server from before it kept them.
        triage = try c.decodeIfPresent(Triage.self, forKey: .triage) ?? Triage()
        group = try c.decodeIfPresent(String.self, forKey: .group)
        hibernated = try c.decodeIfPresent(Double.self, forKey: .hibernated).map(Date.init(timeIntervalSince1970:))
        state = try c.decode(String.self, forKey: .state)
        workBranch = try c.decodeIfPresent(String.self, forKey: .workBranch) ?? ""
        task = try c.decodeIfPresent(String.self, forKey: .task) ?? ""
        interface = try c.decodeIfPresent(String.self, forKey: .interface) ?? "terminal"
        project = try c.decodeIfPresent(String.self, forKey: .project)
        repo = try c.decodeIfPresent(String.self, forKey: .repo) ?? ""
        baseBranch = try c.decodeIfPresent(String.self, forKey: .baseBranch)
        createdAt = try c.decodeIfPresent(Int64.self, forKey: .createdAt) ?? 0
        failure = try c.decodeIfPresent(String.self, forKey: .failure)
        toolchains = try c.decodeIfPresent([String].self, forKey: .toolchains) ?? []
        providers = try c.decodeIfPresent([String].self, forKey: .providers) ?? []
        account = try c.decodeIfPresent(String.self, forKey: .account)
        policy = try c.decodeIfPresent(String.self, forKey: .policy)
        sandbox = try c.decodeIfPresent(String.self, forKey: .sandbox) ?? ""
        backend = try c.decodeIfPresent(String.self, forKey: .backend) ?? "sandbox"
        workdir = try c.decodeIfPresent(String.self, forKey: .workdir)
        tmux = try c.decodeIfPresent(String.self, forKey: .tmux) ?? "agent"
        agent = try c.decodeIfPresent(String.self, forKey: .agent) ?? "claude"
        struct Named: Decodable { var name: String }
        skills = (try c.decodeIfPresent([Named].self, forKey: .skills) ?? []).map(\.name)
        mcp = (try c.decodeIfPresent([Named].self, forKey: .mcp) ?? []).map(\.name)
        ticket = try? c.decodeIfPresent(TicketOrigin.self, forKey: .ticket)
        pull = try? c.decodeIfPresent(PullOrigin.self, forKey: .pull)
    }
}

struct Sessions: Decodable {
    var sessions: [Session]
}

/// What the agent is doing, from a session's poll.
public struct AgentReport: Decodable, Equatable, Sendable {
    /// `running`, `waiting` or `idle`.
    public var state: String
    /// The tool, or Claude Code's own sentence, while it waits.
    public var detail: String?
    /// The id of the request it waits on: chat sessions only.
    public var ask: String?
    /// What that request asks, in one line: `Bash: npm test`.
    public var prompt: String?

    public init(state: String, detail: String? = nil, ask: String? = nil, prompt: String? = nil) {
        self.state = state
        self.detail = detail
        self.ask = ask
        self.prompt = prompt
    }
}

public struct Poll: Decodable, Equatable, Sendable {
    public var status: AgentReport?
    /// What the session has spent, once its agent has reported.
    public var usage: Usage?
    public var stat: DiffStat?
    /// What the sandbox listens on.
    public var ports: [Listening]?

    public struct Listening: Decodable, Equatable, Sendable {
        public var port: Int
        /// `v4` or `v6`.
        public var host: String
    }
}

struct Names: Encodable {
    let names: [String]
}

struct Retitle: Encodable {
    let name: String
    let title: String
}

struct Told: Decodable {
    var message: String
}

/// `PushView`, as `hurad` answers every push request.
struct PushView: Decodable {
    var configured: Bool
    var label: String
    var prefs: [String: Bool]
    var encrypted: Bool
    var broken: String?
    var lastError: String?
    var queued: Int
    var relayURL: String?

    enum CodingKeys: String, CodingKey {
        case configured, label, prefs, encrypted, broken, queued
        case lastError = "last_error"
        case relayURL = "relay_url"
    }

    var status: PushStatus {
        PushStatus(configured: configured, label: label.isEmpty ? nil : label, prefs: prefs, broken: broken,
                   lastError: lastError, encrypted: encrypted, queued: queued,
                   relayURL: relayURL.flatMap { $0.isEmpty ? nil : $0 })
    }
}
