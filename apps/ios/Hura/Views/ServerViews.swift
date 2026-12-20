import HuraKit
import SwiftUI

/// A server in the list: a card on the canvas, its name and how it stands,
/// with what needs you in the colour that says so.
struct ServerRow: View {
    let server: Server

    /// A row as a session's is (docs/design/lists.html, "A · Rows"): where
    /// it stands as a dot, its name, and under them one quiet line with
    /// what is going on there, on the canvas with a hairline under it.
    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            ServerDot(state: server.state)
                .padding(.top, 6)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(server.record.name)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(.ink)
                        .lineLimit(1)
                    Spacer(minLength: 8)
                    // Where it is, unless its name already says so.
                    if server.record.name != server.record.host {
                        Text(server.record.host)
                            .font(.footnote.monospaced())
                            .foregroundStyle(.dimmer)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
                summary
                    .font(.footnote)
                    .foregroundStyle(.dim)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Color.line).frame(height: 0.5).padding(.leading, 24)
        }
        .contentShape(Rectangle())
    }

    private var summary: Text {
        guard server.state == .online else { return Text(server.state.label) }
        if let problem = server.problem { return Text(problem).foregroundStyle(Color.warn) }
        // Those in sight on the server's screen: what is snoozed or settled
        // is put away, and counted only once it needs you again.
        let now = Date()
        let live = server.sessions.filter {
            guard $0.isLive else { return false }
            let place = $0.triage.place(needsYou: liveState($0, server.reports[$0.name]) == "waiting", now: now)
            return place == .pinned || place == .active
        }
        var parts = [Text("\(live.count) active")]
        let waiting = server.waiting.count
        if waiting > 0 { parts.append(Text("\(waiting) need\(waiting == 1 ? "s" : "") you").foregroundStyle(Color.attention)) }
        let working = live.filter { server.reports[$0.name]?.state == "running" }.count
        if working > 0 { parts.append(Text("\(working) working").foregroundStyle(Color.working)) }
        return parts.dropFirst().reduce(parts[0]) { Text("\($0) · \($1)") }
    }
}

struct ServerDot: View {
    let state: Server.State

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: 8, height: 8)
            .accessibilityLabel(state.label)
    }

    private var color: Color {
        switch state {
        case .online: .ok
        case .connecting: .working
        case .offline: .dimmer
        }
    }
}

/// A hura server: its projects as T3 Code's folders with their worktrees as
/// cards, a project's groups of them first, then sessions that belong to
/// none. Above them the worktrees pinned to the top, and below them the
/// shelves of what is put off and what is done, as the desktop's sidebar has
/// it (`Tree.tsx`). The pins, shelves and groups are the server's, so the
/// list is arranged the same on every device; only what is folded is this
/// phone's.
struct ServerView: View {
    let server: Server
    @Environment(AppModel.self) private var model
    @Environment(TrackersModel.self) private var trackers
    @State private var addingProject = false
    @State private var creatingIn: Project?
    /// A chat with no project being drafted.
    @State private var creatingChat = false
    @State private var destroying: Session?
    @State private var renaming: Session?
    @State private var newTitle = ""
    @State private var forgetting: Project?
    @Environment(\.openPull) private var openPull
    @Environment(\.openRoute) private var openRoute
    @State private var error: String?
    /// Whether the list is being put in order: every worktree gets a handle
    /// to drag it by, and the projects are listed at the top to be dragged
    /// the same way, since a folder has nothing to hold.
    @State private var editMode: EditMode = .inactive
    /// The groups folded shut, by id: this phone's, where the groups
    /// themselves are the server's. See `FoldedGroups`.
    @State private var foldedGroups: Set<String>
    /// A group whose name is being asked for, and the name typed so far.
    @State private var naming: GroupNaming?
    @State private var groupName = ""
    /// The projects folded shut, by name. Kept as the folded ones rather than
    /// the open ones so a project that appears -- made here, or on the
    /// desktop -- comes in open: the reason it appeared is usually that
    /// somebody asked for it.
    @State private var folded: Set<String>
    /// Which of the shelves at the foot are open. Shut until opened.
    @State private var openShelves: Set<Shelf> = []
    /// The time the list was placed at, moved on when a snooze runs out.
    @State private var now = Date()
    @State private var query = ""

    init(server: Server) {
        self.server = server
        // With what was folded when the phone kept the groups itself, in
        // case that has not been moved over yet.
        _foldedGroups = State(initialValue: FoldedGroups().read(server: server.id)
            .union(LocalTriageMigration.keptFolded(server: server.id)))
        _folded = State(initialValue: Set(UserDefaults.standard.stringArray(forKey: Self.foldedKey(server.id)) ?? []))
    }

    private static func foldedKey(_ server: String) -> String { "hura.folded.\(server)" }

    enum Shelf: Hashable { case snoozed, settled }

