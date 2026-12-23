import Foundation
import Testing
@testable import HuraKit

private func json(_ s: String) -> JSONValue {
    try! JSONDecoder().decode(JSONValue.self, from: Data(s.utf8))
}

struct ChatTranscriptTests {
    @Test func translatesWhatTheHostWrites() throws {
        let raw = [
            #"{"seq":1,"at":0,"ev":{"kind":"prompt","text":"fix the tests","uuid":"u"}}"#,
            #"{"seq":2,"at":0,"ev":{"kind":"sdk","msg":{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"thinking","thinking":"hm"},{"type":"text","text":"Running them."},{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"npm test"}}]}}}}"#,
            #"{"seq":3,"at":0,"ev":{"kind":"sdk","msg":{"type":"user","parent_tool_use_id":null,"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":[{"type":"text","text":"1 failing"}],"is_error":true}]}}}}"#,
            #"{"seq":4,"at":0,"ev":{"kind":"sdk","msg":{"type":"result","subtype":"success","duration_ms":4200}}}"#,
        ].map(json)
        let entries = raw.compactMap(ChatTranscript.entry)
        #expect(entries.map(\.kind) == ["prompt", "assistant", "tool_result", "turn_end"])
        #expect(entries[1].blocks?.map(\.type) == ["thinking", "text", "tool_use"])
        #expect(entries[1].blocks?[2].input?["command"]?.string == "npm test")
        #expect(entries[2].blocks?.first?.text == "1 failing")
        #expect(entries[2].blocks?.first?.isError == true)
        #expect(entries[3].durationMS == 4200)
        #expect(entries[3].stopped != true)
    }

