import HuraKit
import SwiftUI
import UIKit

/// A link that one of the trackers reads, tapped anywhere in the app: a chat,
/// a ticket's description, a pull request's conversation.
struct OpenedLink: Identifiable, Hashable {
    let link: TrackerLink
    /// Where it goes in the browser, if the tracker cannot read it after all.
    let url: URL
    var id: Self { self }
}

/// The ticket or pull request a link opened, over whatever it was tapped in,
/// as the desktop opens one beside its sidebar. Its row from the inbox when
/// it has one; otherwise read first, and one the tracker cannot read goes to
/// the browser instead.
struct LinkedView: View {
    let opened: OpenedLink
    @Environment(TrackersModel.self) private var trackers
    @Environment(\.dismiss) private var dismiss
    @State private var item: Item?
    @State private var starting: WorkOrigin?

    private enum Item {
        case ticket(TrackerTask)
        case pull(PullRequestSummary)
    }

    var body: some View {
        NavigationStack {
            Group {
                switch item {
                case let .ticket(t)?: TicketView(task: t, starting: $starting)
                case let .pull(p)?: PullView(pull: p, starting: $starting)
                case nil: Sprout(size: Sprout.screen).foregroundStyle(Color.dim).frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            // Another in its stack, from its Stack section.
            .navigationDestination(for: PullRequestSummary.self) { PullView(pull: $0, starting: $starting) }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .sheet(item: $starting) { origin in StartWorkView(origin: origin) }
        .task { await load() }
    }

    private func load() async {
        guard let stored = trackers.tracker(named: opened.link.tracker) else { return elsewhere() }
        do {
            if let t = try await opened.link.task(in: trackers.inbox, tracker: stored) {
                item = .ticket(t)
            } else if let p = try await opened.link.pull(in: trackers.inbox, tracker: stored) {
                item = .pull(p)
            }
        } catch {
            elsewhere()
        }
    }

    private func elsewhere() {
        dismiss()
        browse(opened.url.absoluteString)
    }
}

/// Open an address in the browser, past the app's own handling of links:
/// what "Open in the Browser" means on a ticket the app is already showing.
func browse(_ url: String) {
    guard let u = URL(string: url) else { return }
    UIApplication.shared.open(u)
}
