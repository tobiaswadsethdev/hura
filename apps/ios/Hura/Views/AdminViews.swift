import HuraKit
import SwiftUI

/// The places on a server that aren't a worktree: what it holds for its
/// sessions, its defaults, and what it is. The desktop window's
/// integrations, settings and about screens; and the server's usage and a
/// project's defaults for its new worktrees. Each is pushed on the servers'
/// path, as a session is, so the path says the tab bar is hidden under it.
enum ServerScreen: Hashable {
    case integrations, settings, about, usage
    case defaults(project: String)
}

/// One of a server's screens, as the path names it.
struct ServerScreenView: View {
    let server: Server
    let screen: ServerScreen
    @Environment(AppModel.self) private var model

    var body: some View {
        switch screen {
        case .integrations: IntegrationsView(server: server)
        case .settings: ServerSettingsView(server: server)
        case .about: AboutView(server: server)
        case .usage:
            UsageView(server: server) { name in
                model.pendingRoute = [.server(server.id), .session(serverID: server.id, name: name)]
            }
        case let .defaults(name):
            if let project = server.projects.first(where: { $0.name == name }) {
                ProjectDefaultsView(server: server, project: project)
            } else {
                ContentUnavailableView("Project not found", image: Glyph.folder.name,
                                       description: Text(server.state == .online ? "It may have been forgotten." : server.state.label))
            }
        }
    }
}

// MARK: Integrations

/// MCP servers, the secrets they're given, and the skills every new session
/// gets. Every change answers with the whole view re-read, since a stored
/// secret is usually what a container was waiting for.
struct IntegrationsView: View {
    let server: Server
    @State private var view: Integrations?
    @State private var error: String?
    @State private var failed: String?
    @State private var busy: String?
    @State private var setting: NamedSecret?
    @State private var adding = false