    /// An interrupt ends a turn with an error that is not a failure: the turn
    /// is marked stopped, and Claude Code's note saying so is known for one.
    @Test func aTurnYouStoppedSaysSo() {
        let end = json(#"{"seq":4,"at":0,"ev":{"kind":"sdk","msg":{"type":"result","subtype":"error_during_execution","duration_ms":97000}}}"#)
        #expect(ChatTranscript.entry(end)?.stopped == true)
        #expect(ChatTranscript.entry(end)?.durationMS == 97000)
        #expect(ChatTranscript.interrupted("[Request interrupted by user]"))
        #expect(ChatTranscript.interrupted("[Request interrupted by user for tool use]"))
        #expect(ChatTranscript.interrupted("The user doesn't want to proceed with this tool use. The tool use was rejected"))
        #expect(!ChatTranscript.interrupted("Exit code 1"))
    }

    @Test func aToolSearchResultNamesTheToolsItLoaded() {
        let e = json(#"{"seq":3,"at":0,"ev":{"kind":"sdk","msg":{"type":"user","parent_tool_use_id":null,"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":[{"type":"tool_reference","tool_name":"WebSearch"},{"type":"tool_reference","tool_name":"WebFetch"}]}]}}}}"#)
        #expect(ChatTranscript.entry(e)?.blocks?.first?.text == "WebSearch\nWebFetch")
    }

    @Test func marksSubagentsAndLeavesOutAllows() {
        let sub = json(#"{"seq":5,"at":0,"ev":{"kind":"sdk","msg":{"type":"assistant","parent_tool_use_id":"toolu_9","message":{"content":[{"type":"text","text":"inner"}]}}}}"#)
        #expect(ChatTranscript.entry(sub)?.parent == "toolu_9")
        #expect(ChatTranscript.entry(sub)?.blocks?.first?.text == "inner")
        let started = json(#"{"seq":8,"at":0,"ev":{"kind":"sdk","msg":{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_9","description":"Read the docs","task_type":"local_agent"}}}"#)
        #expect(ChatTranscript.entry(started)?.kind == TranscriptEntry.Kind.task)
        #expect(ChatTranscript.entry(started)?.task?["task_id"]?.string == "a1")
        let allowed = json(#"{"seq":6,"at":0,"ev":{"kind":"answer","id":"t","tool":"Bash","allow":true,"always":false,"message":null}}"#)
        #expect(ChatTranscript.entry(allowed) == nil)
        let declined = json(#"{"seq":7,"at":0,"ev":{"kind":"answer","id":"t","tool":"Bash","allow":false,"always":false,"message":"use make"}}"#)
        #expect(ChatTranscript.entry(declined)?.blocks?.first?.text == "Declined Bash: use make")
        let skipped = json(#"{"seq":9,"at":0,"ev":{"kind":"answer","id":"q","tool":"AskUserQuestion","allow":false,"always":false,"message":"The user did not answer."}}"#)
        #expect(ChatTranscript.entry(skipped)?.blocks?.first?.text == "You skipped Claude's question")
    }

    @Test func aFailedMessageIsAnError() {
        let e = json(#"{"seq":8,"at":0,"ev":{"kind":"sdk","msg":{"type":"assistant","parent_tool_use_id":null,"error":"authentication_failed","message":{"content":[{"type":"text","text":"Not logged in"}]}}}}"#)
        let entry = ChatTranscript.entry(e)
        #expect(entry?.kind == "notice" && entry?.level == "error")
        #expect(entry?.blocks?.first?.text == "Not logged in")
    }

    @Test func aPromptShowsThePicturesItSentAndNamesTheRest() {
        let e = json(#"{"seq":9,"at":0,"ev":{"kind":"prompt","text":"look","uuid":"u","files":[{"name":"a.png","path":"/sandbox/.hura/uploads/agent/u/a.png","mime":"image/png","size":3,"data":"AAA="},{"name":"b.csv","path":"/sandbox/.hura/uploads/agent/u/b.csv","mime":"text/csv","size":9,"data":null}]}}"#)
        let blocks = ChatTranscript.entry(e)?.blocks ?? []
        #expect(blocks.map(\.type) == ["image", "file", "text"])
        #expect(blocks[0].pictures == [Picture(mime: "image/png", data: "AAA=")])
        #expect(blocks[1].name == "b.csv")
        #expect(blocks[1].text == "/sandbox/.hura/uploads/agent/u/b.csv")
        #expect(blocks[2].text == "look")
    }

    /// A replay to a client that fetches pictures has, where each one's
    /// bytes were, the place to ask for it by.
    @Test func aHeldPictureSaysWhereToAskForIt() {
        let result = json(#"{"seq":12,"at":0,"ev":{"kind":"sdk","msg":{"type":"user","parent_tool_use_id":null,"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":[{"type":"image","source":{"type":"held","media_type":"image/png","index":1}}]}]}}}}"#)
        #expect(ChatTranscript.entry(result)?.blocks?.first?.pictures
            == [Picture(mime: "image/png", held: HeldPicture(seq: 12, index: 1))])
        let sent = json(#"{"seq":13,"at":0,"ev":{"kind":"prompt","text":"look","uuid":"u","files":[{"name":"a.png","path":"/u/a.png","mime":"image/png","size":3,"held":0}]}}"#)
        let blocks = ChatTranscript.entry(sent)?.blocks ?? []
        #expect(blocks.map(\.type) == ["image", "text"])
        #expect(blocks[0].pictures?.first?.held == HeldPicture(seq: 13, index: 0))
        // One whose number was not kept, read back from history, is nothing to draw.
        let kept = json(#"{"seq":14,"at":0,"ev":{"kind":"sdk","msg":{"type":"user","parent_tool_use_id":null,"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_2","content":[{"type":"image","source":{"type":"held","media_type":"image/png"}}]}]}}}}"#)
        #expect(ChatTranscript.entry(kept)?.blocks?.first?.pictures == nil)
    }

    @Test func aPromptKeepsWhenItWasSentAndAReceiptNamesIt() {
        let prompt = ChatTranscript.entry(json(#"{"seq":1,"at":1790000000000,"ev":{"kind":"prompt","text":"hi","uuid":"u1","receipt":true}}"#))
        #expect(prompt?.uuid == "u1")
        #expect(prompt?.receipt == true)
        #expect(prompt?.at == Date(timeIntervalSince1970: 1_790_000_000))
        let read = ChatTranscript.entry(json(#"{"seq":2,"at":1790000002500,"ev":{"kind":"read","uuid":"u1"}}"#))
        #expect(read?.kind == TranscriptEntry.Kind.read)
        #expect(read?.uuid == "u1")
        #expect(read?.at == Date(timeIntervalSince1970: 1_790_000_002.5))
    }

    @Test func readsTheReplyAsItIsWritten() {
        let delta = json(#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hel"}}}"#)
        #expect(ChatTranscript.streamedText(delta) == "Hel")
        let other = json(#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"message_start"}}"#)
        #expect(ChatTranscript.streamedText(other) == nil)
    }

    @Test func aShellCommandAndHowItEndedAreTwoEntries() {
        let started = ChatTranscript.entry(json(#"{"seq":1,"at":0,"ev":{"kind":"shell","uuid":"s1","command":"git status"}}"#))
        #expect(started?.kind == TranscriptEntry.Kind.shell)
        #expect(started?.uuid == "s1")
        #expect(started?.blocks?.first?.text == "git status")
        let ended = ChatTranscript.entry(json(#"{"seq":2,"at":0,"ev":{"kind":"exited","uuid":"s1","output":"clean\n","code":1,"stopped":false,"truncated":true}}"#))
        #expect(ended?.kind == TranscriptEntry.Kind.exited)
        #expect(ended?.blocks?.first?.text == "clean\n")
        #expect(ended?.blocks?.first?.truncated == true)
        #expect(ended?.code == 1)
        #expect(ended?.stopped == false)
        let stopped = ChatTranscript.entry(json(#"{"seq":3,"at":0,"ev":{"kind":"exited","uuid":"s2","output":"","code":null,"stopped":true}}"#))
        #expect(stopped?.code == nil)
        #expect(stopped?.stopped == true)
    }

    @Test func aLocalCommandsAnswerIsANotice() {
        let e = json(#"{"seq":4,"at":0,"ev":{"kind":"sdk","msg":{"type":"system","subtype":"local_command_output","content":"Total cost: $0.12"}}}"#)
        #expect(ChatTranscript.entry(e)?.kind == TranscriptEntry.Kind.notice)
        #expect(ChatTranscript.entry(e)?.blocks?.first?.text == "Total cost: $0.12")
    }

    @Test func describesAnAskLikeTheHost() throws {
        let ask = try #require(Ask(json(#"{"id":"t","tool":"Bash","input":{"command":"npm test"},"title":null}"#)))
        #expect(ask.summary == "Bash: npm test")
        #expect(!ask.isQuestion)
        #expect(Ask(json(#"{"id":"q","tool":"AskUserQuestion","input":{}}"#))?.isQuestion == true)
    }

    @Test func aTurnStartsWithWhatWentInAfterTheLastOne() {
        let raw = [
            #"{"seq":1,"at":1000,"ev":{"kind":"prompt","text":"first","uuid":"a"}}"#,
            #"{"seq":2,"at":2000,"ev":{"kind":"sdk","msg":{"type":"result","subtype":"success","duration_ms":1000}}}"#,
            // A `!` command and a background agent's work between turns.
            #"{"seq":3,"at":3000,"ev":{"kind":"shell","command":"ls","uuid":"s"}}"#,
            #"{"seq":4,"at":4000,"ev":{"kind":"sdk","msg":{"type":"assistant","parent_tool_use_id":"toolu_bg","message":{"content":[{"type":"text","text":"still going"}]}}}}"#,
            #"{"seq":5,"at":5000,"ev":{"kind":"prompt","text":"second","uuid":"b"}}"#,
            #"{"seq":6,"at":5100,"ev":{"kind":"read","uuid":"b"}}"#,
            #"{"seq":7,"at":6000,"ev":{"kind":"sdk","msg":{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"text","text":"On it."}]}}}}"#,
        ].map(json)
        let entries = raw.compactMap(ChatTranscript.entry)
        #expect(ChatTranscript.turnStart(entries) == Date(timeIntervalSince1970: 5))
        #expect(ChatTranscript.turnStart(Array(entries.prefix(4))) == nil)
        #expect(ChatTranscript.turnStart([]) == nil)
    }
}

struct SlashCommandTests {
    static let commands = [
        SlashCommand(name: "compact", description: "Free up context by summarizing the conversation so far",
                     argumentHint: "<optional custom summarization instructions>"),
        SlashCommand(name: "code-review", description: "Review the current diff"),
        SlashCommand(name: "security-review", description: "Complete a security review"),
        SlashCommand(name: "usage", description: "Show session cost", aliases: ["cost", "stats"]),
        SlashCommand(name: "context", description: "Show current context usage"),
        SlashCommand(name: "clear", description: "Clear the conversation and start over"),
    ]

    @Test func ranksANamesStartThenAnAliasThenAWordThenADescription() {
        #expect(SlashCommand.matching("co", in: Self.commands).map(\.name) == ["code-review", "compact", "context", "usage"])
        #expect(SlashCommand.matching("rev", in: Self.commands).map(\.name) == ["code-review", "security-review"])
        #expect(SlashCommand.matching("cost", in: Self.commands).map(\.name) == ["usage"])
        #expect(SlashCommand.matching("summ", in: Self.commands).map(\.name) == ["compact"])
        #expect(SlashCommand.matching("", in: Self.commands).count == Self.commands.count)
    }

    @Test func readsWhatIsTypedAsTheTerminalDoes() {
        guard case let .command(name, known, rest) = ComposerInput.parse("/compact keep the plan", commands: Self.commands, shell: true) else {
            Issue.record("not a command")
            return
        }
        #expect(name == "compact")
        #expect(known?.name == "compact")
        #expect(rest == " keep the plan")
        guard case let .command(_, alias, _) = ComposerInput.parse("/cost", commands: Self.commands, shell: true) else {
            Issue.record("not a command")
            return
        }
        #expect(alias?.name == "usage", "an alias names its command")
        #expect(ComposerInput.parse("!ls -la", commands: Self.commands, shell: true) == .shell("ls -la"))
        #expect(ComposerInput.parse("!ls", commands: Self.commands, shell: false) == .message, "not for a host that runs none")
        #expect(ComposerInput.parse("/etc/hosts is wrong", commands: Self.commands, shell: true) == .message)
        #expect(ComposerInput.naming("/co") == "co")
        #expect(ComposerInput.naming("/") == "")
        #expect(ComposerInput.naming("/compact now") == nil)
        #expect(ComposerInput.leadingCommand("/plugin:do it")?.command == "/plugin:do")
        #expect(ComposerInput.leadingCommand("/plugin:do it")?.rest == " it")
        #expect(ComposerInput.leadingCommand("/etc/hosts") == nil)
    }
}

/// A websocket that plays a script: what the server says, and when it hangs up.
@MainActor
final class ScriptedSocket: WebSocketTransport {
    var incoming: [WSMessage] = []
    var sent: [JSONValue] = []
    /// Throw once the script runs out, as a dropped connection does.
    var dropWhenDone = true
    private var waiters: [CheckedContinuation<Void, Never>] = []

    func say(_ frames: String...) {
        say(messages: frames.map { .text(Data($0.utf8)) })
    }

    func say(messages: [WSMessage]) {
        incoming += messages
        let w = waiters
        waiters = []
        w.forEach { $0.resume() }
    }

    func send(_ message: WSMessage) async throws {
        if case let .text(d) = message { sent.append(try JSONDecoder().decode(JSONValue.self, from: d)) }
    }

    func receive() async throws -> WSMessage {
        while incoming.isEmpty {
            if dropWhenDone { throw TransportError.closed(1006) }
            await withCheckedContinuation { waiters.append($0) }
        }
        return incoming.removeFirst()
    }

    func sendPing() async throws {}
    func close(code: Int) {}
}

@MainActor
struct ChatTests {
    static let record = ServerRecord(serverID: "h_aaaabbbbccccdddd", name: "studio", host: "127.0.0.1", port: "1",
                                   fingerprint: String(repeating: "ab", count: 32), token: "t")

    static func entry(_ seq: Int, _ text: String) -> String {
        #"{"is":"chat","id":1,"frame":{"t":"entry","entry":{"seq":\#(seq),"at":0,"ev":{"kind":"prompt","text":"\#(text)","uuid":"u"}}}}"#
    }

    /// A long transcript comes as several replay frames; the first state
    /// after them is what says it is all here, so the view can open at the
    /// newest rather than draw the oldest and scroll through the rest.
    @Test func isLoadedOnlyOnceTheWholeReplayIsIn() async throws {
        let socket = ScriptedSocket()
        socket.dropWhenDone = false
        socket.say(#"{"is":"opened","id":1}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"replay","seq":1,"entries":[{"seq":1,"at":0,"ev":{"kind":"prompt","text":"one","uuid":"a"}}]}}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"replay","seq":2,"entries":[{"seq":2,"at":0,"ev":{"kind":"prompt","text":"two","uuid":"b"}}]}}"#)
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in socket })
        chat.start()
        defer { chat.stop() }
        try await until { chat.entries.count == 2 }
        #expect(!chat.loaded)

        socket.say(#"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle"}}}"#)
        try await until { chat.loaded }
    }

    /// A large frame comes deflated, as a binary message, to a client that
    /// said it takes one; and frames keep their order whichever way they came.
    @Test func readsADeflatedReplay() async throws {
        let words = String(repeating: "a long conversation ", count: 4000)
        // One entry saying them, deflated by zlib rather than by Foundation: it
        // is Rust's deflate this has to read.
        let small = try #require(Data(base64Encoded: """
            7cwxTsNAFEXRrVi/dhFabwVRjJIBRiS2sScRyPLeGVNkFac9V+9tUdYY4vyZavRRLjG89PG+pFuOYYva0pLna/ptcc3f/zWPdSm5\
            rV63p7X1cGrpcay+yth+Yl6m23y81vxzHKXuOo0f3XkaH3lZUy3T2DHGGGOMMcYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOM\
            McYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOM\
            McYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOMMcYYY4wxxhhjjDHGGGOM\
            McYYY4wxxhhj0cf9Xi4xRIp9f9v3Pw==
            """))
        let socket = ScriptedSocket()
        socket.dropWhenDone = false
        socket.say(messages: [.text(Data(#"{"is":"opened","id":1}"#.utf8)), .binary(small),
                              .binary(Data("not deflated".utf8)), .text(Data(Self.entry(2, words).utf8))])
        socket.say(Self.entry(3, "three"), #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle"}}}"#)
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in socket })
        chat.start()
        defer { chat.stop() }
        try await until { chat.loaded }
        #expect(socket.sent.first?["channel"]?["deflate"] == .bool(true))
        #expect(chat.entries.map(\.seq) == [1, 2, 3])
        #expect(chat.entries.first?.blocks?.last?.text == words)
    }

    @Test func replaysThenFollowsAndResumesWhereItLeftOff() async throws {
        var sockets: [ScriptedSocket] = []
        let first = ScriptedSocket()
        first.say(#"{"is":"opened","id":1}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"replay","seq":2,"entries":[{"seq":1,"at":0,"ev":{"kind":"prompt","text":"one","uuid":"a"}},{"seq":2,"at":0,"ev":{"kind":"prompt","text":"two","uuid":"b"}}]}}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"waiting","pending":[{"id":"toolu_1","tool":"Bash","input":{"command":"ls"}}]}}}"#,
                  Self.entry(3, "three"))
        let second = ScriptedSocket()
        second.dropWhenDone = false
        // A server replaying a little too much must not duplicate anything.
        second.say(#"{"is":"opened","id":1}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"replay","seq":4,"entries":[]}}"#,
                   Self.entry(3, "three again"), Self.entry(4, "four"))
        var queue = [first, second]
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in
            let s = queue.removeFirst()
            sockets.append(s)
            return s
        })
        chat.start()
        defer { chat.stop() }
        try await until { chat.entries.count == 4 }

        #expect(chat.entries.map { $0.blocks?.first?.text } == ["one", "two", "three", "four"])
        #expect(chat.pending.map(\.id) == ["toolu_1"])
        #expect(chat.activity == "waiting")
        // The second connection asked only for what came after entry 3.
        let open = sockets[1].sent.first
        #expect(open?["channel"]?["since"] == .number(3))
        #expect(open?["channel"]?["session"]?.string == "fix-tests")
        #expect(open?["channel"]?["conv"]?.string == "agent")

        try await chat.answer("toolu_1", allow: false)
        let answer = sockets[1].sent.last
        #expect(answer?["do"]?.string == "chat")
        #expect(answer?["command"]?["op"]?.string == "answer")
        #expect(answer?["command"]?["id"]?.string == "toolu_1")
        #expect(answer?["command"]?["decision"]?["allow"] == .bool(false))
    }

    /// The channel says it fetches pictures, and a picture asked for is asked
    /// once, answered from the host, and asked again on the next connection
    /// when the one it was asked on drops first.
    @Test func fetchesAHeldPictureWhenItIsDrawn() async throws {
        let first = ScriptedSocket()
        first.dropWhenDone = false
        first.say(#"{"is":"opened","id":1}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"replay","seq":0,"entries":[]}}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle"}}}"#)
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in first })
        chat.start()
        defer { chat.discard() }
        try await until { chat.loaded }
        #expect(first.sent.first?["channel"]?["fetch_pictures"] == .bool(true))

        let held = HeldPicture(seq: 7, index: 1)
        async let one = chat.picture(held)
        async let two = chat.picture(held)
        try await until { first.sent.count == 2 }
        #expect(first.sent.last?["command"]?["op"]?.string == "picture")
        #expect(first.sent.last?["command"]?["seq"] == .number(7))
        #expect(first.sent.last?["command"]?["index"] == .number(1))

        first.say(#"{"is":"chat","id":1,"frame":{"t":"picture","seq":7,"index":1,"picture":{"mime":"image/png","data":"AAAA"}}}"#)
        let (a, b) = await (one, two)
        #expect(a == Picture(mime: "image/png", data: "AAAA"))
        #expect(b == a)
        #expect(first.sent.count == 2, "asked once for both")
        // Kept, so drawing it again asks nothing.
        #expect(await chat.picture(held) == a)
        #expect(first.sent.count == 2)

        first.say(#"{"is":"chat","id":1,"frame":{"t":"picture","seq":9,"index":0,"picture":null}}"#)
        #expect(await chat.picture(HeldPicture(seq: 9, index: 0)) == nil)
    }

    @Test func aPictureAskedForAsTheChannelDropsIsAskedAgain() async throws {
        let first = ScriptedSocket()
        first.dropWhenDone = false
        first.say(#"{"is":"opened","id":1}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle"}}}"#)
        let second = ScriptedSocket()
        second.dropWhenDone = false
        var queue = [first, second]
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in queue.removeFirst() })
        chat.start()
        defer { chat.discard() }
        try await until { chat.loaded }
        async let got = chat.picture(HeldPicture(seq: 3, index: 0))
        try await until { first.sent.count == 2 }
        first.dropWhenDone = true
        first.say()
        second.say(#"{"is":"opened","id":1}"#)
        try await until { second.sent.count == 2 }
        #expect(second.sent.last?["command"]?["op"]?.string == "picture")
        second.say(#"{"is":"chat","id":1,"frame":{"t":"picture","seq":3,"index":0,"picture":{"mime":"image/png","data":"BBBB"}}}"#)
        #expect(await got?.data == "BBBB")
    }

    /// A host that answers with less than was asked from has started its
    /// transcript again, as one closed and opened under the same name does:
    /// what was here goes, and all of the new one is asked for.
    @Test func aTranscriptThatStartedAgainIsReplayedWhole() async throws {
        var sockets: [ScriptedSocket] = []
        let first = ScriptedSocket()
        first.say(#"{"is":"opened","id":1}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"replay","seq":3,"entries":[{"seq":1,"at":0,"ev":{"kind":"prompt","text":"one","uuid":"a"}},{"seq":2,"at":0,"ev":{"kind":"prompt","text":"two","uuid":"b"}},{"seq":3,"at":0,"ev":{"kind":"prompt","text":"three","uuid":"c"}}]}}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle"}}}"#)
        let second = ScriptedSocket()
        second.say(#"{"is":"opened","id":1}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"replay","seq":1,"entries":[]}}"#)
        let third = ScriptedSocket()
        third.dropWhenDone = false
        third.say(#"{"is":"opened","id":1}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"replay","seq":1,"entries":[{"seq":1,"at":0,"ev":{"kind":"prompt","text":"new","uuid":"d"}}]}}"#,
                  #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle"}}}"#)
        var queue = [first, second, third]
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in
            let s = queue.removeFirst()
            sockets.append(s)
            return s
        })
        chat.start()
        defer { chat.discard() }
        try await until { sockets.count == 3 && chat.loaded }
        #expect(chat.entries.map { $0.blocks?.first?.text } == ["new"])
        #expect(sockets[1].sent.first?["channel"]?["since"] == .number(3))
        #expect(sockets[2].sent.first?["channel"]?["since"] == .number(0))
    }

    @Test func offersTheEffortsOfTheModelInUseAndSetsOne() async throws {
        let socket = ScriptedSocket()
        socket.dropWhenDone = false
        socket.say(#"{"is":"opened","id":1}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"replay","seq":0,"entries":[]}}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle","model":"claude-opus-5-5","effort":"high","models":[{"value":"default","display_name":"Default","description":"","resolved":"claude-sonnet-5-5","efforts":["low","medium","high"]},{"value":"opus","display_name":"Opus","description":"","resolved":"claude-opus-5-5","efforts":["low","medium","high","xhigh","max"]}]}}}"#)
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in socket })
        chat.start()
        defer { chat.stop() }
        try await until { chat.loaded && chat.effort != nil }

        #expect(chat.effort == "high")
        #expect(chat.efforts == ["low", "medium", "high", "xhigh", "max"], "Opus, by the id the alias stands for")

        try await chat.setEffort("max")
        #expect(socket.sent.last?["command"]?["op"]?.string == "effort")
        #expect(socket.sent.last?["command"]?["effort"]?.string == "max")
        try await chat.setEffort(nil)
        #expect(socket.sent.last?["command"]?["effort"] == .null, "nil is sent, as the model's default")
    }

    @Test func readsHowFullTheContextIsAndOfWhat() async throws {
        let socket = ScriptedSocket()
        socket.dropWhenDone = false
        socket.say(#"{"is":"opened","id":1}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"replay","seq":0,"entries":[]}}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle","context_percentage":42.5,"context_size":200000}}}"#)
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in socket })
        chat.start()
        defer { chat.stop() }
        try await until { chat.loaded }
        #expect(chat.contextPercentage == 42.5)
        #expect(chat.contextSize == 200_000)
    }

    @Test func sendsFilesOnlyToAHostThatTakesThem() async throws {
        let socket = ScriptedSocket()
        socket.dropWhenDone = false
        socket.say(#"{"is":"opened","id":1}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"replay","seq":0,"entries":[]}}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle","files":true}}}"#)
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in socket })
        chat.start()
        defer { chat.stop() }
        try await until { chat.takesFiles }

        try await chat.send("plain")
        #expect(socket.sent.last?["command"]?["files"] == nil, "a message without files is the one it always was")
        try await chat.send("", files: [ChatUpload(name: "a.txt", mime: "text/plain", bytes: Data("hi".utf8))])
        guard case let .array(files)? = socket.sent.last?["command"]?["files"] else {
            Issue.record("no files sent")
            return
        }
        #expect(files.first?["name"]?.string == "a.txt")
        #expect(files.first?["data"]?.string == "aGk=")

        let big = ChatUpload(name: "big", mime: "", bytes: Data(count: ChatUpload.limit + 1))
        await #expect(throws: ServerError.self) { try await chat.send("", files: [big]) }
    }

    @Test func offersDescribedCommandsAndRunsAShellCommandOnlyWhereItCan() async throws {
        let socket = ScriptedSocket()
        socket.dropWhenDone = false
        socket.say(#"{"is":"opened","id":1}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"replay","seq":0,"entries":[]}}"#,
                   #"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle","commands":["review"],"slash_commands":[{"name":"review","description":"Review a pull request","argument_hint":"<pr>","aliases":[]}],"shell":true}}}"#)
        let chat = Chat(record: Self.record, session: "fix-tests", transport: { _ in socket })
        chat.start()
        defer { chat.stop() }
        try await until { chat.runsShell }

        #expect(chat.commands == [SlashCommand(name: "review", description: "Review a pull request", argumentHint: "<pr>")])
        try await chat.shell("git status")
        #expect(socket.sent.last?["command"]?["op"]?.string == "shell")
        #expect(socket.sent.last?["command"]?["command"]?.string == "git status")

        socket.say(#"{"is":"chat","id":1,"frame":{"t":"state","state":{"activity":"idle","commands":["compact"]}}}"#)
        try await until { !chat.runsShell }
        #expect(chat.commands.map(\.name) == ["compact"], "an older host's names, undescribed")
    }

    private func until(_ condition: () -> Bool) async throws {
        for _ in 0..<200 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        Issue.record("timed out")
    }
}
