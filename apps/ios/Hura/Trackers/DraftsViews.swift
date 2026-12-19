import HuraKit
import SwiftUI

/// A review session's drafts, in the phone's pull request view, and a
/// review of the session's own work in its Git pane: the desktop's
/// `Drafts.tsx`. Read from the session's server every few seconds while the
/// pull request is open, since the agent keeps filing them while you read;
/// each one rewritten, given another severity, dismissed or restored, or
/// asked about; your own beside them; the kept ones published as one review.
@MainActor @Observable final class DraftsStore {
    var review: Review?
    var error: String?
    /// Which change is in flight: a draft's id, `add`, `recheck`, `publish`.
    var busy: String?
    @ObservationIgnored private var on: (server: Server, name: String)?

    func attach(_ on: (server: Server, name: String)?) {
        guard self.on?.name != on?.name || self.on?.server.id != on?.server.id else { return }
        self.on = on
        review = nil
    }

    var kept: [ReviewDraft] { review?.drafts.filter { $0.state == "draft" } ?? [] }
    /// Which kind of review to keep: a pull request's, or one of the
    /// session's own work, which the Git pane shows before there is one.
    @ObservationIgnored var own = false

    /// The drafts on one file, by its path as either forge writes it.
    func drafts(on path: String) -> [ReviewDraft] {
        review?.drafts.filter { $0.path == barePath(path) && $0.state != "published" } ?? []
    }

    func load() async {
        guard let on else { return }
        do {
            let r = try await on.server.api.review(on.name)
            review = (own ? r.pull == nil : r.pull != nil) ? r : nil
            error = nil
        } catch {
            // A session still starting, or one whose host is older than
            // drafts, has none; said only once there were some.
            if review != nil { self.error = error.userMessage }
        }
    }

    /// Read now, and again every few seconds for as long as the view is;
    /// every half minute while a review of the session's own work has not
    /// begun, since one may, from another window.
    func poll() async {
        while !Task.isCancelled {
            await load()
            let idle = own && (review?.local == nil)
            try? await Task.sleep(for: .seconds(idle ? 30 : 4))
        }
    }

    @discardableResult
    func change(_ c: ReviewChange) async -> Bool {
        guard let on else { return false }
        busy = c.id ?? c.do
        defer { busy = nil }
        do {
            try await on.server.api.changeReview(on.name, c)
            await load()
            error = nil
            return true
        } catch {
            self.error = error.userMessage
            return false
        }
    }
}

func severityColor(_ s: String) -> Color {
    switch s {
    case "blocking": .bad
    case "risk": .warn
    case "question": .accentColor
    default: .dim
    }
}

let severities = ["blocking", "risk", "nit", "question"]

/// One draft: how much it matters, where, what it says, its questions and
/// answers, and what can be done to it, in its menu.
struct DraftRow: View {
    let draft: ReviewDraft
    let store: DraftsStore
    var outdated = false
    @State private var rewriting = false
    @State private var asking = false

