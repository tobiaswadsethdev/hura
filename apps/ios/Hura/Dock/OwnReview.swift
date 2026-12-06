import HuraKit
import SwiftUI

/// A review of the session's own work, in its Git pane: the desktop's
/// `OwnReview`. A second agent in the session's host, the reviewer, reads what
/// the branch has done and files drafts; one round started from here, or a
/// loop of them, which ends by itself. The kept drafts go to the session's
/// agent to fix, and each opens its file's diff at its line.
struct OwnReviewSection: View {
    let server: Server
    let name: String
    let store: DraftsStore
    @State private var how = "once"
    /// The reviewer's model; empty for the session's own.
    @State private var model = ""

    private static let models = [("", "Same as Session"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")]

    var body: some View {
        let review = store.review
        let looping = review?.looping ?? false
        let going = review?.going ?? false
        let kept = review?.kept ?? []
        let fresh = review?.toHandOver ?? []
        Section {
            if let e = store.error {
                Text(e).font(.footnote).foregroundStyle(Color.bad)
            }
            if !looping {
                Picker("Rounds", selection: $how) {
                    Text("One Round").tag("once")
                    Text("Rounds, You Hand Over").tag("loop")
                    Text("Rounds Until Clean").tag("auto")
                }
                .disabled(store.busy != nil || going)
                Picker("Reviewer", selection: $model) {
                    ForEach(Self.models, id: \.0) { Text($0.1).tag($0.0) }
                }
                .disabled(store.busy != nil || going)
            }
            if looping {
                Button(role: .destructive) {
                    Task { await store.change(.stop) }
                } label: {
                    HStack {
                        Label("Stop", systemImage: "stop.circle")
                        if store.busy == "stop" { Spacer(); Spinner() }
                    }
                }
                .disabled(store.busy != nil)
            } else {
                Button {
                    let on = model.isEmpty ? nil : model
                    Task { await store.change(how == "once" ? .round(model: on) : .loop(auto: how == "auto", model: on)) }
                } label: {
                    HStack {
                        Label(start(review), systemImage: "checklist")
                        if going || store.busy == "round" || store.busy == "loop" { Spacer(); Spinner() }
                    }
                }
                .disabled(store.busy != nil || going)
            }
            if let review, let loop = review.loop, loop.shown(review) {
                Text(loop.line(review)).font(.footnote).foregroundStyle(.dim)
            }
            if let review, let last = review.last {
                Text(last.line(review)).font(.footnote).foregroundStyle(.dim)
            }
            // By hand, or when a loop waits on you; a loop that hands over by
            // itself, or waits on the agent, is not to be raced.
            if !fresh.isEmpty && (!looping || review?.loop?.waiting == "you") {
                Button {
                    Task { await store.change(.handover) }
                } label: {
                    HStack {
                        Label(fresh.count == 1 ? "Fix This" : "Fix These \(fresh.count)", systemImage: "wrench.and.screwdriver")
                        if store.busy == "handover" { Spacer(); Spinner() }
                    }
                }
                .disabled(store.busy != nil)
            }
        } header: {
            HStack {
                Text(kept.isEmpty ? "Review" : "Review · \(kept.count) kept")
                Spacer()
                if let spent = review?.spent, spent > 0 { Text(String(format: "$%.2f", spent)).textCase(nil) }
            }
        } footer: {
            if review?.rounds.isEmpty ?? true {
                Text("A second agent reads what this branch has done and files what it finds as drafts. It changes nothing; you keep the drafts that are right and hand them to the agent to fix.")
            } else if let said = counts(review) {
                Text(said)
            }
        }
        if !kept.isEmpty {
            Section {
                ForEach(kept) { d in
                    if let path = d.path {
                        NavigationLink {
                            FileDiffView(server: server, name: name, path: path, against: .base, drafts: store, reveal: d.line)
                                .toolbar(.hidden, for: .tabBar)
                        } label: {
                            DraftRow(draft: d, store: store)
                        }
                    } else {
                        DraftRow(draft: d, store: store)
                    }
                }
            }
        }
    }

    /// How many the work has fixed and how many were thrown away, when any.
    private func counts(_ review: Review?) -> String? {
        let all = review?.drafts ?? []
        let fixed = all.filter { $0.state == "draft" && $0.resolved != nil }.count
        let dismissed = all.filter { $0.state == "dismissed" }.count
        let said = [fixed > 0 ? "\(fixed) fixed" : nil, dismissed > 0 ? "\(dismissed) dismissed" : nil].compactMap { $0 }
        return said.isEmpty ? nil : said.joined(separator: ", ")
    }

    private func start(_ review: Review?) -> String {
        if how != "once" { return "Start" }
        return review?.rounds.isEmpty ?? true ? "Review My Changes" : "Review Again"
    }
}
