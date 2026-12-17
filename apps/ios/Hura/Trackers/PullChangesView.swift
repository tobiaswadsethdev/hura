import HuraKit
import SwiftUI

/// Every file a pull request changes, one after another in one scroll, as
/// GitHub's app shows them: each under a header that stays at the top while
/// its diff is read, and folds the file shut when tapped. A tap on a line
/// starts a thread there, as on a file's own screen; the threads and the
/// review's drafts are under the lines they are on. The review is finished
/// from the button over the diffs.
///
/// Narrowed to one commit, as GitHub's commit picker does, it shows what
/// that commit changes; threads, drafts and commenting on a line are the
/// whole pull request's, so they stay with All Commits.
struct PullChangesView: View {
    let tracker: StoredTracker
    let pull: PullRequestSummary
    let store: PullStore
    /// The commit the files are narrowed to; `nil` for all of them.
    @State var commit: PullCommit? = nil
    /// Each commit's files, by its hash, once read.
    @State private var commitFiles: [String: PullFiles] = [:]
    @Environment(DraftsStore.self) private var drafts: DraftsStore?
    @State private var error: String?
    /// The files folded shut, by path.
    @State private var collapsed: Set<String> = []
    @State private var choosing = false
    /// A file to bring to the top, chosen from the list of them.
    @State private var jump: String?
    @State private var opened: PullFile?
    @State private var commenting: LineTarget?
    /// The file whose threads are listed in full.
    @State private var listing: PullFile?
    @State private var writing = PullWriting()
    /// The threads' sheet's own: its replies are presented from it.
    @State private var listed = PullWriting()
    @State private var voting = false
    @State private var failed: String?
    @AppStorage(DiffModel.hideWhitespaceKey) private var hideWhitespace = true

    /// The files on screen: the whole pull request's, or the commit's.
    private var shown: PullFiles? { commit.map { commitFiles[$0.sha] } ?? store.files }

