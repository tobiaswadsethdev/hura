import Foundation

// What is true about a worktree beside its tabs: its files, its git, the
// review, and the network policy with the decisions it made. The desktop
// window's dock (`apps/desktop/src/Dock.tsx`); each type mirrors one in
// hura-core.

// MARK: Files

/// One directory of the working copy, read on demand.
public struct Dir: Decodable, Equatable, Sendable {
    public var path: String
    public var entries: [Entry]

    public struct Entry: Decodable, Equatable, Hashable, Sendable {
        public var name: String
        public var dir: Bool
    }
}

/// A file of the working copy, read-only: the agent owns it.
public struct FileText: Decodable, Equatable, Sendable {
    public var path: String
    public var text: String
    public var bytes: Int
    /// Only the first part was read.
    public var truncated: Bool
    public var binary: Bool
    /// The whole file, when it is an image the server can tell by its bytes.
    /// Absent from an older server.
    public var image: Picture?
}

/// A file, whole, out of the sandbox to keep on the phone: a screenshot the
/// agent took, a report it wrote -- or a folder of them, as a zip the server
/// made (`files::Fetched`).
public struct Fetched: Decodable, Equatable, Sendable {
    /// The file's own name.
    public var name: String
    public var bytes: Int
    /// Base64.
    public var data: String

    /// Written to a folder of its own under `dir`, under its own name, for a
    /// share sheet to hand on: the name is what Files and AirDrop show, so it
    /// cannot be a temporary one.
    public func save(in dir: URL) throws -> URL {
        guard let raw = Data(base64Encoded: data) else { throw ServerError.malformed("the file came back malformed") }
        let folder = dir.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appendingPathComponent(name.isEmpty ? "download" : name)
        try raw.write(to: url)
        return url
    }

    /// The absolute paths to files in some text, in the order they first
    /// appear, as the desktop's `pathsIn` finds them: what an agent names when
    /// it says where it put something. A file is told by an extension:
    /// `/usr/bin` named in passing in a command's output is not one to save.
    public static func paths(in text: String) -> [String] {
        let pattern = #"(?:^|[\s"'`(=:\[])((?:/[\w.@+~-]+)+\.[A-Za-z0-9]{1,8})(?=\.?(?:$|[\s"'`),;:\]]))"#
        guard let re = try? NSRegularExpression(pattern: pattern, options: [.anchorsMatchLines]) else { return [] }
        let ns = text as NSString
        var found: [String] = []
        for m in re.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
            let p = ns.substring(with: m.range(at: 1))
            if !p.contains("/.."), !found.contains(p) { found.append(p) }
            if found.count == 8 { break }
        }
        return found
    }

    /// Whether some code is nothing but an absolute path, a file's or a
    /// folder's: looser than `paths(in:)`, since it is asked only of what the
    /// agent set apart as code, which is where it names the folder it used.
    public static func isPath(_ text: String) -> Bool {
        text.range(of: #"^(/[\w.@+~-]+)+/?$"#, options: .regularExpression) != nil && !text.contains("/..")
    }
}

/// An image, whole: a file of the working copy, or one a tool answered with.
/// Or, in a conversation's replay, one whose bytes the host held back until
/// it is drawn: `held` says where to ask for them, and `data` is empty.
public struct Picture: Codable, Equatable, Hashable, Sendable {
    /// `image/png` and the like.
    public var mime: String
    /// Base64.
    public var data: String
    public var held: HeldPicture?

    public init(mime: String, data: String) {
        self.mime = mime
        self.data = data
    }

    public init(mime: String, held: HeldPicture) {
        self.mime = mime
        data = ""
        self.held = held
    }

    public var bytes: Data? { Data(base64Encoded: data) }

    /// Where the working copy is in the sandbox.
    static let repo = "/sandbox/repo/"

    /// The sandbox path an image in a reply names -- relative to the working
    /// copy, or absolute, since an agent renders a mockup into `/tmp` as often
    /// as into the repository -- or nil for one that is not a file: a URL of
    /// any scheme. Nothing is loaded from the network on an agent's say-so, as
    /// on the desktop.
    public static func sandboxPath(_ src: String) -> String? {
        if src.range(of: "^[A-Za-z][A-Za-z0-9+.-]*:", options: .regularExpression) != nil { return nil }
        var path = src
        if path.hasPrefix(repo) { path.removeFirst(repo.count) } else if path.hasPrefix("./") { path.removeFirst(2) }
        path = path.removingPercentEncoding ?? path
        return path.isEmpty || path == "/" ? nil : path
    }
}

