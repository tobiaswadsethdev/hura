import Foundation
import Observation

/// A permission request, question or plan waiting in a hura chat
/// (`ChatAsk` in `hura-core/src/chat.rs`).
public struct Ask: Equatable, Identifiable, Sendable {
    public var id: String
    public var tool: String
    public var input: JSONValue
    /// Claude Code's own sentence for it, when it has one.
    public var title: String?
    public var description: String?
    public var displayName: String?
    /// Why it asks rather than deciding.
    public var reason: String?
    /// A path outside the working copy that the call would touch.
    public var blockedPath: String?
    /// Whether "don't ask again" is on offer.
    public var canRemember: Bool
    /// Approving it mustn't be one stray tap.
    public var defaultToNo: Bool
    /// The subagent asking, when it isn't the main thread.
    public var agent: String?
    /// Questions and plans need a choice a button can't carry.
    public var isQuestion: Bool { tool == "AskUserQuestion" || tool == "ExitPlanMode" }

    public init?(_ v: JSONValue) {
        guard let id = v["id"]?.string, let tool = v["tool"]?.string else { return nil }
        self.id = id
        self.tool = tool
        input = v["input"] ?? .object([:])
        title = v["title"]?.string
        description = v["description"]?.string
        displayName = v["display_name"]?.string
        reason = v["reason"]?.string
        blockedPath = v["blocked_path"]?.string
        canRemember = v["can_remember"]?.bool ?? false
        defaultToNo = v["default_to_no"]?.bool ?? false
        agent = v["agent"]?.string
    }

    /// One line saying what it asks, as the chat host describes it.
    public var summary: String {
        if let title, !title.isEmpty { return title }
        let target = ["command", "file_path", "url", "path", "pattern"].lazy
            .compactMap { self.input[$0]?.string }.first { !$0.isEmpty }
        return target.map { "\(tool): \($0)" } ?? tool
    }
}

/// A model Claude Code offers (`ChatModel`).
public struct ChatModel: Equatable, Identifiable, Sendable {
    public var value: String
    public var displayName: String
    public var description: String
    /// The model id an alias such as `opus` stands for.
    public var resolved: String?
    /// The reasoning efforts it takes, lowest first; empty for none, or a
    /// host too old to say.
    public var efforts: [String]

    public var id: String { value }

    init?(_ v: JSONValue) {
        guard let value = v["value"]?.string else { return nil }
        self.value = value
        displayName = v["display_name"]?.string ?? value
        description = v["description"]?.string ?? ""
        resolved = v["resolved"]?.string
        if case let .array(list)? = v["efforts"] { efforts = list.compactMap(\.string) } else { efforts = [] }
    }
}

/// A slash command Claude Code offers (`SlashCommand` in hura-core).
public struct SlashCommand: Equatable, Identifiable, Sendable {
    /// Without the slash.
    public var name: String
    public var description: String
    /// What it takes after its name, such as `<file>`; empty for nothing.
    public var argumentHint: String
    /// Other names that run it: `/cost` for `/usage`.
    public var aliases: [String]

    public var id: String { name }

    public init(name: String, description: String = "", argumentHint: String = "", aliases: [String] = []) {
        self.name = name
        self.description = description
        self.argumentHint = argumentHint
        self.aliases = aliases
    }

    init?(_ v: JSONValue) {
        guard let name = v["name"]?.string, !name.isEmpty else { return nil }
        self.name = name
        description = v["description"]?.string ?? ""
        argumentHint = v["argument_hint"]?.string ?? ""
        if case let .array(list)? = v["aliases"] { aliases = list.compactMap(\.string) } else { aliases = [] }
    }

    /// The commands that fit what has been typed, best first, ranked as the
    /// desktop ranks them (`apps/desktop/src/chat/commands.ts`): a name that
    /// starts with it, then an alias that does, then a name with it at the
    /// start of a word (`review` in `security-review`), then anywhere in the
    /// name, then in what the command does. Alphabetical within each, so the
    /// list doesn't shuffle as it narrows.
    public static func matching(_ query: String, in commands: [SlashCommand]) -> [SlashCommand] {
        let q = query.lowercased()
        func rank(_ c: SlashCommand) -> Int? {
            let name = c.name.lowercased()
            if name.hasPrefix(q) { return 0 }
            if c.aliases.contains(where: { $0.lowercased().hasPrefix(q) }) { return 1 }
            if name.split(whereSeparator: { "-_:.".contains($0) }).contains(where: { $0.hasPrefix(q) }) { return 2 }
            if name.contains(q) { return 3 }
            if q.count > 2, c.description.lowercased().contains(q) { return 4 }
            return nil
        }
        return commands
            .compactMap { c in rank(c).map { (command: c, rank: $0) } }
            .sorted { $0.rank != $1.rank ? $0.rank < $1.rank : $0.command.name < $1.command.name }
            .map(\.command)
    }
}