    var body: some View {
        List {
            // In the list rather than `.searchable`'s drawer: the drawer is
            // the navigation bar's, which fades on the way back to the
            // servers rather than going with the screen it belongs to.
            SearchField(prompt: "Worktrees", text: $query)
                .canvasRow(.head)
            if server.state != .online {
                HStack(spacing: 8) {
                    ServerDot(state: server.state)
                    Text(server.state.label).font(.subheadline).foregroundStyle(.dim)
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .card()
                .canvasRow(.card)
            } else if let problem = server.problem {
                Label(problem, glyph: .warning)
                    .font(.subheadline)
                    .foregroundStyle(Color.warn)
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .card()
                    .canvasRow(.card)
            }
            if editMode.isEditing, server.projects.count > 1 {
                Section {
                    ShelfHead(label: "Projects").canvasRow(.head)
                    ForEach(server.projects) { p in
                        HStack(spacing: 10) {
                            ProjectMonogram(name: p.name)
                            Text(p.name).font(.subheadline.weight(.semibold)).foregroundStyle(.ink)
                        }
                        .canvasRow(.folder)
                    }
                    .onMove { from, to in
                        var names = server.projects.map(\.name)
                        names.move(fromOffsets: from, toOffset: to)
                        act { try await server.reorderProjects(names) }
                    }
                }
            }
            if !searching, !pinned.isEmpty {
                Section {
                    ShelfHead(label: "Pinned").canvasRow(.head)
                    ForEach(pinned) { card($0, showingProject: true) }
                }
            }
            ForEach(shownProjects) { project in
                folder(project)
            }
            chatsFolder
            unfiledFolder
            if !searching {
                shelf(.snoozed, "Snoozed", snoozed)
                shelf(.settled, "Settled", settled)
            }
            if searching, nothingFound {
                ContentUnavailableView.search(text: query).canvasRow(.card)
            }
            if server.state == .online, server.projects.isEmpty, server.sessions.isEmpty {
                ContentUnavailableView {
                    Label("No projects", glyph: .folder)
                } description: {
                    Text("A project is a repository on this server that you start worktrees from.")
                } actions: {
                    Button("New Project") { addingProject = true }
                        .prominentButton()
                    Button("New Chat") { creatingChat = true }
                }
                .canvasRow(.card)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .groveCanvas()
        .environment(\.editMode, $editMode)
        .navigationTitle(server.record.name)
        .scrollDismissesKeyboard(.immediately)
        .refreshable { await server.refresh() }
        .modifier(Keeping(server: server, now: $now, foldedGroups: foldedGroups, folded: folded,
                          foldedKey: Self.foldedKey(server.id)))
        .toolbar {
            if editMode.isEditing {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { withAnimation { editMode = .inactive } }
                }
            } else {
                toolbarItems
            }
        }
        .modifier(GroupNamingAlert(naming: $naming, name: $groupName, done: named))
        .sheet(isPresented: $addingProject) {
            NewProjectView(server: server)
        }
        .sheet(isPresented: $creatingChat) {
            NewWorktreeView(server: server, project: nil) { on, name in
                model.pendingRoute = [.server(on.id), .session(serverID: on.id, name: name)]
            }
        }
        .sheet(item: $creatingIn) { project in
            // To the server it was started on, which the draft may have moved
            // to from this one.
            NewWorktreeView(server: server, project: project) { on, name in
                model.pendingRoute = [.server(on.id), .session(serverID: on.id, name: name)]
            }
        }
        .confirmationDialog("Forget \(forgetting?.name ?? "")?", isPresented: .constant(forgetting != nil),
                            titleVisibility: .visible, presenting: forgetting) { p in
            Button("Forget Project", role: .destructive) {
                forgetting = nil
                act { try await server.forgetProject(p.name) }
            }
            Button("Cancel", role: .cancel) { forgetting = nil }
        } message: { _ in
            Text("Its worktrees keep running. The checkout on the server isn't touched.")
        }
        .alert("Couldn't do that", isPresented: .constant(error != nil)) {
            Button("OK") { error = nil }
        } message: {
            Text(error ?? "")
        }
        .alert("Couldn't delete it", isPresented: .constant(server.deleteFailure != nil)) {
            Button("OK") { server.deleteFailure = nil }
        } message: {
            Text(server.deleteFailure ?? "")
        }
    }

    /// Pushes one of the server's own screens over the list.
    private func show(_ screen: ServerScreen) {
        openRoute?(.screen(serverID: server.id, screen))
    }

    /// Adding things, and the server's own screens. Away while the list is
    /// being put in order, when the one thing to do is say it is done.
    @ToolbarContentBuilder
    private var toolbarItems: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Menu {
                Button { addingProject = true } label: { Label("New Project", glyph: .newProject) }
                if !server.projects.isEmpty {
                    Menu {
                        ForEach(server.projects) { p in
                            Button(p.name) { creatingIn = p }
                        }
                    } label: {
                        Label("New Worktree", glyph: .branch)
                    }
                }
                Button { creatingChat = true } label: { Label("New Chat", glyph: .chat) }
            } label: {
                Label("Add", systemImage: "plus")
            }
            .disabled(server.state != .online)
        }
        ToolbarItem(placement: .primaryAction) {
            Menu {
                Button("Integrations", glyph: .integrations) { show(.integrations) }
                Button("Settings", glyph: .settings) { show(.settings) }
                Button("Usage", glyph: .events) { show(.usage) }
                Button("About", glyph: .info) { show(.about) }
                Divider()
                Button("Reorder", systemImage: "arrow.up.arrow.down") {
                    withAnimation { editMode = .active }
                }
                .disabled(server.state != .online)
            } label: {
                Label("Server", systemImage: "ellipsis.circle")
            }
        }
    }

    // MARK: Where each worktree goes

