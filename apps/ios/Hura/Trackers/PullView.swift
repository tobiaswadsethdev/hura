import HuraKit
import SwiftUI

/// A pull request in full: what it is, its checks and reviewers, its
/// conversation (replies, resolving a thread, rewriting or deleting what you
/// said), a review to give, merging it now or once it can, and its files,
/// with a comment on any line of them. Read with the tracker's own token, as
/// the desktop reads it.

/// A pull request's images, once per launch: it is read again on every
/// refresh, and its images with it.
@MainActor enum PullPictures {
    static var cache: [String: Picture] = [:]
}

/// One pull request as read, shared by its screen and the screens pushed from
/// it, so that a reply under a file's line is in the conversation, and the
/// other way round, without either reading it again for itself.
@MainActor @Observable final class PullStore {
    var detail: PullDetail?
    /// The files it changes, once read: by the files tab, or with the pull
    /// request where the forge does not say how many there are.
    var files: PullFiles?
    /// How many files it changes: the forge's count, or the list's.
    var fileCount: Int? { detail?.changedFiles ?? files?.files.count }
    var error: String?
    /// Which change is in flight: `merge`, `vote`, `comment`, `line`, a
    /// thread's or a comment's id.
    var busy: String?
    @ObservationIgnored private var source: (tracker: StoredTracker, pull: PullRequestSummary)?

    func load(_ tracker: StoredTracker?, _ pull: PullRequestSummary) async {
        guard let tracker else {
            error = "No tracker called \(pull.tracker) in your account."
            return
        }
        source = (tracker, pull)
        do {
            detail = try await TrackerCore.pull(tracker, repo: pull.repo, id: pull.id)
            error = nil
        } catch {
            self.error = error.userMessage
        }
        // Azure DevOps does not count its files, so the list is read now for
        // the count, and the files tab then has it at once. A failure is the
        // tab's to say, when it is opened.
        if detail != nil, detail?.changedFiles == nil, files == nil {
            files = try? await TrackerCore.pullFiles(tracker, repo: pull.repo, id: pull.id)
        }
    }

    /// One change, then the pull request read again: the answer to a change
    /// is whether it worked, and the pull request says what it now is.
    func act(_ key: String, _ work: @escaping (StoredTracker, PullRequestSummary) async throws -> Void) async throws {
        guard let source else { return }
        busy = key
        defer { busy = nil }
        try await work(source.tracker, source.pull)
        await load(source.tracker, source.pull)
    }

    /// The threads on one file, by its path as either forge writes it.
    func threads(on path: String) -> [PullThread] {
        (detail?.conversation ?? []).filter { $0.path.map(barePath) == barePath(path) }
    }
}

/// Azure DevOps starts a path with `/`, in its threads and its files alike,
/// and GitHub does not.
func barePath(_ path: String) -> String {
    path.hasPrefix("/") ? String(path.dropFirst()) : path
}

/// What is being written or deleted from one screen, and what went wrong:
/// each screen that shows threads has its own, since a sheet belongs to the
/// screen it is presented from.
@MainActor @Observable final class PullWriting {
    var replying: PullThread?
    var rewriting: PullComment?
    var deleting: PullComment?
    var failed: String?

    func run(_ store: PullStore, _ key: String, _ work: @escaping (StoredTracker, PullRequestSummary) async throws -> Void) {
        Task {
            do { try await store.act(key, work) } catch { failed = error.userMessage }
        }
    }
}

extension View {
    /// The sheets for replying, rewriting and deleting, and what went wrong.
    func pullWriting(_ writing: PullWriting, store: PullStore) -> some View {
        modifier(PullWritingSheets(writing: writing, store: store))
    }
}

private struct PullWritingSheets: ViewModifier {
    @Bindable var writing: PullWriting
    let store: PullStore

    func body(content: Content) -> some View {
        content
            .sheet(item: $writing.replying) { t in
                CommentEditor(title: "Reply", text: "", lost: []) { text in
                    writing.run(store, t.id) {
                        try await TrackerCore.pullComment($0, repo: $1.repo, id: $1.id, body: text, thread: t.id)
                    }
                }
            }
            .sheet(item: $writing.rewriting) { c in
                CommentEditor(title: "Edit Comment", text: c.written ?? "", lost: []) { text in
                    guard let id = c.id else { return }
                    writing.run(store, id) {
                        try await TrackerCore.pullEditComment($0, repo: $1.repo, id: $1.id, comment: id, body: text)
                    }
                }
            }
            .confirmationDialog("Delete your comment?", isPresented: Binding(get: { writing.deleting != nil },
                                                                             set: { if !$0 { writing.deleting = nil } }),
                                titleVisibility: .visible, presenting: writing.deleting) { c in
                Button("Delete", role: .destructive) {
                    guard let id = c.id else { return }
                    writing.run(store, id) {
                        try await TrackerCore.pullDeleteComment($0, repo: $1.repo, id: $1.id, comment: id)
                    }
                }
            } message: { _ in
                Text("It goes from the forge, for everybody. There is no undo.")
            }
            .failure($writing.failed)
    }
}