/// What is being typed in the composer, as Claude Code's terminal reads it.
public enum ComposerInput: Equatable, Sendable {
    case message
    /// `/name` and what follows it. `known` is the command it names, by its
    /// name or an alias, when the host offers one.
    case command(name: String, known: SlashCommand?, rest: String)
    /// `!` and the command after it, for a host that runs one.
    case shell(String)

    public static func parse(_ text: String, commands: [SlashCommand], shell: Bool) -> ComposerInput {
        if shell, text.hasPrefix("!") { return .shell(String(text.dropFirst())) }
        guard let lead = leadingCommand(text) else { return .message }
        let name = String(lead.command.dropFirst())
        let known = commands.first { $0.name == name } ?? commands.first { $0.aliases.contains(name) }
        return .command(name: name, known: known, rest: lead.rest)
    }

    /// The name being typed, while the list of commands is worth showing:
    /// from the slash until the first space.
    public static func naming(_ text: String) -> String? {
        guard text.hasPrefix("/"), !text.contains(where: \.isWhitespace) else { return nil }
        return String(text.dropFirst())
    }

    /// The slash command a message starts with, by its shape: a plugin's are
    /// `plugin:name`, and a path such as `/etc/hosts` is not one.
    public static func leadingCommand(_ text: String) -> (command: String, rest: String)? {
        guard let m = text.prefixMatch(of: /\/[A-Za-z0-9][\w:.\-]*(?=\s|$)/) else { return nil }
        return (String(m.output), String(text[m.range.upperBound...]))
    }
}

/// The chat protocol's entries, translated into the transcript shapes the
/// chat screen draws.
public enum ChatTranscript {
    /// One hura `ChatEntry` (`{seq, at, ev}`) as a transcript entry, or nil
    /// for what the chat doesn't show. Follows what the desktop window
    /// shows (`apps/desktop/src/chat/transcript.ts`): a subagent's messages
    /// are left out, a user message's text is Claude Code's own note (yours
    /// arrive as `prompt` entries), and a `result` ends the turn.
    public static func entry(_ raw: JSONValue) -> TranscriptEntry? {
        guard case let .number(n)? = raw["seq"], let ev = raw["ev"], let kind = ev["kind"]?.string else { return nil }
        let seq = UInt64(n)
        var entry = entryWithoutTime(seq: seq, ev: ev, kind: kind)
        if case let .number(ms)? = raw["at"] { entry?.at = Date(timeIntervalSince1970: ms / 1000) }
        return entry
    }

    private static func entryWithoutTime(seq: UInt64, ev: JSONValue, kind: String) -> TranscriptEntry? {
        switch kind {
        case "prompt":
            // Each file sent with it: a picture the model saw, or the path the
            // agent was given for anything else.
            var blocks = [TranscriptBlock]()
            if case let .array(files)? = ev["files"] {
                for f in files {
                    if let data = f["data"]?.string, let mime = f["mime"]?.string {
                        blocks.append(TranscriptBlock(type: "image", name: f["name"]?.string,
                                                      pictures: [Picture(mime: mime, data: data)]))
                    } else if case let .number(i)? = f["held"], let mime = f["mime"]?.string {
                        let held = HeldPicture(seq: seq, index: Int(i))
                        blocks.append(TranscriptBlock(type: "image", name: f["name"]?.string,
                                                      pictures: [Picture(mime: mime, held: held)]))
                    } else if let path = f["path"]?.string {
                        blocks.append(TranscriptBlock(type: "file", text: path, name: f["name"]?.string))
                    }
                }
            }
            blocks.append(TranscriptBlock(type: "text", text: ev["text"]?.string ?? ""))
            var prompt = TranscriptEntry(seq: seq, uuid: ev["uuid"]?.string, kind: TranscriptEntry.Kind.prompt, blocks: blocks)
            prompt.receipt = ev["receipt"]?.bool ?? false
            return prompt
        case "read":
            return ev["uuid"]?.string.map { TranscriptEntry(seq: seq, uuid: $0, kind: TranscriptEntry.Kind.read) }
        case "answer":
            // An allow shows as the tool running; a refusal is worth a line.
            guard ev["allow"]?.bool == false else { return nil }
            // A question skipped is said so, rather than as a tool declined
            // with the words sent to Claude for it.
            if ev["tool"]?.string == "AskUserQuestion" { return notice(seq, "You skipped Claude's question") }
            var text = "Declined \(ev["tool"]?.string ?? "a tool")"
            if let m = ev["message"]?.string, !m.isEmpty { text += ": \(m)" }
            return notice(seq, text)
        case "error":
            return notice(seq, ev["message"]?.string ?? "The conversation failed.", level: "error")
        case "shell":
            // A `!` command you ran; its `exited`, with the same uuid, follows.
            guard let uuid = ev["uuid"]?.string else { return nil }
            return TranscriptEntry(seq: seq, uuid: uuid, kind: TranscriptEntry.Kind.shell,
                                   blocks: [TranscriptBlock(type: "text", text: ev["command"]?.string ?? "")])
        case "exited":
            guard let uuid = ev["uuid"]?.string else { return nil }
            var exited = TranscriptEntry(seq: seq, uuid: uuid, kind: TranscriptEntry.Kind.exited,
                                         blocks: [TranscriptBlock(type: "text", text: ev["output"]?.string ?? "",
                                                                  truncated: ev["truncated"]?.bool)])
            if case let .number(n)? = ev["code"] { exited.code = Int(n) }
            exited.stopped = ev["stopped"]?.bool ?? false
            return exited
        case "sdk":
            return ev["msg"].flatMap { sdk($0, seq: seq) }
        default:
            return nil
        }
    }

