import HuraKit
import PhotosUI
import SwiftUI

/// A chat session's conversation: the transcript, the reply as it is
/// written, what is waiting on you, and a composer. hura runs Claude Code
/// through the Agent SDK, so a permission request is a request with an id,
/// answered with a button.
/// An entry a search found, for a conversation to open at, and which time:
/// a second tap on the same result goes there again.
struct ChatJump: Equatable {
    var seq: UInt64
    var nonce: Int
}

struct ChatView: View {
    let chat: Chat
    /// The sandbox is still being made. The conversation cannot be reached
    /// until it is, and that is not news: the chat says what is happening, so
    /// a banner saying the server cannot be reached would be a false alarm.
    var preparing = false
    /// The agent the session runs, whose mark is on the model's pill.
    var agent: String?
    /// The open pull request the session is on: a bar over the composer.
    var pull: PullRequestSummary?
    /// The session's figures, asked for when the context ring is opened: the
    /// account's limits are in a poll, not in the conversation.
    var usage: (() async -> Usage?)?
    /// An entry a search found here, to open the conversation at. Taken, and
    /// `onJumped` said, so that coming back later does not go there again.
    var jump: ChatJump?
    var onJumped: (() -> Void)?
    /// Messages waiting on the server to be said to this session's agent.
    var waiting: [QueuedMessage] = []
    /// Keep a message on the server to say at a time, and again by a rule if
    /// one is given. nil hides the clock.
    var onSchedule: ((String, Date, Repeat?) async throws -> Void)?
    /// The server's offset from UTC, from its queue: a repeat's time of day is
    /// on its clock. nil from a server too old to repeat, which is then not
    /// offered.
    var utcOffset: Int?
    /// Take one of `waiting` back.
    var onUnqueue: ((QueuedMessage) -> Void)?
    /// Where this conversation's draft is kept on the phone (`Drafts.key`).
    var draftKey: String?
    /// Paths in the working copy for what is typed after `@`.
    var findFiles: ((String) async throws -> FoundPaths)?
    /// The end of a file in the sandbox: a background command's output.
    var tailFile: ((String) async throws -> TailText)?
    /// Say something else in place of an earlier message: a new conversation
    /// forked at `at`, the uuid of what the agent said last before it (nil
    /// for a plain new one), with `text` said in it. Unset where a
    /// conversation cannot fork, such as a side chat.
    var onBranch: ((_ at: String?, _ text: String) -> Void)?
    /// Ask a question on the side (`/btw`). Unset in a side chat itself.
    var onSideChat: ((String) -> Void)?
    /// To say as soon as the conversation is open, once: a side chat's
    /// question, an edited message's new words. `onSaidFirst` takes it.
    var sayFirst: String?
    var onSaidFirst: (() -> Void)?
    @State private var target: ChatJump?
    /// While a message is being written for later: the time it is for.
    @State private var later: Date?
    /// And how it comes round again; nil is once.
    @State private var cadence: Cadence?
    @State private var found: FoundRow?
    @State private var draft = ""
    @State private var sending = false
    /// Which text field the composer has: a new one each time it is emptied
    /// (`empty()`).
    @State private var field = 0
    @State private var answering: String?
    @State private var atBottom = true
    /// How tall the transcript and what floats over it may be: the screen
    /// under the navigation bar, less the keyboard when it is up.
    @State private var room: CGFloat = 0
    @State private var end = ListEnd()
    @State private var items: [ChatItem] = []
    /// Sent and not yet read: drawn after the turn in progress.
    @State private var queued: [ChatItem] = []
    /// Files to send with the next message.
    @State private var attached: [ChatUpload] = []
    /// Messages sent that the host has not said it has, drawn at once,
    /// rising out of the composer: see `Outgoing`.
    @State private var outgoing: [Outgoing] = []
    /// Where the composer's field and files are, for a message to rise from.
    @State private var pads = LaunchPads()
    /// Where each of `outgoing` is in the list, for its flight to head to.
    @State private var flights = Flights()
    @State private var choosingPhotos = false
    @State private var choosingFiles = false
    @State private var photos: [PhotosPickerItem] = []
    /// The subagents, kept with the items they're folded beside.
    @State private var agents: [AgentInfo] = []
    /// The commands the agent left running in the background.
    @State private var commands: [BackgroundCommand] = []
    /// The subagent being followed, by task id.
    @State private var following: Following?
    /// The background command being followed, by its id.
    @State private var followingCommand: Following?
    /// The message being edited, by its entry's seq: sending forks the
    /// conversation from just before it.
    @State private var branchFrom: UInt64?
    /// What the server found for the last `@` asked about.
    @State private var mentioned: (query: String, paths: [String], error: String?)?
    /// The stash is open in the drawer.
    @State private var stashOpen = false
    @FocusState private var composing: Bool
    private let stash = PromptStash.shared

    /// hura clones every session's repository here.
    private static let cwd = "/sandbox/repo"
    private var working: Bool { chat.activity == "running" }
    /// The last thing Claude did is a tool call still waiting on its result.
    private var callRunning: Bool {
        if case let .tool(_, call)? = items.last { call.result == nil } else { false }
    }
    /// The newest thing is a `!` command still running, whose card says so.
    private var shellRunning: Bool {
        if case let .shell(_, run)? = items.last { run.running } else { false }
    }
    /// The commands on offer: Claude Code's, and the side chat where there
    /// can be one.
    private var offered: [SlashCommand] {
        onSideChat == nil ? chat.commands : [sideCommand] + chat.commands
    }
    /// What is being typed, as Claude Code's terminal reads it.
    private var input: ComposerInput {
        ComposerInput.parse(draft, commands: offered, shell: chat.runsShell)
    }
    private var isShell: Bool {
        if case .shell = input { true } else { false }
    }
    /// A command, which the keyboard mustn't correct: `wc` became "we".
    private var isCode: Bool { isShell || ComposerInput.naming(draft) != nil }
    /// `/btw` and the question.
    private var sideQuestion: String? {
        guard onSideChat != nil, case let .command(name, _, rest) = input,
              name == sideCommand.name || sideCommand.aliases.contains(name) else { return nil }
        return rest.trimmingCharacters(in: .whitespacesAndNewlines)
    }
    /// Sending would steer: while a turn runs, a message waits for it to end,
    /// and a long press on send stops it and says this now instead.
    private var steers: Bool {
        working && branchFrom == nil && later == nil && !isShell && sideQuestion == nil
    }
    /// The `@` being typed, while there is a server to ask.
    private var mention: Mention? {
        guard findFiles != nil, later == nil, !isShell else { return nil }
        return ComposerInput.mention(draft)
    }

