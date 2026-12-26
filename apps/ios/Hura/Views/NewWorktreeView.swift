import HuraKit
import PhotosUI
import SwiftUI

/// Starting a worktree, as T3 Code starts a thread and the desktop's draft
/// does (`apps/desktop/src/NewWorktree.tsx`): no form, but what to build
/// asked over a composer, and sending it the start. The agent and when it
/// starts are the composer's controls; where it runs, the base branch, the
/// policy and the name are rows under it, and the toolchains, credentials,
/// skills and MCP servers under those, each only when there are any. It opens
/// with the project's defaults, each the server's where the project sets none.
///
/// Nothing here decides anything `hura new` decides differently: the name is
/// made by the server when this leaves it blank, and the choices and their
/// defaults arrive from the server.

/// Where a worktree's work comes from, when it isn't typed.
enum WorkOrigin: Hashable {
    case ticket(TrackerTask)
    /// A pull request, to work on (its pushes update it) or to review.
    case pull(PullRequestSummary, review: Bool)
}

struct NewWorktreeView: View {
    /// The server it was opened from, and the project there: `nil` for a
    /// chat, with no project and no code behind it.
    private let opened: Server
    private let project: Project?
    var origin: WorkOrigin?
    /// Opens the new worktree once it exists, on the server it was started
    /// on, which the draft's server chip may have moved from `opened`.
    private let created: (Server, String) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(AppModel.self) private var model

    /// Another paired server, picked in the strip, as the desktop's draft
    /// moves to one.
    @State private var moved: Server?
    /// Another of the server's projects, picked in the headline, or the one
    /// the draft went to on another server.
    @State private var picked: Project?
    /// No project picked in the headline: a chat. Starts as whether it was
    /// opened as one.
    @State private var chatting: Bool
    @State private var options: NewOptions?
    @State private var task = ""
    @State private var name = ""
    @State private var base = ""
    @State private var policy = ""
    @State private var agentInterface = "chat"
    /// Which agent: Claude Code unless Codex is chosen.
    @State private var agent = "claude"
    /// "" for the agent's own default.
    @State private var startModel = ""
    /// Sent with the task, as a message's files are with a message.
    @State private var attached: [ChatUpload] = []
    @State private var photos: [PhotosPickerItem] = []
    @State private var choosingPhotos = false
    @State private var choosingFiles = false
    /// A worktree on the server instead of a sandbox; only offered where the
    /// server's config allows it.
    @State private var worktree = false
    @State private var toolchains: Set<String> = []
    @State private var providers: Set<String> = []
    @State private var busy = false
    @State private var error: String?
    /// The work branch a ticket or a pull request names; empty otherwise.
    @State private var branch = ""
    @State private var when: When = .now
    @State private var at = Date.now.addingTimeInterval(60 * 60)
    /// Or again and again: how often, and at what time of day on the phone's
    /// clock. Nine on a weekday, as the desktop starts it.
    @State private var cadence: Cadence = .weekdays
    @State private var time = Calendar.current.date(bySettingHour: 9, minute: 0, second: 0, of: .now) ?? .now
    @FocusState private var typing: Bool

    /// Now, once the server's queue has room, at a time, or on a schedule.
    enum When: Hashable { case now, queue, at, `repeat` }

    /// Given only the name, as it always was. A caller that opens the name on
    /// the server it passed in goes to the wrong one once the draft has moved
    /// to another, so the app's own callers take the server as well.
    init(server: Server, project: Project?, origin: WorkOrigin? = nil, onCreated: @escaping (String) -> Void = { _ in }) {
        self.init(server: server, project: project, origin: origin) { _, name in onCreated(name) }
    }

    /// `onCreated` is given the server the worktree was started on, and its name.
    init(server: Server, project: Project?, origin: WorkOrigin? = nil, onCreated: @escaping (Server, String) -> Void) {
        opened = server
        self.project = project
        _chatting = State(initialValue: project == nil)
        self.origin = origin
        created = onCreated
    }

    /// The server it starts on.
    private var server: Server { moved ?? opened }