    /// A subagent's messages are kept, marked with the call that started it,
    /// for the screen that follows one; the conversation leaves them out.
    /// When the turn in progress started: the first thing after the last
    /// turn ended that is part of a turn, which is your message going in, or
    /// the main thread's first message when nothing of yours started it. Not
    /// a `!` command run between turns, and not a background agent's work,
    /// which goes on after the turn that started it has ended. Nil when
    /// nothing has. As `turnStart` in the desktop's `transcript.ts`.
    ///
    /// Only the conversation's activity says whether a turn is in progress;
    /// this says since when, should it be.
    public static func turnStart(_ entries: [TranscriptEntry]) -> Date? {
        var start: Date?
        for e in entries.reversed() {
            if e.kind == TranscriptEntry.Kind.turnEnd { break }
            // The host's own failure ends the conversation, and the turn with it.
            if e.kind == TranscriptEntry.Kind.notice && e.level == "error" { break }
            let mine = e.kind == TranscriptEntry.Kind.prompt || e.kind == TranscriptEntry.Kind.read
            let claude = e.parent == nil
                && (e.kind == TranscriptEntry.Kind.assistant || e.kind == TranscriptEntry.Kind.toolResult)
            if mine || claude { start = e.at ?? start }
        }
        return start
    }

    static func sdk(_ m: JSONValue, seq: UInt64) -> TranscriptEntry? {
        var entry = sdkEntry(m, seq: seq)
        entry?.parent = m["parent_tool_use_id"]?.string
        return entry
    }