struct PullView: View {
    let pull: PullRequestSummary
    @Binding var starting: WorkOrigin?
    @Environment(TrackersModel.self) private var trackers
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL
    @State private var store = PullStore()
    /// What the review session on it has filed, when the worktree on it is one.
    @State private var drafts = DraftsStore()
    @State private var writing = PullWriting()
    @State private var failed: String?
    @State private var tab = 0
    @State private var draft = ""
    @FocusState private var composing: Bool
    /// Settled threads are most of a long review; what is read for is what
    /// is still open.
    @AppStorage("pull.hideResolved") private var hideResolved = false
    /// A thread's file, pushed from the conversation.
    @State private var spot: FileSpot?
    @State private var voting = false
    @State private var merging: MergeSheet.Mode?
    @State private var cancelling = false
    /// What became of sending its reviewers' comments to the agent.
    @State private var told: String?

    private var stored: StoredTracker? { trackers.tracker(named: pull.tracker) }
    private var detail: PullDetail? { store.detail }
    private var busy: String? { store.busy }

    var body: some View {
        Loaded(value: store.detail, error: store.error) { d in
            CanvasForm {
                DetailHeader(glyph: .pullRequest, overline: "\(d.key) · \(d.repo) · Pull request", title: d.title) {
                    // Where it stands, in the pill a ticket's status is in.
                    if d.draft, d.state == "open" {
                        WordChip("Draft")
                    } else {
                        WordChip(d.state.prefix(1).uppercased() + d.state.dropFirst(),
                                 color: d.state == "open" ? Color.ok : nil)
                    }
                    if d.conflicts { WordChip("Conflicts", color: Color.warn) }
                    Spacer(minLength: 0)
                    if let n = store.fileCount {
                        Text(n == 1 ? "1 file" : "\(n) files").foregroundStyle(.dim).monospacedDigit()
                    }
                    if let a = d.additions, let r = d.deletions {
                        Text("+\(a)").foregroundStyle(Color.ok).monospacedDigit()
                        Text("−\(r)").foregroundStyle(Color.bad).monospacedDigit()
                    }
                }
                Section {
                    LabeledContent("Author") { PersonValue(person: d.author, nobody: "Unknown") }
                    LabeledContent("Branch") {
                        Text("\(d.branch) → \(d.base)").font(.footnote.monospaced()).lineLimit(1).truncationMode(.middle)
                    }
                    if !ago(d.created).isEmpty { LabeledContent("Opened", value: ago(d.created)) }
                    ForEach(d.warnings, id: \.self) { Label($0, glyph: .warning).font(.footnote).foregroundStyle(Color.warn) }
                }
                Picker("Show", selection: $tab) {
                    Text("Conversation").tag(0)
                    Text("Files\(store.fileCount.map { " · \($0)" } ?? "")").tag(1)
                    if drafts.review != nil { Text("Drafts · \(drafts.kept.count)").tag(2) }
                }
                .pickerStyle(.segmented)
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
                if tab == 0 {
                    conversation(d)
                } else if tab == 2 {
                    DraftsSection(detail: d, pull: pull, tracker: stored, store: drafts, pullStore: store)
                } else if let stored {
                    PullFilesSection(tracker: stored, pull: pull, store: store)
                }
            }
        }
        // Its text's images are the forge's, read through the tracker.
        .environment(\.readForgePicture) { [stored] url in
            guard let stored else { return nil }
            if let cached = PullPictures.cache[url] { return cached }
            let picture = try? await TrackerCore.pullImage(stored, url: url)
            PullPictures.cache[url] = picture
            return picture
        }
        .navigationTitle(pullName(pull))
        // A pull request has the whole screen; back is the way to the tabs.
        .toolbar(.hidden, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    if !pull.fork, detail?.state ?? "open" == "open" {
                        Button("Work on It", glyph: .workOn) { starting = .pull(pull, review: false) }
                        Button("Review It", glyph: .review) { starting = .pull(pull, review: true) }
                    }
                    if let on = model.pullSession(pull) {
                        Button("Send Comments to the Agent", glyph: .sendReview) { tell(on) }
                            .disabled(busy != nil)
                    }
                    if let d = detail, !d.offers.isEmpty {
                        Button("Give a Review…", glyph: .approve) { voting = true }
                    }
                    if let d = detail, let m = d.merging, !m.methods.isEmpty, !d.draft {
                        let words = MergeWords(kind: d.kind)
                        Button("\(words.now)…", glyph: .merge) { merging = .now }
                        if m.auto == nil, m.canAuto {
                            Button("\(words.auto)…", glyph: .autoMerge) { merging = .auto }
                        }
                    }
                    Button("Open in the Browser", systemImage: "safari") { browse(pull.url) }
                    Button("Copy Branch", systemImage: "doc.on.doc") { UIPasteboard.general.string = pull.branch }
                    Button("Copy Link", systemImage: "link") { UIPasteboard.general.string = pull.url }
                } label: {
                    Label("More", systemImage: "ellipsis.circle")
                }
            }
        }
        .task { await load() }
        .task(id: model.pullSession(pull).map { "\($0.server.id)/\($0.name)" }) {
            drafts.attach(model.pullSession(pull))
            await drafts.poll()
        }
        .environment(drafts)
        .refreshable { await load() }
        .navigationDestination(item: $spot) { spot in
            if let stored {
                PullFileAtPath(tracker: stored, pull: pull, store: store, spot: spot).toolbar(.hidden, for: .tabBar)
            }
        }
        .pullWriting(writing, store: store)
        .sheet(item: $merging) { mode in
            if let d = detail, let m = d.merging {
                MergeSheet(mode: mode, kind: d.kind, base: d.base, merging: m) { how, deleteBranch in
                    change("merge") {
                        switch mode {
                        case .now:
                            try await TrackerCore.pullMerge($0, repo: pull.repo, id: pull.id, how: how, head: m.head,
                                                            deleteBranch: deleteBranch)
                        case .auto:
                            try await TrackerCore.pullAutoMerge($0, repo: pull.repo, id: pull.id, how: how,
                                                                deleteBranch: deleteBranch)
                        }
                    }
                }
            }
        }
        .confirmationDialog(detail.map { "\(MergeWords(kind: $0.kind).cancel)?" } ?? "", isPresented: $cancelling,
                            titleVisibility: .visible) {
            Button(detail.map { MergeWords(kind: $0.kind).cancel } ?? "Cancel", role: .destructive) {
                change("merge") {
                    try await TrackerCore.pullAutoMerge($0, repo: pull.repo, id: pull.id, how: nil, deleteBranch: false)
                }
            }
        } message: {
            Text("It stays open, and merges only when someone merges it.")
        }
        .sheet(isPresented: $voting) {
            if let d = detail {
                VoteSheet(offers: d.offers, mine: d.myVote) { verdict, body in
                    change("vote") { try await TrackerCore.pullVote($0, repo: pull.repo, id: pull.id, verdict: verdict, body: body) }
                }
            }
        }
        .failure($failed)
        .alert(told ?? "", isPresented: Binding(get: { told != nil }, set: { if !$0 { told = nil } })) {
            Button("OK") {}
        }
    }

    /// Its open review comments, in one message, to the agent of the worktree
    /// on it, leaving out the ones that agent has been sent before.
    private func tell(_ on: (server: Server, name: String)) {
        guard let stored else { return }
        store.busy = "tell"
        Task {
            defer { store.busy = nil }
            do {
                let message = try await ReviewToAgent.send(stored, pull: pull, to: on.server, session: on.name)
                told = message.isEmpty ? "Nothing new: it has been told everything still open." : "Sent to \(on.name)."
            } catch {
                failed = error.userMessage
            }
        }
    }

    @ViewBuilder
    private func conversation(_ d: PullDetail) -> some View {
        Section("Description") {
            if d.body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text("No description").foregroundStyle(.dim)
            } else {
                MarkdownText(text: d.body)
            }
        }
        if !d.checks.isEmpty {
            Section("Checks") {
                ForEach(Array(d.checks.enumerated()), id: \.offset) { _, c in
                    HStack {
                        Image(glyph: checkIcon(c.state)).foregroundStyle(checkColor(c.state))
                        Text(c.name).font(.callout).foregroundStyle(.ink)
                        if c.required { WordChip("required") }
                        Spacer()
                        if let url = c.url.flatMap(URL.init(string:)) {
                            Button { openURL(url) } label: { Image(systemName: "arrow.up.right.square") }.buttonStyle(.borderless)
                        }
                    }
                }
            }
        }
        if !d.reviewers.isEmpty {
            Section("Reviewers") {
                ForEach(Array(d.reviewers.enumerated()), id: \.offset) { _, r in
                    HStack(spacing: 8) {
                        ProjectMonogram(name: r.who.name, size: 22)
                        Text(r.who.me ? "\(r.who.name) (you)" : r.who.name).foregroundStyle(.ink).lineLimit(1)
                        if r.required { WordChip("required") }
                        Spacer(minLength: 8)
                        Text(verdictSaid(r.verdict))
                            .font(.footnote)
                            .foregroundStyle(verdictColor(r.verdict))
                    }
                }
            }
        }
        if let m = d.merging { mergeSection(d, m) }
        let threads = d.conversation.filter(\.isThread)
        let resolved = threads.filter(\.resolved).count
        let shown = hideResolved ? d.conversation.filter { !$0.resolved } : d.conversation
        Section {
            if d.older > 0 {
                Text("\(d.older) older thread\(d.older == 1 ? "" : "s") not shown").font(.caption).foregroundStyle(.dim)
            }
            if d.conversation.isEmpty {
                Text("Nothing said yet").foregroundStyle(.dim)
            } else if shown.isEmpty {
                Text("Every thread is resolved").foregroundStyle(.dim)
            }
            ForEach(shown, id: \.rowKey) { t in
                PullEntryRow(thread: t, store: store, writing: writing,
                             quote: t.isThread ? nil : { quote($0) },
                             show: t.path.map { path in { spot = FileSpot(path: path, line: t.line) } })
            }
            CommentBox(prompt: "Comment (Markdown)", text: $draft, busy: busy == "comment", focus: $composing) {
                let body = draft
                change("comment") {
                    try await TrackerCore.pullComment($0, repo: pull.repo, id: pull.id, body: body, thread: nil)
                    await MainActor.run { draft = "" }
                }
            }
        } header: {
            HStack {
                Text("Conversation")
                if !threads.isEmpty {
                    Text("· \(threads.count - resolved) open").foregroundStyle(.dim)
                }
                Spacer()
                if resolved > 0 {
                    Button(hideResolved ? "Show Resolved" : "Hide Resolved") { hideResolved.toggle() }
                        .font(.caption)
                        .textCase(nil)
                }
            }
        }
    }

    /// GitHub has no replies to a comment on the pull request itself, so the
    /// way to answer one is the forge's own: quote it in a new one.
    private func quote(_ c: PullComment) {
        let quoted = c.body.trimmingCharacters(in: .whitespacesAndNewlines)
            .split(separator: "\n", omittingEmptySubsequences: false)
            .map { $0.isEmpty ? ">" : "> \($0)" }
            .joined(separator: "\n")
        let now = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = (now.isEmpty ? "" : now + "\n\n") + quoted + "\n\n"
        composing = true
    }

    @ViewBuilder
    private func mergeSection(_ d: PullDetail, _ m: PullMerging) -> some View {
        let words = MergeWords(kind: d.kind)
        Section {
            if let auto = m.auto {
                VStack(alignment: .leading, spacing: 3) {
                    Label(words.isSet, glyph: .autoMerge).foregroundStyle(Color.ok)
                    let parts = [auto.by.map { "by \($0.me ? "you" : $0.name)" },
                                 auto.method.map(words.method),
                                 auto.deleteBranch ? "deletes the branch" : nil].compactMap { $0 }
                    if !parts.isEmpty {
                        Text(parts.joined(separator: " · ")).font(.caption).foregroundStyle(.dim)
                    }
                }
                Button(words.cancel, systemImage: "xmark.circle", role: .destructive) { cancelling = true }
                    .disabled(busy != nil)
            }
            if d.draft {
                Text("A draft can't be merged until it's published.").font(.callout).foregroundStyle(.dim)
            } else if m.methods.isEmpty {
                Text("This account can't merge it.").font(.callout).foregroundStyle(.dim)
            } else {
                if d.conflicts {
                    Label("It conflicts with \(d.base), so it can't merge as it stands.", glyph: .warning)
                        .font(.callout).foregroundStyle(Color.warn)
                }
                HStack {
                    // Text, not a Label: in a list row the label's icon is
                    // laid out but not drawn, which pushes the title off centre.
                    Button { merging = .now } label: {
                        Text(words.now).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    if m.auto == nil, m.canAuto {
                        Button { merging = .auto } label: {
                            Text(words.autoShort).frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.bordered)
                    }
                }
                .disabled(busy != nil)
            }
        } header: {
            HStack {
                Text(words.section)
                Spacer()
                if busy == "merge" { Spinner().foregroundStyle(Color.dim) }
            }
        }
    }

    private func checkIcon(_ s: String) -> Glyph {
        switch s {
        case "passing": .passing
        case "failing": .failing
        case "pending": .pending
        default: .skipped
        }
    }

    private func checkColor(_ s: String) -> Color {
        switch s {
        case "passing": Color.ok
        case "failing": Color.bad
        case "pending": Color.working
        default: Color.dim
        }
    }

    private func load() async {
        await store.load(stored, pull)
    }

    private func change(_ key: String, _ work: @escaping (StoredTracker) async throws -> Void) {
        Task {
            do { try await store.act(key) { t, _ in try await work(t) } } catch { failed = error.userMessage }
        }
    }
}