    /// `nil` while it is a chat.
    private var current: Project? { chatting ? nil : picked ?? project }
    /// No repository: an empty directory in a sandbox, so no base, no
    /// checkout to read and no worktree.
    private var chat: Bool { current == nil }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    headline
                    originLine
                    VStack(alignment: .leading, spacing: 8) {
                        composer
                        status
                    }
                    setup
                }
                .padding(.horizontal, 16)
                .padding(.top, 16)
                .padding(.bottom, 40)
            }
            .scrollDismissesKeyboard(.interactively)
            .groveCanvas()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .disabled(busy)
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            .interactiveDismissDisabled(busy || !task.isEmpty)
            // Again for each project picked, and each server: the checkout
            // says the base and the toolchains, and the project its own
            // defaults.
            .task(id: "\(server.id)/\(current?.name ?? "")") { await load() }
            // A worktree runs the server's own Codex: choosing one on a server
            // without it goes back to Claude Code.
            .onChange(of: codexRefused) {
                if codexRefused != nil, agent == "codex", let options { chooseAgent("claude", in: options) }
            }
        }
    }

    // MARK: The headline

    /// "What should we build in ‹project›?", the project a menu of the
    /// server's others. A pull request's draft is its
    /// repository's, so it stays put.
    private var headline: some View {
        // A ticket's or a pull request's work is in its repository.
        let offersChat = origin == nil
        let choosable = !isPull && server.projects.count + (offersChat ? 1 : 0) > 1
        let lead = chat ? "What should we talk about " : "What should we build in "
        let place = current?.name ?? "without a project"
        // The chevron and the mark held to the name by a space that does not
        // break, so a long name never leaves them on a line of their own.
        let words = Text(lead)
            + Text(place).fontWeight(.bold)
            + Text(choosable ? "\u{00A0}\(Image(systemName: "chevron.down"))" : "").font(.headline)
                .foregroundStyle(.dimmer)
            + Text("?")
        return Menu {
            ForEach(server.projects) { p in
                Button {
                    picked = p
                    chatting = false
                } label: {
                    if p.name == current?.name { Label(p.name, systemImage: "checkmark") } else { Text(p.name) }
                }
            }
            if offersChat {
                Divider()
                Button {
                    chatting = true
                } label: {
                    if chat { Label("No Project", systemImage: "checkmark") } else { Text("No Project") }
                }
            }
        } label: {
            // In the titles' serif, as the desktop's headline and the
            // phone's large titles are.
            words
                .font(.title.weight(.medium))
                .fontDesign(.serif)
                .foregroundStyle(.ink)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .disabled(!choosable || busy)
        .accessibilityLabel("\(lead)\(place)?")
        .accessibilityHint(choosable ? "Picks another project" : "")
    }

    /// Where the work came from, when it was not typed.
    @ViewBuilder
    private var originLine: some View {
        switch origin {
        case let .ticket(t)?:
            OriginLine(glyph: .tracker, key: t.key, branch: branch, note: nil)
        case let .pull(p, review)?:
            OriginLine(glyph: .pullRequest, key: pullName(p), branch: p.branch,
                       note: review ? "Review only, no pushes" : "Pushes update it")
        case nil:
            EmptyView()
        }
    }

    // MARK: The composer

    private var composer: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !attached.isEmpty {
                AttachedStrip(files: attached) { f in attached.removeAll { $0.id == f.id } }
            }
            // The agent's first prompt, sent once it is ready; empty, it waits.
            TextField(chat ? "Ask anything" : "Describe the task", text: $task, axis: .vertical)
                .lineLimit(3...12)
                .focused($typing)
                .foregroundStyle(.ink)
                .padding(.horizontal, 14)
                .padding(.top, 14)
                .padding(.bottom, 10)
            HStack(spacing: 6) {
                if options?.taskFiles == true { attachMenu }
                ControlMenu(label: agentInterface == "terminal" ? "Terminal" : "Chat",
                            glyph: agentInterface == "terminal" ? .agentTerminal : .chat) {
                    Picker("Agent", selection: $agentInterface) {
                        Label("Chat", glyph: .chat).tag("chat")
                        Label("Terminal", glyph: .agentTerminal).tag("terminal")
                    }
                }
                .disabled(options == nil)
                .accessibilityLabel("Agent: \(agentInterface == "terminal" ? "Terminal" : "Chat")")
                // Only from a server that can start one on a model: an older
                // one would drop the choice and start on the default.
                if let models = options?.models(agent: agent, account: account), !models.isEmpty {
                    let chosen = models.first { $0.model == startModel }
                    ControlMenu(label: chosen?.label ?? "Model", systemImage: "cpu") {
                        // The names alone: the description each model comes
                        // with is more than a menu wants.
                        Choice(title: "Default", note: nil, on: startModel.isEmpty) { startModel = "" }
                        ForEach(models) { m in
                            Choice(title: m.label, note: nil, on: m.model == startModel) { startModel = m.model }
                        }
                    }
                    .accessibilityLabel("Model: \(chosen?.label ?? "Default")")
                }
                ControlMenu(label: whenLabel, systemImage: whenSymbol) {
                    Picker("Starts", selection: $when) {
                        Label("Now", systemImage: "play").tag(When.now)
                        Label("When one is free", systemImage: "hourglass").tag(When.queue)
                        Label("At a time", systemImage: "calendar.badge.clock").tag(When.at)
                        if server.queue.canRepeat {
                            Label("On a schedule", systemImage: "repeat").tag(When.repeat)
                        }
                    }
                }
                .accessibilityLabel("Starts: \(whenLabel)")
                Spacer(minLength: 8)
                sendButton
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 8)
            if when == .at || when == .repeat {
                Divider().overlay(Color.line)
                schedule
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
            }
        }
        .card(radius: 22)
        .contentShape(RoundedRectangle(cornerRadius: 22))
        .onTapGesture { typing = true }
        .onAppear { if origin == nil { typing = true } }
    }

    /// Files to send with the task, from the photo library or Files, as a
    /// chat's `+` has them. Only from a server that keeps them: an older one
    /// would start the session without them.
    private var attachMenu: some View {
        Menu {
            Button("Photo Library", systemImage: "photo.on.rectangle") { choosingPhotos = true }
            Button("Files", glyph: .folder) { choosingFiles = true }
        } label: {
            Image(systemName: "plus")
                .font(.body.weight(.medium))
                .foregroundStyle(Color.ink)
                .frame(width: 34, height: 34)
                .background(Color.hover, in: Circle())
                .contentShape(Circle())
        }
        .accessibilityLabel("Attach files")
        .photosPicker(isPresented: $choosingPhotos, selection: $photos, maxSelectionCount: 10, matching: .images)
        .onChange(of: photos) {
            let picked = photos
            photos = []
            Task {
                for (i, item) in picked.enumerated() {
                    guard let data = try? await item.loadTransferable(type: Data.self),
                          let photo = Attachments.photo(data, name: "photo-\(attached.count + i + 1).jpg")
                    else {
                        error = "That photo couldn't be read."
                        continue
                    }
                    take([photo])
                }
            }
        }
        .fileImporter(isPresented: $choosingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            do {
                take(try result.get().map(Attachments.file))
            } catch {
                self.error = error.userMessage
            }
        }
    }

    /// Attach what was picked, unless it takes the files past what a task
    /// carries.
    private func take(_ files: [ChatUpload]) {
        let total = (attached + files).reduce(0) { $0 + $1.size }
        guard total <= ChatUpload.limit else {
            error = "A task takes \(ChatUpload.limit >> 20) MB of files; these come to \(ByteCountFormatter.string(fromByteCount: Int64(total), countStyle: .file))."
            return
        }
        error = nil
        attached += files
    }

    private var sendButton: some View {
        Button(action: submit) {
            ZStack {
                Circle().fill(ready ? Color.accentColor : Color.surface2)
                if busy {
                    Sprout().foregroundStyle(Color.accentInk)
                } else {
                    Image(systemName: when == .now ? "arrow.up" : whenSymbol)
                        .font(.system(size: 14, weight: .bold))
                        .foregroundStyle(ready ? Color.accentInk : Color.dimmer)
                }
            }
            .frame(width: 32, height: 32)
        }
        .buttonStyle(.plain)
        .disabled(!ready)
        .accessibilityLabel(sendTitle)
    }

    /// The time it starts at, or the schedule it comes round on, under the
    /// controls that chose them.
    @ViewBuilder
    private var schedule: some View {
        if when == .at {
            DatePicker("Starts at", selection: $at, in: Date.now..., displayedComponents: [.date, .hourAndMinute])
                .font(.subheadline)
                .foregroundStyle(.dim)
        } else {
            HStack {
                Menu {
                    Picker("How often", selection: $cadence) {
                        ForEach(Cadence.all) { Text($0.label).tag($0) }
                    }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "repeat")
                        Text(cadence.label)
                        Image(systemName: "chevron.up.chevron.down").font(.caption2)
                    }
                    .font(.subheadline)
                    .foregroundStyle(.ink)
                }
                Spacer()
                if cadence.takesTime {
                    DatePicker("At", selection: $time, displayedComponents: .hourAndMinute)
                        .labelsHidden()
                }
            }
        }
    }

    // MARK: Where it runs

    /// Where the work happens, a row each, the whole width: what is chosen
    /// grows into its row, never off the screen's edge.
    private var details: some View {
        VStack(alignment: .leading, spacing: 0) {
            if model.servers.count > 1 { serverRow }

            // Only from a server that runs more than one agent.
            if let options, let agents = options.agents, agents.count > 1 {
                DetailRow(glyph: .agent, title: "Agent") {
                    Menu {
                        ForEach(agents, id: \.self) { id in
                            let refused = id == "codex" ? codexRefused : nil
                            Choice(title: AgentMark.name(of: id), note: refused ?? AgentMark.maker(of: id),
                                   on: id == agent) { chooseAgent(id, in: options) }
                                .disabled(refused != nil)
                        }
                    } label: {
                        MenuValue(text: AgentMark.name(of: agent))
                    }
                }
                .accessibilityLabel("Agent: \(AgentMark.name(of: agent))")
            }

            // Which account the agent runs on: one of its credentials at a
            // time, the config file's or a signed-in one. A worktree has the
            // server user's own.
            if let options, !options.accounts(of: agent).isEmpty, !worktree {
                DetailRow(glyph: .account, title: "Account") {
                    Menu {
                        ForEach(options.accounts(of: agent), id: \.name) { p in
                            Choice(title: Self.accountName(p.name), note: p.isDefault ? "Default" : nil,
                                   on: p.name == account) { chooseAccount(p.name, in: options) }
                        }
                    } label: {
                        MenuValue(text: account.map(Self.accountName) ?? "None")
                    }
                }
                .accessibilityLabel("\(agent == "codex" ? "OpenAI" : "Claude") account: \(account.map(Self.accountName) ?? "none")")
            }

            if !chat {
                // Only where the server's config allows a worktree: otherwise
                // it is always a sandbox, and there is nothing to choose.
                if options?.worktrees == true {
                    DetailRow(glyph: worktree ? .unsandboxed : nil, systemImage: "shippingbox", title: "Runs in",
                              tint: worktree ? .attention : nil) {
                        Menu {
                            Choice(title: "Sandbox", note: "Its own VM, under a policy", on: !worktree) { worktree = false }
                            Choice(title: "Worktree", note: "On the server, as its user, unrestricted", on: worktree) { worktree = true }
                        } label: {
                            MenuValue(text: worktree ? "Worktree" : "Sandbox", tint: worktree ? .attention : nil)
                        }
                    }
                    .accessibilityLabel("Runs in: \(worktree ? "Worktree, unrestricted" : "Sandbox")")
                }

                DetailRow(glyph: .branch, title: isPull ? "Into" : "Base") {
                    FieldValue(placeholder: "Default", text: $base, mono: true)
                }
                .disabled(isPull || options == nil)
                .accessibilityLabel(isPull ? "Merges into" : "Base branch")
            }

            // A worktree has no policy: it has the server's whole network.
            if !worktree {
                DetailRow(glyph: .policy, title: "Policy") {
                    Menu {
                        ForEach(options?.policies ?? [], id: \.spec) { p in
                            Choice(title: p.spec, note: p.summary, on: p.spec == policy) { policy = p.spec }
                        }
                    } label: {
                        MenuValue(text: policy.isEmpty ? "Default" : policy)
                    }
                }
                .disabled(options == nil)
                .accessibilityLabel("Network policy: \(policy)")
            }

            DetailRow(glyph: .edit, title: "Name") {
                FieldValue(placeholder: "Automatic", text: $name, mono: false)
            }
            .accessibilityLabel("Name")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 4)
    }

    /// Where it runs and what it is given, as one card under the box, as the
    /// desktop's: the place, then (a sandbox's) toolchains, credentials,
    /// skills and MCP servers under a hairline.
    private var setup: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Where it runs")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(.dim)
                .padding(.horizontal, 14)
                .padding(.top, 12)
            details
            extras
        }
        .card(radius: 18)
    }

    /// What the sandbox is given beyond the checkout, each kind only when the
    /// server has some. A worktree is given none: it has the server user's.
    @ViewBuilder
    private var extras: some View {
        if let options, !worktree {
            let credentials = options.providers.filter { !ProviderChoice.accountKinds.contains($0.kind) }
            let any = !options.toolchains.isEmpty || !credentials.isEmpty || options.providersError != nil
                || !options.skills.isEmpty || !options.mcp.isEmpty
            if any {
                VStack(alignment: .leading, spacing: 14) {
                    if !options.toolchains.isEmpty {
                        PickRow(title: "Toolchains", glyph: .tool) {
                            ForEach(options.toolchains, id: \.name) { t in
                                Pill(text: t.name, on: toolchains.contains(t.name)) { toggle(t.name, in: &toolchains) }
                                    .accessibilityHint(t.summary)
                            }
                        }
                    }
                    if !credentials.isEmpty || options.providersError != nil {
                        PickRow(title: "Credentials", systemImage: "key") {
                            // Not an agent's: the Account row chooses those.
                            ForEach(credentials, id: \.name) { p in
                                Pill(text: p.name, on: providers.contains(p.name)) { toggle(p.name, in: &providers) }
                                    .accessibilityHint(p.kind)
                            }
                            if options.providersError != nil {
                                Label("Couldn't list", glyph: .warning).font(.footnote).foregroundStyle(.bad).frame(height: 28)
                            }
                        }
                    }
                    // Named, not offered: set in the server's config file.
                    if !options.skills.isEmpty {
                        PickRow(title: "Skills", systemImage: "sparkles") {
                            ForEach(options.skills, id: \.self) { Pill(text: $0, on: false, held: true) {} }
                        }
                    }
                    if !options.mcp.isEmpty {
                        PickRow(title: "MCP", glyph: .integrations) {
                            ForEach(options.mcp, id: \.self) { Pill(text: $0, on: false, held: true) {} }
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
                .overlay(alignment: .top) { Rectangle().fill(Color.line).frame(height: 0.5) }
            }
        } else if options == nil {
            WaitingRow()
        }
    }

    /// The server it starts on, offering the others, when more than one is
    /// paired.
    private var serverRow: some View {
        DetailRow(glyph: .server, title: "Server") {
            Menu {
                ForEach(model.servers) { s in
                    Choice(title: s.record.name, note: serverNote(s), on: s.id == server.id) { move(to: s) }
                        .disabled(s.state != .online || (!chat && project(on: s) == nil))
                }
            } label: {
                MenuValue(text: server.record.name)
            }
        }
        .disabled(busy)
        .accessibilityLabel("Starts on: \(server.record.name)")
    }

    /// Why another server can't take the draft, said under its name.
    private func serverNote(_ s: Server) -> String? {
        if s.state != .online { return s.state.label }
        if !chat, project(on: s) == nil { return isPull ? "Repository not cloned" : "No projects" }
        return nil
    }

    private func project(on s: Server) -> Project? {
        guard let current else { return nil }
        return DraftMove.project(like: current, in: s.projects, sameRepo: isPull)
    }

    private func move(to s: Server) {
        guard s.id != server.id, s.state == .online else { return }
        // A chat goes as it is: it has no project to find there.
        let there = project(on: s)
        guard chat || there != nil else { return }
        // That server's answers, not this one's: its options and the checkout
        // are fetched again for the project there.
        options = nil
        moved = s.id == opened.id ? nil : s
        picked = there
    }

    /// The error, or when a later start comes.
    @ViewBuilder
    private var status: some View {
        let lines = error != nil || when == .queue || when == .repeat
        if lines {
            VStack(alignment: .leading, spacing: 4) {
                if let error {
                    Text(error).foregroundStyle(.bad)
                }
                switch when {
                case .now, .at: EmptyView()
                case .queue:
                    Label("Waits for a free slot, \(server.queue.limit) at once", systemImage: "hourglass")
                case .repeat:
                    if let rule = scheduleRule {
                        let offset = server.queue.utcOffset ?? TimeZone.current.secondsFromGMT()
                        // The first time is the server's to work out, as the
                        // desktop leaves it; this is that same sum, said ahead.
                        if let first = rule.next(after: .now, serverOffset: offset) {
                            Label("First \(firstWords(first))", systemImage: "repeat")
                        }
                        // The times are this phone's; the server is told the
                        // same moment on its own clock.
                        if let other = clockDifference(serverOffset: offset) {
                            Label("Server clock \(other)", systemImage: "clock")
                        }
                    }
                }
            }
            .font(.footnote)
            .foregroundStyle(.dimmer)
            .padding(.horizontal, 4)
        }
    }

    // MARK: Words

    private var isPull: Bool { if case .pull? = origin { true } else { false } }

    private var ready: Bool { !busy && options != nil }

    private var whenLabel: String {
        switch when {
        case .now: "Now"
        case .queue: "When free"
        case .at: at.formatted(.dateTime.weekday(.abbreviated).hour().minute())
        case .repeat: cadence.label
        }
    }

    private var whenSymbol: String {
        switch when {
        case .now: "play"
        case .queue: "hourglass"
        case .at: "calendar.badge.clock"
        case .repeat: "repeat"
        }
    }

    private var sendTitle: String {
        switch when {
        case .now: "Start It"
        case .queue: "Queue It"
        case .at: "Schedule It"
        case .repeat: "Schedule It to Repeat"
        }
    }

    /// The rule the schedule's choices make, on the server's clock.
    private var scheduleRule: Repeat? {
        guard let offset = server.queue.utcOffset else { return nil }
        let parts = Calendar.current.dateComponents([.hour, .minute], from: time)
        return cadence.rule(hour: parts.hour ?? 9, minute: parts.minute ?? 0, serverOffset: offset)
    }

    private func firstWords(_ date: Date) -> String {
        Calendar.current.isDateInToday(date) ? "today at \(date.formatted(date: .omitted, time: .shortened))"
            : Calendar.current.isDateInTomorrow(date) ? "tomorrow at \(date.formatted(date: .omitted, time: .shortened))"
            : date.formatted(.dateTime.weekday(.wide).day().month(.abbreviated).hour().minute())
    }

    /// The ticked credential of the agent's: the account the session runs on.
    private var account: String? {
        guard let options else { return nil }
        return options.accounts(of: agent).first { providers.contains($0.name) }?.name
    }

    private func chooseAccount(_ name: String, in options: NewOptions) {
        providers.subtract(options.accounts(of: agent).map(\.name))
        if !name.isEmpty { providers.insert(name) }
        // A model this account does not have would be refused when it starts.
        if !startModel.isEmpty && !options.models(agent: agent, account: name).contains(where: { $0.model == startModel }) {
            startModel = ""
        }
    }

    /// Why Codex can't be chosen here, when it can't: a worktree runs the
    /// server's own, which it may not have, and a review is Claude Code's.
    private var codexRefused: String? {
        if worktree && !chat && options?.codexWorktrees != true { return "Codex isn't installed on the server" }
        if case .pull(_, true)? = origin { return "A review runs on Claude Code" }
        return nil
    }

    /// Another agent is another account and another list of models: the last
    /// one's go, and its own default account is ticked, as the server would.
    private func chooseAgent(_ next: String, in options: NewOptions) {
        guard next != agent else { return }
        providers.subtract(options.accounts(of: agent).map(\.name))
        providers = Set(options.withAccount(Array(providers), agent: next))
        agent = next
        startModel = ""
    }

    /// An agent's credential as the Account menu names it: a signed-in account
    /// by its own name (`work` for `claude:work` or `codex:work`), a config
    /// file's by its table's.
    nonisolated static func accountName(_ credential: String) -> String {
        guard let colon = credential.firstIndex(of: ":"), colon != credential.startIndex else { return credential }
        return String(credential[credential.index(after: colon)...])
    }

    private func toggle(_ value: String, in set: inout Set<String>) {
        if set.contains(value) { set.remove(value) } else { set.insert(value) }
    }

    // MARK: Loading and sending

    private func load() async {
        error = nil
        do {
            let o: NewOptions
            if let options { o = options } else { o = try await server.api.newOptions() }
            if origin != nil, task.isEmpty { await prefill() }
            // The checkout's own facts: its branch as the base, the
            // toolchains it points at, the providers to tick. A pull
            // request's base is its own.
            var pullBase: String?
            if case let .pull(p, _)? = origin { pullBase = p.base }
            var checkout: Picked?
            // A chat has no checkout to read.
            if let current {
                do {
                    checkout = try await server.api.inspect(path: current.path, branch: pullBase)
                } catch {
                    self.error = error.userMessage
                }
            }
            let chosen = DraftDefaults(project: current?.defaults ?? .init(), options: o, checkout: checkout, pullBase: pullBase)
            // A review's drafts come from the chat host's tools, which a
            // terminal agent does not have.
            if case .pull(_, true)? = origin { agentInterface = "chat" } else { agentInterface = chosen.interface }
            worktree = chosen.worktree && !chat
            policy = chosen.policy
            base = chosen.base
            toolchains = Set(chosen.toolchains)
            // A server that doesn't run the agent chosen on the last one
            // starts on Claude Code; one that does is given its account.
            if agent != "claude", o.agents?.contains(agent) != true { agent = "claude"; startModel = "" }
            if agent == "claude" {
                providers = Set(chosen.providers)
            } else {
                let claude = Set(o.accounts(of: "claude").map(\.name))
                providers = Set(o.withAccount(chosen.providers.filter { !claude.contains($0) }, agent: agent))
            }
            // Last, so nothing above can be changed before the defaults land.
            options = o
        } catch {
            self.error = error.userMessage
        }
    }

    /// The task, name and branch a ticket or a pull request suggests, as the
    /// desktop's draft fills them in.
    private func prefill() async {
        switch origin {
        case let .ticket(t)?:
            task = "\(t.key): \(t.title)\n\n\(t.url)"
            // A name as a person writes one; the server makes the slug.
            name = "\(t.key) \(t.title)"
            // The branch under this server's prefix, which is what a session
            // here will be given.
            let prefix = (try? await server.api.settings()).map { $0.settings.branchPrefix ?? $0.defaultBranchPrefix } ?? "hura"
            branch = ticketBranch(prefix: prefix, key: t.key, title: t.title)
        case let .pull(p, review)?:
            task = pullTask(p, review: review)
            branch = p.branch
        case nil:
            break
        }
    }

    private func submit() {
        guard let options else { return }
        if when == .at, at <= .now {
            error = "Pick a time after now to start it at."
            return
        }
        let rule = scheduleRule
        if when == .repeat, rule == nil {
            error = "This server can't keep a schedule."
            return
        }
        busy = true
        error = nil
        let trimmed = { (s: String) -> String? in
            let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
            return t.isEmpty ? nil : t
        }
        // Empty for a chat, which the server makes an empty repository for.
        let session = NewSession(project: current?.name, name: trimmed(name), repo: current?.repo ?? "", task: task,
                                 base: chat ? nil : trimmed(base), branch: trimmed(branch), policy: policy,
                                 providers: options.providers.map(\.name).filter(providers.contains),
                                 toolchains: options.toolchains.map(\.name).filter(toolchains.contains),
                                 interface: agentInterface, ticket: ticketOrigin, pull: pullOrigin,
                                 worktree: worktree && !chat, model: startModel.isEmpty ? nil : startModel,
                                 files: options.taskFiles == true ? attached : [],
                                 // Left out for Claude Code, so a server from
                                 // before the choice gets the request it knows.
                                 agent: agent == "claude" ? nil : agent)
        let target = server
        Task {
            defer { busy = false }
            do {
                switch when {
                case .now:
                    let name = try await target.create(session)
                    dismiss()
                    created(target, name)
                case .queue:
                    try await target.enqueue(session, at: nil)
                    dismiss()
                case .at:
                    try await target.enqueue(session, at: at)
                    dismiss()
                case .repeat:
                    // No first time: the server's is the rule's next, on its
                    // own clock, as the desktop sends it.
                    try await target.enqueue(session, at: nil, repeat: rule)
                    dismiss()
                }
            } catch {
                self.error = error.userMessage
            }
        }
    }

    private var ticketOrigin: TicketOrigin? {
        guard case let .ticket(t)? = origin else { return nil }
        return TicketOrigin(tracker: t.tracker, kind: t.kind, id: t.id, key: t.key, url: t.url, repo: t.repo)
    }

    private var pullOrigin: PullOrigin? {
        guard case let .pull(p, review)? = origin else { return nil }
        return PullOrigin(tracker: p.tracker, kind: p.kind, id: p.id, key: p.key, url: p.url, repo: p.repo, review: review)
    }
}

// MARK: The pieces

/// What the ticket or pull request is, over the composer.
private struct OriginLine: View {
    let glyph: Glyph
    let key: String
    let branch: String
    let note: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                Image(glyph: glyph)
                Text(key).foregroundStyle(.ink)
                if !branch.isEmpty {
                    Text("on").foregroundStyle(.dimmer)
                    Text(branch).font(.footnote.monospaced()).lineLimit(1).truncationMode(.middle)
                }
            }
            if let note { Text(note).foregroundStyle(.dimmer) }
        }
        .font(.footnote)
        .foregroundStyle(.dim)
    }
}