    var body: some View {
        Loaded(value: view, error: error) { view in
            CanvasForm {
                Section {
                    if view.mcp.isEmpty {
                        Text("None. An [[mcp]] table in the server's config file adds one.").foregroundStyle(.dim)
                    }
                    ForEach(view.mcp) { mcpRow($0) }
                } header: {
                    Text("MCP servers")
                } footer: {
                    Text("Tools the agent can call. They run on the server, in their own containers, holding their own credentials, and the sandbox is granted one endpoint for each. An MCP server is something the agent can do with your credentials: fine for Jira, a way out of the sandbox for a filesystem or Docker server.")
                }
                Section {
                    ForEach(view.secrets) { s in
                        Button { setting = s } label: { secretRow(s) }
                            .swipeActions {
                                if s.set {
                                    Button("Forget", role: .destructive) {
                                        act("secret:\(s.name)") { try await server.api.secret(s.name, value: nil) }
                                    }
                                }
                            }
                    }
                    Button("Add a Secret", systemImage: "plus") { adding = true }
                } header: {
                    Text("Secrets")
                } footer: {
                    Text("Held by the server and given to the containers above as environment. A value goes in and never comes back out.")
                }
                Section {
                    if !view.configuredSkills.isEmpty {
                        LabeledContent("From the config file", value: view.configuredSkills.joined(separator: ", "))
                    }
                    if view.skills.isEmpty && view.configuredSkills.isEmpty {
                        Text("None").foregroundStyle(.dim)
                    }
                    ForEach(view.skills) { s in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(s.name).foregroundStyle(.ink)
                            Text(s.origin).font(.caption.monospaced()).foregroundStyle(.dim).lineLimit(1).truncationMode(.head)
                        }
                        .swipeActions {
                            Button("Forget", role: .destructive) {
                                act("skill:\(s.name)") { try await server.api.forgetSkill(s.name) }
                            }
                        }
                    }
                } header: {
                    Text("Skills")
                } footer: {
                    Text("Copied into every new session. Skills are pushed to the server from a computer's ~/.claude/skills, by the desktop window; a phone has none of its own to push.")
                }
            }
        }
        .navigationTitle("Integrations")
        .refreshable { await load() }
        .task { await load() }
        .sheet(item: $setting) { s in
            SecretSheet(name: s.name, fixedName: true, replacing: s.set) { name, value in
                act("secret:\(name)") { try await server.api.secret(name, value: value) }
            }
        }
        .sheet(isPresented: $adding) {
            SecretSheet(name: "", fixedName: false, replacing: false) { name, value in
                act("secret:\(name)") { try await server.api.secret(name, value: value) }
            }
        }
        .failure($failed)
    }

    private func mcpRow(_ s: McpStatus) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(s.name).font(.body.weight(.medium)).foregroundStyle(.ink)
                WordChip(s.managed ? s.state : "external", color: stateColor(s))
                Spacer()
                if busy == "mcp:\(s.name)" {
                    Sprout().foregroundStyle(Color.dim)
                } else if s.managed {
                    if s.state == "running" {
                        Button("Restart", glyph: .restart) { mcp(s, "restart") }
                            .labelStyle(.iconOnly)
                        Button("Stop", glyph: .stop) { mcp(s, "stop") }
                            .labelStyle(.iconOnly)
                    } else {
                        Button("Start", glyph: .start) { mcp(s, "start") }
                            .labelStyle(.iconOnly)
                    }
                }
            }
            .buttonStyle(.borderless)
            Text(s.image ?? s.url).font(.caption.monospaced()).foregroundStyle(.dim).lineLimit(1).truncationMode(.middle)
            if let problem = s.problem { Text(problem).font(.caption).foregroundStyle(Color.warn) }
            if let log = s.log {
                Text(log).font(.caption2.monospaced()).foregroundStyle(.dim).lineLimit(8).textSelection(.enabled)
            }
        }
    }

    private func stateColor(_ s: McpStatus) -> Color? {
        guard s.managed else { return nil }
        switch s.state {
        case "running": return Color.ok
        case "crashing", "detached": return Color.warn
        default: return nil
        }
    }

    private func secretRow(_ s: NamedSecret) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(s.name).font(.callout.monospaced()).foregroundStyle(.ink)
                Text(s.usedBy.isEmpty ? "Nothing uses it" : "Used by \(s.usedBy.joined(separator: ", "))")
                    .font(.caption).foregroundStyle(.dim)
            }
            Spacer()
            if busy == "secret:\(s.name)" {
                Sprout().foregroundStyle(Color.dim)
            } else {
                WordChip(s.set ? "stored" : "not set", color: s.set ? Color.ok : Color.bad)
            }
        }
    }

    private func mcp(_ s: McpStatus, _ action: String) {
        act("mcp:\(s.name)") { try await server.api.mcp(s.name, action: action) }
    }

    private func act(_ key: String, _ work: @escaping () async throws -> Integrations) {
        busy = key
        Task {
            defer { busy = nil }
            do { view = try await work() } catch { failed = error.userMessage }
        }
    }

    private func load() async {
        do {
            view = try await server.api.integrations()
            error = nil
        } catch {
            self.error = error.userMessage
        }
    }
}

/// Storing a secret: a name and a value that goes one way.
private struct SecretSheet: View {
    @State var name: String
    let fixedName: Bool
    let replacing: Bool
    let store: (String, String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var value = ""

    init(name: String, fixedName: Bool, replacing: Bool, store: @escaping (String, String) -> Void) {
        _name = State(initialValue: name)
        self.fixedName = fixedName
        self.replacing = replacing
        self.store = store
    }

    private var ready: Bool {
        name.trimmingCharacters(in: .whitespaces).wholeMatch(of: /[A-Za-z_][A-Za-z0-9_]*/) != nil && !value.isEmpty
    }

    var body: some View {
        NavigationStack {
            CanvasForm {
                Section {
                    if fixedName {
                        Text(name).font(.body.monospaced())
                    } else {
                        TextField("ANOTHER_TOKEN", text: $name)
                            .font(.body.monospaced())
                            .textInputAutocapitalization(.characters)
                            .autocorrectionDisabled()
                    }
                    SecureField(replacing ? "Replace it" : "Paste the value", text: $value)
                } footer: {
                    Text("The server keeps it and never sends it back.")
                }
            }
            .navigationTitle(replacing ? "Replace Secret" : "Store Secret")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Store") {
                        store(name.trimmingCharacters(in: .whitespaces), value)
                        dismiss()
                    }
                    .disabled(!ready)
                }
            }
        }
        .presentationDetents([.medium])
    }
}