    var body: some View {
        let echoes = self.echoes
        let sending = outgoing.filter { !($0.landed && echoes[$0.id] != nil) }
        // The host's copies of messages still drawn as on their way, and the
        // day a copy would start, out of sight until those have landed.
        let hidden = Set(sending.compactMap { echoes[$0.id] }.flatMap { [$0, "\($0).day"] })
        let items = hidden.isEmpty ? self.items : self.items.filter { !hidden.contains($0.id) }
        let queued = hidden.isEmpty ? self.queued : self.queued.filter { !hidden.contains($0.id) }
        let grouped = ChatItem.group(items, working: working)
        let started = working ? ChatTranscript.turnStart(chat.entries) : nil
        // The clock is on the work log's line while it has one.
        let liveFold = grouped.contains { if case .steps(_, _, true) = $0 { true } else { false } }
        VStack(spacing: 0) {
            if !preparing, case let .offline(why) = chat.phase {
                Label(why, glyph: .offline)
                    .font(.footnote)
                    .foregroundStyle(Color.dim)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
                    .background(Color.surface2)
            }
            ScrollViewReader { proxy in
                ZStack(alignment: .bottomTrailing) {
                    // A list, not a lazy stack in a scroll view. The stack
                    // guessed the height of rows it had not drawn, and when
                    // a turn ended and its steps folded shut under the screen
                    // it lost its place: it drew nothing, wherever it was
                    // scrolled, until the next message came.
                    List {
                        Group {
                            if items.isEmpty && queued.isEmpty && waiting.isEmpty && sending.isEmpty { emptyState }
                            ChatRows(items: grouped, cwd: Self.cwd, working: working, receipts: chat.receipts, agent: agent ?? "claude")
                            sendingRows(sending.filter { !$0.behind }, after: items)
                            // Under whatever is being written, for the whole
                            // turn, as on the desktop; not the dots while a
                            // tool call is running, whose line has its own,
                            // but still how long the turn has taken.
                            Writing(chat: chat,
                                    showsWorking: working && chat.pending.isEmpty && !callRunning && !shellRunning,
                                    started: working && chat.pending.isEmpty && !shellRunning && !liveFold
                                        ? started : nil)
                            ChatRows(items: queued, cwd: Self.cwd, working: working, receipts: chat.receipts)
                            sendingRows(sending.filter(\.behind), after: nil)
                            // What is waiting on the server to be said, last,
                            // on your side: it is what you will say next.
                            ForEach(waiting) { m in
                                WaitingBubble(message: m, utcOffset: utcOffset,
                                              edit: onUnqueue.map { unqueue in { unqueue(m); takeBack(m) } },
                                              remove: onUnqueue.map { unqueue in { unqueue(m) } })
                            }
                            Color.clear.frame(height: 1).id("bottom")
                                .onAppear { atBottom = true }
                                // Not the empty one's, going as the history
                                // arrives: that came after the new one's
                                // appearing, and left the arrow up for good.
                                .onDisappear { [empty = items.isEmpty] in
                                    if items.isEmpty == empty && !end.gliding { atBottom = false }
                                }
                        }
                        .listRowInsets(EdgeInsets(top: 6, leading: 14, bottom: 6, trailing: 14))
                        .listRowSeparator(.hidden)
                        .listRowBackground(Color.clear)
                        .environment(\.foundRow, found)
                        .environment(\.turnStarted, started)
                        .environment(\.editPrompt, onBranch == nil ? nil : EditPrompt { seq, text in edit(from: seq, text) })
                        .environment(\.backgroundCommands, tailFile == nil ? nil : BackgroundCommands(all: commands) {
                            followingCommand = Following(id: $0.id)
                        })
                    }
                    .listStyle(.plain)
                    .scrollContentBackground(.hidden)
                    .environment(\.defaultMinListRowHeight, 0)
                    .contentMargins(.vertical, 6, for: .scrollContent)
                    // A button in a row with no style of its own is the
                    // whole row's, in a list.
                    .buttonStyle(.borderless)
                    .onChange(of: chat.entries.count, initial: true) { fold(proxy) }
                    .onChange(of: chat.loaded) { fold(proxy) }
                    .onChange(of: jump, initial: true) {
                        guard let jump else { return }
                        target = jump
                        onJumped?()
                    }
                    .onChange(of: target) { fold(proxy) }
                    .onChange(of: waiting.count) { if atBottom { end.scroll() } }
                    .background {
                        FollowsReply(chat: chat) {
                            if atBottom { end.glide() }
                        }
                    }
                    .scrollDismissesKeyboard(.interactively)
                    .background { ListEnd.Finder(end: end) }
                    FlightLayer(flights: flights,
                                flying: sending.compactMap { o in
                                    o.landed ? nil : o.from.map { .init(id: o.id, prompt: o.prompt, from: $0) }
                                },
                                landed: land)
                    if !atBottom {
                        Button {
                            end.scroll(animated: true)
                        } label: {
                            Image(systemName: "arrow.down")
                                .font(.headline)
                                .frame(width: 40, height: 40)
                                .contentShape(Circle())
                                .glass(in: Circle(), interactive: true)
                        }
                        .buttonStyle(.plain)
                        .padding(14)
                    }
                }
                // Over the transcript rather than under it, which scrolls on
                // beneath the composer.
                .glassBar(edge: .bottom) { bottom }
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { room = $0 }
            }
        }
        // Grove's canvas, lit from the top, with the cards and your bubble a
        // step up from it.
        .groveCanvas()
        // A picture tapped in a row opens from here, so it stays open as
        // the rows are drawn again; a subagent's screen opens its own.
        .picturesOpenHere()
        .sheet(item: $following) { f in AgentScreen(chat: chat, id: f.id).picturesOpenHere() }
        .sheet(item: $followingCommand) { f in
            if let tailFile { CommandScreen(chat: chat, id: f.id, tail: tailFile).picturesOpenHere() }
        }
        .alert("Couldn't do that", isPresented: Binding(get: { chat.error != nil }, set: { if !$0 { chat.error = nil } })) {
            Button("OK") { chat.error = nil }
        } message: {
            Text(chat.error ?? "")
        }
        // A draft left here last time, unless something is already typed.
        .task(id: draftKey) {
            if let draftKey, draft.isEmpty { draft = Drafts().read(draftKey) }
        }
        .onChange(of: draft) {
            if let draftKey { Drafts().write(draftKey, draft) }
        }
        // A side chat's question or an edited message's words, said as soon
        // as the conversation is there to hear them.
        .task(id: chat.loaded && chat.phase == .live) {
            guard chat.loaded, chat.phase == .live, let words = sayFirst else { return }
            onSaidFirst?()
            do { try await chat.send(words) } catch { chat.error = error.userMessage }
        }
        // What the server has for the `@` being typed, a moment after typing
        // stops.
        .task(id: mention?.query) {
            guard let query = mention?.query, let findFiles else { return }
            try? await Task.sleep(for: .milliseconds(200))
            guard !Task.isCancelled else { return }
            do {
                mentioned = (query, try await findFiles(query).paths, nil)
            } catch {
                guard !Task.isCancelled else { return }
                let said = error.userMessage
                mentioned = (query, [], said.firstMatch(of: /(?i)unsupported|unknown variant/) != nil
                    ? "This server can't look for files yet: update hurad." : said)
            }
        }
    }

