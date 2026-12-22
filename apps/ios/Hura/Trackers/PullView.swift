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
    /// Its commits, oldest first, once read. `nil` until then, and where
    /// they could not be: the row for them is left out rather than an error.
    var commits: [PullCommit]?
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
        guard detail != nil else { return }
        // Both at once, each the forge's request of its own.
        let wantFiles = detail?.changedFiles == nil && files == nil
        async let listed: PullFiles? = wantFiles
            ? try? await TrackerCore.pullFiles(tracker, repo: pull.repo, id: pull.id) : nil
        async let made = try? await TrackerCore.pullCommits(tracker, repo: pull.repo, id: pull.id)
        if let f = await listed { files = f }
        if let c = await made { commits = c }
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
                // Reply and Resolve, as the desktop has it, on an open thread
                // this account can resolve: the last word and the settling
                // of it at once.
                let resolve = t.resolved ? nil : t.resolve
                CommentEditor(title: "Reply", text: "", lost: [], also: resolve.map { r in
                    ("Reply and Resolve", { text in
                        writing.run(store, t.id) {
                            try await TrackerCore.pullComment($0, repo: $1.repo, id: $1.id, body: text, thread: t.id)
                            try await TrackerCore.pullResolve($0, id: $1.id, thread: r, resolved: true)
                        }
                    })
                }) { text in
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
    /// A comment on the pull request being written, and what it starts with.
    @State private var composing: CommentDraft?
    /// Settled threads are most of a long review; what is read for is what
    /// is still open.
    @AppStorage("pull.hideResolved") private var hideResolved = false
    /// Whether the reviewers and the checks are listed under their summaries.
    @AppStorage("pull.showReviewers") private var showReviewers = true
    @AppStorage("pull.showChecks") private var showChecks = false
    /// The check runs whose steps are shown, by `PullCheck.run`.
    @State private var openRuns: Set<String> = []
    /// A thread's file, pushed from the conversation.
    @State private var spot: FileSpot?
    @State private var voting = false
    @State private var merging: MergeSheet.Mode?
    @State private var cancelling = false
    /// The way of merging the big button is about to merge with, asked about first.
    @State private var confirming: String?
    /// What became of sending its reviewers' comments to the agent.
    @State private var told: String?

    private var stored: StoredTracker? { trackers.tracker(named: pull.tracker) }
    /// The stack it is in, from the bottom up as the inbox draws it, when it
    /// is in one: see HuraKit's `Stacks`.
    private var stackRows: [StackRow]? {
        guard let inbox = trackers.inbox else { return nil }
        let all = inbox.pulls + inbox.others
        return Stacks.around(pull, all, Stacks.of(all))
    }
    /// The open pull request it is opened onto, which merges first.
    private func stackedOn(_ d: PullDetail) -> PullRequestSummary? {
        stackRows?.first { $0.pull.branch == d.base && $0.pull.stackID != pull.stackID }?.pull
    }
    private var detail: PullDetail? { store.detail }
    private var busy: String? { store.busy }

    var body: some View {
        Loaded(value: store.detail, error: store.error) { d in
            CanvasForm {
                header(d)
                about(d)
                stack(d)
                changes(d)
                status(d)
                conversation(d)
            }
            // Room for the last of the conversation past the comment button.
            .contentMargins(.bottom, 72, for: .scrollContent)
        }
        // Its text's images are the forge's, read through the tracker.
        .environment(\.readForgePicture) { [stored] url in
            guard let stored else { return nil }
            if let cached = PullPictures.cache[url] { return cached }
            let picture = try? await TrackerCore.pullImage(stored, url: url)
            PullPictures.cache[url] = picture
            return picture
        }
        // And its people's pictures, through the same tracker.
        .environment(\.peopleTracker, stored)
        // A pull request has the whole screen; back is the way to the tabs.
        .toolbar(.hidden, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
        .barTitle(detail?.title ?? pull.title, under: detail?.repo ?? pull.repo)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    // The worktree already on it first, as the desktop's
                    // title button has it, by the inbox's route to a session.
                    if let on = model.pullSession(pull) {
                        Button("Go to \(on.name)", glyph: .goTo) {
                            model.pendingRoute = [.server(on.server.id), .session(serverID: on.server.id, name: on.name)]
                        }
                    }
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
                    Label("More", systemImage: "ellipsis")
                }
            }
        }
        // The way to say something, over the conversation wherever it is
        // scrolled to, and the review beside it as the one prominent
        // button. Floating on their own, not a bar: a bar's scroll edge
        // dimmed the whole width of the screen under two buttons.
        .overlay(alignment: .bottomTrailing) {
            if let d = detail {
                HStack(spacing: 10) {
                    Button { composing = CommentDraft(text: "") } label: {
                        Label("Comment", glyph: .comment)
                            .font(.body.weight(.semibold))
                            .foregroundStyle(.ink)
                            .padding(.horizontal, 18)
                            .padding(.vertical, 12)
                            .glass(interactive: true)
                    }
                    .buttonStyle(.plain)
                    .disabled(busy == "comment")
                    if !d.offers.isEmpty {
                        Button { voting = true } label: {
                            Text(d.myVote == nil ? "Review" : "Your Review")
                                .font(.body.weight(.semibold))
                                .padding(.horizontal, 8)
                                .padding(.vertical, 5)
                        }
                        .prominentButton()
                        .buttonBorderShape(.capsule)
                        .disabled(busy != nil)
                    }
                }
                .glassGroup(spacing: 10)
                .padding(.horizontal)
                .padding(.bottom, 6)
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
        .sheet(item: $composing) { c in
            CommentEditor(title: "Comment", text: c.text, lost: []) { text in
                change("comment") {
                    try await TrackerCore.pullComment($0, repo: pull.repo, id: pull.id, body: text, thread: nil)
                }
            }
        }
        .sheet(item: $merging) { mode in
            if let d = detail, let m = d.merging {
                MergeSheet(mode: mode, kind: d.kind, base: d.base, merging: m) { how, deleteBranch in
                    merge(mode, how: how, deleteBranch: deleteBranch, m)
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
        .confirmationDialog(confirmTitle, isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
                            titleVisibility: .visible, presenting: confirming) { how in
            if let m = detail?.merging {
                Button(detail.map { MergeWords(kind: $0.kind).method(how) } ?? "Merge") {
                    merge(.now, how: how, deleteBranch: m.deletesBranch ?? true, m)
                }
            }
        } message: { _ in
            if let m = detail?.merging {
                Text([m.deletesBranch == false ? "The branch is kept." : "The branch is deleted after merging.", m.stackSaid]
                    .compactMap { $0 }.joined(separator: " "))
            }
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

    private var confirmTitle: String {
        guard let d = detail else { return "" }
        return "\(MergeWords(kind: d.kind).now) into \(d.base)?"
    }

    // MARK: What it is

    /// Where it is from, its title, where it stands, and which branch goes
    /// into which, in the shape every ticket and pull request opens with.
    private func header(_ d: PullDetail) -> some View {
        DetailHeader(glyph: .pullRequest, overline: "\(d.key) · \(d.repo)", title: d.title) {
            StatePill(detail: d)
            if d.conflicts { WordChip("Conflicts", color: Color.warn) }
            (Text(d.base) + Text(" ← ").foregroundStyle(.dimmer) + Text(d.branch))
                .font(.footnote.monospaced())
                .foregroundStyle(.dim)
                .lineLimit(1)
                .truncationMode(.middle)
                .textSelection(.enabled)
        }
    }

    /// Who opened it, when, and what they said about it.
    private func about(_ d: PullDetail) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 10) {
                Byline(name: d.author?.name ?? "Someone", avatar: d.author?.avatar, me: d.author?.me ?? false, when: ago(d.created))
                if d.body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Text("No description provided.").foregroundStyle(.dim)
                } else {
                    MarkdownText(text: d.body)
                }
            }
            .padding(.vertical, 4)
            ForEach(d.warnings, id: \.self) { Label($0, glyph: .warning).font(.footnote).foregroundStyle(Color.warn) }
        }
    }

    // MARK: Its stack

    /// Every pull request in its stack, the bottom first, as the inbox sets
    /// them in, with this one marked and the others a tap away.
    @ViewBuilder
    private func stack(_ d: PullDetail) -> some View {
        if let rows = stackRows {
            Section {
                ForEach(rows) { row in
                    let here = row.pull.stackID == pull.stackID
                    let line = HStack(spacing: 10) {
                        Image(glyph: .pullRequest)
                            .foregroundStyle(row.pull.draft ? Color.dim : here ? Color.ink : Color.ok)
                        Text(row.pull.key).font(.callout.monospacedDigit()).foregroundStyle(.dim)
                        Text(row.pull.title)
                            .font(.callout.weight(here ? .semibold : .regular))
                            .foregroundStyle(.ink)
                            .lineLimit(1)
                        Spacer(minLength: 0)
                    }
                    .padding(.leading, CGFloat(min(row.depth, 3)) * 18)
                    if here {
                        line
                            .accessibilityAddTraits(.isSelected)
                            .accessibilityHint("This one")
                    } else {
                        NavigationLink(value: row.pull) { line }
                    }
                }
            } header: {
                Text("Stack of \(rows.count)")
            } footer: {
                Text("In the order they merge, top to bottom.")
            }
        }
    }

    // MARK: Its changes

    @ViewBuilder
    private func changes(_ d: PullDetail) -> some View {
        Section {
            if let stored {
                NavigationLink {
                    PullChangesView(tracker: stored, pull: pull, store: store)
                        .environment(drafts)
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        Image(glyph: .diff).foregroundStyle(.dim)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(store.fileCount.map { $0 == 1 ? "1 file changed" : "\($0) files changed" } ?? "Files changed")
                                .foregroundStyle(.ink)
                            if let said = yourReview(d) {
                                Text(said).font(.subheadline).foregroundStyle(.dim)
                            }
                        }
                        Spacer(minLength: 8)
                        if let a = d.additions, let r = d.deletions {
                            (Text("+\(a)").foregroundStyle(Color.ok) + Text(" −\(r)").foregroundStyle(Color.bad))
                                .font(.subheadline.monospacedDigit())
                        }
                    }
                }
            }
            if let commits = store.commits, !commits.isEmpty {
                NavigationLink {
                    PullCommitsView(commits: commits, tracker: stored, pull: pull, store: store)
                        .environment(drafts)
                        .environment(\.peopleTracker, stored)
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        Image(glyph: .commit).foregroundStyle(.dim)
                        Text(commits.count == 1 ? "1 commit" : "\(commits.count) commits").foregroundStyle(.ink)
                        Spacer(minLength: 8)
                        if let last = commits.last, !ago(last.at).isEmpty {
                            Text(ago(last.at)).font(.subheadline).foregroundStyle(.dim)
                        }
                    }
                }
            }
            if drafts.review != nil {
                NavigationLink {
                    CanvasForm {
                        DraftsSection(detail: d, pull: pull, tracker: stored, store: drafts, pullStore: store)
                    }
                    .navigationTitle("Review Drafts")
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar(.hidden, for: .tabBar)
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        Image(glyph: .review).foregroundStyle(.dim)
                        Text("Review drafts").foregroundStyle(.ink)
                        Spacer(minLength: 8)
                        Text("\(drafts.kept.count)").font(.subheadline.monospacedDigit()).foregroundStyle(.dim)
                    }
                }
            }
        } header: {
            Text("Changes")
        }
    }

    /// Where your own review stands, under the files, as GitHub's app says it.
    private func yourReview(_ d: PullDetail) -> String? {
        switch d.myVote {
        case "approved": "You approved these changes"
        case "suggestions": "You approved with suggestions"
        case "changes-requested": "You asked for changes"
        case "waiting": "You're waiting for the author"
        case "rejected": "You rejected these changes"
        default: nil
        }
    }

    // MARK: Where it stands

    @ViewBuilder
    private func status(_ d: PullDetail) -> some View {
        Section {
            reviews(d)
            if !d.checks.isEmpty { checks(d) }
            if let m = d.merging { mergeRows(d, m) }
        } header: {
            Text("Status")
        }
    }

    @ViewBuilder
    private func reviews(_ d: PullDetail) -> some View {
        let verdicts = d.reviewers.map(\.verdict)
        let (glyph, color): (Glyph, Color) =
            verdicts.contains { ["changes-requested", "rejected"].contains($0) } ? (.failing, Color.bad)
            : !verdicts.isEmpty && verdicts.allSatisfy { ["approved", "suggestions"].contains($0) } ? (.passing, Color.ok)
            : (.pending, Color.attention)
        let approved = verdicts.filter { ["approved", "suggestions"].contains($0) }.count
        StatusSummary(glyph: glyph, color: color, title: "Reviews",
                      detail: d.reviewers.isEmpty ? "No reviewers" : "\(approved) of \(d.reviewers.count) approved",
                      open: d.reviewers.isEmpty ? nil : $showReviewers)
        if showReviewers {
            ForEach(Array(d.reviewers.enumerated()), id: \.offset) { _, r in
                HStack(spacing: 10) {
                    Image(glyph: verdictGlyph(r.verdict))
                        .foregroundStyle(verdictColor(r.verdict))
                        .frame(width: 22)
                    PersonTile(name: r.who.name, avatar: r.who.avatar, size: 26)
                    Text(r.who.me ? "\(r.who.name) (you)" : r.who.name).foregroundStyle(.ink).lineLimit(1)
                    if r.required { WordChip("required") }
                    Spacer(minLength: 8)
                    Text(verdictSaid(r.verdict)).font(.footnote).foregroundStyle(verdictColor(r.verdict)).lineLimit(1)
                }
                .padding(.leading, 34)
                .accessibilityElement(children: .combine)
            }
        }
        if !d.offers.isEmpty {
            Button { voting = true } label: {
                Text(d.myVote == nil ? "Review Changes" : "Change Your Review").frame(maxWidth: .infinity)
            }
            .buttonStyle(.bordered)
            .padding(.leading, 34)
            .disabled(busy != nil)
        }
    }

    @ViewBuilder
    private func checks(_ d: PullDetail) -> some View {
        let failing = d.checks.filter { $0.state == "failing" }.count
        let pending = d.checks.filter { $0.state == "pending" }.count
        let passing = d.checks.filter { $0.state == "passing" }.count
        StatusSummary(glyph: failing > 0 ? .failing : pending > 0 ? .pending : .passing,
                      color: failing > 0 ? Color.bad : pending > 0 ? Color.working : Color.ok,
                      title: "Checks",
                      detail: failing > 0 ? "\(failing) failing" : pending > 0 ? "\(pending) in progress"
                          : "\(passing) passed",
                      open: $showChecks)
        if showChecks {
            // Failing first: what needs looking at.
            let order = ["failing": 0, "pending": 1, "passing": 2]
            ForEach(Array(d.checks.sorted { (order[$0.state] ?? 3) < (order[$1.state] ?? 3) }.enumerated()),
                    id: \.offset) { _, c in
                let open = c.run.map(openRuns.contains) ?? false
                HStack(spacing: 10) {
                    Image(glyph: checkIcon(c.state)).foregroundStyle(checkColor(c.state)).frame(width: 22)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(c.name).font(.callout).foregroundStyle(.ink).lineLimit(1)
                        if let detail = c.detail, !detail.isEmpty {
                            Text(detail).font(.caption).foregroundStyle(.dim).lineLimit(1)
                        }
                    }
                    if c.required { WordChip("required") }
                    Spacer()
                    if let url = c.url.flatMap(URL.init(string:)) {
                        Button { openURL(url) } label: { Image(systemName: "arrow.up.right.square") }
                            .buttonStyle(.borderless)
                            .accessibilityLabel("Open \(c.name)")
                    }
                    if c.run != nil {
                        Image(systemName: "chevron.right")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.dim)
                            .rotationEffect(.degrees(open ? 90 : 0))
                    }
                }
                .padding(.leading, 34)
                .contentShape(Rectangle())
                .onTapGesture {
                    guard let run = c.run else { return }
                    withAnimation(.snappy) {
                        if openRuns.contains(run) { openRuns.remove(run) } else { openRuns.insert(run) }
                    }
                }
                .accessibilityAddTraits(c.run != nil ? .isButton : [])
                .accessibilityHint(c.run != nil ? (open ? "Hides its steps" : "Shows its steps") : "")
                if open, let run = c.run, let stored {
                    CheckSteps(stored: stored, pull: d.id, run: run)
                        .padding(.leading, 66)
                }
            }
        }
    }

    /// Whether it can merge, and the button that merges it: the forge's
    /// first way of merging on it, with the others behind the gear.
    @ViewBuilder
    private func mergeRows(_ d: PullDetail, _ m: PullMerging) -> some View {
        let words = MergeWords(kind: d.kind)
        let held = holding(d)
        let (glyph, color, title, said): (Glyph, Color, String, String) =
            d.state != "open" ? (.merge, Color.dim, d.state == "merged" ? "Merged" : "Closed", "Nothing left to merge.")
            : d.draft ? (.pending, Color.dim, "Draft", "A draft can't be merged until it's published.")
            : d.conflicts ? (.failing, Color.warn, "This branch has conflicts", "It conflicts with \(d.base), so it can't merge as it stands.")
            : m.auto != nil ? (.autoMerge, Color.ok, words.isSet, autoSaid(m, words))
            : held.map { ($0.bad ? .failing : .pending, $0.bad ? Color.bad : Color.attention, $0.title, $0.said) }
            ?? (m.methods.isEmpty ? (.pending, Color.dim, "Can't be merged from here", "This account can't merge it.")
                : (.passing, Color.ok, "Ready to merge",
                   d.checks.contains { $0.state == "failing" } ? "Only optional checks are failing." : "Its checks and reviews let it merge."))
        StatusSummary(glyph: glyph, color: color, title: title, detail: nil, open: nil, busy: busy == "merge",
                      subtitle: stackSaid(d).map { "\(said) \($0)" } ?? said)
        if d.state == "open", !d.draft, let first = m.methods.first {
            HStack(spacing: 10) {
                Button { confirming = first } label: {
                    // Text, not a Label: in a list row the label's icon is
                    // laid out but not drawn, which pushes the title off centre.
                    Text(words.method(first)).frame(maxWidth: .infinity)
                }
                .prominentButton()
                Button { merging = .now } label: {
                    Image(systemName: "gearshape")
                }
                .buttonStyle(.bordered)
                .accessibilityLabel("Merge Options")
            }
            .padding(.leading, 34)
            .disabled(busy != nil)
            .listRowSeparator(.hidden, edges: .top)
            if m.auto != nil {
                Button(words.cancel, systemImage: "xmark.circle", role: .destructive) { cancelling = true }
                    .padding(.leading, 34)
                    .disabled(busy != nil)
            } else if m.canAuto {
                Button(words.auto, glyph: .autoMerge) { merging = .auto }
                    .padding(.leading, 34)
                    .disabled(busy != nil)
            } else if m.stack != nil {
                Text("GitHub has no auto-merge for a stack").font(.caption).foregroundStyle(.dim)
                    .padding(.leading, 34)
            }
        }
    }

    /// What it is stacked on, when that one is still open: merging a
    /// stacked one first puts it into that one's branch, which is the forge's
    /// doing and rarely what was meant.
    private func stackSaid(_ d: PullDetail) -> String? {
        guard d.state == "open", let on = stackedOn(d) else { return nil }
        if d.merging?.stack?.isEmpty == false {
            return "Stacked on \(on.key), which GitHub merges with it."
        }
        let root = stackRows?.first?.pull.base
        let not = root.map { $0 != on.branch ? ", not \($0)" : "" } ?? ""
        return "Stacked on \(on.key), which merges first. Merged now, it goes into \(on.branch)\(not)."
    }

    /// The first thing holding an open pull request back, as the desktop's
    /// merge card says it: whether it is a no (`bad`) or still to come.
    private func holding(_ d: PullDetail) -> (bad: Bool, title: String, said: String)? {
        let plural = { (n: Int, one: String, many: String) in n == 1 ? one : many }
        let failing = d.checks.filter { $0.state == "failing" && $0.required }.count
        if failing > 0 {
            return (true, "Checks failing", "\(failing) required \(plural(failing, "check is", "checks are")) failing.")
        }
        let asking = d.reviewers.filter { ["changes-requested", "waiting", "rejected"].contains($0.verdict) }
        if !asking.isEmpty {
            let who = asking.map { $0.who.me ? "You" : $0.who.name }.joined(separator: ", ")
            return (true, "Changes requested", "\(who) \(plural(asking.count, "has", "have")) asked for changes.")
        }
        let approving = ["approved", "suggestions"]
        let required = d.reviewers.filter { $0.required && !approving.contains($0.verdict) }.count
        if required > 0 {
            return (false, "Approval required", "\(required) required \(plural(required, "review is", "reviews are")) still to come.")
        }
        let running = d.checks.filter { $0.state == "pending" && $0.required }.count
        if running > 0 {
            return (false, "Checks running", "Waiting for \(running) required \(plural(running, "check", "checks")).")
        }
        if !d.reviewers.contains(where: { approving.contains($0.verdict) }), d.reviewers.contains(where: { !$0.group }) {
            return (false, "Review required", "Nobody has approved it yet.")
        }
        return nil
    }

    private func autoSaid(_ m: PullMerging, _ words: MergeWords) -> String {
        guard let auto = m.auto else { return "" }
        let parts = [auto.by.map { "by \($0.me ? "you" : $0.name)" },
                     auto.method.map(words.method),
                     auto.deleteBranch ? "deletes the branch" : nil].compactMap { $0 }
        return parts.isEmpty ? "It merges once it can." : parts.joined(separator: " · ")
    }

    /// Merging with the big button merges at once, the forge's first way,
    /// with the head it was read at so a push since is refused; the gear
    /// asks which way first.
    private func merge(_ mode: MergeSheet.Mode, how: String, deleteBranch: Bool, _ m: PullMerging) {
        change("merge") {
            switch mode {
            case .now:
                try await TrackerCore.pullMerge($0, repo: pull.repo, id: pull.id, how: how, head: m.head,
                                                deleteBranch: deleteBranch, with: m.stack ?? [])
            case .auto:
                try await TrackerCore.pullAutoMerge($0, repo: pull.repo, id: pull.id, how: how,
                                                    deleteBranch: deleteBranch)
            }
        }
    }

    // MARK: What was said

    @ViewBuilder
    private func conversation(_ d: PullDetail) -> some View {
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

    /// GitHub has no replies to a comment on the pull request itself, so the
    /// way to answer one is the forge's own: quote it in a new one.
    private func quote(_ c: PullComment) {
        let quoted = c.body.trimmingCharacters(in: .whitespacesAndNewlines)
            .split(separator: "\n", omittingEmptySubsequences: false)
            .map { $0.isEmpty ? ">" : "> \($0)" }
            .joined(separator: "\n")
        composing = CommentDraft(text: quoted + "\n\n")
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

/// A comment being written on the pull request, and what it starts with: a
/// quote of another, or nothing.
private struct CommentDraft: Identifiable {
    let id = UUID()
    let text: String
}

/// One line of where it stands: a mark in the state's colour, what it is, a
/// word on it, and, where there is more, folding it open.
private struct StatusSummary: View {
    let glyph: Glyph
    let color: Color
    let title: String
    let detail: String?
    /// Whether what is under it is shown; `nil` when there is nothing under it.
    let open: Binding<Bool>?
    var busy = false
    /// A sentence under the title, as the merge's state has.
    var subtitle: String?

    var body: some View {
        HStack(alignment: subtitle == nil ? .center : .firstTextBaseline, spacing: 12) {
            Image(glyph: glyph).font(.title3).foregroundStyle(color).frame(width: 22)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.body.weight(.semibold)).foregroundStyle(.ink)
                if let subtitle { Text(subtitle).font(.subheadline).foregroundStyle(.dim) }
            }
            Spacer(minLength: 8)
            if busy { Sprout().foregroundStyle(Color.dim) }
            if let detail { Text(detail).font(.subheadline).foregroundStyle(.dim).lineLimit(1) }
            if let open {
                Image(systemName: "chevron.down")
                    .font(.footnote.weight(.semibold))
                    .rotationEffect(.degrees(open.wrappedValue ? 180 : 0))
                    .foregroundStyle(.dim)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { if let open { withAnimation { open.wrappedValue.toggle() } } }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(open == nil ? [] : .isButton)
        .accessibilityValue(open.map { $0.wrappedValue ? "Expanded" : "Collapsed" } ?? "")
    }
}

/// Where a pull request stands, in the pill a ticket's status is in: open in
/// green, and a draft, a merged one or a closed one grey.
private struct StatePill: View {
    let detail: PullDetail

    var body: some View {
        let d = detail
        if d.state != "open" {
            WordChip(d.state.prefix(1).uppercased() + d.state.dropFirst())
        } else if d.draft {
            WordChip("Draft")
        } else {
            WordChip("Open", color: Color.ok)
        }
    }
}

/// A reviewer's verdict as a mark.
private func verdictGlyph(_ v: String) -> Glyph {
    switch v {
    case "approved", "suggestions": .passing
    case "changes-requested", "rejected": .failing
    case "commented": .comment
    default: .pending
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
                    if let b = store.busy, [t.id, t.resolve].contains(b) { Sprout().foregroundStyle(Color.dim) }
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
                    Byline(name: t.author?.name ?? "Someone", avatar: t.author?.avatar, me: t.author?.me ?? false, when: ago(t.at))
                    WordChip(verdictSaid(v), color: verdictColor(v))
                }
            } else {
                ForEach(Array(t.comments.enumerated()), id: \.offset) { _, c in said(c) }
            }
        }
        .swipeActions {
            if t.canReply, !folded { Button("Reply", systemImage: "arrowshape.turn.up.left") { writing.replying = t }.tint(Color.accentFill) }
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
                Byline(name: c.author?.name ?? "Someone", avatar: c.author?.avatar, me: c.author?.me ?? false, when: ago(c.created),
                       note: c.edited != nil ? "· edited" : nil)
                if let v = t.verdict { WordChip(verdictSaid(v), color: verdictColor(v)) }
                Spacer()
                if let id = c.id, store.busy == id { Sprout().foregroundStyle(Color.dim) }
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
struct MergeWords {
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

extension PullMerging {
    /// The ones below it in its stack that GitHub merges with it, said.
    var stackSaid: String? {
        guard let stack, !stack.isEmpty else { return nil }
        return "GitHub merges \(stack.map { "#\($0)" }.joined(separator: ", ")) below it in the stack too."
    }
}

/// Merging now, or once it can: which way, and whether the branch goes.
struct MergeSheet: View {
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
                        // One with others below it goes into the stack's base, not its own.
                        let into = merging.stackSaid == nil ? " into \(base)" : ""
                        Text(["Merges \(head.prefix(7))\(into).", merging.stackSaid,
                              "If anything was pushed since, it is refused: refresh and look again."]
                            .compactMap { $0 }.joined(separator: " "))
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
struct VoteSheet: View {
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
struct PullFileDiffView: View {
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
    @State private var commenting: LineTarget?
    @State private var listing = false
    @AppStorage(DiffModel.hideWhitespaceKey) private var hideWhitespace = true
    @AppStorage("diff.wrap") private var wrap = false

    private var threads: [PullThread] { store.threads(on: file.path) }
    @Environment(DraftsStore.self) private var drafts: DraftsStore?
    /// Folded shut from its header, as among the rest of the files.
    @State private var shut = false

    var body: some View {
        Loaded(value: diff, error: error, canvas: false) { diff in
            if diff.binary {
                ContentUnavailableView("Binary file", image: Glyph.binary.name,
                                       description: Text("There's no diff to show."))
            } else if let model {
                VStack(spacing: 0) {
                    // The header it has in Files Changed.
                    DiffFileHeader(path: file.path, shut: shut, additions: file.additions ?? model.added,
                                   deletions: file.deletions ?? model.removed) {
                        shut.toggle()
                    } extras: {
                        // Its threads, open ones in the warning colour, as in Files Changed.
                        if !threads.isEmpty {
                            let open = threads.filter { !$0.resolved }.count
                            Button { listing = true } label: {
                                Label("\(open > 0 ? open : threads.count)", glyph: .reviewComment)
                                    .labelStyle(.titleAndIcon)
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(open > 0 ? Color.warn : Color.dim)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("\(threads.count) threads, \(open) open")
                        }
                    } actions: {
                        if !threads.isEmpty { Button("Threads", glyph: .reviewComment) { listing = true } }
                        Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = barePath(file.path) }
                    }
                    if shut {
                        Spacer()
                    } else {
                        DiffLines(model: model, jump: $jump, tap: { line in
                            commenting = LineTarget(file: file, line: line)
                        }) { line, layout in
                            PullRemarks(line: line, layout: layout, path: file.path, threads: threads, drafts: drafts) {
                                listing = true
                            }
                        }
                        // Compared again, its folds are in other places.
                        .id(hideWhitespace)
                    }
                }
            }
        }
        .groveCanvas()
        .navigationTitle((file.path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            DiffTitle(title: (file.path as NSString).lastPathComponent,
                      under: file.oldPath.map { "\(barePath($0)) → \(barePath(file.path))" }
                          ?? diff.map { "\($0.originalLabel) → \($0.modifiedLabel)" })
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
                } label: {
                    Label("View", systemImage: "gearshape")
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
        .sheet(isPresented: $listing) {
            PullThreadsSheet(file: file, store: store, writing: listed)
        }
        .pullWriting(writing, store: store)
        .task {
            do {
                let d = try await TrackerCore.pullFile(tracker, files: files, file: file)
                model = DiffModel(original: d.original, modified: d.modified, hideWhitespace: hideWhitespace)
                diff = d
                if let line { jump = model?.all.first { $0.new == line }?.id }
                model?.syntax = await DiffSyntax.of(original: d.original, modified: d.modified, path: file.path)
            } catch {
                self.error = error.userMessage
            }
        }
        // The same two sides, compared again: there is nothing to fetch.
        .onChange(of: hideWhitespace) {
            guard let diff else { return }
            model = DiffModel(original: diff.original, modified: diff.modified, hideWhitespace: hideWhitespace,
                              syntax: model?.syntax)
            jump = nil
        }
    }
}

/// A pull request opened from a worktree that is on it rather than from the
/// inbox: the same screen, starting its own work where the inbox would.
extension View {
    /// A screen's title and where it is -- a pull request's repository, a
    /// session's project and branch -- as GitHub's app heads one. On iOS 26
    /// the bar's own title and subtitle, which it truncates short of its
    /// buttons; a title view there took the width of its whole title, running
    /// under the menu button and off the screen.
    @ViewBuilder
    func barTitle(_ title: String, under repo: String) -> some View {
        if #available(iOS 26, *) {
            navigationTitle(title).navigationSubtitle(repo)
        } else {
            navigationTitle(title).toolbar {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 1) {
                        Text(title).font(.headline).foregroundStyle(.ink).lineLimit(1)
                        Text(repo).font(.caption).foregroundStyle(.dim).lineLimit(1)
                    }
                }
            }
        }
    }
}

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

/// A check run's steps, read when its check is opened and again while it
/// runs.
private struct CheckSteps: View {
    let stored: StoredTracker
    let pull: String
    let run: String
    @State private var got: PullCheckRun?
    @State private var failed: String?

    var body: some View {
        Group {
            if let got, !got.steps.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(got.steps, id: \.number) { s in
                        HStack(spacing: 8) {
                            Image(glyph: glyph(s.state)).font(.caption).foregroundStyle(color(s.state)).frame(width: 16)
                            Text(s.name).font(.footnote).foregroundStyle(.ink).lineLimit(1)
                            Spacer()
                            if let took = took(s) {
                                Text(took).font(.caption).monospacedDigit().foregroundStyle(.dim)
                            }
                        }
                    }
                }
            } else if let got {
                Text(got.note ?? got.summary ?? "It has no steps; its page says more.")
                    .font(.footnote).foregroundStyle(.dim).lineLimit(4)
            } else if let failed {
                Text(failed).font(.footnote).foregroundStyle(Color.bad)
            } else {
                ProgressView().controlSize(.small)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task(id: run) {
            while !Task.isCancelled {
                do {
                    let r = try await TrackerCore.pullCheck(stored, id: pull, run: run)
                    got = r
                    failed = nil
                    if r.state != "pending" { return }
                } catch {
                    failed = error.userMessage
                    return
                }
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    private func took(_ s: PullCheckStep) -> String? {
        guard let a = s.started.flatMap(ISO8601DateFormatter.lenient),
              let b = s.completed.flatMap(ISO8601DateFormatter.lenient) else { return nil }
        return ChatFormat.duration(Int64(max(0, b.timeIntervalSince(a)) * 1000))
    }

    private func glyph(_ s: String) -> Glyph {
        switch s {
        case "passing": .passing
        case "failing": .failing
        case "pending": .pending
        default: .skipped
        }
    }

    private func color(_ s: String) -> Color {
        switch s {
        case "passing": Color.ok
        case "failing": Color.bad
        case "pending": Color.working
        default: Color.dim
        }
    }
}