    private var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }

    /// Whether a worktree is what is being looked for: by its title, its
    /// name, its branch or its project.
    private func matches(_ s: Session) -> Bool {
        let q = query.trimmingCharacters(in: .whitespaces)
        return [s.title, s.name, s.workBranch, s.project].contains { $0?.localizedStandardContains(q) ?? false }
    }

    private func matches(_ w: QueuedSession) -> Bool {
        let q = query.trimmingCharacters(in: .whitespaces)
        return [w.new.title, w.new.name, w.new.project].contains { $0?.localizedStandardContains(q) ?? false }
    }

    private func place(_ s: Session) -> Triage.Place {
        s.triage.place(needsYou: liveState(s, server.reports[s.name]) == "waiting", now: now)
    }

    /// Every worktree, in the order the folders draw them, for the shelves.
    private var everyone: [Session] {
        server.projects.flatMap { server.worktrees(in: $0) } + server.chatOnly + server.unfiled
    }

    private var pinned: [Session] { everyone.filter { place($0) == .pinned } }
    private var snoozed: [Session] { everyone.filter { place($0) == .snoozed } }
    private var settled: [Session] { everyone.filter { place($0) == .settled } }

    /// A folder's worktrees: the ones in it that are on no shelf; or, while
    /// searching, every one that matches wherever it is kept, since what is
    /// being looked for may well be settled.
    private func shown(_ rows: [Session]) -> [Session] {
        searching ? rows.filter(matches) : rows.filter { place($0) == .active }
    }

    private func shown(_ rows: [QueuedSession]) -> [QueuedSession] {
        searching ? rows.filter(matches) : rows
    }

    /// The projects to draw: all of them, or while searching the ones with
    /// something that matches.
    private var shownProjects: [Project] {
        guard searching else { return server.projects }
        return server.projects.filter {
            !shown(server.worktrees(in: $0)).isEmpty || !shown(server.waiting(in: $0)).isEmpty
        }
    }

    private var nothingFound: Bool {
        shownProjects.isEmpty && shown(server.unfiled).isEmpty && shown(server.waitingUnfiled).isEmpty
            && shown(server.chatOnly).isEmpty && shown(server.waitingChatOnly).isEmpty
    }

    // MARK: Folders and shelves

    private func folder(_ project: Project) -> some View {
        let worktrees = shown(server.worktrees(in: project))
        let arranged = Arrangement(worktrees, groups: project.groups) { server.group(of: $0)?.id }
        let waiting = shown(server.waiting(in: project))
        let open = searching || !folded.contains(project.name)
        return Section {
            ProjectHeader(project: project, folded: !open, count: worktrees.count + waiting.count,
                          canCreate: server.state == .online,
                          toggle: { fold(project.name) },
                          create: { creatingIn = project },
                          newGroup: { name(.new(project: project.name, with: nil)) },
                          defaults: { show(.defaults(project: project.name)) },
                          forget: { forgetting = project })
                .canvasRow(.folder)
            if open {
                // The project's groups first, as a folder's folders are, then
                // the worktrees in none.
                ForEach(arranged.groups) { group($0, in: project.name, among: worktrees) }
                ForEach(arranged.rest) { card($0) }
                    .onMove(perform: editMode.isEditing ? { reorder(worktrees, moving: arranged.rest, from: $0, to: $1) } : nil)
                ForEach(waiting) { waitingRow($0) }
            }
        }
    }

    /// A group within a project's folder: its header, and its worktrees under
    /// it on a line, as T3 Code draws a folder's folders. While searching,
    /// only one holding a match is drawn, and it is open, as the folders are.
    @ViewBuilder
    private func group(_ g: Arrangement<Session>.Grouped, in project: String, among worktrees: [Session]) -> some View {
        if !searching || !g.rows.isEmpty {
            let open = searching || !foldedGroups.contains(g.id)
            GroupHeader(group: g.group, open: open, count: g.rows.count,
                        needsYou: g.rows.filter { liveState($0, server.reports[$0.name]) == "waiting" }.count,
                        toggle: { foldGroup(g.id) },
                        rename: { name(.rename(project: project, g.group)) },
                        remove: { regroup(project, .remove(id: g.id)) })
                .canvasRow(.group)
            if open {
                if g.rows.isEmpty {
                    Text("Add worktrees from their menus.")
                        .font(.caption)
                        .foregroundStyle(.dimmer)
                        .padding(.vertical, 6)
                        .canvasRow(.inGroup)
                }
                ForEach(g.rows) { card($0, fit: .inGroup) }
                    .onMove(perform: editMode.isEditing ? { reorder(worktrees, moving: g.rows, from: $0, to: $1) } : nil)
            }
        }
    }

    /// Chats: sessions started with no project, and no code behind them.
    @ViewBuilder
    private var chatsFolder: some View {
        let chats = shown(server.chatOnly)
        let waiting = shown(server.waitingChatOnly)
        if !chats.isEmpty || !waiting.isEmpty {
            Section {
                ShelfHead(label: "Chats").canvasRow(.head)
                ForEach(chats) { card($0) }
                    .onMove(perform: editMode.isEditing ? { reorder(chats, moving: chats, from: $0, to: $1) } : nil)
                ForEach(waiting) { waitingRow($0) }
            }
        }
    }

    /// Sessions that belong to no project this server knows: started from a
    /// terminal, or from a project since forgotten.
    @ViewBuilder
    private var unfiledFolder: some View {
        let unfiled = shown(server.unfiled)
        let waiting = shown(server.waitingUnfiled)
        if !unfiled.isEmpty || !waiting.isEmpty {
            Section {
                ShelfHead(label: server.projects.isEmpty ? "Sessions" : "Not in a project").canvasRow(.head)
                ForEach(unfiled) { card($0) }
                    .onMove(perform: editMode.isEditing ? { reorder(unfiled, moving: unfiled, from: $0, to: $1) } : nil)
                ForEach(waiting) { waitingRow($0) }
            }
        }
    }

    /// A shelf at the foot: its name and how many, folded until opened. A
    /// row on it opens its worktree; a swipe or a long press takes it off.
    @ViewBuilder
    private func shelf(_ which: Shelf, _ label: String, _ rows: [Session]) -> some View {
        if !rows.isEmpty {
            let open = openShelves.contains(which)
            Section {
                ShelfHead(label: label, count: rows.count, open: open) {
                    withAnimation {
                        if open { openShelves.remove(which) } else { openShelves.insert(which) }
                    }
                }
                .canvasRow(.head)
                if open {
                    ForEach(rows) { s in
                        let t = s.triage
                        let undo = which == .snoozed ? "Wake It" : "Unsettle"
                        let undoing: Triage.Change = which == .snoozed ? .unsnooze : .unsettle
                        ShelfRow(session: s, note: which == .snoozed
                                 ? "back \(startsAt(t.snoozedUntil ?? now))"
                                 : age(Int64((t.settled ?? now).timeIntervalSince1970)))
                            .background { NavigationLink(value: Route.session(serverID: server.id, name: s.name)) { EmptyView() }.opacity(0) }
                            .cardSwipe(leading: [
                                CardAction(label: undo, systemImage: "arrow.uturn.backward") { change(s.name, undoing) },
                            ])
                            .canvasRow(.slim)
                            .contextMenu {
                                Button(undo, systemImage: "arrow.uturn.backward") { change(s.name, undoing) }
                            }
                    }
                }
            }
        }
    }

    private func fold(_ project: String) {
        withAnimation {
            if folded.contains(project) { folded.remove(project) } else { folded.insert(project) }
        }
    }

    private func foldGroup(_ id: String) {
        withAnimation {
            if foldedGroups.contains(id) { foldedGroups.remove(id) } else { foldedGroups.insert(id) }
        }
    }

    /// Pins, settles or snoozes a worktree on the server, which every other
    /// device then draws the same; shown here at once.
    private func change(_ name: String, _ change: Triage.Change) {
        withAnimation { now = Date() }
        act { try await server.triage(name, change) }
    }

    /// A folder's worktrees after a drag among `part` of them -- one group's,
    /// or the ones in none -- sent as the order to keep for the whole folder.
    private func reorder(_ all: [Session], moving part: [Session], from: IndexSet, to: Int) {
        let names = Grouping.reordered(all.map(\.name), moving: part.map(\.name), from: from, to: to)
        act { try await server.reorderSessions(names) }
    }

    /// Makes, renames or removes one of a project's groups on the server.
    private func regroup(_ project: String, _ change: WorktreeGroup.Change) {
        act { try await server.changeGroup(in: project, change) }
    }

    /// Puts worktrees in a group on the server, or with nil in none.
    private func join(_ names: [String], _ group: String?) {
        act { try await server.setGroup(names, to: group) }
    }

    /// Asks for a group's name: a new one's, or one being renamed.
    private func name(_ what: GroupNaming) {
        if case let .rename(_, g) = what { groupName = g.name } else { groupName = "" }
        naming = what
    }

    private func named(_ what: GroupNaming, _ name: String) {
        switch what {
        case let .new(project, session):
            // The id is made here, so the worktree can go in before the
            // server has answered.
            let id = UUID().uuidString
            act {
                try await server.changeGroup(in: project, .create(id: id, name: name))
                if let session { try await server.setGroup([session], to: id) }
            }
            // Made from a folded project's menu, it would be made out of sight.
            withAnimation { _ = folded.remove(project) }
        case let .rename(project, g):
            regroup(project, .rename(id: g.id, name: name))
        }
    }

    // MARK: Rows

    private func card(_ s: Session, showingProject: Bool = false, fit: RowFit = .card) -> some View {
        let pull = sessionPull(s, in: trackers.inbox?.pulls ?? [])
        let t = s.triage
        let inGroup = server.group(of: s) != nil
        return SessionRow(session: s, report: server.reports[s.name], pull: pull,
                          waiting: server.queue.messages(for: s.name),
                          project: showingProject ? s.project : nil)
            // The link behind the row rather than around it, so the list
            // draws no chevron, and the whole row is still what is tapped.
            .background { NavigationLink(value: Route.session(serverID: server.id, name: s.name)) { EmptyView() }.opacity(0) }
            .cardSwipe(
                // Settle at the edge, so a full swipe settles; pin beside the row.
                leading: [
                    CardAction(label: "Settle", systemImage: "checkmark.circle", tint: .ok) { change(s.name, .settle) },
                    t.pinned
                        ? CardAction(label: "Unpin", systemImage: "pin.slash") { change(s.name, .unpin) }
                        : CardAction(label: "Pin", systemImage: "pin") { change(s.name, .pin) },
                ],
                trailing: [
                    // Asks first, in the dialog on the row below.
                    CardAction(label: "Delete", systemImage: "trash", tint: .bad) { destroying = s },
                ] + (inGroup ? [
                    CardAction(label: "Ungroup", systemImage: "arrow.uturn.backward", tint: .dim) { join([s.name], nil) },
                ] : [])
            )
            .canvasRow(fit == .inGroup ? .rowInGroup : .row)
            // On the row, not the list, so it opens over the row it is about
            // rather than at the top of the screen.
            .contextMenu {
                if let pull {
                    Button("Open \(pullName(pull))", glyph: .pullRequest) { openPull?(pull) }
                }
                Button("Rename", systemImage: "pencil") {
                    newTitle = s.title ?? ""
                    renaming = s
                }
                Divider()
                if t.pinned {
                    Button("Unpin", systemImage: "pin.slash") { change(s.name, .unpin) }
                } else {
                    Button("Pin to the Top", systemImage: "pin") { change(s.name, .pin) }
                }
                if t.snoozedUntil.map({ $0 > now }) ?? false {
                    Button("Wake It", systemImage: "alarm") { change(s.name, .unsnooze) }
                } else {
                    Menu {
                        // The time is worked out when one is picked, not when
                        // the menu was drawn: an hour is from now.
                        ForEach(Triage.snoozeChoices().map(\.label), id: \.self) { label in
                            Button(label) {
                                guard let until = Triage.snoozeChoices().first(where: { $0.label == label })?.until else { return }
                                change(s.name, .snooze(until: until))
                            }
                        }
                    } label: {
                        Label("Snooze", systemImage: "alarm")
                    }
                }
                if t.settled != nil {
                    Button("Unsettle", systemImage: "arrow.uturn.backward") { change(s.name, .unsettle) }
                } else {
                    Button("Settle", systemImage: "checkmark.circle") { change(s.name, .settle) }
                }
                groupMenu(s)
            }
            .alert("Rename", isPresented: Binding(
                get: { renaming?.name == s.name },
                set: { if !$0 { renaming = nil } }
            )) {
                TextField(s.name, text: $newTitle)
                Button("Cancel", role: .cancel) {}
                Button("Rename") {
                    let title = newTitle
                    act { try await server.retitle(s.name, to: title) }
                }
            } message: {
                Text("Leave it empty to show \(s.name).")
            }
            .confirmationDialog("Delete \(s.label)?", isPresented: Binding(
                get: { destroying?.name == s.name },
                set: { if !$0 { destroying = nil } }
            ), titleVisibility: .visible) {
                Button("Delete Worktree", role: .destructive) {
                    server.destroy(s.name)
                }
            } message: {
                Text(s.isWorktree
                     ? "Its worktree on the server is deleted with its changes. A branch with commits on it is kept."
                     : "Its sandbox is deleted, with everything in it that hasn't been pushed.")
            }
    }

    /// Putting a worktree in one of its project's groups, a new one, or none.
    /// Only for a project this server knows, since only its folder draws
    /// groups.
    @ViewBuilder
    private func groupMenu(_ s: Session) -> some View {
        if let project = s.project, server.projects.contains(where: { $0.name == project }) {
            let all = server.projects.first { $0.name == project }?.groups ?? []
            let current = server.group(of: s)?.id
            Divider()
            if all.isEmpty {
                Button("New Group…", systemImage: "square.stack") { name(.new(project: project, with: s.name)) }
            } else {
                Menu {
                    // Its own group ticked; picking it again takes it out,
                    // as the desktop's menu has it.
                    ForEach(all) { g in
                        Button {
                            join([s.name], Grouping.joining(g.id, from: current))
                        } label: {
                            if g.id == current { Label(g.name, systemImage: "checkmark") } else { Text(g.name) }
                        }
                    }
                    Divider()
                    Button("New Group…", systemImage: "plus") { name(.new(project: project, with: s.name)) }
                } label: {
                    Label("Group", systemImage: "square.stack")
                }
            }
            if current != nil {
                Button("Take Out of the Group", systemImage: "arrow.uturn.backward") {
                    join([s.name], nil)
                }
            }
        }
    }

    /// A session on the server's queue, where it will appear. Nothing to
    /// open yet: starting it now or taking it off is a swipe or a long press.
    private func waitingRow(_ w: QueuedSession) -> some View {
        QueuedRow(waiting: w, place: server.queue.place(of: w), limit: server.queue.limit,
                  serverOffset: server.queue.utcOffset ?? 0)
            // No full swipe: Remove takes it off the queue without asking.
            .cardSwipe(trailing: w.started ? [] : [
                CardAction(label: "Start", systemImage: "play") { act { try await server.startQueued(w.id) } },
                CardAction(label: "Remove", systemImage: "trash", tint: .bad) { act { try await server.unqueue(w.id) } },
            ], fullSwipe: false, radius: Radius.control)
            .canvasRow(.slim)
            .contextMenu {
                if !w.started {
                    Button("Start Now", systemImage: "play") { act { try await server.startQueued(w.id) } }
                    Button("Remove from Queue", systemImage: "trash", role: .destructive) {
                        act { try await server.unqueue(w.id) }
                    }
                }
            }
    }

    private func act(_ work: @escaping () async throws -> Void) {
        Task {
            do { try await work() } catch { self.error = error.userMessage }
        }
    }
}