    private static func sdkEntry(_ m: JSONValue, seq: UInt64) -> TranscriptEntry? {
        let mainThread = m["parent_tool_use_id"] == nil || m["parent_tool_use_id"] == .null
        switch m["type"]?.string {
        case "assistant":
            guard case let .array(content)? = m["message"]?["content"] else { return nil }
            if let error = m["error"]?.string {
                let said = content.compactMap { $0["type"]?.string == "text" ? $0["text"]?.string : nil }
                    .joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
                return notice(seq, said.isEmpty ? error : said, level: "error")
            }
            let blocks: [TranscriptBlock] = content.compactMap { b in
                switch b["type"]?.string {
                case "text": b["text"]?.string.map { TranscriptBlock(type: "text", text: $0) }
                case "thinking": b["thinking"]?.string.map { TranscriptBlock(type: "thinking", text: $0) }
                case "tool_use":
                    b["id"]?.string.map { TranscriptBlock(type: "tool_use", id: $0, name: b["name"]?.string,
                                                          input: b["input"] ?? .object([:])) }
                default: nil
                }
            }
            // With Claude Code's uuid for it: where a conversation forks to
            // edit a message after it (`assistantBefore`).
            return blocks.isEmpty ? nil : TranscriptEntry(seq: seq, uuid: m["uuid"]?.string,
                                                          kind: TranscriptEntry.Kind.assistant, blocks: blocks)
        case "user":
            let content = m["message"]?["content"]
            if case let .string(text)? = content {
                return mainThread ? note(seq, text) : nil
            }
            guard case let .array(blocks)? = content else { return nil }
            let results: [TranscriptBlock] = blocks.compactMap { b in
                guard b["type"]?.string == "tool_result", let id = b["tool_use_id"]?.string else { return nil }
                let pictures = resultPictures(b["content"], seq: seq)
                return TranscriptBlock(type: "tool_result", text: resultText(b["content"]), toolUseID: id,
                                       isError: b["is_error"]?.bool ?? false,
                                       pictures: pictures.isEmpty ? nil : pictures)
            }
            if !results.isEmpty {
                return TranscriptEntry(seq: seq, kind: TranscriptEntry.Kind.toolResult, blocks: results)
            }
            let text = blocks.compactMap { $0["type"]?.string == "text" ? $0["text"]?.string : nil }.joined(separator: "\n")
            return mainThread ? note(seq, text) : nil
        case "result":
            guard case let .number(ms)? = m["duration_ms"] else { return nil }
            var end = TranscriptEntry(seq: seq, kind: TranscriptEntry.Kind.turnEnd, durationMS: Int64(ms))
            // What an interrupt ends with, as the desktop reads it: stopping a
            // turn is not a failure of it, and its work log says you stopped it.
            if m["subtype"]?.string == "error_during_execution" { end.stopped = true }
            return end
        case "system":
            switch m["subtype"]?.string {
            case "compact_boundary":
                return TranscriptEntry(seq: seq, kind: TranscriptEntry.Kind.divider, reason: "compact")
            case "permission_denied":
                return notice(seq, "\(m["tool_name"]?.string ?? "A tool") was not allowed")
            // What a slash command such as `/usage` answered with, when it
            // answers in a message of its own rather than as a reply.
            case "local_command_output", "informational":
                guard let text = m["content"]?.string, !text.isEmpty else { return nil }
                return notice(seq, text)
            case "task_started", "task_updated", "task_notification":
                return TranscriptEntry(seq: seq, kind: TranscriptEntry.Kind.task, task: m)
            default:
                return nil
            }
        case "conversation_reset":
            return TranscriptEntry(seq: seq, kind: TranscriptEntry.Kind.divider, reason: "clear")
        default:
            return nil
        }
    }

    /// A `tool_reference`, which is how ToolSearch answers, is the name of the
    /// tool it loaded.
    static func resultText(_ content: JSONValue?) -> String {
        switch content {
        case let .string(s)?: s
        case let .array(parts)?:
            parts.compactMap { p in
                p["type"]?.string == "tool_reference" ? p["tool_name"]?.string : p["text"]?.string
            }.joined(separator: "\n")
        default: ""
        }
    }

    /// The images in a tool result: sent whole as base64, or held back by a
    /// replay, with the place in entry `seq` to ask for one by.
    static func resultPictures(_ content: JSONValue?, seq: UInt64) -> [Picture] {
        guard case let .array(parts)? = content else { return [] }
        return parts.compactMap { p in
            guard p["type"]?.string == "image", let source = p["source"],
                  let mime = source["media_type"]?.string else { return nil }
            switch source["type"]?.string {
            case "base64": return source["data"]?.string.map { Picture(mime: mime, data: $0) }
            case "held":
                guard case let .number(i)? = source["index"] else { return nil }
                return Picture(mime: mime, held: HeldPicture(seq: seq, index: Int(i)))
            default: return nil
            }
        }
    }

    static func notice(_ seq: UInt64, _ text: String, level: String = "info") -> TranscriptEntry {
        TranscriptEntry(seq: seq, kind: TranscriptEntry.Kind.notice, blocks: [TranscriptBlock(type: "text", text: text)],
                        level: level)
    }

    /// Text in a user message that isn't yours: an interrupt, a skill's
    /// content. Kept short, as the desktop keeps it.
    static func note(_ seq: UInt64, _ text: String) -> TranscriptEntry? {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return nil }
        return notice(seq, t.count > 400 ? String(t.prefix(400)) + "…" : t)
    }

    /// Whether a note or a tool's answer is Claude Code saying you stopped
    /// it: a call you refused, or the turn interrupted. As `INTERRUPTED` in
    /// the desktop's `transcript.ts`.
    public static func interrupted(_ text: String) -> Bool {
        text.hasPrefix("The user doesn't want to proceed with this tool use") || text.hasPrefix("[Request interrupted")
    }

    /// The reply as it is being written: the text of a `stream_event`'s
    /// delta, on the main thread.
    static func streamedText(_ ev: JSONValue) -> String? {
        guard ev["parent_tool_use_id"] == nil || ev["parent_tool_use_id"] == .null,
              let event = ev["event"], event["type"]?.string == "content_block_delta",
              event["delta"]?["type"]?.string == "text_delta"
        else { return nil }
        return event["delta"]?["text"]?.string
    }
}

