import HuraKit
import SwiftUI

/// The worktree's git: the branch and where it stands against its upstream,
/// what is staged and what isn't, a commit, the remote, and the review being
/// written. Every change answers with git's own words and the status re-read,
/// since the agent is editing while this runs.
struct GitPane: View {
    let server: Server
    let name: String
    @State private var answer: GitAnswer?
    @State private var comments: [Comment] = []
    @State private var error: String?
    @State private var failed: String?
    @State private var running: String?
    @State private var message = ""
    @State private var discarding: String?

    var body: some View {
        Loaded(value: answer, error: error, canvas: false) { answer in
            List {
                Group {
                    header(answer)
                    let s = answer.status
                    if s.staged.isEmpty && s.unstaged.isEmpty {
                        Section {
                            Label("Nothing to commit", glyph: .passing).foregroundStyle(Color.ok)
                        }
                    } else {
                        Section {
                            TextField("Commit message", text: $message, axis: .vertical)
                                .lineLimit(1...5)
                            Button {
                                run("commit", [.commit(message)])
                            } label: {
                                Label(s.staged.isEmpty ? "Stage something first" : "Commit \(s.staged.count)",
                                      glyph: .commit)
                            }
                            .disabled(running != nil || s.staged.isEmpty
                                || message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                        changes("Staged", s.staged, against: .staged, verb: "Unstage") { .unstage($0) }
                        changes("Changes", s.unstaged, against: .worktree, verb: "Stage") { .stage($0) }
                    }
                    review
                }
                .listRowBackground(Color.cardTint)
            }
            .listStyle(.insetGrouped)
            // On the dock's canvas (`DockView`), not the system's background.
            .scrollContentBackground(.hidden)
        }
        .refreshable { await load() }
        .task { await load() }
        .failure($failed)
    }

    @ViewBuilder
    private func header(_ answer: GitAnswer) -> some View {
        let s = answer.status
        Section {
            HStack {
                Label(s.branch, glyph: .branch).font(.body)
                Spacer()
                if running != nil { Sprout().foregroundStyle(Color.dim) }
            }
            if let up = s.upstream {
                HStack(spacing: 10) {
                    Text("→ \(up)").font(.caption).foregroundStyle(.secondary)
                    if s.ahead > 0 { Text("\(s.ahead) ahead").font(.caption).foregroundStyle(Color.accentColor) }
                    if s.behind > 0 { Text("\(s.behind) behind").font(.caption).foregroundStyle(Color.warn) }
                    if s.ahead == 0 && s.behind == 0 { Text("in sync").font(.caption).foregroundStyle(.secondary) }
                }
            } else {
                Text("Not on the remote yet").font(.caption).foregroundStyle(.secondary)
            }
            HStack {
                // The desktop's glyphs: a cloud for the two that only talk to
                // the remote, an arrow at a line for the two that move commits.
                remote("Fetch", .fetch, .fetch)
                remote("Pull", .pull, .pull)
                if s.upstream == nil {
                    remote("Publish", .publish, .push)
                } else {
                    remote("Push", .push, .push)
                }
            }
            .buttonStyle(.bordered)
            .font(.callout)
            let said = answer.said.trimmingCharacters(in: .whitespacesAndNewlines)
            if !said.isEmpty {
                Text(said).font(.caption.monospaced()).foregroundStyle(.secondary).textSelection(.enabled)
            }
        }
    }

    private func remote(_ title: String, _ icon: Glyph, _ op: GitOp) -> some View {
        Button {
            run(title, [op])
        } label: {
            // Icon over title so a third of a phone's width fits "Publish" on
            // one line, and all three buttons come out the same height.
            VStack(spacing: 4) {
                Image(glyph: icon).imageScale(.medium).frame(height: 20)
                Text(title).lineLimit(1).minimumScaleFactor(0.8)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 2)
        }
        .disabled(running != nil)
    }

    @ViewBuilder
    private func changes(_ title: String, _ files: [ChangedFile], against: Against, verb: String,
                         op: @escaping (String) -> GitOp) -> some View {
        if !files.isEmpty {
            Section {
                ForEach(files, id: \.self) { f in
                    // All of them in one scroll, as a pull request's, at this one.
                    NavigationLink {
                        SessionChangesView(server: server, name: name, title: title, files: files, against: against,
                                           at: f.path)
                    } label: {
                        ChangeRow(file: f)
                    }
                    .swipeActions(edge: .trailing) {
                        Button(verb, systemImage: verb == "Stage" ? "plus" : "minus") { run(verb, [op(f.path)]) }
                            .tint(verb == "Stage" ? Color.ok : Color.warn)
                        if against == .worktree {
                            // Tinted, not destructive: the dialog asks first.
                            Button("Discard", systemImage: "arrow.uturn.backward") { discarding = f.path }.tint(Color.bad)
                        }
                    }
                    .contextMenu {
                        Button(verb, systemImage: verb == "Stage" ? "plus" : "minus") { run(verb, [op(f.path)]) }
                        NavigationLink {
                            FileDiffView(server: server, name: name, path: f.path, against: .base)
                                .toolbar(.hidden, for: .tabBar)
                        } label: {
                            Label("Diff Against Base", glyph: .diff)
                        }
                        Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = f.path }
                        if against == .worktree {
                            Button("Discard Changes…", systemImage: "arrow.uturn.backward", role: .destructive) {
                                discarding = f.path
                            }
                        }
                    }
                    // On the row, not the list, so it opens over the file it
                    // is about.
                    .confirmationDialog("Throw away your changes?", isPresented: Binding(
                        get: { against == .worktree && discarding == f.path },
                        set: { if !$0 { discarding = nil } }
                    ), titleVisibility: .visible) {
                        Button("Discard Changes", role: .destructive) {
                            discarding = nil
                            run("discard", [.discard(f.path)])
                        }
                    } message: {
                        Text("\(f.path) goes back to what it was, and the agent may be part-way through writing it.")
                    }
                }
            } header: {
                HStack {
                    Text("\(title) · \(files.count)")
                    Spacer()
                    Button("\(verb) All") { run(verb, files.map { op($0.path) }) }
                        .font(.caption)
                        .textCase(nil)
                        .disabled(running != nil)
                }
            }
        }
    }

    @ViewBuilder
    private var review: some View {
        if !comments.isEmpty {
            Section {
                ForEach(comments) { c in
                    VStack(alignment: .leading, spacing: 3) {
                        Text("\(c.file):\(c.line)").font(.caption.monospaced()).foregroundStyle(.secondary)
                        Text(c.body).font(.callout)
                    }
                    .swipeActions {
                        Button("Remove", systemImage: "trash", role: .destructive) {
                            act { comments = try await server.api.uncomment(name, id: c.id) }
                        }
                    }
                }
                Button {
                    act {
                        _ = try await server.api.sendComments(name)
                        comments = try await server.api.comments(name)
                    }
                } label: {
                    Label("Send Review to the Agent", glyph: .sendReview)
                }
            } header: {
                Text("Review · \(comments.count)")
            } footer: {
                Text("Sent as one message, and then forgotten. Add remarks by tapping a line in a diff.")
            }
        }
    }

    private func load() async {
        do {
            async let c = server.api.comments(name)
            answer = try await server.api.gitStatus(name)
            comments = (try? await c) ?? comments
            error = nil
        } catch {
            self.error = error.userMessage
        }
    }

    private func run(_ what: String, _ ops: [GitOp]) {
        running = what
        Task {
            defer { running = nil }
            do {
                for op in ops { answer = try await server.api.git(name, op) }
                if ops.contains(where: { if case .commit = $0 { true } else { false } }) { message = "" }
            } catch {
                failed = error.userMessage
                await load()
            }
        }
    }

    private func act(_ work: @escaping () async throws -> Void) {
        Task {
            do { try await work() } catch { failed = error.userMessage }
        }
    }
}

struct ChangeRow: View {
    let file: ChangedFile
    /// The folder under the name; not in a tree, which says it above.
    var showsFolder = true