/// When something comes back or starts, as briefly as is unambiguous, as the
/// desktop's `startsAt` says it: a time alone today, a weekday within the
/// week, and a date beyond that.
func startsAt(_ date: Date, now: Date = Date()) -> String {
    let time = date.formatted(date: .omitted, time: .shortened)
    if Calendar.current.isDate(date, inSameDayAs: now) { return "at \(time)" }
    let days = date.timeIntervalSince(now) / 86400
    if days >= 0, days < 6 { return "\(date.formatted(.dateTime.weekday(.abbreviated))) at \(time)" }
    return "\(date.formatted(.dateTime.day().month(.abbreviated))) at \(time)"
}

/// How a row sits on the canvas: no separators and no grey cell, each kind
/// of row with its own room around it, so the list reads as T3 Code's sidebar
/// rather than as a table.
enum RowFit {
    /// A worktree's card, a little in from the edges.
    case card
    /// A project's folder row, with room above it to set it off from the one
    /// before.
    case folder
    /// A shelf's label.
    case head
    /// A group's header within a project's folder.
    case group
    /// A worktree's card in a group, in under the group's line.
    case inGroup
    /// A queued session, or one on a shelf: no card, lined up with the cards'
    /// text.
    case slim
    /// A session's row (`SessionRow`): no gap above or below, so its hairline
    /// meets the next; in a group, indented as `inGroup` is.
    case row
    case rowInGroup