/// A file and a line in it, to open from a thread.
struct FileSpot: Hashable {
    let path: String
    let line: Int?
}

extension PullThread {
    /// Unique in a conversation, which `id` is not: a comment on GitHub's
    /// conversation has none.
    var rowKey: String { "\(id):\(at ?? ""):\(comments.first?.id ?? "")" }
}

/// One entry of a pull request's conversation: a review's verdict, a comment,
/// or a thread on a line or on the pull request. A resolved thread starts
/// folded to where it was and who started it, and opens when tapped.
///
/// Swiping replies or resolves; a comment's own menu has the rest: quoting
/// it, showing it in its file, copying it, and rewriting or deleting yours.
struct PullEntryRow: View {
    let thread: PullThread
    let store: PullStore
    let writing: PullWriting
    /// Only where there is a composer to quote into.
    var quote: ((PullComment) -> Void)?
    /// Only where the file is not already what is shown.
    var show: (() -> Void)?
    @State private var unfolded = false

    private var t: PullThread { thread }
    private var folded: Bool { t.resolved && !unfolded }
    private var busy: Bool { store.busy != nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if t.path != nil || (t.isThread && t.resolved) {
                HStack(spacing: 6) {
                    if let path = t.path {
                        Text("\(barePath(path))\(t.line.map { ":\($0)" } ?? "")")
                            .font(.caption.monospaced())
                            .foregroundStyle(.dim)
                            .lineLimit(1)
                            .truncationMode(.head)
                    } else {
                        Text("On the pull request").font(.caption).foregroundStyle(.dim)
                    }
                    if t.resolved { WordChip("resolved", color: Color.ok) }
                    if t.outdated { WordChip("outdated") }
                    Spacer()
                    if [t.id, t.resolve].contains(store.busy) { Spinner().foregroundStyle(Color.dim) }
                    if t.resolved {
                        Image(systemName: folded ? "chevron.right" : "chevron.down")
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(.dimmer)
                    }
                }
                .contentShape(Rectangle())
                .onTapGesture { if t.resolved { withAnimation { unfolded.toggle() } } }
            }
            if folded {
                if let first = t.comments.first {
                    Text("\(first.author?.name ?? "Someone")\(t.comments.count > 1 ? " and \(t.comments.count - 1) more" : "")")
                        .font(.caption)
                        .foregroundStyle(.dim)
                }
            } else if t.comments.isEmpty, let v = t.verdict {
                HStack(spacing: 6) {
                    Byline(name: t.author?.name ?? "Someone", me: t.author?.me ?? false, when: ago(t.at))
                    WordChip(verdictSaid(v), color: verdictColor(v))
                }
            } else {
                ForEach(Array(t.comments.enumerated()), id: \.offset) { _, c in said(c) }
            }
        }
        .swipeActions {
            if t.canReply, !folded { Button("Reply", systemImage: "arrowshape.turn.up.left") { writing.replying = t }.tint(Color.accentColor) }
            if let r = t.resolve {
                Button(t.resolved ? "Reopen" : "Resolve", systemImage: t.resolved ? "arrow.uturn.backward" : "checkmark") { resolve(r, !t.resolved) }
                    .tint(t.resolved ? Color.dim : Color.ok)
                    .disabled(busy)
            }
        }
    }

    private func said(_ c: PullComment) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Byline(name: c.author?.name ?? "Someone", me: c.author?.me ?? false, when: ago(c.created),
                       note: c.edited != nil ? "· edited" : nil)
                if let v = t.verdict { WordChip(verdictSaid(v), color: verdictColor(v)) }
                Spacer()
                if let id = c.id, store.busy == id { Spinner().foregroundStyle(Color.dim) }
            }
            MarkdownText(text: c.body)
        }
        .contextMenu {
            if t.canReply { Button("Reply", systemImage: "arrowshape.turn.up.left") { writing.replying = t } }
            if let quote { Button("Quote", systemImage: "text.quote") { quote(c) } }
            if let r = t.resolve {
                Button(t.resolved ? "Reopen Thread" : "Resolve Thread",
                       systemImage: t.resolved ? "arrow.uturn.backward.circle" : "checkmark.circle") { resolve(r, !t.resolved) }
                    .disabled(busy)
            }
            if let show { Button("Show in the File", glyph: .diff) { show() } }
            Button("Copy Text", systemImage: "doc.on.doc") { UIPasteboard.general.string = c.body }
            if c.written != nil, c.id != nil {
                Button("Edit", systemImage: "pencil") { writing.rewriting = c }.disabled(busy)
            }
            if c.deletable, c.id != nil {
                Button("Delete", systemImage: "trash", role: .destructive) { writing.deleting = c }.disabled(busy)
            }
        }
    }

    private func resolve(_ thread: String, _ resolved: Bool) {
        writing.run(store, thread) { t, pull in
            try await TrackerCore.pullResolve(t, id: pull.id, thread: thread, resolved: resolved)
        }
    }
}