// MARK: Git

public struct ChangedFile: Decodable, Equatable, Hashable, Sendable {
    public var path: String
    /// `added`, `modified`, `deleted`, `renamed`, `untracked` or `conflicted`.
    public var change: String

    public init(path: String, change: String) {
        self.path = path
        self.change = change
    }
}

public struct GitStatus: Decodable, Equatable, Sendable {
    public var branch: String
    public var upstream: String?
    public var ahead: Int
    public var behind: Int
    public var staged: [ChangedFile]
    public var unstaged: [ChangedFile]
}

/// What git said, and the status re-read after it: the agent is editing while
/// this runs, so the status after a stage isn't the one before it plus one.
public struct GitAnswer: Decodable, Equatable, Sendable {
    public var said: String
    public var status: GitStatus
}

/// One thing to do to the working copy or the remote (`GitOp`).
public enum GitOp: Encodable, Equatable, Sendable {
    case stage(String)
    case unstage(String)
    case discard(String)
    case commit(String)
    case push
    case pull
    case fetch

    private enum Key: String, CodingKey { case `do`, path, message }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case let .stage(p): try c.encode("stage", forKey: .do); try c.encode(p, forKey: .path)
        case let .unstage(p): try c.encode("unstage", forKey: .do); try c.encode(p, forKey: .path)
        case let .discard(p): try c.encode("discard", forKey: .do); try c.encode(p, forKey: .path)
        case let .commit(m): try c.encode("commit", forKey: .do); try c.encode(m, forKey: .message)
        case .push: try c.encode("push", forKey: .do)
        case .pull: try c.encode("pull", forKey: .do)
        case .fetch: try c.encode("fetch", forKey: .do)
        }
    }
}

/// Which two sides of a file a diff compares.
public enum Against: String, Codable, Sendable {
    /// The index against HEAD.
    case staged
    /// The working copy against the index.
    case worktree
    /// The working copy against the branch it started from.
    case base
}

/// Both sides of one file's diff.
public struct FileDiff: Decodable, Equatable, Sendable {
    public var path: String
    public var original: String
    public var modified: String
    public var originalLabel: String
    public var modifiedLabel: String
    public var binary: Bool

    enum CodingKeys: String, CodingKey {
        case path, original, modified, binary
        case originalLabel = "original_label"
        case modifiedLabel = "modified_label"
    }
}

// MARK: Review

/// A remark on one line, kept on the server until it is sent to the agent.
public struct Comment: Decodable, Equatable, Identifiable, Sendable {
    public var id: Int64
    public var file: String
    public var line: Int
    /// The line as it read when the remark was made.
    public var excerpt: String
    public var body: String
    public var at: Int64
}

public struct NewComment: Encodable, Equatable, Sendable {
    public var file: String
    public var line: Int
    public var excerpt: String
    public var body: String

    public init(file: String, line: Int, excerpt: String, body: String) {
        self.file = file
        self.line = line
        self.excerpt = excerpt
        self.body = body
    }
}

// MARK: Policy

/// A method and a path on an endpoint (`Route` in hura-core).
public struct PathRoute: Codable, Equatable, Hashable, Sendable {
    public var method: String
    public var path: String

    public init(method: String, path: String) {
        self.method = method
        self.path = path
    }
}

/// One rule on the sandbox.
public struct PolicyRule: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var allow: Bool
    public var hosts: [String]
    /// Empty for every method, which is the whole host.
    public var methods: [String]
    public var path: String?
    /// From the runtime's own policy, for every sandbox: not changed here.
    public var global: Bool
}

public struct Listed: Decodable, Equatable, Sendable {
    public var endpoint: String
    /// Whether this session has it.
    public var inPolicy: Bool

    enum CodingKeys: String, CodingKey {
        case endpoint
        case inPolicy = "in_policy"
    }
}

public struct ListedRoutes: Decodable, Equatable, Sendable {
    public var endpoint: String
    public var routes: [PathRoute]
    public var inPolicy: Bool

    enum CodingKeys: String, CodingKey {
        case endpoint, routes
        case inPolicy = "in_policy"
    }
}