// MARK: Settings

/// The defaults in the server's config file: what every new session on this
/// server starts from, wherever it was started. Saved together, and read
/// back, since a cleared field comes back as the built-in default.
struct ServerSettingsView: View {
    let server: Server
    @State private var view: SettingsView?
    @State private var draft = ServerSettings()
    @State private var options: NewOptions?
    @State private var error: String?
    @State private var failed: String?
    @State private var saving = false

    @Environment(AppModel.self) private var model

    private var dirty: Bool { view.map { $0.settings != draft } ?? false }

    var body: some View {
        CanvasForm {
            // This phone's own: what it calls the server, and whether the
            // server may notify it. Both work while the server is offline.
            Section {
                ServerNameField(server: server)
            } header: {
                Text("On this phone")
            }
            if model.push.isAvailable {
                NotificationSettings(server: server)
            }
            if let view {
                serverSections(view)
            } else if let error {
                Section("Server") { Text(error).foregroundStyle(.dim).font(.callout) }
            } else {
                Section("Server") { WaitingRow() }
            }
        }
        .navigationTitle("Settings")
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                if saving {
                    Sprout().foregroundStyle(Color.dim)
                } else if view != nil {
                    Button("Save", action: save).disabled(!dirty)
                }
            }
        }
        .task { await load() }
        .failure($failed)
    }

    /// The defaults in the server's config file.
    @ViewBuilder
    private func serverSections(_ view: SettingsView) -> some View {
                ForEach(view.agents.filter { $0.agent == "claude" || $0.agent == "codex" }, id: \.agent) { auth in
                    AgentAccountsSection(server: server, auth: auth) { agents in
                        self.view?.agents = agents
                    }
                }
                Section {
                    LabeledContent("Branch prefix") {
                        TextField(view.defaultBranchPrefix, text: text(\.branchPrefix))
                            .multilineTextAlignment(.trailing)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .font(.body.monospaced())
                    }
                    Picker("Agent", selection: Binding(get: { draft.interface ?? "" },
                                                       set: { draft.interface = $0.isEmpty ? nil : $0 })) {
                        Text("Default").tag("")
                        Text("Chat").tag("chat")
                        Text("Terminal").tag("terminal")
                    }
                    LabeledContent("Base branch") {
                        TextField("the remote's default", text: text(\.base))
                            .multilineTextAlignment(.trailing)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .font(.body.monospaced())
                    }
                    Picker("Network policy", selection: Binding(get: { draft.policy ?? "" },
                                                                set: { draft.policy = $0.isEmpty ? nil : $0 })) {
                        Text(options.map { "Default (\($0.defaultPolicy))" } ?? "Default").tag("")
                        ForEach(options?.policies ?? [], id: \.spec) { Text($0.spec).tag($0.spec) }
                        if let p = draft.policy, options?.policies.contains(where: { $0.spec == p }) == false {
                            Text(p).tag(p)
                        }
                    }
                } header: {
                    Text("New sessions")
                } footer: {
                    Text("A work branch is named \(draft.branchPrefix ?? view.defaultBranchPrefix)/<name>.")
                }
                Section {
                    Toggle("Pick for each repository", isOn: Binding(get: { draft.providers == nil },
                                                                     set: { draft.providers = $0 ? nil : [] }))
                    if let picked = draft.providers {
                        ForEach(options?.providers ?? [], id: \.name) { p in
                            Toggle(isOn: Binding(get: { picked.contains(p.name) },
                                                 set: { on in draft.providers = on ? (draft.providers ?? []) + [p.name]
                                                                                   : draft.providers?.filter { $0 != p.name } })) {
                                VStack(alignment: .leading) {
                                    Text(p.name)
                                    Text(p.kind).font(.caption).foregroundStyle(.dim)
                                }
                            }
                        }
                        if let e = options?.providersError { Text(e).foregroundStyle(Color.bad).font(.caption) }
                    }
                } header: {
                    Text("Credentials")
                } footer: {
                    Text(draft.providers == nil ? "Each repository gets its own guess." : "Every new session gets these, whatever the repository.")
                }
                Section {
                    Picker("Names", selection: Binding(get: { draft.names ?? "ai" },
                                                       set: { draft.names = $0 })) {
                        Text("By Claude Haiku").tag("ai")
                        Text("By the rules").tag("rules")
                    }
                } header: {
                    Text("Session names")
                } footer: {
                    Text("For a session started without a name. Claude Haiku is asked as the account the session runs on; Save writes this.")
                }
                Section {
                    Stepper(value: Binding(get: { draft.queueLimit ?? 2 }, set: { draft.queueLimit = $0 }),
                            in: 1...20) {
                        LabeledContent("Run at once", value: "\(draft.queueLimit ?? 2)")
                    }
                } header: {
                    Text("Queue")
                } footer: {
                    Text("A queued session starts once fewer than this many are running. A scheduled one starts at its time regardless.")
                }
                Section {
                    Toggle("Update itself and its images", isOn: Binding(get: { draft.autoUpdate ?? true }, set: { draft.autoUpdate = $0 }))
                } header: {
                    Text("This server")
                } footer: {
                    Text("Written to \(view.path)\(view.present ? "" : ", which doesn't exist yet"). Save writes these; the name and notifications above apply at once.")
                }
    }

    /// A text field over an optional string: empty is nil, the default.
    private func text(_ key: WritableKeyPath<ServerSettings, String?>) -> Binding<String> {
        Binding(get: { draft[keyPath: key] ?? "" }, set: { draft[keyPath: key] = $0.isEmpty ? nil : $0 })
    }

    private func load() async {
        do {
            async let o = server.api.newOptions()
            let v = try await server.api.settings()
            view = v
            draft = v.settings
            options = try? await o
        } catch {
            self.error = error.userMessage
        }
    }

    private func save() {
        saving = true
        Task {
            defer { saving = false }
            do {
                let v = try await server.api.setSettings(draft)
                view = v
                draft = v.settings
            } catch {
                failed = error.userMessage
            }
        }
    }
}