/// A verdict in the colour of what it means for the author.
func verdictColor(_ v: String) -> Color {
    switch v {
    case "approved", "suggestions": Color.ok
    case "changes-requested", "rejected": Color.bad
    case "waiting": Color.attention
    default: Color.dim
    }
}

/// A verdict as the desktop says it.
func verdictSaid(_ v: String) -> String {
    switch v {
    case "approved": "approved"
    case "suggestions": "approved with suggestions"
    case "changes-requested": "asked for changes"
    case "waiting": "waiting for the author"
    case "rejected": "rejected"
    case "commented": "commented"
    case "dismissed": "dismissed"
    default: "not yet"
    }
}

func verdictGive(_ v: String) -> String {
    switch v {
    case "approved": "Approve"
    case "suggestions": "Approve with Suggestions"
    case "changes-requested": "Request Changes"
    case "waiting": "Wait for Author"
    case "rejected": "Reject"
    case "commented": "Comment"
    case "dismissed": "Dismiss"
    default: "Reset My Vote"
    }
}

/// What each forge calls merging: GitHub merges and auto-merges, Azure DevOps
/// completes and auto-completes.
private struct MergeWords {
    let azure: Bool

    init(kind: String) { azure = kind == "azure-dev-ops" }

    var section: String { azure ? "Complete" : "Merge" }
    var now: String { azure ? "Complete" : "Merge" }
    var auto: String { azure ? "Set Auto-Complete" : "Enable Auto-Merge" }
    var autoShort: String { azure ? "Auto-Complete" : "Auto-Merge" }
    var isSet: String { azure ? "Auto-complete is set" : "Auto-merge is on" }
    var cancel: String { azure ? "Cancel Auto-Complete" : "Disable Auto-Merge" }