    /// The transcript as rows, once it is all here. A long one replays in
    /// several frames, oldest first; drawing each as it came scrolled the
    /// whole history past on the way to the newest. Until the chat says it
    /// is loaded there is a spinner, and then the rows arrive at once and
    /// the list opens at the bottom. After that a new entry follows the
    /// bottom only for someone already there.
    private func fold(_ proxy: ScrollViewProxy) {
        guard chat.loaded else { return }
        let had = !items.isEmpty
        (items, queued) = ChatItem.fold(chat.entries)
        agents = AgentInfo.all(chat.entries)
        commands = tailFile == nil ? [] : BackgroundCommand.all(chat.entries)
        if let target, found?.nonce != target.nonce,
           let at = ChatItem.locate(ChatItem.group(items, working: working), seq: target.seq) {
            found = FoundRow(id: at.id, nonce: target.nonce)
            atBottom = false
            ChatView.reveal(at.id, in: proxy)
        } else if !had || atBottom {
            if had { end.glide() } else { end.scroll() }
        }
        settle()
    }

    /// Scrolls a row to the middle: once the stack has been made again with
    /// the history in it, and again once a turn opening around the row, or
    /// rows above it measuring themselves, has moved it.
    static func reveal(_ id: String, in proxy: ScrollViewProxy) {
        Task { @MainActor in
            for wait in [150, 450] {
                try? await Task.sleep(for: .milliseconds(wait))
                proxy.scrollTo(id, anchor: .center)
            }
        }
    }

    /// The most a question, plan or permission may take of the screen. A
    /// fixed height was more than there is with the keyboard up, and the card
    /// pushed past both ends: its question went under the navigation bar and
    /// the composer under the keyboard. A share of the room there is instead,
    /// within which the card scrolls, from its question down.
    private var askHeight: CGFloat {
        guard room > 0 else { return 420 }
        return min(420, max(120, room * 0.6))
    }

    /// What floats over the end of the transcript: what is waiting on you,
    /// the work going on beside the conversation, the pull request, and the
    /// composer.
    private var bottom: some View {
        VStack(spacing: 8) {
            // The oldest first; the rest wait their turn, as in the terminal.
            if let ask = chat.pending.first {
                ScrollView {
                    AskCard(ask: ask, enabled: answering == nil && chat.phase == .live,
                            height: askHeight - (chat.pending.count > 1 ? 24 : 0)) { answer(ask, $0) }
                        .id(ask.id)
                    if chat.pending.count > 1 {
                        Text("\(chat.pending.count - 1) more after this").font(.caption).foregroundStyle(Color.dim)
                            .padding(.bottom, 6)
                    }
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(maxHeight: askHeight)
                .fixedSize(horizontal: false, vertical: true)
                .clipShape(RoundedRectangle(cornerRadius: 24))
                .glass(in: RoundedRectangle(cornerRadius: 24))
                .padding(.horizontal, 12)
            }
            if !agents.isEmpty || !commands.isEmpty {
                AgentsStrip(agents: agents, commands: commands) { following = Following(id: $0.id) } openCommand: {
                    followingCommand = Following(id: $0.id)
                }
            }
            if let pull { PullBar(pull: pull) }
            if !stash.all.isEmpty { stashTab }
            composer
        }
        .padding(.top, 8)
        .padding(.bottom, 6)
        // Where there is Liquid Glass the conversation scrolls on under the
        // glass, and the system softens it at the edge. Elsewhere, the canvas
        // behind it, fading in at its top, as T3 Code's composer sits: the
        // conversation showed through the gaps between the strips.
        .background {
            if #unavailable(iOS 26) {
                VStack(spacing: 0) {
                    LinearGradient(colors: [Color.canvas.opacity(0), Color.canvas], startPoint: .top, endPoint: .bottom)
                        .frame(height: 16)
                    Color.canvas
                }
                .ignoresSafeArea(edges: .bottom)
            }
        }
    }