    private var done: Bool { draft.state == "published" }
    private var gone: Bool { draft.state == "dismissed" }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                WordChip(draft.severity.capitalized, color: severityColor(draft.severity))
                if draft.path != nil {
                    Text(draft.place).font(.caption.monospaced()).foregroundStyle(.dim).lineLimit(1).truncationMode(.head)
                }
                // Who wrote it, as its thread says who said what; not on a
                // reviewer's, whose every draft is the reviewer's.
                if !draft.byReviewer {
                    Text(draft.who(draft.origin))
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(draft.origin == "agent" ? Color.accentColor : Color.dim)
                }
                Spacer(minLength: 4)
                Text([draft.edited ? "edited" : nil,
                      outdated && !done ? "older commit" : nil,
                      !gone && draft.resolved != nil ? "fixed" : nil,
                      !gone && draft.resolved == nil && draft.handed != nil ? "with the agent" : nil,
                      done ? "published" : nil,
                      gone ? "dismissed" : nil].compactMap { $0 }.joined(separator: " · "))
                    .font(.caption2)
                    .foregroundStyle(outdated && !done ? Color.warn : Color.dim)
                if store.busy == draft.id { Spinner().foregroundStyle(Color.dim) }
            }
            if !gone {
                MarkdownText(text: draft.body)
                ForEach(Array(draft.thread.enumerated()), id: \.offset) { _, t in
                    VStack(alignment: .leading, spacing: 1) {
                        Text(draft.who(t.by)).font(.caption2.weight(.semibold))
                            .foregroundStyle(t.by == "agent" ? Color.accentColor : Color.dim)
                        MarkdownText(text: t.text)
                    }
                    .padding(.leading, 10)
                }
                if draft.waiting {
                    Text("The \(draft.who("agent").lowercased()) is answering…").font(.caption).italic().foregroundStyle(.dimmer).padding(.leading, 10)
                }
            }
        }
        .opacity(gone ? 0.55 : 1)
        .contextMenu { menu }
        .swipeActions(edge: .trailing) {
            if !done {
                Button(gone ? "Keep" : "Dismiss", systemImage: gone ? "arrow.uturn.backward" : "trash") {
                    Task { await store.change(.edit(draft.id, state: gone ? "draft" : "dismissed")) }
                }
                .tint(gone ? Color.accentFill : .bad)
            }
        }
        .swipeActions(edge: .leading) {
            if !done && !gone {
                Button("Ask", systemImage: "questionmark.bubble") { asking = true }.tint(Color.accentFill)
            }
        }
        .sheet(isPresented: $rewriting) {
            CommentEditor(title: "Rewrite Draft", text: draft.body, lost: []) { text in
                Task { await store.change(.edit(draft.id, body: text)) }
            }
        }
        .sheet(isPresented: $asking) {
            CommentEditor(title: "Ask the \(draft.who("agent"))", text: "", lost: []) { text in
                Task { await store.change(.ask(draft.id, text)) }
            }
        }
    }

    @ViewBuilder
    private var menu: some View {
        if !done && !gone {
            Button("Rewrite", systemImage: "pencil") { rewriting = true }
            Button("Ask the \(draft.who("agent"))", systemImage: "questionmark.bubble") { asking = true }
            Menu("Severity") {
                ForEach(severities, id: \.self) { s in
                    Button(s.capitalized) { Task { await store.change(.edit(draft.id, severity: s)) } }
                }
            }
        }
        if !done {
            Button(gone ? "Keep It After All" : "Dismiss", systemImage: gone ? "arrow.uturn.backward" : "trash",
                   role: gone ? nil : .destructive) {
                Task { await store.change(.edit(draft.id, state: gone ? "draft" : "dismissed")) }
            }
        }
        Button("Copy", systemImage: "doc.on.doc") { UIPasteboard.general.string = draft.body }
    }
}

/// The verdicts a review can be published with on this forge, with what the
/// agent's suggestion means among them.
private func verdictChoices(_ d: PullDetail) -> [(value: String, label: String)] {
    var out: [(String, String)] = [("comment", "Comment only")]
    for v in d.offers where v != "pending" {
        out.append((v, verdictGive(v)))
    }
    return out
}

private func suggestedVerdict(_ d: PullDetail, _ v: String?) -> String {
    switch v {
    case "approve": d.offers.contains("approved") ? "approved" : "comment"
    case "request-changes":
        d.offers.contains("changes-requested") ? "changes-requested" : d.offers.contains("waiting") ? "waiting" : "comment"
    default: "comment"
    }
}

/// Every draft, the summary, and publishing the kept ones.
struct DraftsSection: View {
    let detail: PullDetail
    let pull: PullRequestSummary
    let tracker: StoredTracker?
    let store: DraftsStore
    let pullStore: PullStore
    @State private var body_: String?
    @State private var verdict: String?
    @State private var said: String?
    @State private var adding = false