    func method(_ m: String) -> String {
        switch m {
        case "merge": azure ? "Merge (no fast forward)" : "Create a merge commit"
        case "squash": azure ? "Squash commit" : "Squash and merge"
        case "rebase": azure ? "Rebase and fast-forward" : "Rebase and merge"
        case "rebase-merge": "Semi-linear merge"
        default: m
        }
    }
}

/// Merging now, or once it can: which way, and whether the branch goes.
private struct MergeSheet: View {
    enum Mode: String, Identifiable {
        case now, auto
        var id: String { rawValue }
    }

    let mode: Mode
    let kind: String
    let base: String
    let merging: PullMerging
    let go: (String, Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var how = ""
    @State private var deleteBranch = true

    private var words: MergeWords { MergeWords(kind: kind) }

    var body: some View {
        NavigationStack {
            CanvasForm {
                Picker("Merge type", selection: $how) {
                    ForEach(merging.methods, id: \.self) { Text(words.method($0)).tag($0) }
                }
                .pickerStyle(.inline)
                Section {
                    if let deletes = merging.deletesBranch {
                        LabeledContent("Branch", value: deletes ? "deleted after merging" : "kept")
                    } else {
                        Toggle("Delete the branch after merging", isOn: $deleteBranch)
                    }
                } footer: {
                    if mode == .auto {
                        Text("It merges into \(base) by itself once its checks and required reviews pass.")
                    } else if let head = merging.head {
                        Text("Merges \(head.prefix(7)) into \(base). If anything was pushed since, it is refused: refresh and look again.")
                    }
                }
            }
            .navigationTitle(mode == .now ? words.now : words.autoShort)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(mode == .now ? words.now : "Set") {
                        go(how, deleteBranch)
                        dismiss()
                    }
                    .disabled(how.isEmpty)
                }
            }
            .onAppear { how = merging.methods.first ?? "" }
        }
        .presentationDetents([.medium, .large])
    }
}

