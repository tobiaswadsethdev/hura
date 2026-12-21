import HuraKit
import SwiftUI

/// A session's changed files, one after another in one scroll, as a pull
/// request's are (`DiffFilesScroll`): what Git's Staged or Changes holds,
/// opened at the file tapped. A tap on a line of the new side remarks on it,
/// for the review sent to the agent from Git, and the remarks are under the
/// lines they are on.
struct SessionChangesView: View {
    let server: Server
    let name: String
    /// What the files are listed under in Git: Staged or Changes.
    let title: String
    let files: [ChangedFile]
    @State var against: Against
    @State private var collapsed: Set<String> = []
    @State private var jump: String?
    @State private var choosing = false
    @State private var opened: ChangedFile?
    @State private var comments: [Comment] = []
    @State private var writing: Remarking?
    @State private var failed: String?
    /// Each file's two sides, for as long as this is open: the working copy
    /// changes under it, so they are read again when it is opened again.
    @State private var sides = DiffSides()
    /// Counts refreshes, which read every file again.
    @State private var reload = 0
    /// How many lines each file adds and removes, once read.
    @State private var counts: [String: (Int, Int)] = [:]
    @AppStorage(DiffModel.hideWhitespaceKey) private var hideWhitespace = true
    @AppStorage("diff.wrap") private var wrap = false

    init(server: Server, name: String, title: String, files: [ChangedFile], against: Against, at path: String?) {
        self.server = server
        self.name = name
        self.title = title
        self.files = files
        _against = State(initialValue: against)
        _jump = State(initialValue: path)
    }

    var body: some View {
        DiffFilesScroll(paths: files.map(\.path), collapsed: $collapsed, jump: $jump) { path in
            header(path)
        } content: { path, width in
            DiffFileSection(
                key: "\(against.rawValue)\n\(path)", path: path, sides: sides, width: width,
                hideWhitespace: hideWhitespace, reload: reload,
                load: { try await server.api.gitDiff(name, path: path, against: against) },
                tap: { line in if line.new != nil { writing = Remarking(path: path, line: line) } },
                counted: { counts[path] = ($0, $1) }
            ) { line, layout in
                SessionRemarks(line: line, layout: layout, remarks: comments.filter { $0.file == path }, wrap: wrap) {
                    remove($0)
                }
            }
        }
        // A pull request's changes' look: Grove's canvas, each file's lines
        // sunken into it.
        .groveCanvas()
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 1) {
                    Text(title).font(.headline).foregroundStyle(.ink)
                    Text(files.count == 1 ? "1 file" : "\(files.count) files").font(.caption).foregroundStyle(.dim)
                }
            }
            ToolbarItemGroup(placement: .primaryAction) {
                Button("Files", glyph: .files) { choosing = true }
                Menu {
                    DiffStyleMenu()
                    Toggle("Hide Whitespace Changes", isOn: $hideWhitespace)
                    Picker("Compare", selection: $against) {
                        Text("Staged against HEAD").tag(Against.staged)
                        Text("Working copy against the index").tag(Against.worktree)
                        Text("Against the base branch").tag(Against.base)
                    }
                    Section {
                        Button(collapsed.isEmpty ? "Collapse All" : "Expand All",
                               systemImage: collapsed.isEmpty ? "rectangle.compress.vertical" : "rectangle.expand.vertical") {
                            collapsed = collapsed.isEmpty ? Set(files.map(\.path)) : []
                        }
                    }
                } label: {
                    Label("View", systemImage: "gearshape")
                }
            }
        }
        .refreshable {
            sides.forget()
            counts = [:]
            reload += 1
            await loadComments()
        }
        .navigationDestination(item: $opened) { f in
            FileDiffView(server: server, name: name, path: f.path, against: against)
        }
        .sheet(isPresented: $choosing) {
            ChangedFileList(files: files.map { f in
                PullFile(path: f.path, change: f.change, additions: counts[f.path]?.0, deletions: counts[f.path]?.1)
            }, count: files.count) { path in
                choosing = false
                jump = path
            }
        }
        .sheet(item: $writing) { r in
            RemarkSheet(path: r.path, line: r.line) { body in await add(body, on: r) }
        }
        .task { await loadComments() }
        .failure($failed)
    }

    private func header(_ path: String) -> some View {
        let shut = collapsed.contains(path)
        let mine = comments.filter { $0.file == path }.count
        return DiffFileHeader(path: path, shut: shut, additions: counts[path]?.0, deletions: counts[path]?.1) {
            if shut { collapsed.remove(path) } else { collapsed.insert(path) }
        } extras: {
            if mine > 0 {
                Label("\(mine)", glyph: .reviewComment)
                    .labelStyle(.titleAndIcon)
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(Color.accentColor)
                    .accessibilityLabel(mine == 1 ? "1 remark" : "\(mine) remarks")
            }
        } actions: {
            if let f = files.first(where: { $0.path == path }) {
                Button("Open File", glyph: .diff) { opened = f }
            }
            Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = path }
        }
    }

    private func loadComments() async {
        if let c = try? await server.api.comments(name) { comments = c }
    }

    private func add(_ body: String, on r: Remarking) async -> Bool {
        do {
            comments = try await server.api.comment(name, NewComment(file: r.path, line: r.line.new ?? 0,
                                                                    excerpt: r.line.text, body: body))
            return true
        } catch {
            failed = error.userMessage
            return false
        }
    }

    private func remove(_ c: Comment) {
        Task {
            do { comments = try await server.api.uncomment(name, id: c.id) } catch { failed = error.userMessage }
        }
    }
}

/// A line of a session's file being remarked on.
struct Remarking: Identifiable {
    let path: String
    let line: UnifiedDiff.Line
    var id: String { path + "\n" + line.id }
}

/// The review's remarks on a line, under it, each with a way to take it back.
struct SessionRemarks: View {
    let line: UnifiedDiff.Line
    let layout: DiffLayout
    /// The file's remarks: those on this line are drawn.
    let remarks: [Comment]
    let wrap: Bool
    let remove: (Comment) -> Void

    var body: some View {
        let here = line.kind != .removed ? remarks.filter { $0.line == line.new } : []
        ForEach(here) { c in
            HStack(alignment: .top, spacing: 6) {
                Image(glyph: .reviewComment).foregroundStyle(Color.accentColor)
                // A width of its own when the diff scrolls sideways: there is
                // no edge for the text to wrap at.
                Text(c.body)
                    .font(.caption)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: wrap ? .infinity : 240, alignment: .leading)
                Button { remove(c) } label: {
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
}

/// Writing a remark on a line, for the review. `add` says whether it was
/// kept, and the sheet closes when it was.
struct RemarkSheet: View {
    let path: String
    let line: UnifiedDiff.Line
    let add: (String) async -> Bool
    @Environment(\.dismiss) private var dismiss
    @State private var draft = ""
    @FocusState private var typing: Bool

    var body: some View {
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
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add") {
                        let body = draft.trimmingCharacters(in: .whitespacesAndNewlines)
                        Task { if await add(body) { dismiss() } }
                    }
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .presentationDetents([.medium])
    }
}
