import HuraKit
import SwiftUI

/// Every file a pull request changes, one after another in one scroll, as
/// GitHub's app shows them: each under a header that stays at the top while
/// its diff is read, and folds the file shut when tapped. A tap on a line
/// starts a thread there, as on a file's own screen; the threads and the
/// review's drafts are under the lines they are on. The review is finished
/// from the button over the diffs. A file marked as viewed is folded and
/// counted, as on the desktop: see `PullViewed`.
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
    /// The files marked as viewed, by path, once the branch's head is known.
    @State private var viewed: Set<String> = []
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
                DiffFilesScroll(paths: files.files.map(\.path), collapsed: $collapsed, jump: $jump) { path in
                    if let f = files.files.first(where: { $0.path == path }) { header(f) }
                } content: { path, width in
                    if let f = files.files.first(where: { $0.path == path }) {
                        changes(f, in: files, width: width)
                    }
                } footer: {
                    if files.truncated {
                        Text("Only the first files are listed.")
                            .font(.caption)
                            .foregroundStyle(.dim)
                            .padding()
                    }
                }
            } else if let error {
                ContentUnavailableView("Couldn't read its files", image: Glyph.diff.name, description: Text(error))
            } else {
                Sprout(size: Sprout.screen).foregroundStyle(Color.dim).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .groveCanvas()
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 1) {
                    Text("Files Changed").font(.headline).foregroundStyle(.ink)
                    if let commit {
                        Text(commit.sha.prefix(7)).font(.caption.monospaced()).foregroundStyle(.dim)
                    } else if let d = store.detail, let a = d.additions, let r = d.deletions {
                        (Text("+\(a)").foregroundStyle(Color.ok) + Text(" −\(r)").foregroundStyle(Color.bad)
                            + Text(seen.map { " · \($0)" } ?? "").foregroundStyle(Color.dim))
                            .font(.caption.monospacedDigit())
                    } else if let seen {
                        Text(seen).font(.caption.monospacedDigit()).foregroundStyle(.dim)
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
                ChangedFileList(files: files.files, count: commit == nil ? store.fileCount : files.files.count) { path in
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
        // What you had viewed, folded, as the files open; forgotten once the
        // branch has moved.
        .task(id: store.files?.head) {
            guard let head = store.files?.head else { return }
            viewed = PullViewed.read(pull, head: head)
            if commit == nil { collapsed.formUnion(viewed) }
        }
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

    /// How many of the files you have viewed, as the desktop's bar says it:
    /// only over the whole pull request's, and once one is.
    private var seen: String? {
        guard commit == nil, let files = store.files, !viewed.isEmpty else { return nil }
        let n = files.files.filter { viewed.contains(barePath($0.path)) }.count
        return "\(n)/\(files.files.count) viewed"
    }

    /// Marked as viewed, which folds it; unmarked, it opens again.
    private func toggleViewed(_ f: PullFile) {
        guard let head = store.files?.head else { return }
        let path = barePath(f.path)
        if viewed.remove(path) == nil {
            viewed.insert(path)
            collapsed.insert(f.path)
        } else {
            collapsed.remove(f.path)
        }
        PullViewed.write(viewed, for: pull, head: head)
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
        return DiffFileHeader(path: f.path, shut: shut, additions: f.additions, deletions: f.deletions,
                              viewed: commit == nil ? viewed.contains(barePath(f.path)) : nil,
                              onViewed: { toggleViewed(f) }) {
            if shut { collapsed.remove(f.path) } else { collapsed.insert(f.path) }
        } extras: {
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
        } actions: {
            if commit == nil { Button("Open File", glyph: .diff) { opened = f } }
            if !threads.isEmpty { Button("Threads", glyph: .reviewComment) { listing = f } }
            Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = barePath(f.path) }
        }
    }

    /// One file's diff among the rest. Only the whole pull request's files,
    /// rather than a commit's, have its threads and drafts at their lines and
    /// take a new thread.
    private func changes(_ f: PullFile, in files: PullFiles, width: CGFloat) -> some View {
        let whole = commit == nil
        return DiffFileSection(
            key: [files.repo, files.base, files.head, f.path].joined(separator: "\n"), path: f.path,
            sides: .pulls, width: width, hideWhitespace: hideWhitespace,
            empty: f.oldPath != nil ? "Renamed, with nothing in it changed." : "Nothing in it to show.",
            load: { try await TrackerCore.pullFile(tracker, files: files, file: f) },
            tap: { line in if whole { commenting = LineTarget(file: f, line: line) } }
        ) { line, layout in
            if whole {
                PullRemarks(line: line, layout: layout, path: f.path, threads: store.threads(on: f.path),
                            drafts: drafts) { listing = f }
            }
        }
    }
}

/// Which of a pull request's files you have marked as viewed, as GitHub
/// keeps them: per pull request, on this phone, and forgotten when its branch
/// moves, since a new commit can change any of them. The desktop keeps its
/// own the same way, on its computer.
enum PullViewed {
    private struct Kept: Codable {
        var head: String
        var paths: [String]
    }

    /// Not the desktop's NUL between the parts: a preferences key with one
    /// in it is not kept.
    private static func key(_ pull: PullRequestSummary) -> String {
        "hura.viewed.\(pull.tracker)\n\(pull.repo)\n\(pull.id)"
    }

    static func read(_ pull: PullRequestSummary, head: String) -> Set<String> {
        guard let data = UserDefaults.standard.data(forKey: key(pull)),
              let kept = try? JSONDecoder().decode(Kept.self, from: data), kept.head == head
        else { return [] }
        return Set(kept.paths)
    }

    static func write(_ paths: Set<String>, for pull: PullRequestSummary, head: String) {
        let data = try? JSONEncoder().encode(Kept(head: head, paths: paths.sorted()))
        UserDefaults.standard.set(data, forKey: key(pull))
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