/// A file sent with a message (`ChatUpload`): saved in the sandbox by the
/// chat host, and shown to the model as well when it is a picture.
public struct ChatUpload: Encodable, Equatable, Identifiable, Sendable {
    public var name: String
    public var mime: String
    /// Base64.
    public var data: String
    /// Kept in step with `UPLOAD_BYTES` in `hura-agent.mjs`: the most a
    /// message's files may come to.
    public static let limit = 10 << 20

    public init(name: String, mime: String, bytes: Data) {
        self.name = name
        self.mime = mime
        data = bytes.base64EncodedString()
        size = bytes.count
        id = UUID()
    }

    /// Decoded, for the limit.
    public let size: Int
    public let id: UUID

    enum CodingKeys: String, CodingKey { case name, mime, data }
}

/// Opens a websocket to a hura server.
public typealias TransportFactory = @MainActor (_ record: ServerRecord) -> WebSocketTransport

/// A picture a conversation's replay left out: the `index`th in entry `seq`,
/// asked for when it is drawn. See `Chat.picture(_:)`.
public struct HeldPicture: Codable, Hashable, Sendable {
    public var seq: UInt64
    public var index: Int

    public init(seq: UInt64, index: Int) {
        self.seq = seq
        self.index = index
    }
}

/// One conversation in a hura chat session, live: its transcript, what is
/// waiting on you, and the reply as it is written. One websocket, one chat
/// channel on it; after a drop it opens again from the last entry it has, so
/// nothing arrives twice and nothing is missed. Every entry that arrives is
/// kept in `history` as well, when there is one: see `ChatHistory`.
@MainActor
@Observable
public final class Chat {
    public enum Phase: Equatable, Sendable {
        case connecting
        case live
        case offline(String)
    }

    public let session: String
    public let conversation: String
    public private(set) var phase: Phase = .connecting
    public private(set) var entries: [TranscriptEntry] = []
    /// `idle`, `running` or `waiting`.
    public private(set) var activity = "idle"
    public private(set) var pending: [Ask] = []
    /// Claude Code's permission mode: `auto`, `default`, `acceptEdits`, `plan`.
    public private(set) var mode: String?
    public private(set) var model: String?
    /// The reasoning effort, `low` to `max`; nil for the model's default.
    public private(set) var effort: String?
    /// The models this account can switch to, once Claude Code has said.
    public private(set) var models: [ChatModel] = []
    /// Slash commands on offer: described by a host that says, and by name
    /// alone from one that doesn't.
    public private(set) var commands: [SlashCommand] = []
    /// What Claude Code is doing that isn't a turn: `compacting`.
    public private(set) var status: String?
    public private(set) var contextPercentage: Double?
    /// How big this conversation's context window is, in tokens. Nil from a
    /// host built before it said.
    public private(set) var contextSize: Int64?
    /// The reply so far, before its message arrives whole.
    public private(set) var streaming = ""
    /// What each running subagent last said it was doing (an SDK
    /// `task_progress`), by task id. Live only: never in the transcript.
    public private(set) var tasks: [String: JSONValue] = [:]
    /// Why there is nothing yet, from hurad: a session still cloning, say.
    public private(set) var notice: String?
    /// The host refused something sent on this channel.
    public var error: String?
    /// The transcript has arrived whole at least once. A long one comes as
    /// several replay frames, and the host sends the state after the last
    /// of them, so it is the first state that says the history is all here
    /// -- the view waits for it rather than drawing the oldest first and
    /// scrolling through the rest as it arrives.
    public private(set) var loaded = false
    /// The host takes files with a message. One built before it did drops
    /// them without a word, so they're offered only when this says.
    public private(set) var takesFiles = false
    /// The host says when Claude has read a message. Without it every
    /// message would look unread, so receipts show only when this says.
    public private(set) var receipts = false
    /// The host runs a `!` command. One built before it did refuses the op,
    /// so `!` is only offered when this says.
    public private(set) var runsShell = false