/// A menu's item with a line under it saying what it means, ticked when it
/// is the one chosen.
private struct Choice: View {
    let title: String
    let note: String?
    let on: Bool
    let action: () -> Void

    var body: some View {
        // A toggle, since that is what a menu ticks.
        Toggle(isOn: Binding(get: { on }, set: { _ in action() })) {
            Text(title)
            if let note { Text(note) }
        }
    }
}

/// One of the composer's controls: an icon and what is chosen, opening a menu
/// of the rest. Quiet until pressed, as T3 Code's are.
private struct ControlMenu<Content: View>: View {
    let label: String
    var glyph: Glyph?
    var systemImage: String?
    @ViewBuilder let content: () -> Content

    var body: some View {
        Menu(content: content) {
            // A pill, as the session composer's model and mode are.
            HStack(spacing: 5) {
                if let glyph { Image(glyph: glyph).foregroundStyle(.dim) } else if let systemImage { Image(systemName: systemImage).foregroundStyle(.dim) }
                Text(label).lineLimit(1).foregroundStyle(.ink)
            }
            .font(.subheadline.weight(.medium))
            .padding(.horizontal, 11)
            .frame(height: 34)
            .background(Color.hover, in: Capsule())
            .contentShape(Capsule())
        }
    }
}

/// One of the rows under the composer: its icon and what it is, and what is
/// chosen on the right, taking the rest of the width and cut short in the
/// middle when it has to be.
private struct DetailRow<Value: View>: View {
    var glyph: Glyph?
    var systemImage: String?
    let title: String
    var tint: Color?
    @ViewBuilder let value: () -> Value
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        HStack(spacing: 10) {
            Group {
                if let glyph { Image(glyph: glyph) } else if let systemImage { Image(systemName: systemImage) }
            }
            .frame(width: 20)
            .foregroundStyle(tint ?? .dimmer)
            Text(title)
                .foregroundStyle(.dim)
                .fixedSize()
            Spacer(minLength: 12)
            value()
        }
        .font(.subheadline)
        .frame(minHeight: 40)
        .opacity(enabled ? 1 : 0.6)
    }
}