/// A review: a verdict from what the tracker offers, and what to say with it.
private struct VoteSheet: View {
    let offers: [String]
    let mine: String?
    let give: (String, String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var verdict = ""
    @State private var body_ = ""

    var body: some View {
        NavigationStack {
            CanvasForm {
                if let mine { Section { LabeledContent("Your vote now", value: verdictSaid(mine)) } }
                Picker("Verdict", selection: $verdict) {
                    ForEach(offers, id: \.self) { Text(verdictGive($0)).tag($0) }
                }
                .pickerStyle(.inline)
                Section("Say something with it") {
                    TextField("Optional (Markdown)", text: $body_, axis: .vertical).lineLimit(3...10)
                }
            }
            .navigationTitle("Review")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Send") {
                        give(verdict, body_)
                        dismiss()
                    }
                    .disabled(verdict.isEmpty)
                }
            }
            .onAppear { verdict = offers.first ?? "" }
        }
    }
}

/// A pull request's files, as a tree of their folders as on the desktop, each
/// opening its diff, with how many threads are on it. A folder folds shut
/// when tapped.
private struct PullFilesSection: View {
    let tracker: StoredTracker
    let pull: PullRequestSummary
    let store: PullStore
    @State private var error: String?
    /// The folders folded shut, by path. Everything starts open: a pull
    /// request's files are a short list, read top to bottom.
    @State private var closed: Set<String> = []

    var body: some View {
        Section {
            if let files = store.files {
                ForEach(pullFileRows(pullFileTree(files.files), closed: closed)) { row in
                    if let f = row.node.file {
                        fileRow(f, files: files).padding(.leading, indent(row.depth))
                    } else {
                        folderRow(row.node).padding(.leading, indent(row.depth))
                    }
                }
                if files.truncated { Text("Only the first files are listed.").font(.caption).foregroundStyle(.dim) }
            } else if let error {
                Text(error).foregroundStyle(Color.bad).font(.callout)
            } else {
                WaitingRow()
            }
        }
        .task {
            // Read again each time the tab is shown, over what was read before.
            do { store.files = try await TrackerCore.pullFiles(tracker, repo: pull.repo, id: pull.id) } catch {
                if store.files == nil { self.error = error.userMessage }
            }
        }
    }

    private func indent(_ depth: Int) -> CGFloat { CGFloat(depth) * 14 }