    var body: some View {
        Group {
            if let files = shown {
                GeometryReader { box in
                    ScrollViewReader { reader in
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                                ForEach(files.files) { f in
                                    Section {
                                        if !collapsed.contains(f.path) {
                                            PullFileChanges(tracker: tracker, files: files, file: f, store: store,
                                                            width: box.size.width, hideWhitespace: hideWhitespace,
                                                            whole: commit == nil,
                                                            comment: { if commit == nil { commenting = LineTarget(file: f, line: $0) } },
                                                            open: { listing = f })
                                        }
                                    } header: {
                                        header(f).id(f.path)
                                    }
                                }
                                if files.truncated {
                                    Text("Only the first files are listed.")
                                        .font(.caption)
                                        .foregroundStyle(.dim)
                                        .padding()
                                }
                            }
                            // Room to read the last lines past the button.
                            .padding(.bottom, 80)
                        }
                        .onChange(of: jump) { _, path in
                            guard let path else { return }
                            collapsed.remove(path)
                            withAnimation { reader.scrollTo(path, anchor: .top) }
                            jump = nil
                        }
                    }
                }
            } else if let error {
                ContentUnavailableView("Couldn't read its files", image: Glyph.diff.name, description: Text(error))
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(Color.canvas.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 1) {
                    Text("Files Changed").font(.headline).foregroundStyle(.ink)
                    if let commit {
                        Text(commit.sha.prefix(7)).font(.caption.monospaced()).foregroundStyle(.dim)
                    } else if let d = store.detail, let a = d.additions, let r = d.deletions {
                        (Text("+\(a)").foregroundStyle(Color.ok) + Text(" −\(r)").foregroundStyle(Color.bad))
                            .font(.caption.monospacedDigit())
                    } else if let n = store.fileCount {
                        Text(n == 1 ? "1 file" : "\(n) files").font(.caption).foregroundStyle(.dim)
                    }
                }
            }
            ToolbarItemGroup(placement: .primaryAction) {
                if let commits = store.commits, commits.count > 1 { commitMenu(commits) }
                Button("Files", glyph: .files) { choosing = true }
                    .disabled(shown == nil)
                Menu {
                    DiffStyleMenu()
                    Toggle("Hide Whitespace Changes", isOn: $hideWhitespace)
                    Section {
                        Button(collapsed.isEmpty ? "Collapse All" : "Expand All",
                               systemImage: collapsed.isEmpty ? "rectangle.compress.vertical" : "rectangle.expand.vertical") {
                            collapsed = collapsed.isEmpty ? Set(shown?.files.map(\.path) ?? []) : []
                        }
                    }
                } label: {
                    Label("View", systemImage: "gearshape")
                }
            }
        }
        // Floating on its own, as the comment button over the conversation
        // is: a bar's scroll edge dimmed the screen's whole width under it.
        .overlay(alignment: .bottomTrailing) {
            if let d = store.detail, !d.offers.isEmpty {
                Button { voting = true } label: {
                    Label("Finish Review", glyph: .reviewComment)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(.ink)
                        .padding(.horizontal, 18)
                        .padding(.vertical, 12)
                        .glass(interactive: true)
                }
                .buttonStyle(.plain)
                .disabled(store.busy != nil)
                .padding(.horizontal)
                .padding(.bottom, 6)
            }
        }
        .navigationDestination(item: $opened) { f in
            if let files = store.files {
                PullFileDiffView(tracker: tracker, pull: pull, store: store, files: files, file: f)
            }
        }
        .sheet(isPresented: $choosing) {
            if let files = shown {
                PullFileList(files: files, count: commit == nil ? store.fileCount : files.files.count) { path in
                    choosing = false
                    jump = path
                }
            }
        }
        .sheet(item: $commenting) { target in
            LineCommentSheet(target: target, drafts: drafts) { body in
                writing.comment(body, on: target, store: store)
            } keep: { body in
                if let drafts { keepDraft(body, on: target, in: drafts) }
            }
        }
        .sheet(item: $listing) { f in
            PullThreadsSheet(file: f, store: store, writing: listed)
        }
        .sheet(isPresented: $voting) {
            if let d = store.detail {
                VoteSheet(offers: d.offers, mine: d.myVote) { verdict, body in
                    Task {
                        do {
                            try await store.act("vote") {
                                try await TrackerCore.pullVote($0, repo: $1.repo, id: $1.id, verdict: verdict, body: body)
                            }
                        } catch {
                            failed = error.userMessage
                        }
                    }
                }
            }
        }
        .pullWriting(writing, store: store)
        .failure($failed)
        .task(id: commit?.sha) {
            error = nil
            if let commit {
                if commitFiles[commit.sha] != nil { return }
                do {
                    commitFiles[commit.sha] = try await TrackerCore.pullCommitFiles(tracker, repo: pull.repo, id: pull.id,
                                                                                    from: commit.sha, to: commit.sha)
                } catch {
                    self.error = error.userMessage
                }
                return
            }
            if store.files != nil { return }
            do { store.files = try await TrackerCore.pullFiles(tracker, repo: pull.repo, id: pull.id) } catch {
                self.error = error.userMessage
            }
        }
    }

    /// All Commits or one of them, as GitHub's commit picker has it, with
    /// the one before and after a step away.
    private func commitMenu(_ commits: [PullCommit]) -> some View {
        let at = commit.flatMap { c in commits.firstIndex { $0.sha == c.sha } }
        return Menu {
            if let at {
                Section {
                    Button("Previous Commit", systemImage: "chevron.up") { commit = commits[at - 1] }
                        .disabled(at == 0)
                    Button("Next Commit", systemImage: "chevron.down") { commit = commits[at + 1] }
                        .disabled(at == commits.count - 1)
                }
            }
            Picker("Commits", selection: $commit) {
                Text("All Commits").tag(PullCommit?.none)
                ForEach(commits) { c in
                    Text(c.title).tag(Optional(c))
                }
            }
        } label: {
            Label("Commits", glyph: .commit)
        }
    }

    /// A file's header: folds it, says how much it changes and how many
    /// threads are on it, and has the rest in its menu.
    private func header(_ f: PullFile) -> some View {
        let shut = collapsed.contains(f.path)
        let threads = commit == nil ? store.threads(on: f.path) : []
        let open = threads.filter { !$0.resolved }.count
        return HStack(spacing: 10) {
            Image(systemName: "chevron.down")
                .font(.footnote.weight(.semibold))
                .rotationEffect(.degrees(shut ? -90 : 0))
                .foregroundStyle(.dim)
                .frame(width: 16)
            // The new path alone: an old one in front would be cut to "…".
            Text(barePath(f.path))
                .font(.footnote.monospaced())
                .foregroundStyle(.ink)
                .lineLimit(1)
                .truncationMode(.head)
            Spacer(minLength: 4)
            if !threads.isEmpty {
                Button { listing = f } label: {
                    Label("\(open > 0 ? open : threads.count)", glyph: .reviewComment)
                        .labelStyle(.titleAndIcon)
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(open > 0 ? Color.warn : Color.dim)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(threads.count) threads, \(open) open")
            }
            if let a = f.additions, let d = f.deletions {
                (Text("+\(a)").foregroundStyle(Color.ok) + Text(" −\(d)").foregroundStyle(Color.bad))
                    .font(.caption.monospacedDigit())
            }
            Menu {
                if commit == nil { Button("Open File", glyph: .diff) { opened = f } }
                if !threads.isEmpty { Button("Threads", glyph: .reviewComment) { listing = f } }
                Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = barePath(f.path) }
            } label: {
                Image(systemName: "ellipsis")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.dim)
                    .frame(width: 28, height: 28)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("More")
        }
        .padding(.leading, 14)
        .padding(.trailing, 8)
        .padding(.vertical, 8)
        .background(Color.surface)
        .overlay(alignment: .bottom) { Rectangle().fill(Color.line).frame(height: 1) }
        .contentShape(Rectangle())
        .onTapGesture {
            if shut { collapsed.remove(f.path) } else { collapsed.insert(f.path) }
        }
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isHeader)
        .accessibilityValue(shut ? "Collapsed" : "Expanded")
    }
}