    /// The tab over the box that opens the stash, while it has something in
    /// it, as T3 Code has it.
    private var stashTab: some View {
        HStack {
            Button {
                withAnimation(.snappy) { stashOpen.toggle() }
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: "tray.full")
                    Text("Stash")
                    Text("\(stash.all.count)").foregroundStyle(Color.dimmer)
                    Image(systemName: "chevron.up")
                        .font(.caption2.weight(.semibold))
                        .rotationEffect(.degrees(stashOpen ? 180 : 0))
                }
                .font(.caption)
                .foregroundStyle(stashOpen ? Color.ink : Color.dim)
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .contentShape(Capsule())
                .glass(interactive: true)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Prompts put aside, \(stash.all.count)")
            Spacer()
        }
        .padding(.horizontal, 16)
    }

    @ViewBuilder
    private var emptyState: some View {
        VStack(spacing: 8) {
            if let notice = chat.notice {
                Text(notice)
            } else if chat.loaded {
                Text("No messages yet").font(.headline).foregroundStyle(Color.ink)
                Text("Send \(speaker) a message below.")
            } else {
                Sprout(size: Sprout.screen).foregroundStyle(Color.dim)
            }
        }
        .font(.subheadline)
        .foregroundStyle(Color.dim)
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(.top, 60)
    }

    /// Slash commands that fit the name being typed, best first.
    private var suggestions: [SlashCommand] {
        guard let typed = ComposerInput.naming(draft) else { return [] }
        return SlashCommand.matching(typed, in: offered)
    }

    /// What sending will do, when it isn't to say something to Claude: run a
    /// shell command, or a slash command, which says what it does once the
    /// list of them has gone; and, while a turn runs, that a message waits
    /// for it, and how to say it now instead.
    @ViewBuilder
    private var modeNote: some View {
        switch input {
        case .shell:
            note(Label("Runs in the working copy. \(speaker) sees what it prints with your next message.", glyph: .agentTerminal))
        case let .command(_, known?, _) where suggestions.isEmpty:
            HStack(spacing: 6) {
                Text("/\(known.name)")
                    .font(.caption.monospaced().weight(.semibold))
                    .foregroundStyle(Color.accentColor)
                if !known.argumentHint.isEmpty {
                    Text(known.argumentHint).font(.caption.monospaced()).foregroundStyle(Color.dimmer)
                }
                Text(known.description).font(.caption).foregroundStyle(Color.dim)
            }
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.top, 12)
        default:
            if steers && canSend {
                note(Label("Sends when this turn ends. Hold send to stop it and send now.", systemImage: "text.append"))
            }
        }
    }

    private func note(_ label: some View) -> some View {
        label
            .font(.caption)
            .foregroundStyle(Color.dim)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.top, 12)
    }

    private var canSend: Bool {
        if case let .shell(line) = input { return !line.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        if let sideQuestion { return !sideQuestion.isEmpty }
        return !(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && attached.isEmpty)
    }

    /// Claude Code's permission modes, in the desktop window's words, and
    /// shorter for the composer, where they share a line with the model.
    nonisolated static let modes: [(value: String, label: String, short: String)] = [
        ("auto", "Auto", "Auto"),
        ("default", "Ask", "Ask"),
        ("acceptEdits", "Accept Edits", "Edits"),
        ("plan", "Plan", "Plan"),
    ]

    /// The modes `agent` has: Codex has no plan mode, which `hura-codex.mjs`
    /// would ask in as Ask does.
    nonisolated static func modes(for agent: String?) -> [(value: String, label: String, short: String)] {
        agent == "codex" ? modes.filter { $0.value != "plan" } : modes
    }

    /// Who a message is said to, as the composer names it.
    private var speaker: String { agent == "codex" ? "Codex" : "Claude" }

    /// A reasoning effort as Claude Code's `/effort` says it.
    static func effortName(_ e: String) -> String {
        e == "xhigh" ? "Extra High" : e.prefix(1).uppercased() + e.dropFirst()
    }

    /// The same, shorter, for the composer's pill when the line has no room
    /// for the whole: the menu still says it in full.
    static func shortEffortName(_ e: String) -> String {
        switch e {
        case "xhigh": "X-High"
        case "medium": "Med"
        default: effortName(e)
        }
    }

    /// Attach, put what is written aside, and send it later: what the `+`
    /// holds, as the Claude app's holds its extras, so the line under the
    /// message keeps room for the model.
    private var attachMenu: some View {
        Menu {
            // Only for a host that keeps them: an older one drops them.
            if chat.takesFiles {
                Button("Photo Library", systemImage: "photo.on.rectangle") { choosingPhotos = true }
                Button("Files", glyph: .folder) { choosingFiles = true }
                Divider()
            }
            Button("Put Aside", systemImage: "tray.and.arrow.down") { putAside() }
                .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            // Text only: a file isn't something the server keeps for later.
            if onSchedule != nil, later == nil, !isShell, branchFrom == nil {
                Button("Send Later", systemImage: "calendar.badge.clock") { later = .now.addingTimeInterval(60 * 60) }
                    .disabled(!attached.isEmpty)
            }
        } label: {
            Image(systemName: "plus")
                .font(.body.weight(.medium))
                .foregroundStyle(Color.ink)
                .frame(width: 36, height: 36)
                .background(Color.hover, in: Circle())
                .contentShape(Circle())
        }
        .accessibilityLabel("Attach or put aside")
    }

    /// Stop while Claude works and nothing is typed; send otherwise. While a
    /// turn runs, send says it will wait, and a long press offers to stop the
    /// turn and send now.
    @ViewBuilder
    private var sendButton: some View {
        if later != nil {
            Button { send() } label: {
                Round(symbol: "calendar.badge.clock", fill: .accentColor, dim: !canSend || sending)
            }
            .disabled(!canSend || sending)
            .accessibilityLabel("Schedule")
        } else if working && draft.isEmpty && attached.isEmpty {
            Button {
                Task { try? await chat.interrupt() }
            } label: {
                Image(systemName: "stop.fill")
                    .font(.caption)
                    .foregroundStyle(.white)
                    .frame(width: 36, height: 36)
                    .background(Color.stop, in: Circle())
            }
            .accessibilityLabel("Stop \(speaker)")
        } else if steers {
            Button { send() } label: {
                Round(symbol: "text.append", fill: .accentColor, dim: !canSend || sending)
            }
            .disabled(!canSend || sending)
            .contextMenu {
                Button("Send Now", systemImage: "arrow.turn.up.right") { send(steer: true) }
                Button("Send After This Turn", systemImage: "text.append") { send() }
            }
            .accessibilityLabel("Send after this turn")
            .accessibilityAction(named: "Stop the turn and send now") { send(steer: true) }
        } else {
            Button { send() } label: {
                Round(symbol: branchFrom != nil ? "arrow.triangle.branch" : "arrow.up", fill: .accentColor,
                      dim: !canSend || sending)
            }
            .disabled(!canSend || sending)
            .accessibilityLabel(isShell ? "Run" : branchFrom != nil ? "Send in a new conversation" : "Send")
        }
    }

    /// The drawer on the card's top edge: the commands or files that fit what
    /// is typed, or the stash.
    @ViewBuilder
    private var drawer: some View {
        if !suggestions.isEmpty {
            ComposerDrawer {
                CommandSuggestions(commands: suggestions) { draft = "/\($0.name) " }
            }
        } else if let mention {
            ComposerDrawer {
                MentionSuggestions(paths: mentioned?.paths ?? [], error: mentioned?.error,
                                   searching: mentioned?.query != mention.query) { path in
                    draft = ComposerInput.mentioning(path, in: draft)
                }
            }
        } else if stashOpen, !stash.all.isEmpty {
            ComposerDrawer {
                StashList(stashed: stash.all) { s in
                    takeOut(s)
                } delete: { s in
                    stash.take(s.id)
                }
            }
        }
    }

    /// Whether the composer is open as a card rather than shut to one line:
    /// while it is being written in, and whenever there is something in it
    /// or on it to see.
    private var composerOpen: Bool {
        composing || !draft.isEmpty || !attached.isEmpty || later != nil || branchFrom != nil
            || !suggestions.isEmpty || mention != nil || (stashOpen && !stash.all.isEmpty)
    }

    /// The composer as Messages and the Claude app have theirs on iOS 26.
    /// Shut, it is one capsule of glass: attach, the message, and send or
    /// stop. Open, while writing or with something in it, it is a card with
    /// the drawer on its top edge, what is attached, the message, and under
    /// it attach (which holds send later), the model and the mode as pills,
    /// how full the context is, and send. The field is one view in both, so it keeps the
    /// keyboard as the card opens around it.
    private var composer: some View {
        let open = composerOpen
        return VStack(alignment: .leading, spacing: 0) {
            drawer
            if branchFrom != nil {
                ComposerBar(glyph: .edit, text: "Editing an earlier message: sending starts a new conversation from there.") {
                    branchFrom = nil
                    draft = ""
                }
            }
            if !attached.isEmpty {
                AttachedStrip(files: attached) { f in attached.removeAll { $0.id == f.id } }
                    .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { pads.strip = $0 }
            }
            modeNote
            if let at = later { scheduleLine(at) }
            HStack(alignment: .bottom, spacing: 8) {
                if !open { attachMenu }
            TextField(later == nil ? "Message \(speaker)" : "Message for later", text: $draft, axis: .vertical)
                .lineLimit(1...6)
                // A `!` command is code, and set as code.
                .font(isShell ? Font.body.monospaced() : Font.body)
                .foregroundStyle(Color.ink)
                .autocorrectionDisabled(isCode)
                .textInputAutocapitalization(isCode ? TextInputAutocapitalization.never : .sentences)
                .focused($composing)
                .id(field)
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { pads.field = $0 }
                // Level with the round buttons beside it when shut, and the
                // card's text inset when open.
                .padding(.vertical, open ? 0 : 7)
                .padding(.leading, open ? 8 : 4)
                if !open { sendButton }
            }
            .buttonStyle(.plain)
            .padding(open ? EdgeInsets(top: 14, leading: 8, bottom: 10, trailing: 16) : EdgeInsets(top: 8, leading: 8, bottom: 8, trailing: 8))
            if open {
                HStack(spacing: 6) {
                    attachMenu
                    ModelMenu(chat: chat, agent: agent)
                    ModeMenu(chat: chat, agent: agent)
                    Spacer(minLength: 0)
                    if chat.status == "compacting" {
                        Text("compacting").font(.caption).foregroundStyle(Color.dim).lineLimit(1)
                    }
                    if chat.loaded {
                        ContextRing(percentage: chat.contextPercentage, size: chat.contextSize, usage: usage)
                    }
                    sendButton
                }
                .buttonStyle(.plain)
                .padding(.horizontal, 8)
                .padding(.bottom, 8)
                .transition(.opacity)
            }
        }
        .animation(.smooth(duration: 0.25), value: open)
        // 26 round: shut, half of its 52 points, so a capsule; open, the
        // card's corners.
        .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
        .glass(in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 26, style: .continuous)
            .strokeBorder(isShell ? Color.accentColor : .clear, lineWidth: 1))
        .padding(.horizontal, 12)
        .disabled(chat.phase != .live)
        .photosPicker(isPresented: $choosingPhotos, selection: $photos, maxSelectionCount: 10, matching: .images)
        .onChange(of: photos) {
            let picked = photos
            photos = []
            Task {
                for (i, item) in picked.enumerated() {
                    guard let data = try? await item.loadTransferable(type: Data.self),
                          let photo = Attachments.photo(data, name: "photo-\(attached.count + i + 1).jpg")
                    else {
                        chat.error = "That photo couldn't be read."
                        continue
                    }
                    attached.append(photo)
                }
            }
        }
        .fileImporter(isPresented: $choosingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            do {
                attached += try result.get().map(Attachments.file)
            } catch {
                chat.error = error.userMessage
            }
        }
    }

    /// When a message for later is to be said, and whether it comes round
    /// again: once, or by one of the queue's rules, where the server can.
    private func scheduleLine(_ at: Date) -> some View {
        HStack(spacing: 6) {
            DatePicker(cadence == .hourly ? "From" : "Say it at", selection: Binding(get: { at }, set: { later = $0 }),
                       in: Date.now..., displayedComponents: cadence == nil ? [.date, .hourAndMinute] : [.hourAndMinute])
                .font(.footnote)
                .foregroundStyle(Color.dim)
            if utcOffset != nil {
                Menu {
                    Picker("Repeat", selection: $cadence) {
                        Text("Once").tag(Cadence?.none)
                        ForEach(Cadence.all) { c in Text(c.label).tag(Cadence?.some(c)) }
                    }
                } label: {
                    HStack(spacing: 3) {
                        if cadence != nil { Image(systemName: "repeat") }
                        Text(cadence?.label ?? "Once")
                    }
                    .font(.footnote)
                    .foregroundStyle(cadence == nil ? Color.dim : Color.ink)
                    .padding(.horizontal, 8)
                    .frame(height: 30)
                    .background(Color.surface2, in: Capsule())
                }
                .menuOrder(.fixed)
                .accessibilityLabel("Repeat, \(cadence?.label ?? "Once")")
            }
            Button {
                later = nil
                cadence = nil
            } label: { Image(systemName: "xmark.circle.fill") }
                .foregroundStyle(Color.dimmer)
                .accessibilityLabel("Send now instead")
        }
        .padding(.horizontal, 16)
        .padding(.top, 12)
    }

    // MARK: Sending

    private func send(steer: Bool = false) {
        if let at = later, let onSchedule {
            let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { return }
            let parts = Calendar.current.dateComponents([.hour, .minute], from: at)
            let rule = cadence?.rule(hour: parts.hour ?? 0, minute: parts.minute ?? 0,
                                     serverOffset: utcOffset ?? TimeZone.current.secondsFromGMT())
            sending = true
            Task {
                defer { sending = false }
                do {
                    try await onSchedule(text, at, rule)
                    empty()
                    later = nil
                    cadence = nil
                } catch {
                    chat.error = error.userMessage
                }
            }
            return
        }
        if case let .shell(line) = input {
            run(line)
            return
        }
        if let question = sideQuestion, let onSideChat {
            guard !question.isEmpty else { return }
            onSideChat(question)
            empty()
            return
        }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        if let from = branchFrom, let onBranch {
            guard !text.isEmpty else { return }
            // Forked from what the agent said last before the message; the
            // conversation edited stays as it was.
            onBranch(ChatTranscript.assistantBefore(chat.entries, seq: from), text)
            empty()
            branchFrom = nil
            return
        }
        let files = attached
        guard !text.isEmpty || !files.isEmpty else { return }
        // Emptied now rather than once the server has it, so nothing typed
        // during the round trip is wiped with it; put back if it fails and
        // nothing new has been typed.
        let on = launch(text: text, files: files)
        empty()
        attached = []
        sending = true
        let steering = steer && working
        Task {
            defer { sending = false }
            do {
                // Steering is the turn stopped and this said in its place:
                // the host takes the message as the next turn once the
                // interrupt has ended this one.
                if steering { try await chat.interrupt() }
                try await chat.send(text, files: files)
            } catch {
                outgoing.removeAll { $0.id == on }
                if draft.isEmpty { draft = text }
                if attached.isEmpty { attached = files }
                chat.error = error.userMessage
            }
        }
    }

    // MARK: On its way

    /// A message sent, drawn at once as the host will keep it, rising from
    /// where it was in the composer: the words from the field, or the whole
    /// of it from the files, growing from their size there. Returns its id,
    /// to take it back if sending fails.
    private func launch(text: String, files: [ChatUpload]) -> UUID {
        let pictures = files.filter(Self.keptAsPicture)
        let prompt = Prompt(text: text, pictures: pictures.map { Picture(mime: $0.mime, data: $0.data) },
                            files: files.filter { !Self.keptAsPicture($0) }.map(\.name), sent: Date(), read: nil)
        // The strip's first file is 14 points in and 10 down, 56 wide when it
        // is a picture; the bubble's words 13 in and 8 down from its corner.
        let from: Launch? = files.isEmpty
            ? pads.field.map { Launch(origin: CGPoint(x: $0.minX - 13, y: $0.minY - 8)) }
            : pads.strip.map { Launch(origin: CGPoint(x: $0.minX + 14, y: $0.minY + 10),
                                      width: pictures.isEmpty ? nil : 56) }
        let o = Outgoing(prompt: prompt, after: chat.entries.last?.seq ?? 0, behind: working && chat.receipts,
                         from: from)
        outgoing.append(o)
        // Sending goes to the foot of the conversation, as Messages does.
        atBottom = true
        end.glide()
        // Landed when its flight does; this in case it never flies, with
        // nowhere to fly from or its row never laid out.
        DispatchQueue.main.asyncAfter(deadline: .now() + Outgoing.landing) { land(o.id) }
        DispatchQueue.main.asyncAfter(deadline: .now() + Outgoing.lost) {
            outgoing.removeAll { $0.id == o.id }
            flights.targets[o.id] = nil
        }
        return o.id
    }

    /// A message on its way has landed: its row shows, in place of its
    /// flight, and lets go for the host's copy if that has come.
    private func land(_ id: UUID) {
        if let i = outgoing.firstIndex(where: { $0.id == id }), !outgoing[i].landed {
            var quiet = Transaction()
            quiet.disablesAnimations = true
            withTransaction(quiet) { outgoing[i].landed = true }
        }
        settle()
    }

    /// The pictures the host keeps the bytes of, and so sends back to be
    /// drawn; anything else comes back as its name. As `PICTURE_TYPES` and
    /// `PICTURE_BASE64` in `hura-agent.mjs`.
    private static func keptAsPicture(_ f: ChatUpload) -> Bool {
        ["image/png", "image/jpeg", "image/gif", "image/webp"].contains(f.mime) && f.data.utf8.count <= 5 << 20
    }

    /// Each message on its way matched with the host's copy of it, once that
    /// has come, by the copy's row: the first of your messages with its
    /// words and as many files, after the entry it was sent at.
    private var echoes: [UUID: String] {
        var found: [UUID: String] = [:]
        var claimed = Set<String>()
        for o in outgoing {
            for case let .prompt(id, p) in items + queued {
                guard let seq = ChatItem.seq(of: id), seq > o.after, !claimed.contains(id),
                      p.text == o.prompt.text, p.pictures.count == o.prompt.pictures.count,
                      p.files.count == o.prompt.files.count else { continue }
                found[o.id] = id
                claimed.insert(id)
                break
            }
        }
        return found
    }

    /// Lets go of each message on its way whose copy has come and that has
    /// landed: the copy takes its place, where it already is.
    private func settle() {
        let echoes = echoes
        guard outgoing.contains(where: { $0.landed && echoes[$0.id] != nil }) else { return }
        var quiet = Transaction()
        quiet.disablesAnimations = true
        withTransaction(quiet) {
            for o in outgoing where o.landed && echoes[o.id] != nil { flights.targets[o.id] = nil }
            outgoing.removeAll { $0.landed && echoes[$0.id] != nil }
        }
    }

    /// Messages on their way, where their copies will be: after the
    /// conversation, or behind the turn with the queued ones. Under the day's
    /// line the copy would start with, drawn now so it does not push the
    /// message down when the copy takes its place; one behind a turn has
    /// none until it is read.
    @ViewBuilder
    private func sendingRows(_ these: [Outgoing], after items: [ChatItem]?) -> some View {
        if let first = these.first, let items, let sent = first.prompt.sent {
            let day: Date? = items.lazy.reversed().compactMap { if case let .day(_, d) = $0 { d } else { nil } }.first
            if day.map({ !Calendar.current.isDate($0, inSameDayAs: sent) }) ?? true {
                ChatRows(items: [.day(id: "sending.day", date: sent)], cwd: Self.cwd, working: working)
            }
        }
        ForEach(these) { o in
            PromptRow(id: "sending.\(o.id)", prompt: o.prompt, receipts: false, working: working,
                      flying: !o.landed && o.from != nil, at: { flights.targets[o.id] = $0 })
        }
    }

    /// A `!` command, for the sandbox's shell. Files wait for the next
    /// message: a command doesn't take them.
    private func run(_ line: String) {
        let command = line.trimmingCharacters(in: .whitespacesAndNewlines)
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !command.isEmpty else { return }
        empty()
        sending = true
        Task {
            defer { sending = false }
            do {
                try await chat.shell(command)
            } catch {
                if draft.isEmpty { draft = text }
                chat.error = error.userMessage
            }
        }
    }

    /// "Edit from Here": the message's words back in the box, and sending
    /// them forks the conversation from just before it.
    private func edit(from seq: UInt64, _ text: String) {
        branchFrom = seq
        later = nil
        draft = text
        composing = true
    }

    /// A queued message taken back off the queue to be changed: its words in
    /// the box, after anything already there.
    private func takeBack(_ m: QueuedMessage) {
        draft = draft.isEmpty ? m.text : draft + "\n\n" + m.text
        composing = true
    }

    /// What is written, put aside in the stash, and the box emptied for the
    /// next thing.
    private func putAside() {
        stash.put(draft)
        empty()
    }

    /// The box emptied of what was just sent or put aside, in a new text
    /// field rather than the old one cleared: the keyboard commits a pending
    /// prediction, correction or marked text into the field it was typing in
    /// after it is emptied, which put the message back, or kept it on screen
    /// while the draft was empty. Now that lands in a field that is gone. The
    /// keyboard stays up, moved to the new one.
    private func empty() {
        let focused = composing
        draft = ""
        field += 1
        if focused { DispatchQueue.main.async { composing = true } }
    }

    /// One taken out of the stash: back in the box, and out of the stash. What
    /// was in the box goes into the stash in its place, so nothing is lost.
    private func takeOut(_ s: Stashed) {
        let had = draft
        stash.take(s.id)
        stash.put(had)
        draft = s.text
        stashOpen = false
        composing = true
    }

    private func answer(_ ask: Ask, _ decision: ChatDecision) {
        answering = ask.id
        Task {
            defer { answering = nil }
            do { try await chat.answer(ask.id, decision: decision) } catch { chat.error = error.userMessage }
        }
    }
}