    var body: some View {
        HStack(spacing: 10) {
            Text(mark)
                .font(.caption.monospaced().weight(.bold))
                .foregroundStyle(color)
                .frame(width: 16)
            VStack(alignment: .leading, spacing: 1) {
                Text((file.path as NSString).lastPathComponent).font(.callout)
                let dir = (file.path as NSString).deletingLastPathComponent
                if showsFolder, !dir.isEmpty {
                    Text(dir).font(.caption2.monospaced()).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
                }
            }
        }
    }

    private var mark: String {
        switch file.change {
        case "added": "A"
        case "modified": "M"
        case "deleted": "D"
        case "renamed": "R"
        case "untracked": "U"
        case "conflicted": "!"
        default: "?"
        }
    }

    private var color: Color {
        switch file.change {
        case "added", "untracked": Color.ok
        case "deleted", "conflicted": Color.bad
        case "renamed": Color.accentColor
        default: Color.warn
        }
    }
}

/// One file's diff in one column, with the review's remarks on it. Tap a line
/// of the new side to remark on it, as clicking one does on the desktop.
struct FileDiffView: View {
    let server: Server
    let name: String
    let path: String
    @State var against: Against
    @State private var diff: FileDiff?
    @State private var model: DiffModel?
    @State private var comments: [Comment] = []
    @State private var error: String?
    @State private var failed: String?
    @State private var writing: Remarking?
    @State private var jump: String?
    /// Counts loads, so each one starts with nothing unfolded.
    @State private var loads = 0
    @AppStorage("diff.wrap") private var wrap = false
    @AppStorage(DiffModel.hideWhitespaceKey) private var hideWhitespace = true