/// The two sides of a pull request's files, once read: a file scrolled away
/// from and back to is not read again.
@MainActor enum PullSides {
    static var cache: [String: FileDiff] = [:]

    static func key(_ files: PullFiles, _ file: PullFile) -> String {
        [files.repo, files.base, files.head, file.path].joined(separator: "\n")
    }
}

/// One file's diff among the rest: read when it is first scrolled to, as wide
/// as its longest line and scrolled sideways on its own, or wrapped.
private struct PullFileChanges: View {
    let tracker: StoredTracker
    let files: PullFiles
    let file: PullFile
    let store: PullStore
    /// The screen's width, which a wrapped diff is as wide as.
    let width: CGFloat
    let hideWhitespace: Bool
    /// The whole pull request's files, rather than a commit's: only those
    /// have its threads and drafts at their lines.
    let whole: Bool
    let comment: (UnifiedDiff.Line) -> Void
    /// Its threads, listed in full.
    let open: () -> Void
    @Environment(DraftsStore.self) private var drafts: DraftsStore?
    @State private var sides: FileDiff?
    @State private var model: DiffModel?
    @State private var error: String?
    @State private var unfolded: Set<Int> = []
    @AppStorage("diff.wrap") private var wrap = false
    @AppStorage("diff.fontSize") private var fontSize: Double = 12

    var body: some View {
        Group {
            if let error {
                note(error, color: Color.bad)
            } else if sides?.binary == true {
                note("A binary file: there's no diff to show.")
            } else if let model {
                if model.all.isEmpty {
                    note(file.oldPath != nil ? "Renamed, with nothing in it changed." : "Nothing in it to show.")
                } else {
                    lines(model)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity).padding()
            }
        }
        .background(Color.sunken)
        .task(id: hideWhitespace) { await load() }
    }

    @ViewBuilder
    private func lines(_ model: DiffModel) -> some View {
        let layout = DiffLayout(diff: model.all, size: fontSize, wrap: wrap, viewport: width)
        let rows = VStack(alignment: .leading, spacing: 0) {
            DiffRows(model: model, layout: layout, unfolded: $unfolded, tap: comment) { line, layout in
                if whole {
                    PullRemarks(line: line, layout: layout, path: file.path, threads: store.threads(on: file.path),
                                drafts: drafts, open: open)
                }
            }
        }
        .frame(width: layout.width, alignment: .leading)
        .font(.system(size: fontSize, design: .monospaced))
        // Straight under the header, and a little room under the last line
        // before the next file's.
        .padding(.bottom, 4)
        if wrap {
            rows
        } else {
            ScrollView(.horizontal, showsIndicators: false) { rows }
        }
    }

    private func note(_ text: String, color: Color = .dim) -> some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(color)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
    }

    private func load() async {
        let key = PullSides.key(files, file)
        do {
            let d: FileDiff
            if let seen = sides ?? PullSides.cache[key] {
                d = seen
            } else {
                d = try await TrackerCore.pullFile(tracker, files: files, file: file)
                PullSides.cache[key] = d
            }
            model = DiffModel(original: d.original, modified: d.modified, hideWhitespace: hideWhitespace,
                              syntax: model?.syntax)
            sides = d
            unfolded = []
            if model?.syntax == nil {
                model?.syntax = await DiffSyntax.of(original: d.original, modified: d.modified, path: file.path)
            }
        } catch {
            self.error = error.userMessage
        }
    }
}