/// The composer's round button: a glyph on a filled circle.
private struct Round: View {
    let symbol: String
    let fill: Color
    let dim: Bool

    var body: some View {
        Image(systemName: symbol)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(Color.accentInk)
            .frame(width: 36, height: 36)
            .background(fill, in: Circle())
            .opacity(dim ? 0.4 : 1)
    }
}


/// A model id as a person would say it: `claude-opus-5-5[1m]` is Opus 5.5
/// (1M). Anything that doesn't look like an id is left as it is.
func modelName(_ id: String) -> String {
    guard let m = id.wholeMatch(of: /claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?(\[1m\])?/) else { return id }
    let family = m.1.prefix(1).uppercased() + m.1.dropFirst()
    let name = "\(family) \(m.2)\(m.3.map { ".\($0)" } ?? "")"
    return m.4 == nil ? name : "\(name) (1M)"
}


/// The reply as Claude writes it, and that it is still working. The only
/// rows that read the reply: when the transcript's own view did, every word
/// drew the whole lazy stack again, and rows scrolled to while it was busy
/// came up blank until it caught up.
private struct Writing: View {
    let chat: Chat
    let showsWorking: Bool
    /// When the turn in progress started, while there is one to time.
    let started: Date?

    var body: some View {
        if !chat.streaming.isEmpty {
            SmoothMarkdown(text: chat.streaming).opacity(0.8)
        }
        // T3 Code's line for a turn under way, as the desktop's: "Working
        // for" and a running clock, with no spinner beside it.
        if showsWorking || started != nil {
            HStack(spacing: 4) {
                Text(started == nil ? "Working" : "Working for")
                if let started { Elapsed(since: started).font(.subheadline.monospacedDigit()) }
            }
            .font(.subheadline)
            .foregroundStyle(Color.dim)
        }
    }
}