    init(server: Server, name: String, path: String, against: Against) {
        self.server = server
        self.name = name
        self.path = path
        _against = State(initialValue: against)
    }

    private var mine: [Comment] { comments.filter { $0.file == path } }
    /// Folded shut from its header, as among the rest of the files.
    @State private var shut = false

    var body: some View {
        Loaded(value: diff, error: error, canvas: false) { diff in
            if diff.binary {
                ContentUnavailableView("Binary file", image: Glyph.binary.name,
                                       description: Text("There's no diff to show."))
            } else if let model {
                VStack(spacing: 0) {
                    // The header it has among the rest (`SessionChangesView`).
                    DiffFileHeader(path: path, shut: shut, additions: model.added, deletions: model.removed) {
                        shut.toggle()
                    } extras: {
                        EmptyView()
                    } actions: {
                        Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = path }
                    }
                    if shut {
                        Spacer()
                    } else {
                        DiffLines(model: model, jump: $jump, tap: { line in
                            if line.new != nil { writing = Remarking(path: path, line: line) }
                        }) { line, layout in
                            SessionRemarks(line: line, layout: layout, remarks: mine, wrap: wrap) { c in
                                Task {
                                    do { comments = try await server.api.uncomment(name, id: c.id) } catch {
                                        failed = error.userMessage
                                    }
                                }
                            }
                        }
                        .id(loads)
                    }
                }
            }
        }
        .groveCanvas()
        .navigationTitle((path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            DiffTitle(title: (path as NSString).lastPathComponent,
                      under: diff.map { "\($0.originalLabel) → \($0.modifiedLabel)" })
            ToolbarItemGroup(placement: .primaryAction) {
                if (model?.changes.count ?? 0) > 1 {
                    Button("Previous Change", systemImage: "chevron.up") { jump = model?.step(-1, from: jump) }
                    Button("Next Change", systemImage: "chevron.down") { jump = model?.step(1, from: jump) }
                }
                Menu {
                    DiffStyleMenu()
                    Picker("Compare", selection: $against) {
                        Text("Staged against HEAD").tag(Against.staged)
                        Text("Working copy against the index").tag(Against.worktree)
                        Text("Against the base branch").tag(Against.base)
                    }
                } label: {
                    Label("View", systemImage: "gearshape")
                }
            }
        }
        .sheet(item: $writing) { r in
            RemarkSheet(path: r.path, line: r.line) { body in await add(body, on: r.line) }
        }
        .task(id: against) { await load() }
        // The same two sides, compared again: there is nothing to fetch.
        .onChange(of: hideWhitespace) {
            guard let diff else { return }
            model = DiffModel(original: diff.original, modified: diff.modified, hideWhitespace: hideWhitespace,
                              syntax: model?.syntax)
            loads += 1
            jump = nil
        }
        .failure($failed)
    }

    private func load() async {
        do {
            async let c = server.api.comments(name)
            let d = try await server.api.gitDiff(name, path: path, against: against)
            let made = DiffModel(original: d.original, modified: d.modified, hideWhitespace: hideWhitespace)
            model = made
            loads += 1
            jump = nil
            diff = d
            comments = (try? await c) ?? comments
            error = nil
            model?.syntax = await DiffSyntax.of(original: d.original, modified: d.modified, path: path)
        } catch {
            self.error = error.userMessage
        }
    }

    private func add(_ body: String, on line: UnifiedDiff.Line) async -> Bool {
        do {
            comments = try await server.api.comment(name, NewComment(file: path, line: line.new ?? 0,
                                                                     excerpt: line.text, body: body))
            return true
        } catch {
            failed = error.userMessage
            return false
        }
    }
}