    var insets: EdgeInsets {
        switch self {
        case .card: EdgeInsets(top: 3, leading: 12, bottom: 3, trailing: 12)
        case .folder: EdgeInsets(top: 14, leading: 16, bottom: 4, trailing: 12)
        case .head: EdgeInsets(top: 14, leading: 16, bottom: 2, trailing: 16)
        case .group: EdgeInsets(top: 6, leading: 16, bottom: 2, trailing: 12)
        case .inGroup: EdgeInsets(top: 3, leading: 30, bottom: 3, trailing: 12)
        case .slim: EdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12)
        case .row: EdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12)
        case .rowInGroup: EdgeInsets(top: 0, leading: 30, bottom: 0, trailing: 12)
        }
    }
}

extension View {
    func canvasRow(_ fit: RowFit) -> some View {
        listRowInsets(fit.insets)
            .listRowSeparator(.hidden)
            .listRowBackground(
                // A group's worktrees hang off a line under its chevron.
                // Each row draws its piece, so the line runs on through the
                // gaps between the cards. Clear, so the canvas's glow runs
                // on behind the rows rather than stopping at each.
                Color.clear.overlay(alignment: .leading) {
                    if fit == .inGroup || fit == .rowInGroup {
                        Rectangle().fill(Color.line).frame(width: 1).padding(.leading, 21)
                    }
                }
            )
    }
}