/// Keeps the transcript at its bottom as the reply grows, from outside it,
/// for the same reason.
private struct FollowsReply: View {
    let chat: Chat
    let follow: () -> Void

    var body: some View {
        Color.clear.onChange(of: chat.streaming) { follow() }
    }
}

/// The model and its effort, in one menu, as Claude Code's app has them:
/// "Opus 5.5 Medium". A view of its own, so that only the model's state draws
/// it again: a menu drawn again while it is open goes back to its top, and the
/// chat around it is drawn again with every word Claude writes.
private struct ModelMenu: View {
    let chat: Chat
    let agent: String?

    @ViewBuilder
    var body: some View {
        if !chat.models.isEmpty || !chat.efforts.isEmpty {
            Menu {
                if !chat.models.isEmpty {
                    Section("Model") {
                        Picker("Model", selection: Binding(get: { chat.model ?? chat.models[0].value }, set: { m in
                            Task { do { try await chat.setModel(m) } catch { chat.error = error.userMessage } }
                        })) {
                            ForEach(chat.models) { m in
                                Text(m.displayName).tag(m.value)
                            }
                        }
                        .pickerStyle(.inline)
                    }
                }
                if !chat.efforts.isEmpty {
                    Section("Effort") {
                        Picker("Effort", selection: Binding(get: { chat.effort ?? "" }, set: { e in
                            Task { do { try await chat.setEffort(e.isEmpty ? nil : e) } catch { chat.error = error.userMessage } }
                        })) {
                            Text("Model's Default").tag("")
                            ForEach(chat.efforts, id: \.self) { e in
                                Text(ChatView.effortName(e)).tag(e)
                            }
                        }
                        .pickerStyle(.inline)
                    }
                }
            } label: {
                ModelLabel(agent: agent, model: modelLabel, effort: chat.effort,
                           models: chat.models.map(\.displayName), efforts: chat.models.flatMap(\.efforts) + chat.efforts)
                    .modifier(Chip())
            }
            // The model first, as the pill says it, though the menu opens
            // upwards from the bottom of the screen.
            .menuOrder(.fixed)
            .accessibilityLabel("Model and effort")
        }
    }

