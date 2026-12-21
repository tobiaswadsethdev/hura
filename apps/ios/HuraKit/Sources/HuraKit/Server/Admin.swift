import Foundation

// What a server holds on its sessions' behalf, and its editable defaults:
// the desktop window's integrations and settings screens.

/// One MCP server as the integrations screen shows it.
public struct McpStatus: Decodable, Equatable, Identifiable, Sendable {
    public var name: String
    /// The URL the agent is given.
    public var url: String
    /// Whether `hurad` runs it in a container of its own.
    public var managed: Bool
    public var image: String?
    /// `running`, `detached`, `crashing`, `stopped`, `absent` or `unknown`.
    public var state: String
    public var container: String?
    /// The secrets it asks for, and whether each is stored.
    public var secrets: [NamedSecret]
    /// What is wrong, written for a person.
    public var problem: String?
    /// The container's last words, when it isn't running.
    public var log: String?

    public var id: String { name }
}

/// A secret's name, and whether there is a value behind it. A value is never
/// read back.
public struct NamedSecret: Decodable, Equatable, Identifiable, Sendable {
    public var name: String
    public var set: Bool
    /// The MCP servers whose entry names it.
    public var usedBy: [String]

    public var id: String { name }

    enum CodingKeys: String, CodingKey {
        case name, set
        case usedBy = "used_by"
    }
}

/// A skill in the server's library.
public struct StoredSkill: Decodable, Equatable, Identifiable, Sendable {
    public var name: String
    /// Where it came from on the machine that uploaded it.
    public var origin: String
    public var uploadedAt: Int64

    public var id: String { name }

    enum CodingKeys: String, CodingKey {
        case name, origin
        case uploadedAt = "uploaded_at"
    }
}

public struct Integrations: Decodable, Equatable, Sendable {
    public var mcp: [McpStatus]
    public var secrets: [NamedSecret]
    public var skills: [StoredSkill]
    /// Skills the server's config file names, which aren't in the library.
    public var configuredSkills: [String]

    enum CodingKeys: String, CodingKey {
        case mcp, secrets, skills
        case configuredSkills = "configured_skills"
    }
}

/// The editable defaults in the server's config file. nil is the built-in
/// default, and is written as a missing key.
public struct ServerSettings: Codable, Equatable, Sendable {
    public var branchPrefix: String?
    public var base: String?
    public var policy: String?
    /// nil lets each repository guess; a list replaces the guess.
    public var providers: [String]?
    public var autoUpdate: Bool?
    /// `chat` or `terminal`.
    public var interface: String?
    /// How a session given no name is named: `ai` or `rules`.
    public var names: String?
    /// How many sessions the server's queue lets run at once; nil for its
    /// default. Sent back as it came, so saving from a build that shows it
    /// does not take it out of the file.
    public var queueLimit: Int?

    public init(branchPrefix: String? = nil, base: String? = nil, policy: String? = nil, providers: [String]? = nil,
                autoUpdate: Bool? = nil, interface: String? = nil, names: String? = nil, queueLimit: Int? = nil) {
        self.names = names
        self.queueLimit = queueLimit
        self.branchPrefix = branchPrefix
        self.base = base
        self.policy = policy
        self.providers = providers
        self.autoUpdate = autoUpdate
        self.interface = interface
    }

    enum CodingKeys: String, CodingKey {
        case base, policy, providers, interface, names
        case branchPrefix = "branch_prefix"
        case autoUpdate = "auto_update"
        case queueLimit = "queue_limit"
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(branchPrefix, forKey: .branchPrefix)
        try c.encode(base, forKey: .base)
        try c.encode(policy, forKey: .policy)
        try c.encode(providers, forKey: .providers)
        try c.encode(autoUpdate, forKey: .autoUpdate)
        try c.encode(interface, forKey: .interface)
        try c.encode(names, forKey: .names)
        try c.encode(queueLimit, forKey: .queueLimit)
    }
}