/// What a row's menu has chosen, with the marks of a menu beside it.
private struct MenuValue: View {
    let text: String
    var tint: Color?

    var body: some View {
        HStack(spacing: 4) {
            Text(text)
                .lineLimit(1)
                .truncationMode(.middle)
            Image(systemName: "chevron.up.chevron.down")
                .font(.caption2.weight(.semibold))
                .foregroundStyle(.dimmer)
        }
        .foregroundStyle(tint ?? .ink)
        .contentShape(Rectangle())
    }
}

/// A row's field: the base branch and the name, typed on the right.
private struct FieldValue: View {
    let placeholder: String
    @Binding var text: String
    let mono: Bool

    var body: some View {
        TextField(placeholder, text: $text)
            .font(mono ? .subheadline.monospaced() : .subheadline)
            .multilineTextAlignment(.trailing)
            .foregroundStyle(.ink)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
    }
}

/// One kind of choice, its name said above them.
private struct PickRow<Content: View>: View {
    let title: String
    var glyph: Glyph?
    var systemImage: String?
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 5) {
                if let glyph { Image(glyph: glyph) } else if let systemImage { Image(systemName: systemImage) }
                Text(title)
            }
            .font(.caption.weight(.medium))
            .foregroundStyle(.dimmer)
            WrapRows(spacing: 6) { content() }
        }
    }
}