    @ObservationIgnored private let record: ServerRecord
    @ObservationIgnored private let transport: TransportFactory
    @ObservationIgnored private var socket: WebSocketTransport?
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var lastSeq: UInt64 = 0
    /// What the channel open now asked from, which a replay ending before
    /// says is a host whose transcript started again.
    @ObservationIgnored private var since: UInt64 = 0
    @ObservationIgnored private let history: ChatHistory?
    /// The pictures the replay held back that have been fetched, nil for one
    /// the host said it hasn't got, oldest first so the oldest can go: a
    /// screenshot is megabytes.
    @ObservationIgnored private var fetched: [HeldPicture: Picture?] = [:]
    @ObservationIgnored private var fetchedOrder: [HeldPicture] = []
    /// Asked for and not yet answered: asked again on the next connection
    /// when this one drops first.
    @ObservationIgnored private var asked: [HeldPicture: [CheckedContinuation<Picture?, Never>]] = [:]
    /// The host's transcript started again: what is here is another
    /// conversation's, so it goes and the next connection asks for all of it.
    @ObservationIgnored private var restarted = false
    private static let channel = 1
    private static let keepPictures = 24

    public init(record: ServerRecord, session: String, conversation: String = "agent",
                transport: @escaping TransportFactory = Chat.network, history: ChatHistory? = nil) {
        self.record = record
        self.session = session
        self.conversation = conversation
        self.transport = transport
        self.history = history
    }

    private var kept: ChatHistory.Conversation {
        ChatHistory.Conversation(serverID: record.serverID, session: session, conv: conversation)
    }

    public static let network: TransportFactory = { record in
        NetworkTransport(host: record.host, port: record.port, pin: record.fingerprint, token: record.token,
                         path: "/ws", subprotocol: nil, maximumMessageSize: 64 << 20)
    }

    public func start() {
        guard loop == nil else { return }
        loop = Task { [weak self] in
            var delay: Duration = .seconds(1)
            while !Task.isCancelled {
                guard let self else { return }
                if await self.connectOnce() { delay = .seconds(1) }
                if Task.isCancelled { return }
                try? await Task.sleep(for: delay)
                delay = min(delay * 2, .seconds(30))
            }
        }
    }

    public func stop() {
        loop?.cancel()
        loop = nil
        socket?.close(code: 1000)
        socket = nil
    }

    /// Stopped for good: what is still waiting for a picture is told there
    /// won't be one.
    public func discard() {
        stop()
        let waiting = asked
        asked = [:]
        for c in waiting.values.joined() { c.resume(returning: nil) }
    }

    /// A picture the replay held back, from the host. Asked once however many
    /// rows draw it, and kept for a while after.
    public func picture(_ held: HeldPicture) async -> Picture? {
        if let had = fetched[held] { return had }
        return await withCheckedContinuation { c in
            let first = asked[held] == nil
            asked[held, default: []].append(c)
            // Not connected now, it goes when the channel opens again.
            if first { Task { await askFor(held) } }
        }
    }

    private func askFor(_ held: HeldPicture) async {
        struct Body: Encodable {
            var seq: UInt64
            var index: Int
        }
        try? await command(Op(op: "picture", body: Body(seq: held.seq, index: held.index)))
    }