/// One account the server is signed in to for an agent.
public struct AgentAccount: Decodable, Equatable, Sendable {
    /// What it was called: `work`.
    public var label: String
    /// The credential it is offered as: `claude:work`.
    public var name: String
    /// The one a session given none of the agent's credentials gets.
    public var isDefault: Bool

    enum CodingKeys: String, CodingKey {
        case label, name
        case isDefault = "default"
    }
}

/// A sign-in under way. Claude's waits on the code its link's page shows,
/// sent back with `finish`; Codex's goes the other way, `code` being what to
/// type on the link's page, and `finish` asks whether that has happened.
public struct PendingSignIn: Decodable, Equatable, Sendable {
    /// The account it signs in.
    public var label: String
    public var link: String
    /// The one-time code to enter on the link's page, for a sign-in that
    /// shows one. nil for Claude's, and from a server from before Codex.
    public var code: String?
}

/// The accounts the server has for an agent, and how a client can add one.
/// The tokens never leave the server.
public struct AgentAuth: Decodable, Equatable, Sendable {
    /// As a session names it: `claude` or `codex`.
    public var agent: String
    /// By label; one of them is the default whenever there are any.
    public var accounts: [AgentAccount]
    public var pending: PendingSignIn?
    /// Whether the agent's command (`claude`, `codex`) is on the server to
    /// sign in with. Without it Claude's token can still be pasted.
    public var canSignIn: Bool

    enum CodingKeys: String, CodingKey {
        case agent, accounts, pending
        case canSignIn = "can_sign_in"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        agent = try c.decode(String.self, forKey: .agent)
        accounts = try c.decodeIfPresent([AgentAccount].self, forKey: .accounts) ?? []
        pending = try c.decodeIfPresent(PendingSignIn.self, forKey: .pending)
        canSignIn = try c.decodeIfPresent(Bool.self, forKey: .canSignIn) ?? false
    }
}

/// What to ask of an agent's accounts.
public enum AgentAuthOp: Sendable, Equatable {
    /// Start signing in the account `label`, new or not; the answer's
    /// `pending` has the link to open.
    case begin(label: String)
    /// The code the sign-in page showed; empty for Codex's, whose page took
    /// the code instead, to wait for that to have happened.
    case finish(code: String)
    case cancel
    /// A token made with `claude setup-token` elsewhere.
    case token(label: String, token: String)
    case signOut(label: String)
    case makeDefault(label: String)

    /// What it is called on the wire.
    public var name: String {
        switch self {
        case .begin: "begin"
        case .finish: "finish"
        case .cancel: "cancel"
        case .token: "token"
        case .signOut: "sign-out"
        case .makeDefault: "make-default"
        }
    }
}

extension AgentAuthOp: Encodable {
    enum CodingKeys: String, CodingKey { case `do`, code, label, token }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(name, forKey: .do)
        switch self {
        case .begin(let label), .signOut(let label), .makeDefault(let label):
            try c.encode(label, forKey: .label)
        case .finish(let code):
            try c.encode(code, forKey: .code)
        case .token(let label, let token):
            try c.encode(label, forKey: .label)
            try c.encode(token, forKey: .token)
        case .cancel:
            break
        }
    }
}

public struct SettingsView: Decodable, Equatable, Sendable {
    /// The config file, on the server.
    public var path: String
    /// Whether that file exists yet.
    public var present: Bool
    public var settings: ServerSettings
    public var defaultBranchPrefix: String
    /// Whether the server is signed in for each agent.
    public var agents: [AgentAuth]

    enum CodingKeys: String, CodingKey {
        case path, present, settings, agents
        case defaultBranchPrefix = "default_branch_prefix"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decode(String.self, forKey: .path)
        present = try c.decode(Bool.self, forKey: .present)
        settings = try c.decode(ServerSettings.self, forKey: .settings)
        defaultBranchPrefix = try c.decode(String.self, forKey: .defaultBranchPrefix)
        // A server from before sign-ins has none to offer.
        agents = try c.decodeIfPresent([AgentAuth].self, forKey: .agents) ?? []
    }
}