/// A project as T3 Code draws it: a folder row with its monogram and name,
/// how many it holds when folded, a `+` for a new worktree (the reason to be
/// looking at a project), and its menu. A tap anywhere else folds it.
private struct ProjectHeader: View {
    let project: Project
    let folded: Bool
    let count: Int
    let canCreate: Bool
    let toggle: () -> Void
    let create: () -> Void
    let newGroup: () -> Void
    let defaults: () -> Void
    let forget: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            HStack(spacing: 10) {
                ProjectMonogram(name: project.name)
                Text(project.name)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.ink)
                    .lineLimit(1)
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.bold))
                    .foregroundStyle(.dimmer)
                    .rotationEffect(.degrees(folded ? 0 : 90))
                if folded, count > 0 {
                    Text("\(count)")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.dimmer)
                }
                Spacer(minLength: 8)
            }
            .contentShape(Rectangle())
            .onTapGesture(perform: toggle)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(folded ? "\(project.name), folded, \(count) inside" : project.name)
            .accessibilityAddTraits(.isButton)
            .accessibilityHint(folded ? "Unfolds the project" : "Folds the project")
            Button(action: create) {
                Image(systemName: "plus")
                    .frame(width: 30, height: 30)
                    .contentShape(Rectangle())
            }
            .disabled(!canCreate)
            .accessibilityLabel("New Worktree in \(project.name)")
            Menu {
                // Where it clones from, which the folder row has no room for.
                Section(project.repo) {
                    Button("New Worktree", systemImage: "plus", action: create)
                        .disabled(!canCreate)
                    Button("New Group…", systemImage: "square.stack", action: newGroup)
                    Button("Defaults for New Worktrees", glyph: .settings, action: defaults)
                        .disabled(!canCreate)
                    Button("Forget Project", glyph: .forgetProject, role: .destructive, action: forget)
                }
            } label: {
                Image(systemName: "ellipsis")
                    .frame(width: 30, height: 30)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("\(project.name) menu")
        }
        .font(.subheadline.weight(.medium))
        .foregroundStyle(.dim)
        .buttonStyle(.borderless)
    }
}

/// A shelf's head, T3 Code's section header: its name, a hairline, how many,
/// and a chevron when it folds.
struct ShelfHead: View {
    let label: String
    var count: Int?
    var open: Bool?
    var toggle: (() -> Void)?

    var body: some View {
        HStack(spacing: 8) {
            Text(label)
            Rectangle().fill(Color.line).frame(height: 1)
            if let count { Text("\(count)").monospacedDigit() }
            if let open {
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.bold))
                    .rotationEffect(.degrees(open ? 90 : 0))
            }
        }
        .font(.caption.weight(.medium))
        .foregroundStyle(.dim)
        .contentShape(Rectangle())
        .onTapGesture { toggle?() }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(count.map { "\(label), \($0)" } ?? label)
        .accessibilityAddTraits(toggle == nil ? .isHeader : .isButton)
    }
}

/// A group's header within a project's folder, as the desktop draws it: a
/// chevron, its name, a hairline and how many it holds; folded, how many in
/// it need you as well. A tap folds it, and its menu, a long press or a swipe
/// renames or removes it. Removing it keeps its worktrees.
private struct GroupHeader: View {
    let group: WorktreeGroup
    let open: Bool
    let count: Int
    let needsYou: Int
    let toggle: () -> Void
    let rename: () -> Void
    let remove: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.bold))
                    .foregroundStyle(.dimmer)
                    .rotationEffect(.degrees(open ? 90 : 0))
                    .frame(width: 12)
                Text(group.name)
                    .foregroundStyle(.ink)
                    .lineLimit(1)
                Rectangle().fill(Color.line).frame(height: 1)
                // What the fold hides that needs you, as T3 Code's shut
                // folders say it.
                if !open, needsYou > 0 {
                    Text(Self.needing(needsYou))
                        .foregroundStyle(.attention)
                        .fixedSize()
                }
                Text("\(count)").monospacedDigit()
            }
            .contentShape(Rectangle())
            .onTapGesture(perform: toggle)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(label)
            .accessibilityAddTraits(.isButton)
            .accessibilityHint(open ? "Folds the group" : "Unfolds the group")
            Menu {
                actions
            } label: {
                Image(systemName: "ellipsis")
                    .frame(width: 30, height: 26)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("\(group.name) menu")
        }
        .font(.caption.weight(.medium))
        .foregroundStyle(.dim)
        .buttonStyle(.borderless)
        .contextMenu { actions }
        // No full swipe: Remove takes the group away without asking.
        .cardSwipe(
            leading: [CardAction(label: "Rename", systemImage: "pencil", run: rename)],
            trailing: [CardAction(label: "Remove", systemImage: "trash", tint: .bad, run: remove)],
            fullSwipe: false, radius: Radius.control
        )
    }

    @ViewBuilder
    private var actions: some View {
        Button("Rename…", systemImage: "pencil", action: rename)
        Section("Its worktrees stay") {
            Button("Remove Group", systemImage: "trash", role: .destructive, action: remove)
        }
    }

    private static func needing(_ n: Int) -> String { "\(n) need\(n == 1 ? "s" : "") you" }

    private var label: String {
        var parts = [group.name]
        if !open { parts.append("folded") }
        parts.append("\(count) inside")
        if !open, needsYou > 0 { parts.append(Self.needing(needsYou)) }
        return parts.joined(separator: ", ")
    }
}