/// A choice that is on or off. A held one is named, not offered.
private struct Pill: View {
    let text: String
    let on: Bool
    var held = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                if on { Image(systemName: "checkmark").font(.caption2.weight(.bold)) }
                Text(text).lineLimit(1).truncationMode(.middle)
            }
            .font(.footnote.weight(.medium))
            .foregroundStyle(on ? Color.accentColor : held ? Color.dim : Color.dim)
            .padding(.horizontal, 10)
            .frame(height: 28)
            .background(on ? Color.accentColor.opacity(0.14) : held ? Color.surface2 : Color.clear, in: Capsule())
            .overlay(Capsule().strokeBorder(on ? Color.accentColor.opacity(0.4) : Color.line))
        }
        .buttonStyle(.plain)
        .disabled(held)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// Its children in rows, as many to a row as fit: the pills of a kind.
private struct WrapRows: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(width: proposal.width ?? .infinity, subviews: subviews)
        return CGSize(width: rows.map(\.width).max() ?? 0,
                      height: rows.map(\.height).reduce(0, +) + spacing * CGFloat(max(0, rows.count - 1)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in arrange(width: bounds.width, subviews: subviews) {
            var x = bounds.minX
            for i in row.items {
                let size = fitted(subviews[i], width: bounds.width)
                subviews[i].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2),
                                  proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += row.height + spacing
        }
    }

    private struct Row { var items: [Int] = []; var width: CGFloat = 0; var height: CGFloat = 0 }

    /// A child at its own size, or the row's width when it is wider: a long
    /// name is cut short rather than drawn past the card's edge.
    private func fitted(_ subview: LayoutSubview, width: CGFloat) -> CGSize {
        let size = subview.sizeThatFits(.unspecified)
        guard size.width > width else { return size }
        return subview.sizeThatFits(ProposedViewSize(width: width, height: nil))
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = []
        var row = Row()
        for i in subviews.indices {
            let size = fitted(subviews[i], width: width)
            if !row.items.isEmpty, row.width + spacing + size.width > width {
                rows.append(row)
                row = Row()
            }
            row.width += (row.items.isEmpty ? 0 : spacing) + size.width
            row.height = max(row.height, size.height)
            row.items.append(i)
        }
        if !row.items.isEmpty { rows.append(row) }
        return rows
    }
}