extension ServerClient {
    public func integrations() async throws -> Integrations {
        try await call("integrations", Nothing(), as: Integrations.self)
    }

    /// Starts, restarts or stops a managed MCP server: `start`, `restart` or
    /// `stop`.
    public func mcp(_ name: String, action: String) async throws -> Integrations {
        struct Body: Encodable { var name: String; var action: String }
        return try await call("mcp", Body(name: name, action: action), as: Integrations.self)
    }

    /// Stores a secret, or forgets it when `value` is nil.
    public func secret(_ name: String, value: String?) async throws -> Integrations {
        struct Body: Encodable {
            var name: String
            var value: String?
            enum CodingKeys: String, CodingKey { case name, value }
            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(name, forKey: .name)
                try c.encode(value, forKey: .value)
            }
        }
        return try await call("secret", Body(name: name, value: value), as: Integrations.self)
    }

    /// Drops a skill from the server's library.
    public func forgetSkill(_ name: String) async throws -> Integrations {
        try await call("forget-skill", Named(name: name), as: Integrations.self)
    }

    public func settings() async throws -> SettingsView {
        try await call("settings", Nothing(), as: SettingsView.self)
    }

    /// Writes the defaults back; answers with the file re-read.
    public func setSettings(_ settings: ServerSettings) async throws -> SettingsView {
        try await call("set-settings", settings, as: SettingsView.self)
    }

    /// Signs the server in for an agent, or out; answers with the settings,
    /// whose `agents` say where it got to. The server runs the sign-in, which
    /// can take it twenty seconds to answer, so this waits longer than most.
    public func agentAuth(_ agent: String, _ action: AgentAuthOp) async throws -> SettingsView {
        struct Body: Encodable { var agent: String; var action: AgentAuthOp }
        return try await call("agent-auth", Body(agent: agent, action: action), as: SettingsView.self,
                              timeout: .seconds(45))
    }
}

// MARK: Updating the server

/// The server's own version against the published ones.
public struct ServerUpdate: Decodable, Equatable, Sendable {
    /// The `hurad` that answered.
    public var running: String
    /// The newest release; nil when github couldn't be asked, which is never
    /// "up to date": `error` says why.
    public var latest: String?
    /// Whether `latest` is newer than `running`, said by the server.
    public var newer: Bool
    /// A newer release downloaded and waiting for the next start.
    public var staged: String?
    public var error: String?
}

private struct Restarting: Decodable { var version: String }

extension ServerClient {
    /// The running, newest and staged versions. Asks github, so it is made
    /// when somebody looks rather than on a timer.
    public func updateStatus() async throws -> ServerUpdate {
        try await call("update-status", Nothing(), as: ServerUpdate.self)
    }

    /// Has the server download the newest release and stage it for its next
    /// start. Installs nothing; `restart` applies it.
    public func update() async throws -> ServerUpdate {
        try await call("update", Nothing(), as: ServerUpdate.self, timeout: .seconds(120))
    }

    /// Restarts the server and waits for it to answer again; answers with the
    /// version it came back as.
    ///
    /// The old server goes on answering for a moment after saying it is
    /// restarting, so the first look waits past that rather than mistaking
    /// the old one for the new.
    public func restart() async throws -> String {
        let expected = try await call("restart", Nothing(), as: Restarting.self).version
        try await Task.sleep(for: .milliseconds(1500))
        let deadline = ContinuousClock.now + .seconds(60)
        while true {
            do {
                return try await hello().version
            } catch {
                if ContinuousClock.now >= deadline {
                    throw ServerError.failed(kind: "failed", message:
                        "The server said it would come back as \(expected), and hasn't answered for a minute.")
                }
                try await Task.sleep(for: .milliseconds(500))
            }
        }
    }
}