    var body: some View {
        if let review = store.review {
            let head = detail.merging?.head
            let old = store.kept.filter { $0.behind(head) }
            let text = Binding(get: { body_ ?? review.summary?.body ?? "" }, set: { body_ = $0 })
            let choices = verdictChoices(detail)
            let chosen = Binding(get: { verdict ?? suggestedVerdict(detail, review.summary?.verdict) }, set: { verdict = $0 })
            if let e = store.error {
                Section { Text(e).font(.footnote).foregroundStyle(Color.bad) }
            }
            if let head, !old.isEmpty {
                Section {
                    Text("\(old.count == 1 ? "One draft was" : "\(old.count) drafts were") written at \(old[0].head!.prefix(7)), and the pull request is at \(head.prefix(7)) now; \(old.count == 1 ? "its" : "their") lines may have moved.")
                        .font(.footnote)
                    Button("Review What Changed") {
                        Task { await store.change(.recheck(from: old[0].head, to: head)) }
                    }
                    .disabled(store.busy != nil)
                }
            }
            Section {
                TextField("What the review says as a whole (Markdown)", text: text, axis: .vertical).lineLimit(2...8)
                Picker("Verdict", selection: chosen) {
                    ForEach(choices, id: \.value) { Text($0.label).tag($0.value) }
                }
                Button {
                    publish(text: text.wrappedValue, verdict: chosen.wrappedValue == "comment" ? nil : chosen.wrappedValue)
                } label: {
                    if store.busy == "publish" { Spinner() } else { Label("Publish", systemImage: "icloud.and.arrow.up") }
                }
                .disabled(detail.state != "open" || store.busy != nil || (store.kept.isEmpty && text.wrappedValue.isEmpty))
            } header: {
                Text("Review · \(store.kept.count) kept")
            } footer: {
                if let said { Text(said) }
            }
            Section("On the whole") {
                ForEach(review.drafts.filter { $0.path == nil }) { DraftRow(draft: $0, store: store) }
                Button("Add a Comment of Your Own", systemImage: "plus") { adding = true }
            }
            ForEach(files(review), id: \.self) { path in
                Section(path) {
                    ForEach(review.drafts.filter { $0.path == path }.sorted { ($0.line ?? 0) < ($1.line ?? 0) }) { d in
                        DraftRow(draft: d, store: store, outdated: d.behind(head))
                    }
                }
            }
            .sheet(isPresented: $adding) {
                CommentEditor(title: "Your Comment", text: "", lost: []) { text in
                    Task { await store.change(.add(path: nil, line: nil, body: text, severity: "question")) }
                }
            }
        } else {
            Section {
                Text(store.error ?? "The review has not started yet. Its drafts appear here as the agent files them.")
                    .font(.footnote).foregroundStyle(.dim)
            }
        }
    }

    private func files(_ r: Review) -> [String] {
        var seen = Set<String>()
        return r.drafts.compactMap(\.path).filter { seen.insert($0).inserted }
    }

    private func publish(text: String, verdict: String?) {
        guard let tracker else { return }
        let kept = store.kept
        store.busy = "publish"
        said = nil
        Task {
            defer { store.busy = nil }
            do {
                let answer = try await TrackerCore.pullReview(
                    tracker, repo: pull.repo, id: pull.id,
                    review: PullSubmission(body: text, verdict: verdict, comments: kept.map(PullReviewComment.init)))
                for id in answer.done { await store.change(.published(id)) }
                var words = answer.error.map { "Published \(answer.done.count) of \(kept.count), then: \($0)" }
                    ?? "Published \(answer.done.count) \(answer.done.count == 1 ? "comment" : "comments")."
                if !answer.folded.isEmpty {
                    words += " \(answer.folded.count) on lines outside the diff, which GitHub does not take, went in the review's text."
                }
                said = words
                if answer.error == nil { body_ = "" }
                await pullStore.load(tracker, pull)
            } catch {
                said = error.userMessage
            }
        }
    }
}

/// A draft under its line in a file's diff: what it says, shortly; tapped, it
/// opens whole with what can be done to it.
struct DraftRemark: View {
    let draft: ReviewDraft
    let store: DraftsStore
    var wide = false
    @State private var open = false

    var body: some View {
        Button { open = true } label: {
            HStack(alignment: .top, spacing: 6) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(draft.severity.capitalized) · \(draft.who(draft.origin).lowercased())\(draft.thread.isEmpty ? "" : " · \(draft.thread.count) said")\(draft.state == "dismissed" ? " · dismissed" : "")")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(severityColor(draft.severity))
                    Text(draft.body).font(.caption).lineLimit(draft.state == "dismissed" ? 1 : 5)
                }
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: wide ? .infinity : 260, alignment: .leading)
            }
            .padding(6)
            .background(Color.dim.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
            .opacity(draft.state == "dismissed" ? 0.55 : 1)
        }
        .buttonStyle(.plain)
        .sheet(isPresented: $open) {
            NavigationStack {
                List { DraftRow(draft: store.review?.drafts.first { $0.id == draft.id } ?? draft, store: store) }
                    .navigationTitle(draft.place)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { open = false } } }
            }
            .presentationDetents([.medium, .large])
        }
    }
}