    public func send(_ text: String, files: [ChatUpload] = []) async throws {
        struct Body: Encodable {
            var text: String
            var files: [ChatUpload]
            enum CodingKeys: String, CodingKey { case text, files }
            // Without the key when there are none: the message an older host
            // has always read.
            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(text, forKey: .text)
                if !files.isEmpty { try c.encode(files, forKey: .files) }
            }
        }
        if files.map(\.size).reduce(0, +) > ChatUpload.limit {
            throw ServerError.failed(kind: "too-large", message: "A message takes \(ChatUpload.limit >> 20) MB of files.")
        }
        try await command(Op(op: "send", body: Body(text: text, files: files)))
    }

    public func interrupt() async throws {
        try await command(Op(op: "interrupt", body: Nothing()))
    }

    /// Runs a command in the sandbox's working copy, as `!` does in Claude
    /// Code's terminal: what it prints is kept in the transcript and handed to
    /// Claude with the next message. Only for a host that `runsShell`.
    public func shell(_ line: String) async throws {
        struct Body: Encodable { var command: String }
        try await self.command(Op(op: "shell", body: Body(command: line)))
    }

    public func answer(_ ask: String, allow: Bool) async throws {
        try await answer(ask, decision: ChatDecision(allow: allow))
    }

    public func answer(_ ask: String, decision: ChatDecision) async throws {
        struct Body: Encodable {
            var id: String
            var decision: ChatDecision
        }
        try await command(Op(op: "answer", body: Body(id: ask, decision: decision)))
    }

    /// Switches the permission mode.
    public func setMode(_ mode: String) async throws {
        struct Body: Encodable { var mode: String }
        try await command(Op(op: "mode", body: Body(mode: mode)))
    }

    /// Switches the model; nil for the account's default.
    public func setModel(_ model: String?) async throws {
        struct Body: Encodable {
            var model: String?
            enum CodingKeys: String, CodingKey { case model }
            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(model, forKey: .model)
            }
        }
        try await command(Op(op: "model", body: Body(model: model)))
    }

    /// The efforts the model in use takes: found by its alias or by the id
    /// it stands for, and the default's when nothing has been chosen.
    public var efforts: [String] {
        guard let model else { return models.first?.efforts ?? [] }
        return models.first { $0.value == model || $0.resolved == model }?.efforts ?? []
    }

    /// Sets the reasoning effort; nil for the model's default.
    public func setEffort(_ effort: String?) async throws {
        struct Body: Encodable {
            var effort: String?
            enum CodingKeys: String, CodingKey { case effort }
            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(effort, forKey: .effort)
            }
        }
        try await command(Op(op: "effort", body: Body(effort: effort)))
    }

    private func command<C: Encodable>(_ command: C) async throws {
        guard let socket, phase == .live else { throw ServerError.malformed("not connected") }
        try await socket.send(.text(JSONEncoder().encode(CommandFrame(id: Self.channel, command: command))))
    }

    /// One connection, until it ends. True when it got as far as the channel.
    private func connectOnce() async -> Bool {
        let socket = transport(record)
        self.socket = socket
        if phase != .live { phase = .connecting }
        since = lastSeq
        // With `fetch_pictures`, the replay leaves every picture's bytes out
        // and they're asked for as they're drawn: most are in turns that
        // open folded shut, and a session that screenshots a lot was mostly
        // pictures, all of which a phone waited for before drawing anything.
        let open: [String: RequestJSON] = [
            "do": .string("open"), "id": .number(Self.channel),
            "channel": .object(["kind": .string("chat"), "session": .string(session),
                                "conv": .string(conversation), "since": .number(Int(lastSeq)),
                                "fetch_pictures": .bool(true), "deflate": .bool(true)]),
        ]
        var opened = false
        do {
            try await socket.send(.text(JSONEncoder().encode(open)))
            while !Task.isCancelled {
                guard let frame = await ChatFrames.decode(try await socket.receive()) else { continue }
                switch frame["is"]?.string {
                case "opened":
                    opened = true
                    phase = .live
                    for held in asked.keys { Task { await askFor(held) } }
                case "chat":
                    if let f = frame["frame"] { apply(f) }
                    if restarted {
                        restarted = false
                        socket.close(code: 1000)
                        self.socket = nil
                        return opened
                    }
                case "closed":
                    phase = .offline(frame["reason"]?.string.map(Plain.server) ?? "The conversation closed.")
                    socket.close(code: 1000)
                    return opened
                default:
                    continue
                }
            }
        } catch let e as TransportError {
            phase = .offline(e == .unauthorized ? ServerError.unauthorized.localizedDescription
                                                : "Can't reach the server.")
        } catch {
            phase = .offline(error.userMessage)
        }
        self.socket = nil
        return opened
    }

    /// Sets a property only when it is something else.
    private func update<T: Equatable>(_ key: ReferenceWritableKeyPath<Chat, T>, _ value: T) {
        if self[keyPath: key] != value { self[keyPath: key] = value }
    }

    func apply(_ f: JSONValue) {
        switch f["t"]?.string {
        case "replay":
            let seq = f["seq"]?.uint ?? 0
            if case let .array(list)? = f["entries"] {
                history?.replay(kept, since: since, seq: seq, entries: list)
                // Ending before what was asked from, the host has less than
                // this has: its transcript started again.
                if seq < since {
                    startAgain()
                    return
                }
                list.forEach(append)
            }
        case "entry":
            if let e = f["entry"] {
                history?.keep(kept, [e])
                append(e)
            }
        case "task":
            if let ev = f["ev"], let id = ev["task_id"]?.string { tasks[id] = ev }
        case "partial":
            if let ev = f["ev"], let text = ChatTranscript.streamedText(ev) { streaming += text }
        case "state":
            // A state frame comes with every step and says mostly what the
            // last one did. Only what changed is set: an observed property
            // set to what it was is still a change, and redrew everything
            // that reads it -- an open model menu came back to its top at
            // every step.
            guard let s = f["state"] else { return }
            update(\.activity, s["activity"]?.string ?? "idle")
            if case let .array(list)? = s["pending"] { update(\.pending, list.compactMap(Ask.init)) } else { update(\.pending, []) }
            update(\.mode, s["mode"]?.string)
            update(\.model, s["model"]?.string)
            update(\.effort, s["effort"]?.string)
            if case let .array(list)? = s["models"] { update(\.models, list.compactMap(ChatModel.init)) } else { update(\.models, []) }
            if case let .array(list)? = s["slash_commands"], !list.isEmpty {
                update(\.commands, list.compactMap { SlashCommand($0) })
            } else if case let .array(list)? = s["commands"] {
                update(\.commands, list.compactMap(\.string).map { SlashCommand(name: $0) })
            } else {
                update(\.commands, [])
            }
            update(\.status, s["status"]?.string)
            if case let .number(n)? = s["context_percentage"] { update(\.contextPercentage, n) } else { update(\.contextPercentage, nil) }
            if case let .number(n)? = s["context_size"] { update(\.contextSize, Int64(n)) } else { update(\.contextSize, nil) }
            update(\.takesFiles, s["files"]?.bool ?? false)
            update(\.receipts, s["receipts"]?.bool ?? false)
            update(\.runsShell, s["shell"]?.bool ?? false)
            if activity == "idle" { update(\.streaming, "") }
            update(\.loaded, true)
        case "error":
            error = f["message"]?.string.map(Plain.server)
        case "notice":
            notice = f["text"]?.string
            loaded = true
        case "picture":
            guard let seq = f["seq"]?.uint, case let .number(i)? = f["index"] else { return }
            let held = HeldPicture(seq: seq, index: Int(i))
            var got: Picture?
            if let p = f["picture"], let mime = p["mime"]?.string, let data = p["data"]?.string {
                got = Picture(mime: mime, data: data)
            }
            keep(got, for: held)
            for c in asked.removeValue(forKey: held) ?? [] { c.resume(returning: got) }
        default:
            break
        }
    }

    private func keep(_ picture: Picture?, for held: HeldPicture) {
        if fetched.updateValue(picture, forKey: held) == nil { fetchedOrder.append(held) }
        while fetchedOrder.count > Self.keepPictures { fetched[fetchedOrder.removeFirst()] = nil }
    }

    /// Everything here was another transcript's. Asked for again from the
    /// start, on a connection of its own.
    private func startAgain() {
        entries = []
        lastSeq = 0
        loaded = false
        streaming = ""
        tasks = [:]
        fetched = [:]
        fetchedOrder = []
        let waiting = asked
        asked = [:]
        for c in waiting.values.joined() { c.resume(returning: nil) }
        restarted = true
    }

    private func append(_ raw: JSONValue) {
        guard case let .number(n)? = raw["seq"] else { return }
        let seq = UInt64(n)
        // A replay after a reconnect starts after what this already has, but
        // never trust that twice.
        guard seq > lastSeq else { return }
        lastSeq = seq
        notice = nil
        if let msg = raw["ev"]?["msg"], msg["type"]?.string == "assistant",
           msg["parent_tool_use_id"]?.string == nil { streaming = "" }
        if let entry = ChatTranscript.entry(raw) { entries.append(entry) }
    }
}