/// The accounts the server is signed in to for an agent, each a credential a
/// session is given when it starts, and the rows that add one. For Claude the
/// server runs `claude setup-token` and hands back its link; this opens it,
/// takes the code the page shows, and sends that back. For Codex it runs
/// `codex login --device-auth`, whose page takes the code this shows instead,
/// and Done asks the server whether that has happened. No token comes to the
/// phone. Done at once rather than with Save, since accounts aren't in the
/// config file.
private struct AgentAccountsSection: View {
    let server: Server
    let auth: AgentAuth
    let changed: ([AgentAuth]) -> Void
    @Environment(\.openURL) private var openURL
    @State private var label = ""
    @State private var code = ""
    @State private var token = ""
    @State private var pasting = false
    @State private var busy = false
    @State private var failed: String?

    private var codex: Bool { auth.agent == "codex" }

    var body: some View {
        Section {
            ForEach(auth.accounts, id: \.label) { account in
                HStack {
                    VStack(alignment: .leading) {
                        Text(account.label)
                        Text(account.name).font(.caption.monospaced()).foregroundStyle(.dim)
                    }
                    Spacer()
                    if account.isDefault {
                        Text("Default").font(.caption).foregroundStyle(.dim)
                    }
                    Menu {
                        if !account.isDefault {
                            Button("Make Default") { act(.makeDefault(label: account.label)) }
                        }
                        if auth.canSignIn {
                            Button("Sign In Again") { act(.begin(label: account.label)) }
                        }
                        Button("Sign Out", role: .destructive) { act(.signOut(label: account.label)) }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                    .disabled(busy || auth.pending != nil)
                }
            }
            if codex, let pending = auth.pending, let link = URL(string: pending.link) {
                Button("Open the sign-in page for \(pending.label)") { openURL(link) }
                if let code = pending.code {
                    LabeledContent("Code") {
                        Text(code)
                            .font(.body.monospaced().weight(.semibold))
                            .foregroundStyle(.ink)
                            .textSelection(.enabled)
                    }
                    Button("Copy the Code") { UIPasteboard.general.string = code }
                }
                HStack {
                    Button("Done") { act(.finish(code: "")) }.disabled(busy)
                    if busy {
                        Spacer()
                        Sprout().foregroundStyle(Color.dim)
                    }
                }
                Button("Cancel", role: .cancel) { act(.cancel) }.disabled(busy)
            } else if let pending = auth.pending, let link = URL(string: pending.link) {
                Button("Open the sign-in page for \(pending.label)") { openURL(link) }
                HStack {
                    TextField("Paste the code", text: $code)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .onSubmit(finish)
                    if busy {
                        Sprout().foregroundStyle(Color.dim)
                    } else if !trimmed(code).isEmpty {
                        Button("Finish", action: finish)
                    }
                }
                Button("Cancel", role: .cancel) { act(.cancel) }.disabled(busy)
            } else {
                TextField(auth.accounts.isEmpty ? "Account name, like personal" : "New account's name, like work",
                          text: $label)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                if codex {
                    Button(auth.accounts.isEmpty ? "Sign In with ChatGPT" : "Add an Account") {
                        act(.begin(label: trimmed(label)))
                    }
                    .disabled(busy || trimmed(label).isEmpty || !auth.canSignIn)
                } else if pasting || !auth.canSignIn {
                    HStack {
                        SecureField("sk-ant-oat01-…", text: $token)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                        if busy {
                            Sprout().foregroundStyle(Color.dim)
                        } else if !trimmed(token).isEmpty && !trimmed(label).isEmpty {
                            Button("Store") { act(.token(label: trimmed(label), token: trimmed(token))) }
                        }
                    }
                    if auth.canSignIn {
                        Button("Sign in instead") { pasting = false }.disabled(busy)
                    }
                } else {
                    Button(auth.accounts.isEmpty ? "Sign In with Claude" : "Add an Account") {
                        act(.begin(label: trimmed(label)))
                    }
                    .disabled(busy || trimmed(label).isEmpty)
                    Button("Paste a token instead") { pasting = true }.disabled(busy)
                }
            }
        } header: {
            Text(codex ? "ChatGPT accounts" : "Claude accounts")
        } footer: {
            Text(footer)
        }
        .failure($failed)
    }

    private var footer: String {
        if codex { return codexFooter }
        if let pending = auth.pending {
            return "Sign in on the page with the account that should be \(pending.label), then paste the code it shows. A code works once."
        }
        let pick = "Each is a credential, claude:name, picked when a session starts; one given none of them gets the default. Kept on the server; tokens can't be shown again."
        if !auth.canSignIn {
            return "claude isn't installed on the server to sign in with. Paste a token from claude setup-token run anywhere else. \(pick)"
        }
        return auth.accounts.isEmpty ? "Sign in with your Pro or Max plan. \(pick)" : pick
    }

    private var codexFooter: String {
        if let pending = auth.pending {
            return "Enter \(pending.code ?? "the code") on the page, signed in with the ChatGPT account that should be \(pending.label), then choose Done."
        }
        let pick = "Each is a credential, codex:name, picked when a Codex session starts; one given none of them gets the default. Kept on the server; tokens can't be shown again."
        if !auth.canSignIn {
            return "codex isn't installed on the server to sign in with. Install it there with npm install -g @openai/codex. \(pick)"
        }
        return auth.accounts.isEmpty ? "Sign in with your ChatGPT plan, for Codex. \(pick)" : pick
    }

    private func trimmed(_ s: String) -> String { s.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func finish() {
        guard !trimmed(code).isEmpty, !busy else { return }
        act(.finish(code: trimmed(code)))
    }

    private func act(_ action: AgentAuthOp) {
        busy = true
        Task {
            defer { busy = false }
            do {
                let next = try await server.api.agentAuth(auth.agent, action)
                code = ""
                token = ""
                pasting = false
                if action.name == "finish" || action.name == "token" { label = "" }
                changed(next.agents)
                if action.name == "begin",
                   let link = next.agents.first(where: { $0.agent == auth.agent })?.pending.flatMap({ URL(string: $0.link) }) {
                    openURL(link)
                }
            } catch {
                failed = error.userMessage
                // A refused code ends the sign-in on the server, so this has
                // to stop asking for another one.
                if let v = try? await server.api.settings() { changed(v.agents) }
            }
        }
    }
}

// MARK: About

/// What this app is, and what the server runs.
struct AboutView: View {
    let server: Server?
    @State private var hello: Hello?
    @State private var error: String?

    private var appVersion: String {
        let info = Bundle.main.infoDictionary
        return "\(info?["CFBundleShortVersionString"] as? String ?? "?") (\(info?["CFBundleVersion"] as? String ?? "?"))"
    }

    var body: some View {
        CanvasForm {
            Section {
                HStack(spacing: 12) {
                    Image("Logo")
                        .resizable()
                        .frame(width: 38, height: 38)
                        .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 3) {
                        Text("hura for iOS").font(.headline).foregroundStyle(.ink)
                        Text("\(appVersion) · updates come from TestFlight").font(.subheadline).foregroundStyle(.dim)
                    }
                }
                .padding(.vertical, 2)
                .accessibilityElement(children: .combine)
            }
            if let server {
                Section(server.record.name) {
                    if let hello {
                        LabeledContent("hurad", value: hello.version)
                        LabeledContent("Protocol", value: "\(hello.protocol)")
                    } else if let error {
                        Text(error).foregroundStyle(Color.bad)
                    } else {
                        WaitingRow()
                    }
                    LabeledContent("Address") { Text("\(server.record.host):\(server.record.port)").font(.footnote.monospaced()) }
                    LabeledContent("Certificate") {
                        Text(server.record.fingerprint.prefix(16) + "…").font(.footnote.monospaced())
                    }
                }
                if hello != nil {
                    ServerUpdateSection(server: server) { await loadHello() }
                }
            }
        }
        .navigationTitle("About")
        .task { await loadHello() }
    }

    private func loadHello() async {
        guard let server else { return }
        do {
            hello = try await server.api.hello()
            error = nil
        } catch {
            self.error = error.userMessage
        }
    }
}

/// Whether a newer `hurad` is out, and the buttons that download it and
/// restart the server onto it. Asked when the screen opens, since the answer
/// comes from github; restarting asks first.
private struct ServerUpdateSection: View {
    let server: Server
    /// Called once the server answers again after a restart.
    let restarted: () async -> Void

