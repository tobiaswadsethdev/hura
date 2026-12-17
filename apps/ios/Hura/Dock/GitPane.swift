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
    /// A review of the session's own work, by a second agent.
    @State private var drafts = DraftsStore()

    var body: some View {
        Loaded(value: answer, error: error) { answer in
            List {
                header(answer)
                // Over the lists, and whether or not anything is uncommitted:
                // what is reviewed is the branch, commits and all.
                OwnReviewSection(server: server, name: name, store: drafts)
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
            .listStyle(.insetGrouped)
        }
        .refreshable { await load() }
        .task { await load() }
        .task {
            drafts.own = true
            drafts.attach((server: server, name: name))
            await drafts.poll()
        }
        .confirmationDialog("Throw away your changes?", isPresented: .constant(discarding != nil),
                            titleVisibility: .visible, presenting: discarding) { path in
            Button("Discard Changes", role: .destructive) {
                discarding = nil
                run("discard", [.discard(path)])
            }
            Button("Cancel", role: .cancel) { discarding = nil }
        } message: { path in
            Text("\(path) goes back to what it was, and the agent may be part-way through writing it.")
        }
        .failure($failed)
    }

    @ViewBuilder
    private func header(_ answer: GitAnswer) -> some View {
        let s = answer.status
        Section {
            HStack {
                Label(s.branch, glyph: .branch).font(.body)
                Spacer()
                if running != nil { Spinner().foregroundStyle(Color.dim) }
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
                    NavigationLink {
                        FileDiffView(server: server, name: name, path: f.path, against: against, drafts: drafts)
                            .toolbar(.hidden, for: .tabBar)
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
                            FileDiffView(server: server, name: name, path: f.path, against: .base, drafts: drafts)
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
/// of the new side to remark on it, as clicking one does on the desktop. The
/// reviewer's open drafts on the file are under their lines too, and `reveal`
/// is a line to show, from one of them.
struct FileDiffView: View {
    let server: Server
    let name: String
    let path: String
    var drafts: DraftsStore?
    var reveal: Int?
    @State var against: Against
    @State private var diff: FileDiff?
    @State private var model: DiffModel?
    @State private var comments: [Comment] = []
    @State private var error: String?
    @State private var failed: String?
    @State private var writing: UnifiedDiff.Line?
    @State private var draft = ""
    @State private var jump: String?
    /// Counts loads, so each one starts with nothing unfolded.
    @State private var loads = 0
    @AppStorage("diff.wrap") private var wrap = false
    @AppStorage(DiffModel.hideWhitespaceKey) private var hideWhitespace = true
    @FocusState private var typing: Bool

    init(server: Server, name: String, path: String, against: Against, drafts: DraftsStore? = nil, reveal: Int? = nil) {
        self.server = server
        self.name = name
        self.path = path
        self.drafts = drafts
        self.reveal = reveal
        _against = State(initialValue: against)
    }

    /// The reviewer's drafts on this file still open: a fixed one, or one
    /// thrown away, is counted in Git and would only be in the way here.
    private var open: [ReviewDraft] {
        guard let drafts, drafts.review?.local != nil else { return [] }
        return drafts.drafts(on: path).filter { $0.side == "new" && $0.state == "draft" && $0.resolved == nil }
    }

    private var mine: [Comment] { comments.filter { $0.file == path } }

    var body: some View {
        Loaded(value: diff, error: error) { diff in
            if diff.binary {
                ContentUnavailableView("Binary file", image: Glyph.binary.name,
                                       description: Text("There's no diff to show."))
            } else if let model {
                VStack(spacing: 0) {
                    Text("\(diff.originalLabel) → \(diff.modifiedLabel)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity)
                        .padding(6)
                        .background(.bar)
                    DiffLines(model: model, jump: $jump, tap: { line in
                        guard line.new != nil else { return }
                        draft = ""
                        writing = line
                    }) { line, layout in
                        remarks(line, layout)
                    }
                    .id(loads)
                }
            }
        }
        .navigationTitle((path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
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
                    Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = path }
                } label: {
                    Label("Compare", glyph: .diff)
                }
            }
        }
        .sheet(item: $writing) { line in
            NavigationStack {
                Form {
                    Section {
                        Text(line.text).font(.caption.monospaced())
                    } header: {
                        Text("\(path):\(line.new ?? 0)")
                    }
                    Section {
                        TextField("Your remark", text: $draft, axis: .vertical)
                            .lineLimit(3...10)
                            .focused($typing)
                            .onAppear { typing = true }
                    } footer: {
                        Text("Kept with the review until you send it to the agent from Git.")
                    }
                }
                .navigationTitle("Comment")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel") { writing = nil } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Add") { add(line) }
                            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
            .presentationDetents([.medium])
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

    @ViewBuilder
    private func remarks(_ line: UnifiedDiff.Line, _ layout: DiffLayout) -> some View {
        let remarks = line.kind != .removed ? mine.filter { $0.line == line.new } : []
        if let drafts, line.kind != .removed {
            ForEach(open.filter { ($0.endLine ?? $0.line) == line.new }) { d in
                DraftRemark(draft: d, store: drafts, wide: wrap)
                    .padding(.leading, layout.indent)
                    .padding(.trailing, 8)
                    .padding(.vertical, 2)
            }
        }
        ForEach(remarks) { c in
            HStack(alignment: .top, spacing: 6) {
                Image(glyph: .reviewComment).foregroundStyle(Color.accentColor)
                // A width of its own when the diff scrolls sideways: there is
                // no edge for the text to wrap at.
                Text(c.body)
                    .font(.caption)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: wrap ? .infinity : 240, alignment: .leading)
                Button {
                    Task {
                        do { comments = try await server.api.uncomment(name, id: c.id) } catch { failed = error.userMessage }
                    }
                } label: {
                    Image(systemName: "xmark.circle").foregroundStyle(.secondary)
                }
                .accessibilityLabel("Remove the comment on line \(c.line)")
            }
            .padding(6)
            .background(Color.accentColor.opacity(0.12), in: RoundedRectangle(cornerRadius: 6))
            .padding(.leading, layout.indent)
            .padding(.trailing, 8)
            .padding(.vertical, 2)
        }
    }

    private func load() async {
        do {
            async let c = server.api.comments(name)
            let d = try await server.api.gitDiff(name, path: path, against: against)
            let made = DiffModel(original: d.original, modified: d.modified, hideWhitespace: hideWhitespace)
            model = made
            loads += 1
            // The line a draft is on, the first time; DiffLines opens a fold
            // that hides it.
            jump = loads == 1 ? reveal.flatMap { n in made.all.first { $0.new == n && $0.kind != .removed }?.id } : nil
            diff = d
            comments = (try? await c) ?? comments
            error = nil
            model?.syntax = await DiffSyntax.of(original: d.original, modified: d.modified, path: path)
        } catch {
            self.error = error.userMessage
        }
    }

    private func add(_ line: UnifiedDiff.Line) {
        let body = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            do {
                comments = try await server.api.comment(name, NewComment(file: path, line: line.new ?? 0,
                                                                         excerpt: line.text, body: body))
                writing = nil
            } catch {
                failed = error.userMessage
            }
        }
    }
}