/// What every new session starts from.
public struct PolicyLists: Decodable, Equatable, Sendable {
    public var allow: [Listed]
    public var routes: [ListedRoutes]
    public var block: [Listed]
}

/// A session's network policy (`View` in hura-core's policy module).
public struct PolicyView: Decodable, Equatable, Sendable {
    public var template: String?
    public var rules: [PolicyRule]
    /// Hosts whose requests the runtime reads one by one, so a refused one is
    /// named by its path. None from a server older than this.
    public var watching: [Watching]?
    public var lists: PolicyLists?
}

/// A host read request by request: an allow that lets nothing through, whose
/// rule removing stops it.
public struct Watching: Decodable, Equatable, Hashable, Sendable {
    public var id: String
    public var host: String
}

// MARK: Events

/// One decision the sandbox runtime made.
public struct PolicyEvent: Decodable, Equatable, Hashable, Sendable {
    /// Epoch seconds.
    public var at: Int64
    public var count: Int64
    public var last: Int64
    /// `NET:OPEN`, `HTTP:POST`, …
    public var `class`: String
    /// `Info`, `Medium`, `High`, `Critical` or `Other`.
    public var severity: String
    /// `Allowed`, `Denied` or `Neutral`.
    public var verdict: String
    public var subject: String
    public var policy: String?
    public var reason: String?

    enum CodingKeys: String, CodingKey {
        case at, count, last, `class`, severity, verdict, subject, policy, reason
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        at = try c.decode(Int64.self, forKey: .at)
        count = try c.decodeIfPresent(Int64.self, forKey: .count) ?? 1
        last = try c.decodeIfPresent(Int64.self, forKey: .last) ?? 0
        `class` = try c.decode(String.self, forKey: .class)
        severity = try c.decode(String.self, forKey: .severity)
        verdict = try c.decode(String.self, forKey: .verdict)
        subject = try c.decode(String.self, forKey: .subject)
        policy = try c.decodeIfPresent(String.self, forKey: .policy)
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
    }

    public init(at: Int64, subject: String, verdict: String = "Denied", class: String = "NET:OPEN",
                reason: String? = nil, count: Int64 = 1) {
        self.at = at
        self.count = count
        last = at
        self.class = `class`
        severity = "Info"
        self.verdict = verdict
        self.subject = subject
        policy = nil
        self.reason = reason
    }

    /// The endpoint this was about, when it was about one: what makes the
    /// feed actionable, since an allow and a block both take one. Read the way
    /// `Event::target` in hura-core reads it, and as strictly: prose must
    /// never become a policy change.
    public var endpoint: String? {
        let s = subject.trimmingCharacters(in: .whitespaces)
        // `/usr/bin/curl(79) -> pastebin.com:443`, and with a request after
        // the arrow.
        if let arrow = s.range(of: " -> ") {
            let right = String(s[arrow.upperBound...])
            return endpoint(of: Self.request(right) ?? right)
        }
        // `GET httpbin.org:443/ip`
        if let authority = Self.request(s) { return endpoint(of: authority) }
        return Self.hostPort(s)
    }

    /// `host:port` from an authority, or from the reason when the authority
    /// left the port out and the reason names the same host.
    private func endpoint(of authority: String) -> String? {
        if let e = Self.hostPort(authority) { return e }
        guard let words = reason?.split(whereSeparator: \.isWhitespace),
              let i = words.firstIndex(of: "endpoint"), i + 1 < words.count,
              let e = Self.hostPort(String(words[i + 1])),
              let colon = e.lastIndex(of: ":"), e[..<colon] == authority
        else { return nil }
        return e
    }

    /// The authority of `GET host:443/path`: exactly two words, an uppercase
    /// method first. Anything else is prose.
    static func request(_ s: String) -> String? {
        let words = s.split(whereSeparator: \.isWhitespace)
        guard words.count == 2, words[0].allSatisfy({ $0.isASCII && $0.isUppercase }) else { return nil }
        return String(words[1].split(separator: "/", omittingEmptySubsequences: false).first ?? words[1])
    }