    private enum Phase: Equatable {
        case checking
        case shown(ServerUpdate)
        case downloading(String)
        case restarting
        case restarted(String)
        case unsupported
        case failed(String)
    }

    @State private var phase = Phase.checking
    /// The version a confirmed restart comes back as.
    @State private var confirming: String?

    var body: some View {
        Section {
            rows
        } header: {
            Text("Server updates")
        } footer: {
            if phase == .unsupported {
                Text("This server is older than updating from the phone. `hurad update` on it installs a newer release; restart it afterwards.")
            } else {
                Text("Sessions keep running while the server restarts. Every window and phone connected to it reconnects.")
            }
        }
        .task { await check() }
    }

    /// Asks before restarting as `version`, on the button that asked, so the
    /// dialog opens over it rather than at the top of the screen.
    private func confirmsRestart(_ button: some View, as version: String) -> some View {
        button.confirmationDialog(title(for: version),
                                  isPresented: Binding(get: { confirming == version }, set: { if !$0 { confirming = nil } }),
                                  titleVisibility: .visible) {
            Button(version == running ? "Restart" : "Update & Restart") {
                Task { await go(to: version) }
            }
        }
    }

    private var running: String? {
        if case let .shown(u) = phase { u.running } else { nil }
    }

    private func title(for version: String) -> String {
        version == running ? "Restart hurad on \(server.record.name)?" : "Restart hurad as \(version)?"
    }