/// Reads what a server sends on a chat's connection.
enum ChatFrames {
    /// From this many bytes a frame is decoded away from the main thread. A
    /// replay comes in megabytes, and decoding one there held the whole app
    /// still while a long conversation opened; one step of a turn is quicker
    /// decoded than handed over.
    static let large = 32 << 10

    /// A frame, or nil for what isn't one. A binary message is a large frame
    /// deflated, which is only sent to a client that opened its channel with
    /// `deflate`: see `Channel::Chat` in `hura-proto/src/stream.rs`.
    static func decode(_ message: WSMessage) async -> JSONValue? {
        switch message {
        case let .text(data) where data.count < large:
            return try? JSONDecoder().decode(JSONValue.self, from: data)
        case let .text(data):
            return await Task.detached(priority: .userInitiated) {
                try? JSONDecoder().decode(JSONValue.self, from: data)
            }.value
        case let .binary(data):
            return await Task.detached(priority: .userInitiated) {
                // Foundation's `.zlib` is raw DEFLATE, without zlib's header.
                guard let text = try? (data as NSData).decompressed(using: .zlib) as Data else { return nil }
                return try? JSONDecoder().decode(JSONValue.self, from: text)
            }.value
        }
    }
}

/// `ClientFrame::Chat`: a command on a chat channel.
private struct CommandFrame<C: Encodable>: Encodable {
    var `do` = "chat"
    var id: Int
    var command: C
}