    private func folderRow(_ node: PullFileNode) -> some View {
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

    private func fileRow(_ f: PullFile, files: PullFiles) -> some View {
        let threads = store.threads(on: f.path)
        let open = threads.filter { !$0.resolved }.count
        return NavigationLink {
            PullFileDiffView(tracker: tracker, pull: pull, store: store, files: files, file: f)
                .toolbar(.hidden, for: .tabBar)
        } label: {
            HStack {
                ChangeRow(file: ChangedFile(path: f.path, change: f.change), showsFolder: false)
                Spacer()
                if !threads.isEmpty {
                    Label("\(open > 0 ? open : threads.count)", glyph: .reviewComment)
                        .labelStyle(.titleAndIcon)
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(open > 0 ? Color.warn : Color.dim)
                        .accessibilityLabel("\(threads.count) threads, \(open) open")
                }
                if let a = f.additions, let d = f.deletions {
                    (Text("+\(a)").foregroundStyle(Color.ok) + Text(" −\(d)").foregroundStyle(Color.bad))
                        .font(.caption.monospacedDigit())
                }
            }
        }
    }
}

/// The file a thread is on, opened from the conversation: its files read to
/// find it, then its diff at the thread's line.
private struct PullFileAtPath: View {
    let tracker: StoredTracker
    let pull: PullRequestSummary
    let store: PullStore
    let spot: FileSpot
    @State private var files: PullFiles?
    @State private var error: String?

    var body: some View {
        Loaded(value: files, error: error) { files in
            if let file = files.files.first(where: { barePath($0.path) == barePath(spot.path) }) {
                PullFileDiffView(tracker: tracker, pull: pull, store: store, files: files, file: file, line: spot.line)
            } else {
                ContentUnavailableView("Not among its files", image: Glyph.diff.name,
                                       description: Text("\(barePath(spot.path)) has changed since, or is past the files the forge lists."))
            }
        }
        .task {
            do { files = try await TrackerCore.pullFiles(tracker, repo: pull.repo, id: pull.id) } catch {
                self.error = error.userMessage
            }
        }
    }
}

/// One file of a pull request, both sides as one column, drawn as the
/// session's diff is: its threads under the lines they are on, and a tap on
/// a line to start one there.
private struct PullFileDiffView: View {
    let tracker: StoredTracker
    let pull: PullRequestSummary
    let store: PullStore
    let files: PullFiles
    let file: PullFile
    /// One to scroll to once it is shown.
    var line: Int?
    @State private var diff: FileDiff?
    @State private var model: DiffModel?
    @State private var error: String?
    @State private var jump: String?
    @State private var writing = PullWriting()
    /// The threads' sheet's own: its replies are presented from it.
    @State private var listed = PullWriting()
    @State private var commenting: UnifiedDiff.Line?
    @State private var draft = ""
    @State private var listing = false
    @FocusState private var typing: Bool
    @AppStorage(DiffModel.hideWhitespaceKey) private var hideWhitespace = true
    @AppStorage("diff.wrap") private var wrap = false

    private var threads: [PullThread] { store.threads(on: file.path) }
    @Environment(DraftsStore.self) private var drafts: DraftsStore?