/// The files as a tree of their folders, to go to one of them.
private struct PullFileList: View {
    let files: PullFiles
    /// How many files there are: the forge's count where it has one.
    let count: Int?
    let go: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var closed: Set<String> = []

    var body: some View {
        NavigationStack {
            List {
                ForEach(pullFileRows(pullFileTree(files.files), closed: closed)) { row in
                    Group {
                        if let f = row.node.file {
                            Button { go(f.path) } label: {
                                HStack {
                                    ChangeRow(file: ChangedFile(path: f.path, change: f.change), showsFolder: false)
                                    Spacer()
                                    if let a = f.additions, let d = f.deletions {
                                        (Text("+\(a)").foregroundStyle(Color.ok) + Text(" −\(d)").foregroundStyle(Color.bad))
                                            .font(.caption.monospacedDigit())
                                    }
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        } else {
                            folder(row.node)
                        }
                    }
                    .padding(.leading, CGFloat(row.depth) * 14)
                    .listRowBackground(Color.surface)
                }
            }
            .canvasBackground()
            .navigationTitle(count.map { $0 == 1 ? "1 File" : "\($0) Files" } ?? "Files")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func folder(_ node: PullFileNode) -> some View {
        let open = !closed.contains(node.path)
        return Button {
            if open { closed.insert(node.path) } else { closed.remove(node.path) }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.semibold))
                    .rotationEffect(.degrees(open ? 90 : 0))
                    .foregroundStyle(.dim)
                    .frame(width: 16)
                Image(glyph: .folder).foregroundStyle(.dim)
                Text(node.name).font(.callout).foregroundStyle(.ink).lineLimit(1).truncationMode(.head)
                Spacer()
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Folder \(node.name)")
        .accessibilityValue(open ? "Expanded" : "Collapsed")
    }
}

// MARK: What a file's diff shares, on its own screen and among the rest

/// A line of one of a pull request's files, to start a thread on.
struct LineTarget: Identifiable {
    let file: PullFile
    let line: UnifiedDiff.Line
    var id: String { file.path + "\n" + line.id }
}

extension PullWriting {
    /// A thread started on a line. One the pull request removes is only on
    /// the side it was.
    func comment(_ body: String, on target: LineTarget, store: PullStore) {
        let line = target.line
        let on = PullLine(path: target.file.path, line: line.new ?? line.old ?? 0, old: line.new == nil)
        run(store, "line") { t, pull in
            try await TrackerCore.pullLineComment(t, repo: pull.repo, id: pull.id, body: body, on: on)
        }
    }
}

/// The line written about, as a draft of your own in the review.
@MainActor func keepDraft(_ body: String, on target: LineTarget, in drafts: DraftsStore) {
    let line = target.line
    Task {
        await drafts.change(.add(path: barePath(target.file.path), line: line.new ?? line.old ?? 0,
                                 side: line.new == nil ? "old" : "new", body: body))
    }
}

/// Writing about a line: a thread on it for everybody, or, beside a review
/// session, a draft kept with the review's.
struct LineCommentSheet: View {
    let target: LineTarget
    let drafts: DraftsStore?
    let send: (String) -> Void
    let keep: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var draft = ""
    @FocusState private var typing: Bool

    private var empty: Bool { draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        let line = target.line
        NavigationStack {
            Form {
                Section {
                    Text(line.text).font(.caption.monospaced())
                } header: {
                    Text("\(barePath(target.file.path)):\(line.new ?? line.old ?? 0)\(line.new == nil ? " (as it was)" : "")")
                }
                Section {
                    TextField("Comment (Markdown)", text: $draft, axis: .vertical)
                        .lineLimit(3...10)
                        .focused($typing)
                        .onAppear { typing = true }
                } footer: {
                    Text("Starts a thread on this line of the pull request, for everybody on it.")
                }
                if let drafts, drafts.review != nil {
                    Section {
                        Button("Add to the Review", systemImage: "text.badge.plus") {
                            keep(draft)
                            dismiss()
                        }
                        .disabled(empty)
                    } footer: {
                        Text("Kept with the review's drafts instead, and published with them.")
                    }
                }
            }
            .navigationTitle("Comment")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Comment") {
                        send(draft)
                        dismiss()
                    }
                    .disabled(empty)
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}

/// The threads on one file, in full, where they are replied to.
struct PullThreadsSheet: View {
    let file: PullFile
    let store: PullStore
    let writing: PullWriting
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                ForEach(store.threads(on: file.path), id: \.rowKey) { t in
                    PullEntryRow(thread: t, store: store, writing: writing)
                }
            }
            .navigationTitle("Threads on \((file.path as NSString).lastPathComponent)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .pullWriting(writing, store: store)
        }
    }
}

/// The threads on a line, under it: both forges count a thread's line on the
/// file as it is now, unless it is on one the pull request removes. Tapped,
/// they open in full. The review's drafts are under the last of their lines,
/// on the side they are on.
struct PullRemarks: View {
    let line: UnifiedDiff.Line
    let layout: DiffLayout
    let path: String
    let threads: [PullThread]
    let drafts: DraftsStore?
    let open: () -> Void
    @AppStorage("diff.wrap") private var wrap = false

    var body: some View {
        let here = line.new.map { n in threads.filter { $0.line == n } } ?? []
        let filed = (drafts?.drafts(on: path) ?? []).filter { d in
            let at = d.endLine ?? d.line
            return d.side == "old" ? (line.new == nil && line.old == at) : (line.new != nil && line.new == at)
        }
        if let drafts {
            ForEach(filed) { d in
                DraftRemark(draft: d, store: drafts, wide: wrap)
                    .padding(.leading, layout.indent)
                    .padding(.trailing, 8)
                    .padding(.vertical, 2)
            }
        }
        ForEach(here, id: \.rowKey) { t in
            Button(action: open) {
                HStack(alignment: .top, spacing: 6) {
                    Image(glyph: .reviewComment).foregroundStyle(t.resolved ? Color.dim : Color.accentColor)
                    VStack(alignment: .leading, spacing: 2) {
                        if let first = t.comments.first {
                            Text("\(first.author?.name ?? "Someone")\(t.comments.count > 1 ? " · \(t.comments.count) comments" : "")\(t.resolved ? " · resolved" : "")")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.dim)
                            Text(first.body)
                                .font(.caption)
                                .lineLimit(t.resolved ? 1 : 4)
                        }
                    }
                    // A width of its own when the diff scrolls sideways:
                    // there is no edge for the text to wrap at.
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: wrap ? .infinity : 260, alignment: .leading)
                }
                .padding(6)
                .background((t.resolved ? Color.dim : Color.accentColor).opacity(0.12), in: RoundedRectangle(cornerRadius: 6))
            }
            .buttonStyle(.plain)
            .padding(.leading, layout.indent)
            .padding(.trailing, 8)
            .padding(.vertical, 2)
        }
    }
}