/// A group's name being asked for: a new one's, made from a project's menu or
/// with a worktree in it from that worktree's, or one being renamed.
private enum GroupNaming {
    case new(project: String, with: String?)
    case rename(project: String, WorktreeGroup)
}

/// The alert that asks a group's name. A modifier of its own, to spare the
/// list's chain, which is more than the compiler can type in time.
private struct GroupNamingAlert: ViewModifier {
    @Binding var naming: GroupNaming?
    @Binding var name: String
    let done: (GroupNaming, String) -> Void

    func body(content: Content) -> some View {
        content.alert(title, isPresented: Binding(
            get: { naming != nil },
            set: { if !$0 { naming = nil } }
        ), presenting: naming) { what in
            TextField("New group", text: $name)
            Button("Cancel", role: .cancel) {}
            Button(isNew ? "Create" : "Rename") { done(what, name) }
        } message: { what in
            if case let .new(project, _) = what {
                Text("Related worktrees in \(project), kept together and folded as one.")
            }
        }
    }

    private var isNew: Bool {
        if case .new = naming { return true }
        return false
    }

    private var title: String { isNew ? "New Group" : "Rename Group" }
}

/// A worktree as T3 Code's card: its title at full weight, with its state as
/// a glyph and a word on the right, or its age when there is nothing to say;
/// under it the branch and what else is true about it -- its pull request,
/// that it is not sandboxed, messages waiting to be said to it, the mark of
/// the agent it runs -- and, when
/// there is something to say, what the agent is waiting on or why it failed.
struct SessionRow: View {
    let session: Session
    let report: AgentReport?
    /// The open pull request it is on, if the inbox knows it.
    var pull: PullRequestSummary?
    /// Messages waiting on the server to be said to it, oldest first.
    var waiting: [QueuedMessage] = []
    /// Its project, for a row outside its project's folder: on the Pinned
    /// shelf, where the folder no longer says it.
    var project: String?

    /// A row, as the desktop's sidebar draws a session (docs/design/lists.html,
    /// "A · Rows"): its state as a dot, its title, and the state's word where
    /// the age would be; under them one quiet line with what of the branch
    /// tells something and the marks that are news; and what it waits on you
    /// for, said in amber. On the canvas rather than in a card of its own,
    /// with a hairline under it, as a list of mail is.
    var body: some View {
        let state = liveState(session, report)
        HStack(alignment: .top, spacing: 10) {
            StateDot(state: state, asking: report?.detail)
                .padding(.top, 3)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(session.label)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(.ink)
                        .lineLimit(1)
                    Spacer(minLength: 8)
                    if let word = stateWord(state, asking: report?.detail) {
                        Text(word.label)
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(word.color)
                            .fixedSize()
                    } else {
                        Text(age(session.createdAt))
                            .font(.footnote.monospacedDigit())
                            .foregroundStyle(.dimmer)
                            .accessibilityLabel("Started \(age(session.createdAt)) ago")
                    }
                }
                HStack(spacing: 6) {
                    if let project { Text(project).lineLimit(1).layoutPriority(1) }
                    if let branch = tellingBranch {
                        Text(branch).font(.caption.monospaced()).lineLimit(1).truncationMode(.middle)
                    }
                    Spacer(minLength: 6)
                    if !waiting.isEmpty { WaitingMark(messages: waiting) }
                    // Settled, but back in sight because it asks something.
                    if session.hibernated != nil { AsleepMark() }
                    if session.isWorktree {
                        Image(glyph: .unsandboxed)
                            .font(.caption)
                            .foregroundStyle(Color.warn)
                            .accessibilityLabel("Worktree on the server, not isolated")
                    }
                    if let pull { PullMark(pull: pull) }
                    // Another agent than the usual one says so; Claude Code,
                    // nearly every row's, is not news.
                    if session.agent != "claude" {
                        AgentMark(agent: session.agent, size: 13).opacity(0.6)
                    }
                }
                .font(.footnote)
                .foregroundStyle(.dim)
                if let failure = session.failure, ["failed", "dead"].contains(session.state) {
                    Said(text: failure, color: .bad)
                } else if let prompt = report?.state == "waiting" ? (report?.prompt ?? report?.detail) : nil {
                    Said(text: prompt, color: .attention)
                }
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Color.line).frame(height: 0.5).padding(.leading, 30)
        }
        .contentShape(Rectangle())
    }

    /// What of the branch is worth the room: its last part (the `hura/` or
    /// `tobias/` before it is the folder it is in, or you), and nothing when
    /// it only says the worktree's own name again, as it mostly does. A
    /// chat's branch is the empty repository's, and nobody's business.
    private var tellingBranch: String? {
        guard !session.workBranch.isEmpty, !session.isChatOnly else { return nil }
        let last = session.workBranch.split(separator: "/").last.map(String.init) ?? session.workBranch
        return last == session.name || last == session.title ? nil : last
    }
}

/// What a session waits on you for, or why it failed, in a tinted line of
/// its own under the row, as the desktop's sidebar says it.
private struct Said: View {
    let text: String
    let color: Color

    var body: some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(color)
            .lineLimit(2)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(color.opacity(0.12), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            .padding(.top, 3)
    }
}

/// A session's pull request as one mark, in its checks' colour, as the
/// desktop's sidebar has it: passing green, failing red, running blue.
private struct PullMark: View {
    let pull: PullRequestSummary

    var body: some View {
        Image(glyph: .pullRequest)
            .font(.caption)
            .foregroundStyle(color)
            .accessibilityLabel("Pull request \(pullName(pull))")
    }

    private var color: Color {
        switch pull.checks {
        case "passing": .ok
        case "failing": .bad
        case "pending": .working
        default: .dim
        }
    }
}