    /// The model as its menu names it: the session's model is often an
    /// alias, `sonnet`, which only the list says is Sonnet 5.5.
    private var modelLabel: String? {
        guard let model = chat.model else { return chat.models.first?.displayName }
        return chat.models.first { $0.value == model }?.displayName ?? modelName(model)
    }
}

/// The pill's words: the model and its effort. As wide as the widest the menu
/// can make them, so picking another changes the words and not the pill,
/// which otherwise grew and shrank under the finger. Where the line has no
/// room for the widest in full, the effort is said shorter, and where it has
/// none for that, left out.
private struct ModelLabel: View {
    let agent: String?
    let model: String?
    let effort: String?
    /// Every model and effort the menu offers, to make room for the widest.
    let models: [String]
    let efforts: [String]

    var body: some View {
        ViewThatFits(in: .horizontal) {
            roomy(ChatView.effortName)
            roomy(ChatView.shortEffortName)
            // The model alone, cut short if it must be: the last resort is
            // laid out in whatever room there is.
            HStack(spacing: 4) {
                AgentMark(agent: agent, size: 15)
                if let model { Text(model).foregroundStyle(Color.ink) }
            }
        }
    }

    /// The words with room kept for the widest model and the widest effort,
    /// each said by `say`.
    private func roomy(_ say: @escaping (String) -> String) -> some View {
        HStack(spacing: 4) {
            // Which agent the model is for, as the desktop's pill has it.
            AgentMark(agent: agent, size: 15)
            HStack(spacing: 4) {
                ZStack { ForEach(unique(models + [model].compactMap { $0 }), id: \.self) { Text($0) } }
                let all = unique(efforts + [effort].compactMap { $0 })
                if !all.isEmpty {
                    ZStack { ForEach(all, id: \.self) { Text(say($0)) } }
                }
            }
            .hidden()
            .accessibilityHidden(true)
            .overlay(alignment: .leading) {
                HStack(spacing: 4) {
                    if let model { Text(model).foregroundStyle(Color.ink) }
                    if let effort { Text(say(effort)).foregroundStyle(Color.dim) }
                }
                .fixedSize()
            }
        }
        .fixedSize()
    }

    private func unique(_ words: [String]) -> [String] {
        var seen = Set<String>()
        return words.filter { seen.insert($0).inserted }
    }
}

/// The permission mode, a view of its own for the same reason as the model's.
private struct ModeMenu: View {
    let chat: Chat
    let agent: String?