/// A pull request's commits, oldest first, as GitHub's app lists them: each
/// one's title, then its short hash, who wrote it and when. A tap opens the
/// files narrowed to it.
struct PullCommitsView: View {
    let commits: [PullCommit]
    let tracker: StoredTracker?
    let pull: PullRequestSummary
    let store: PullStore
    @Environment(DraftsStore.self) private var drafts: DraftsStore?
    @State private var opened: PullCommit?

    var body: some View {
        CanvasForm {
            Section {
                ForEach(commits) { c in
                    Button {
                        opened = c
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(c.title).font(.body.weight(.medium)).foregroundStyle(.ink).lineLimit(2)
                            if !c.body.isEmpty {
                                Text(c.body).font(.footnote).foregroundStyle(.dim).lineLimit(3)
                            }
                            HStack(spacing: 6) {
                                Text(c.sha.prefix(7)).font(.caption.monospaced()).foregroundStyle(.dim)
                                if let author = c.author {
                                    PersonTile(name: author, avatar: c.avatar, size: 16)
                                    Text(author).font(.caption.weight(.semibold)).foregroundStyle(.dim).lineLimit(1)
                                }
                                Spacer(minLength: 4)
                                Text(ago(c.at)).font(.caption).foregroundStyle(.dimmer)
                            }
                        }
                        .padding(.vertical, 2)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(tracker == nil)
                    .contextMenu {
                        Button("Copy Hash", systemImage: "doc.on.doc") { UIPasteboard.general.string = c.sha }
                        Button("Copy Message", systemImage: "text.quote") {
                            UIPasteboard.general.string = c.body.isEmpty ? c.title : "\(c.title)\n\n\(c.body)"
                        }
                        if let url = c.url { Button("Open in the Browser", systemImage: "safari") { browse(url) } }
                    }
                }
            }
        }
        .navigationTitle(commits.count == 1 ? "1 Commit" : "\(commits.count) Commits")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .navigationDestination(item: $opened) { c in
            if let tracker {
                PullChangesView(tracker: tracker, pull: pull, store: store, commit: c)
                    .environment(drafts)
            }
        }
    }
}