/// A worktree on a shelf: T3 Code's slim row, its project's mark gone grey,
/// its title, and the shelf's note: when it comes back, or how long since it
/// was settled.
private struct ShelfRow: View {
    let session: Session
    let note: String

    var body: some View {
        HStack(spacing: 10) {
            if let project = session.project {
                ProjectMonogram(name: project, size: 16).grayscale(1).opacity(0.6)
            } else {
                Image(glyph: .branch).font(.footnote).frame(width: 16)
            }
            Text(session.label).font(.subheadline).lineLimit(1)
            Spacer(minLength: 8)
            if session.hibernated != nil { AsleepMark() }
            Text(note).font(.caption.monospacedDigit()).foregroundStyle(.dimmer)
        }
        .foregroundStyle(.dim)
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
    }
}

/// That the server has put a settled worktree to sleep: its sandbox stopped,
/// or its processes ended, so it holds nothing while it is out of the way.
/// Nothing to do about it here: opening it wakes it, and so does unsettling
/// it.
private struct AsleepMark: View {
    var body: some View {
        Image(systemName: "moon.zzz")
            .font(.caption)
            .foregroundStyle(.dimmer)
            .accessibilityLabel("Asleep")
    }
}

/// That something is waiting to be said to a session, and when the first of
/// it will be: after the turn when any is waiting only for that, or else at
/// the soonest time. A glyph and a count, as the desktop's sidebar has it;
/// the time is in the chat, and read out to VoiceOver.
private struct WaitingMark: View {
    let messages: [QueuedMessage]

    var body: some View {
        let times = messages.map(\.at)
        let soonest = times.contains(nil) ? nil : times.compactMap { $0 }.min()
        HStack(spacing: 3) {
            Image(systemName: soonest == nil ? "hourglass" : "calendar.badge.clock")
            if messages.count > 1 { Text("\(messages.count)") }
        }
        .font(.caption.monospacedDigit())
        .foregroundStyle(.dim)
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label(soonest))
    }

    private func label(_ soonest: Date?) -> String {
        let what = messages.count == 1 ? "A message waiting" : "\(messages.count) messages waiting"
        let when = soonest.map { $0.formatted(date: .abbreviated, time: .shortened) } ?? "after this turn"
        return messages.count == 1 ? "\(what), \(when)" : "\(what), the first \(when)"
    }
}

/// A session waiting on the server's queue: T3 Code's slim row, dimmed, with
/// when it starts under its name. A repeating one says its rule, on this
/// phone's clock, and how many times it has come round.
struct QueuedRow: View {
    let waiting: QueuedSession
    let place: Int?
    let limit: Int
    /// The server's offset from UTC, which a repeat's time of day is on.
    var serverOffset: Int = 0

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            Image(systemName: waiting.repeat != nil ? "repeat" : waiting.at == nil ? "hourglass" : "calendar.badge.clock")
                .font(.footnote)
                .foregroundStyle(.dimmer)
                .frame(width: 16)
            VStack(alignment: .leading, spacing: 2) {
                Text(waiting.label)
                    .font(.subheadline)
                    .foregroundStyle(.dim)
                    .lineLimit(1)
                Text(note)
                    .font(.caption)
                    .foregroundStyle(waiting.failed == nil ? Color.dimmer : Color.bad)
                    .lineLimit(2)
            }
            Spacer(minLength: 8)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 7)
    }

    private var note: String {
        if waiting.started { return "Starting…" }
        if let failed = waiting.failed { return "Couldn't start: \(failed)" }
        if let rule = waiting.repeat {
            var parts = [rule.describe(serverOffset: serverOffset)]
            if let at = waiting.at { parts.append("next \(startsAt(at))") }
            if waiting.runs > 0 { parts.append("run \(waiting.runs) time\(waiting.runs == 1 ? "" : "s")") }
            return parts.joined(separator: " · ")
        }
        if let at = waiting.at {
            return "Starts \(at.formatted(.relative(presentation: .named))), \(startsAt(at))"
        }
        if place == 1 { return "Next, when fewer than \(limit) are running" }
        return "Queued, \(place.map { "\($0)" } ?? "?") in line"
    }
}

/// What a session's badge says: the agent's state when there is one,
/// in the words the badge already colours.
func agentStatus(_ session: Session, _ report: AgentReport?) -> String {
    switch report?.state ?? session.state {
    case "waiting": "needs_input"
    case "running": "working"
    case let other: other
    }
}

/// What the server list keeps up to date while it is shown: the time a snooze
/// runs out, what this phone kept for itself before the server kept it, and
/// which folders and groups are folded here. Apart from the list's own long
/// chain of modifiers, which the compiler cannot type-check in reasonable time
/// with these in it.
private struct Keeping: ViewModifier {
    let server: Server
    @Binding var now: Date
    let foldedGroups: Set<String>
    let folded: Set<String>
    let foldedKey: String

    func body(content: Content) -> some View {
        content
            // A snooze runs out while nobody touches the list, so the list is
            // placed again when the soonest one does.
            .task(id: Triage.nextWake(of: server.sessions, after: now)) {
                guard let wake = Triage.nextWake(of: server.sessions, after: now) else { return }
                try? await Task.sleep(for: .seconds(max(1, wake.timeIntervalSinceNow)))
                if !Task.isCancelled { now = Date() }
            }
            // What this phone kept for itself before the server kept it, moved
            // over once the server's lists are in.
            .task(id: server.state) { await LocalTriageMigration.run(on: server) }
            .onChange(of: foldedGroups) { _, ids in FoldedGroups().write(ids, server: server.id) }
            .onChange(of: folded) { _, names in
                UserDefaults.standard.set(names.sorted(), forKey: foldedKey)
            }
    }
}