    var body: some View {
        let modes = ChatView.modes(for: agent)
        let mode = modes.first { $0.value == (chat.mode ?? "auto") }
        return Menu {
            Picker("Permission mode", selection: Binding(get: { chat.mode ?? "auto" }, set: { m in
                Task { do { try await chat.setMode(m) } catch { chat.error = error.userMessage } }
            })) {
                ForEach(modes, id: \.value) { m in
                    Text(m.label).tag(m.value)
                }
            }
        } label: {
            Label(mode?.short ?? (chat.mode ?? "Auto"), glyph: .policy)
                .labelStyle(TightLabel())
                .foregroundStyle(chat.mode == "plan" ? Color.accentColor : Color.dim)
                .modifier(Chip())
                .fixedSize()
        }
        .accessibilityLabel("Permission mode, \(mode?.label ?? chat.mode ?? "Auto")")
    }
}

/// A control in the composer's line: a pill, as the Claude app draws its
/// model, a faint fill on the glass.
private struct Chip: ViewModifier {
    func body(content: Content) -> some View {
        content
            .font(.subheadline)
            .lineLimit(1)
            .padding(.horizontal, 12)
            .frame(height: 36)
            .background(Color.hover, in: Capsule())
            .contentShape(Capsule())
    }
}

/// A label's icon close to its title, for a pill.
private struct TightLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 4) {
            configuration.icon.imageScale(.small)
            configuration.title
        }
    }
}

/// A message you have sent that the host has not said it has. `after` is the
/// last entry there was when it was sent, so only a message after it can be
/// its copy; `behind`, whether it waits behind a turn with the queued ones,
/// which is where its copy will be. Drawn until its copy has come and it has
/// finished rising (`landed`), so the move is never cut short.
private struct Outgoing: Identifiable {
    let id = UUID()
    var prompt: Prompt
    var after: UInt64
    var behind: Bool
    var from: Launch?
    var landed = false

    /// How long it is given to land before it is shown in place anyway: its
    /// flight takes about half of this.
    static let landing: Double = 1.2
    /// How long a copy is waited for before the message is taken to be
    /// lost, and goes; the error says why, when there is one.
    static let lost: Double = 20
}

/// Where the composer's field and its strip of files are on the screen, as
/// they last laid out. A reference nothing observes, so keeping it up to date
/// as the composer moves draws nothing again.
final class LaunchPads {
    var field: CGRect?
    var strip: CGRect?
}

/// A subagent to follow, as `sheet(item:)` wants one.
private struct Following: Identifiable {
    var id: String
}

/// Scrolls the transcript's list to its end by its offset, not to a row. A
/// list scrolled to a row takes the row's index when asked, and a row going
/// in the same update -- the line saying Claude is working, as a turn ends
/// -- left it scrolling past its last row, which it throws for.
@MainActor
final class ListEnd {
    fileprivate weak var view: UIScrollView?
    private var pending = false

    /// After this update, once the list has its rows. Rows it has not drawn
    /// are measured as it reaches them, which moves the end, so it goes
    /// again until the end stays put.
    func scroll(animated: Bool = false) {
        guard !pending else { return }
        pending = true
        DispatchQueue.main.async { [self] in
            pending = false
            guard let view else { return }
            for _ in 0..<4 {
                view.layoutIfNeeded()
                let y = max(-view.adjustedContentInset.top,
                            view.contentSize.height + view.adjustedContentInset.bottom - view.bounds.height)
                if abs(view.contentOffset.y - y) < 1 { break }
                view.setContentOffset(CGPoint(x: view.contentOffset.x, y: y), animated: animated)
                if animated { break }
            }
        }
    }

    /// A glide under way, and when it was last asked to go on.
    private var link: CADisplayLink?
    private var asked = Date.distantPast
    /// Gliding to the end: the end's row passing out of sight on the way is
    /// not someone scrolling away from it.
    private(set) var gliding = false

    /// To the end by gliding, while it grows: each frame a share of the way
    /// that is left, so a new line of a reply slides into view rather than
    /// the list leaping a line at a time. Goes on a moment after the last
    /// ask, since the reply is let out for a moment after the last of it
    /// comes (`Reveal`). A long way -- a card that came in tall -- is jumped,
    /// and a finger on the list stops it.
    func glide() {
        guard view != nil, !UIAccessibility.isReduceMotionEnabled else { return scroll() }
        asked = Date()
        if link != nil { return }
        let link = CADisplayLink(target: Step(end: self), selector: #selector(Step.tick(_:)))
        link.add(to: .main, forMode: .common)
        self.link = link
        gliding = true
    }

    fileprivate func step() {
        guard let view, !view.isTracking, !view.isDecelerating else { return stop() }
        let y = max(-view.adjustedContentInset.top,
                    view.contentSize.height + view.adjustedContentInset.bottom - view.bounds.height)
        let left = y - view.contentOffset.y
        if left > view.bounds.height * 0.75 || left < -1 {
            view.setContentOffset(CGPoint(x: view.contentOffset.x, y: y), animated: false)
        } else if left > 0.5 {
            view.setContentOffset(CGPoint(x: view.contentOffset.x, y: view.contentOffset.y + max(0.5, left * 0.2)),
                                  animated: false)
        } else if Date().timeIntervalSince(asked) > 0.6 {
            stop()
        }
    }

    private func stop() {
        link?.invalidate()
        link = nil
        gliding = false
    }

    /// The display link's target, which it holds strongly. On the main run
    /// loop, so on the main actor.
    @MainActor
    private final class Step: NSObject {
        weak var end: ListEnd?
        init(end: ListEnd) { self.end = end }
        @objc func tick(_ link: CADisplayLink) {
            // The list gone with its glide under way.
            guard let end else { return link.invalidate() }
            end.step()
        }
    }

    /// Beside the list, to find the scroll view under it.
    struct Finder: UIViewRepresentable {
        let end: ListEnd

        func makeUIView(context: Context) -> UIView { Probe(end: end) }
        func updateUIView(_ view: UIView, context: Context) {}

        private final class Probe: UIView {
            let end: ListEnd
            init(end: ListEnd) {
                self.end = end
                super.init(frame: .zero)
                isUserInteractionEnabled = false
            }
            required init?(coder: NSCoder) { nil }

            override func didMoveToWindow() {
                super.didMoveToWindow()
                guard window != nil else { return }
                DispatchQueue.main.async { [self] in
                    var at = superview
                    while let ancestor = at, end.view == nil {
                        end.view = Self.list(in: ancestor)
                        at = ancestor.superview
                    }
                }
            }

            private static func list(in view: UIView) -> UICollectionView? {
                if let list = view as? UICollectionView { return list }
                for sub in view.subviews { if let list = list(in: sub) { return list } }
                return nil
            }
        }
    }
}