    var body: some View {
        Loaded(value: diff, error: error) { diff in
            if diff.binary {
                ContentUnavailableView("Binary file", image: Glyph.binary.name,
                                       description: Text("There's no diff to show."))
            } else if let model {
                VStack(spacing: 0) {
                    Text(file.oldPath.map { "\($0) → \(file.path)" } ?? "\(diff.originalLabel) → \(diff.modifiedLabel)")
                        .font(.caption)
                        .foregroundStyle(.dim)
                        .lineLimit(1)
                        .truncationMode(.head)
                        .frame(maxWidth: .infinity)
                        .padding(6)
                        .background(.bar)
                    DiffLines(model: model, jump: $jump, tap: { line in
                        draft = ""
                        commenting = line
                    }) { line, layout in
                        remarks(line, layout)
                    }
                    // Compared again, its folds are in other places.
                    .id(hideWhitespace)
                }
            }
        }
        .navigationTitle((file.path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                if (model?.changes.count ?? 0) > 1 {
                    Button("Previous Change", systemImage: "chevron.up") { jump = model?.step(-1, from: jump) }
                    Button("Next Change", systemImage: "chevron.down") { jump = model?.step(1, from: jump) }
                }
                if !threads.isEmpty {
                    Button("Threads", glyph: .reviewComment) { listing = true }
                }
                Menu {
                    DiffStyleMenu()
                    Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = file.path }
                } label: {
                    Label("View", systemImage: "textformat.size")
                }
            }
        }
        .sheet(item: $commenting) { line in
            NavigationStack {
                Form {
                    Section {
                        Text(line.text).font(.caption.monospaced())
                    } header: {
                        Text("\(barePath(file.path)):\(line.new ?? line.old ?? 0)\(line.new == nil ? " (as it was)" : "")")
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
                            Button("Add to the Review", systemImage: "text.badge.plus") { keep(line, in: drafts) }
                                .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        } footer: {
                            Text("Kept with the review's drafts instead, and published with them.")
                        }
                    }
                }
                .navigationTitle("Comment")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel") { commenting = nil } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Comment") { send(line) }
                            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
            .presentationDetents([.medium, .large])
        }
        .sheet(isPresented: $listing) {
            NavigationStack {
                List {
                    ForEach(threads, id: \.rowKey) { t in
                        PullEntryRow(thread: t, store: store, writing: listed)
                    }
                }
                .navigationTitle("Threads on \((file.path as NSString).lastPathComponent)")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) { Button("Done") { listing = false } }
                }
                .pullWriting(listed, store: store)
            }
        }
        .pullWriting(writing, store: store)
        .task {
            do {
                let d = try await TrackerCore.pullFile(tracker, files: files, file: file)
                model = DiffModel(original: d.original, modified: d.modified, hideWhitespace: hideWhitespace)
                diff = d
                if let line { jump = model?.all.first { $0.new == line }?.id }
            } catch {
                self.error = error.userMessage
            }
        }
        // The same two sides, compared again: there is nothing to fetch.
        .onChange(of: hideWhitespace) {
            guard let diff else { return }
            model = DiffModel(original: diff.original, modified: diff.modified, hideWhitespace: hideWhitespace)
            jump = nil
        }
    }

    /// The line written about, as a draft of your own in the review.
    private func keep(_ line: UnifiedDiff.Line, in drafts: DraftsStore) {
        let body = draft
        commenting = nil
        Task {
            await drafts.change(.add(path: barePath(file.path), line: line.new ?? line.old ?? 0,
                                     side: line.new == nil ? "old" : "new", body: body))
        }
    }

    private func send(_ line: UnifiedDiff.Line) {
        let body = draft
        // A line the pull request removes is only on the side it was.
        let on = PullLine(path: file.path, line: line.new ?? line.old ?? 0, old: line.new == nil)
        commenting = nil
        writing.run(store, "line") { t, pull in
            try await TrackerCore.pullLineComment(t, repo: pull.repo, id: pull.id, body: body, on: on)
        }
    }

    /// The threads on a line, under it: both forges count a thread's line on
    /// the file as it is now, unless it is on one the pull request removes.
    /// Tapped, they open in full, where they are replied to.
    @ViewBuilder
    private func remarks(_ line: UnifiedDiff.Line, _ layout: DiffLayout) -> some View {
        let here = line.new.map { n in threads.filter { $0.line == n } } ?? []
        // A draft under the last of its lines, on the side it is on.
        let filed = (drafts?.drafts(on: file.path) ?? []).filter { d in
            let at = d.endLine ?? d.line
            return d.side == "old" ? (line.new == nil && line.old == at) : (line.new != nil && line.new == at)
        }
        ForEach(filed) { d in
            DraftRemark(draft: d, store: drafts!, wide: wrap)
                .padding(.leading, layout.indent)
                .padding(.trailing, 8)
                .padding(.vertical, 2)
        }
        ForEach(here, id: \.rowKey) { t in
            Button { listing = true } label: {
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

/// A pull request opened from a worktree that is on it rather than from the
/// inbox: the same screen, starting its own work where the inbox would.
struct LinkedPullView: View {
    let pull: PullRequestSummary
    @State private var starting: WorkOrigin?

    var body: some View {
        PullView(pull: pull, starting: $starting)
            .sheet(item: $starting) { origin in StartWorkView(origin: origin) }
    }
}

/// The pull request a session is on, as the desktop's sidebar row shows it:
/// its number and how its checks stand.
struct PullChip: View {
    let pull: PullRequestSummary

    var body: some View {
        HStack(spacing: 3) {
            Image(glyph: .pullRequest)
            Text(pull.key)
            ChecksMark(checks: pull.checks)
        }
        .font(.caption.weight(.medium))
        .foregroundStyle(.dim)
        .fixedSize()
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Pull request \(pullName(pull))")
    }
}

/// The pull request a chat's session is on, over the composer as Claude
/// Code's desktop app has it: what it is and where it stands, a tap from the
/// whole of it. Glass, floating over the transcript as the composer does.
struct PullBar: View {
    let pull: PullRequestSummary

    var body: some View {
        NavigationLink(value: pull) {
            HStack(spacing: 8) {
                Image(glyph: .pullRequest)
                    .foregroundStyle(pull.draft ? Color.dim : Color.ok)
                Text(pull.key).fontWeight(.semibold)
                Text(pull.title).foregroundStyle(.dim).lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 4)
                if pull.conflicts { Image(glyph: .warning).foregroundStyle(Color.warn).accessibilityLabel("Conflicts") }
                ChecksMark(checks: pull.checks)
                if let r = pull.review {
                    ReviewWord(review: r).fixedSize()
                } else if pull.draft {
                    Text("draft").foregroundStyle(.dim)
                }
                Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(.dimmer)
            }
            .font(.footnote)
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .contentShape(Capsule())
            .glass(interactive: true)
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 12)
        .accessibilityHint("Opens the pull request")
    }
}