// MARK: Defaults, schedules and words

/// What a new worktree in a project opens with: the project's own defaults
/// over what the checkout says, over the server's config, as the desktop's
/// draft settles them.
/// Where a draft goes when it is taken to another server. Outside the view,
/// as `DraftDefaults` is: a view is the main actor's, and a test calling this
/// on a static of the view waited for the main actor and never finished.
enum DraftMove {
    /// The project a draft goes to on another server: the one cloning the
    /// same repository, or else the first, as the desktop picks it.
    /// `sameRepo` for a pull request's draft, which is its repository's, so
    /// only that repository's will do.
    static func project(like current: Project, in projects: [Project], sameRepo: Bool) -> Project? {
        if let same = projects.first(where: { $0.repo == current.repo }) { return same }
        return sameRepo ? nil : projects.first
    }
}

struct DraftDefaults: Equatable {
    var interface: String
    var worktree: Bool
    var policy: String
    var base: String
    var toolchains: [String]
    var providers: [String]

    /// `checkout` is nil until the server has looked at it, or when it could
    /// not. A pull request's base is the branch it merges into, which is not
    /// the checkout's or the project's to decide.
    init(project own: ProjectDefaults, options: NewOptions, checkout: Picked?, pullBase: String? = nil) {
        interface = own.interface ?? options.defaultInterface
        // Only where the server allows one; a project's wish for a worktree
        // on a server that has since stopped allowing them is a sandbox.
        worktree = options.worktrees == true && own.worktree == true
        policy = own.policy ?? options.defaultPolicy
        // The checkout's branch beats the config's default, which is only for
        // a detached HEAD; a branch never pushed is blanked, since a clone of
        // it would fail.
        if let pullBase {
            base = pullBase
        } else if let b = own.base {
            base = b
        } else if let checkout, !checkout.facts.baseOnRemote {
            base = ""
        } else if let b = checkout?.branch, !b.isEmpty {
            base = b
        } else {
            base = options.defaultBase ?? ""
        }
        toolchains = own.toolchains ?? checkout?.facts.toolchains ?? []
        // The checkout's credentials replace the config's when it names any.
        if let p = own.providers {
            providers = p
        } else if let p = checkout?.providers, !p.isEmpty {
            providers = p
        } else {
            providers = options.defaultProviders
        }
        // The default Claude account, when nothing above gives one of
        // Claude's: a draft starts on Claude Code, and the server would give
        // it anyway, so the form should say so.
        providers = options.withAccount(providers, agent: "claude")
    }
}