    @ViewBuilder
    private var rows: some View {
        switch phase {
        case .checking:
            WaitingRow()
        case let .downloading(version):
            busy("Downloading hurad \(version)…")
        case .restarting:
            busy("Restarting hurad…")
        case .unsupported:
            Text("Can't update from here").foregroundStyle(.dim)
        case let .failed(why):
            Text(why).foregroundStyle(Color.bad).font(.callout)
            Button("Check Again") { Task { await check() } }
        case let .restarted(version):
            LabeledContent("Restarted as", value: version)
            Button("Check Again") { Task { await check() } }
        case let .shown(u):
            if let next = u.staged ?? (u.newer ? u.latest : nil) {
                LabeledContent(u.staged != nil ? "Downloaded" : "Available", value: next)
                confirmsRestart(Button("Update & Restart") { confirming = next }.fontWeight(.semibold), as: next)
            } else if let error = u.error {
                Text(error).foregroundStyle(.dim).font(.callout)
                Button("Check Again") { Task { await check() } }
            } else {
                LabeledContent("Up to date", value: u.running)
            }
            confirmsRestart(Button("Restart Server") { confirming = u.running }, as: u.running)
        }
    }

    private func busy(_ text: String) -> some View {
        HStack(spacing: 10) {
            Sprout().foregroundStyle(Color.dim)
            Text(text).foregroundStyle(.dim)
        }
    }