    static func hostPort(_ s: String) -> String? {
        let t = s.trimmingCharacters(in: .whitespaces)
        guard let colon = t.lastIndex(of: ":") else { return nil }
        let host = t[..<colon]
        guard !host.isEmpty, host.contains("."),
              host.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "-") }),
              let port = UInt16(t[t.index(after: colon)...]), port != 0
        else { return nil }
        return "\(host):\(port)"
    }

    /// The request a denial was about, `POST /o/r.git/git-receive-pack`, for
    /// offering to allow just that path.
    public var request: PathRoute? {
        let tail = subject.range(of: " -> ").map { String(subject[$0.upperBound...]) } ?? subject
        let words = tail.split(whereSeparator: \.isWhitespace)
        guard words.count == 2, words[0].allSatisfy({ $0.isASCII && $0.isUppercase }) else { return nil }
        let rest = words[1]
        let path = rest.firstIndex(of: "/").map { String(rest[$0...]) } ?? "/"
        return PathRoute(method: String(words[0]), path: String(path.split(separator: "?", maxSplits: 1).first ?? "/"))
    }
}

// MARK: Usage

/// What a session has done, from its agent's status line.
public struct Usage: Decodable, Equatable, Sendable {
    public var model: String?
    /// What the session has cost in dollars, as its agent reckons it.
    public var costUSD: Double?
    public var durationMS: Int64?
    public var linesAdded: Int64?
    public var linesRemoved: Int64?
    public var contextUsedPercentage: Double?
    public var contextSize: Int64?
    /// The account's rate-limit windows, not this session's.
    public var windows: [Window]?

    public struct Window: Decodable, Equatable, Sendable {
        public var label: String
        public var usedPercentage: Double
        /// Epoch seconds.
        public var resetsAt: Int64?

        enum CodingKeys: String, CodingKey {
            case label
            case usedPercentage = "used_percentage"
            case resetsAt = "resets_at"
        }
    }

    enum CodingKeys: String, CodingKey {
        case model, windows
        case costUSD = "cost_usd"
        case durationMS = "duration_ms"
        case linesAdded = "lines_added"
        case linesRemoved = "lines_removed"
        case contextUsedPercentage = "context_used_percentage"
        case contextSize = "context_size"
    }
}

/// How much the working copy differs from its base.
public struct DiffStat: Decodable, Equatable, Sendable {
    public var added: Int
    public var removed: Int
    public var untracked: Int
}

// MARK: Replies

struct CommentsReply: Decodable {
    var comments: [Comment]
}

struct EventsReply: Decodable {
    var events: [PolicyEvent]
}

/// Paths in a working copy that match what is typed after `@` in the
/// composer (`hura_core::files::FoundPaths`).
public struct FoundPaths: Decodable, Equatable, Sendable {
    /// Relative to the repository root, the best match first. A directory
    /// ends in `/`.
    public var paths: [String]
    /// More matched than were sent.
    public var truncated: Bool

    public init(paths: [String], truncated: Bool = false) {
        self.paths = paths
        self.truncated = truncated
    }
}

/// The end of a file in the sandbox, for following a background command's
/// output as it is written (`hura_core::files::TailText`).
public struct TailText: Decodable, Equatable, Sendable {
    public var path: String
    /// How big the whole file is.
    public var bytes: Int
    public var text: String
    /// There is more before `text`.
    public var cut: Bool
}

/// A port's page at an address Safari can open (`SharePreview` on the
/// server; see "Shared previews" in docs/server.md): a listener of the
/// server's own, behind a token the first request swaps for a cookie.
public struct SharedPreview: Decodable, Equatable, Sendable {
    public var port: Int
    public var token: String

    public init(port: Int, token: String) {
        self.port = port
        self.token = token
    }

    /// The link, on `host`: the address this phone reaches the server by,
    /// which is where the server listens for the share too. An IPv6 address
    /// goes in brackets.
    public func url(host: String) -> URL? {
        let host = host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host
        return URL(string: "https://\(host):\(port)/?hura_preview=\(token)")
    }
}

extension ServerClient {
    /// A port's page shared by the server, for Safari: the same share for the
    /// same port while it lasts. A server too old to share one answers
    /// `unsupported` (`ServerError.isUnsupported`).
    public func sharePreview(_ name: String, port: Int, host: String) async throws -> SharedPreview {
        struct Body: Encodable { var name: String; var port: Int; var host: String }
        return try await call("share-preview", Body(name: name, port: port, host: host), as: SharedPreview.self)
    }
}

extension Error {
    /// The server doesn't know the request: it is older than the client.
    public var isUnsupported: Bool {
        if case let .failed(kind, _)? = self as? ServerError { kind == "unsupported" } else { false }
    }
}