extension Repeat {
    /// The first time after `after` it comes round, for a server whose
    /// clock is `serverOffset` seconds from UTC: the server's own sum
    /// (`Repeat::next_after` in `hura_core::queue`), which it does when it is
    /// sent no first time, said here so the draft can say when that is.
    func next(after: Date, serverOffset: Int) -> Date? {
        switch self {
        case let .interval(minutes):
            // The server's least: a worktree takes minutes to make.
            return after.addingTimeInterval(TimeInterval(max(minutes, 15) * 60))
        case let .fixedTime(hour, minute, weekdays):
            var calendar = Calendar(identifier: .gregorian)
            guard let zone = TimeZone(secondsFromGMT: serverOffset) else { return nil }
            calendar.timeZone = zone
            let today = calendar.startOfDay(for: after)
            // Today and the week after it: some day in eight is one of the
            // days asked for, and the time on it is after `after`.
            for ahead in 0...7 {
                guard let day = calendar.date(byAdding: .day, value: ahead, to: today) else { continue }
                let weekday = calendar.component(.weekday, from: day) - 1
                guard weekdays.isEmpty || weekdays.contains(weekday),
                      let at = calendar.date(bySettingHour: hour, minute: minute, second: 0, of: day),
                      at > after else { continue }
                return at
            }
            return nil
        }
    }
}