    private func check() async {
        phase = .checking
        do {
            phase = .shown(try await server.api.updateStatus())
        } catch {
            phase = error.isUnsupported ? .unsupported : .failed(error.userMessage)
        }
    }

    /// Download first when the version isn't already waiting, so a download
    /// that fails is said before anything stops.
    private func go(to version: String) async {
        guard case let .shown(u) = phase else { return }
        do {
            if version != u.running && u.staged != version {
                phase = .downloading(version)
                let after = try await server.api.update()
                guard after.staged != nil else {
                    phase = .failed(after.error ?? "hurad \(version) couldn't be downloaded.")
                    return
                }
            }
            phase = .restarting
            let back = try await server.api.restart()
            phase = .restarted(back)
            await restarted()
        } catch {
            phase = .failed(error.userMessage)
        }
    }
}

/// A server's name on this phone, saved when editing ends.
struct ServerNameField: View {
    let server: Server
    @Environment(AppModel.self) private var model
    @State private var name = ""
    @State private var failed: String?
    @FocusState private var editing: Bool

    var body: some View {
        LabeledContent("Name") {
            TextField(server.record.host, text: $name)
                .multilineTextAlignment(.trailing)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .focused($editing)
                .onSubmit(save)
        }
        .onAppear { name = server.record.name }
        .onChange(of: editing) { _, now in if !now { save() } }
        .failure($failed)
    }

    private func save() {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        // An empty name goes back to what it was rather than to nothing.
        guard !trimmed.isEmpty else {
            name = server.record.name
            return
        }
        do { try model.rename(server, to: trimmed) } catch { failed = error.userMessage }
    }
}