/// How the server's clock stands against the phone's, in words ("2 hours
/// ahead"); nil when they agree, which is when there is nothing to say.
func clockDifference(serverOffset: Int, localOffset: Int = TimeZone.current.secondsFromGMT()) -> String? {
    let minutes = (serverOffset - localOffset) / 60
    guard minutes != 0 else { return nil }
    let hours = abs(minutes) / 60, rest = abs(minutes) % 60
    var words: [String] = []
    if hours > 0 { words.append("\(hours) hour\(hours == 1 ? "" : "s")") }
    if rest > 0 { words.append("\(rest) minute\(rest == 1 ? "" : "s")") }
    return words.joined(separator: " ") + (minutes > 0 ? " ahead" : " behind")
}


/// The task a pull request starts with: `pullTask` in the desktop's
/// NewWorktree.tsx.
func pullTask(_ p: PullRequestSummary, review: Bool) -> String {
    let where_ = "This worktree is on the pull request's own branch, `\(p.branch)`, which merges into `\(p.base)`."
    if review {
        return "Review \(pullName(p)): \(p.title)\n\(p.url)\n\n\(where_) "
            + "Read what it changes with `git diff origin/\(p.base)...HEAD` and its commits with "
            + "`git log origin/\(p.base)..HEAD`, run the tests that cover it, and file what you "
            + "find as review drafts with the hura-review tools: what is wrong, what is risky, and "
            + "anything smaller, each on its file and lines, then a summary with your verdict. Do not "
            + "commit, push, or comment on the pull request."
    }
    return "\(pullName(p)): \(p.title)\n\(p.url)\n\n\(where_) Pushing updates the pull request.\n\n"
}
