import HuraKit
import SwiftUI

/// What is yours on every tracker: tickets assigned to you or created by you
/// that aren't done, a section for each of a Jira tracker's JQL filters,
/// open pull requests you opened or that wait on you, and under them
/// everybody else's, where a tracker reads a repository.
/// The desktop's tickets sidebar, as a tab: tickets or pull requests, one at
/// a time, so neither is scrolled past to reach the other.
struct InboxView: View {
    @Environment(TrackersModel.self) private var trackers
    @Environment(AppModel.self) private var model
    @State private var path = NavigationPath()
    @State private var settings = false
    @State private var starting: WorkOrigin?
    /// Why the last pick was refused: somebody else got there first, say.
    @State private var picking: String?
    @AppStorage("inboxShowing") private var showing: Showing = .tickets
    @AppStorage("inboxTicketSort") private var ticketSort: TicketSort = .updated
    @AppStorage("inboxPullSort") private var pullSort: PullSort = .updated
    /// The groups folded shut, as "tickets/<title>" or "pulls/<title>":
    /// this phone's, kept as the folded ones so a new filter comes open.
    @State private var folded = Set(UserDefaults.standard.stringArray(forKey: Self.foldedKey) ?? [])
    private static let foldedKey = "inboxFolded"

    enum Showing: String, CaseIterable {
        case tickets, pulls
    }

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                if trackers.signedIn {
                    list
                } else {
                    SignInForTrackers()
                        .navigationTitle("Inbox")
                }
            }
            // A ticket or a pull request has the whole screen. Said here,
            // from the path, rather than only by what is pushed: the path is
            // shorter the moment back is tapped, so the tab bar comes back
            // with the way back instead of a beat after it.
            .toolbar(path.isEmpty ? .visible : .hidden, for: .tabBar)
        }
    }

    private var list: some View {
        List {
            if let inbox = trackers.inbox {
                ForEach(inbox.warnings, id: \.self) { w in
                    Label(w, glyph: .warning).font(.footnote).foregroundStyle(Color.warn).canvasRow(.head)
                }
                switch showing {
                case .tickets:
                    tickets(inbox, title: "Assigned to me") { $0.relation == "assigned" }
                    ForEach(filterNames, id: \.self) { name in
                        tickets(inbox, title: name) { $0.filters.contains(name) }
                    }
                    // Only with something in it: hidden on one tracker, the
                    // group stayed, empty, while another still had it on.
                    if trackers.trackers.contains(where: { !$0.source.hideCreated }),
                       inbox.tasks.contains(where: { $0.relation == "created" }) {
                        tickets(inbox, title: "Created by me") { $0.relation == "created" }
                    }
                case .pulls:
                    // Which are stacked on which, across every group: see
                    // HuraKit's `Stacks`.
                    let stacked = Stacks.of(inbox.pulls + inbox.others)
                    pulls(inbox.pulls.filter(\.reviewRequested), title: "Waiting on my review", stacked: stacked)
                    pulls(inbox.pulls.filter { $0.relation == "matched" }, title: "Ready for review", stacked: stacked)
                    pulls(inbox.pulls.filter { !$0.reviewRequested && $0.relation != "matched" }, title: "My pull requests",
                          stacked: stacked)
                    // Under yours, as on the desktop; not one of them is
                    // yours, so nothing else counts them.
                    pulls(inbox.others, title: "Everyone else", stacked: stacked)
                }
            }
            if let e = picking {
                Text(e).font(.footnote).foregroundStyle(Color.bad).canvasRow(.head)
            }
            if let e = trackers.lastError {
                Text(e).font(.footnote).foregroundStyle(Color.bad).canvasRow(.head)
            }
        }
        // The server list's shape: cards on the canvas, under T3 Code's
        // section heads.
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .groveCanvas()
        .overlay {
            if trackers.trackers.isEmpty {
                ContentUnavailableView {
                    Label("No trackers", glyph: .tracker)
                } description: {
                    Text("Add GitHub, Azure DevOps, Jira or Fizzy to see your tickets and pull requests here, on every device signed in to your account.")
                } actions: {
                    Button("Add a Tracker") { settings = true }.prominentButton()
                }
            } else if trackers.inbox == nil {
                Spinner().foregroundStyle(Color.dim)
            } else if let inbox = trackers.inbox {
                switch showing {
                case .tickets where inbox.tasks.isEmpty:
                    ContentUnavailableView("No tickets", image: Glyph.passing.name,
                                           description: Text("Read from \(inbox.read.joined(separator: ", "))."))
                case .pulls where inbox.pulls.isEmpty && inbox.others.isEmpty:
                    ContentUnavailableView("No pull requests", image: Glyph.passing.name,
                                           description: Text(inbox.pullsRead.isEmpty
                                               ? "Pull requests come from GitHub and Azure DevOps trackers."
                                               : "Read from \(inbox.pullsRead.joined(separator: ", "))."))
                default:
                    EmptyView()
                }
            }
        }
        .navigationTitle("Inbox")
        // The switch is the bar's title, so the rows scroll under the
        // bar's own material rather than showing through a control
        // pinned beneath it; the tab still says Inbox.
        .navigationBarTitleDisplayMode(.inline)
        .refreshable { await trackers.refresh() }
        .toolbar {
            if !trackers.trackers.isEmpty {
                ToolbarItem(placement: .principal) {
                    Picker("Showing", selection: $showing) {
                        // No counts: the segments share the bar equally, and
                        // "Pull Requests (5)" filled its half edge to edge;
                        // each section head already says how many it holds.
                        Text("Tickets").tag(Showing.tickets)
                        Text("Pull Requests").tag(Showing.pulls)
                    }
                    .pickerStyle(.segmented)
                }
            }
            if !trackers.trackers.isEmpty {
                ToolbarItem(placement: .topBarLeading) {
                    Menu {
                        switch showing {
                        case .tickets:
                            Picker("Sort By", selection: $ticketSort) {
                                ForEach(TicketSort.allCases) { Text($0.label).tag($0) }
                            }
                        case .pulls:
                            Picker("Sort By", selection: $pullSort) {
                                ForEach(PullSort.allCases) { Text($0.label).tag($0) }
                            }
                        }
                    } label: {
                        Label("Sort", systemImage: "arrow.up.arrow.down")
                    }
                }
            }
            ToolbarItem(placement: .primaryAction) {
                Button { settings = true } label: { Label("Trackers", glyph: .settings) }
            }
            if trackers.reading {
                ToolbarItem(placement: .status) { Spinner().foregroundStyle(Color.dim) }
            }
        }
        .navigationDestination(for: TrackerTask.self) { TicketView(task: $0, starting: $starting) }
        .navigationDestination(for: PullRequestSummary.self) { PullView(pull: $0, starting: $starting) }
        .sheet(isPresented: $settings) { TrackersView() }
        .sheet(item: $starting) { origin in StartWorkView(origin: origin) }
        .onChange(of: folded) { _, now in
            UserDefaults.standard.set(now.sorted(), forKey: Self.foldedKey)
        }
    }

    /// A group's head, tapped to fold or open it.
    private func head(_ id: String, _ title: String, count: Int) -> some View {
        let open = !folded.contains(id)
        return ShelfHead(label: title, count: count, open: open) {
            withAnimation {
                if open { folded.insert(id) } else { folded.remove(id) }
            }
        }
        .canvasRow(.head)
    }

    /// Every tracker's filters, in the order they are listed; two of one name
    /// are one section, as on the desktop.
    private var filterNames: [String] {
        var seen = Set<String>()
        return trackers.trackers.flatMap { $0.source.jqlFilters.map(\.name) }.filter { seen.insert($0).inserted }
    }

    @ViewBuilder
    private func tickets(_ inbox: Inbox, title: String, holds: (TrackerTask) -> Bool) -> some View {
        let rows = ticketSort.sorted(inbox.tasks.filter(holds))
        if !rows.isEmpty {
            let id = "tickets/\(title)"
            Section {
                head(id, title, count: rows.count)
                if !folded.contains(id) {
                    ForEach(rows) { t in
                        let on = ticketSession(t)
                        TicketRow(task: t, session: on?.name)
                            // Behind the card, so the list draws no chevron, as
                            // a server's worktrees have it.
                            .background { NavigationLink(value: t) { EmptyView() }.opacity(0) }
                            .cardSwipe(trailing: [
                                CardAction(label: "Start", systemImage: "play", tint: .ok) { starting = .ticket(t) },
                            ])
                            .canvasRow(.slim)
                            .contextMenu { rowMenu(on, url: t.url, copy: t.key) }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func pulls(_ rows: [PullRequestSummary], title: String, stacked: [String: Stacked]) -> some View {
        if !rows.isEmpty {
            let id = "pulls/\(title)"
            Section {
                head(id, title, count: rows.count)
                if !folded.contains(id) {
                    let ordered = Stacks.order(pullSort.sorted(rows), stacked)
                    let lines = StackLines.of(ordered)
                    ForEach(Array(ordered.enumerated()), id: \.element.id) { i, row in
                        let p = row.pull
                        let on = pullSession(p)
                        PullRow(pull: p, session: on?.name, stack: stacked[p.stackID], depth: row.depth, lines: lines[i]) {
                            path.append($0)
                        }
                            .background { NavigationLink(value: p) { EmptyView() }.opacity(0) }
                            .cardSwipe(trailing: pickable(p) ? [
                                CardAction(label: "Pick", systemImage: "hand.raised") { pick(p) },
                            ] : [
                                CardAction(label: "Review", systemImage: "eye") { starting = .pull(p, review: true) },
                                CardAction(label: "Work", systemImage: "hammer", tint: .ok) { starting = .pull(p, review: false) },
                            ])
                            .canvasRow(.slim)
                            .contextMenu {
                                if pickable(p), let t = p.ticket {
                                    Button("Pick It (\(t.key))", systemImage: "hand.raised") { pick(p) }
                                    Button("Open \(t.key) in the Browser", systemImage: "safari") {
                                        if let u = URL(string: t.url) { UIApplication.shared.open(u) }
                                    }
                                }
                                rowMenu(on, url: p.url, copy: p.branch)
                            }
                    }
                }
            }
        }
    }

    /// Going to the worktree already on it, and the rest of the desktop's
    /// row menu.
    @ViewBuilder
    private func rowMenu(_ on: (server: String, name: String)?, url: String, copy: String) -> some View {
        if let on {
            Button("Go to \(on.name)", glyph: .goTo) {
                model.pendingRoute = [.server(on.server), .session(serverID: on.server, name: on.name)]
            }
        }
        Button("Open in the Browser", systemImage: "safari") { if let u = URL(string: url) { UIApplication.shared.open(u) } }
        Button("Copy \(copy)", systemImage: "doc.on.doc") { UIPasteboard.general.string = copy }
        Button("Copy Link", systemImage: "link") { UIPasteboard.general.string = url }
    }

    /// A worktree already on this ticket, on any server.
    private func ticketSession(_ t: TrackerTask) -> (server: String, name: String)? {
        for server in model.servers {
            let live = server.sessions.filter { $0.state != "dead" }
            if let s = live.first(where: { $0.ticket?.tracker == t.tracker && $0.ticket?.key == t.key }) { return (server.id, s.name) }
            if t.key.wholeMatch(of: /[A-Z][A-Z0-9]+-\d+/) != nil,
               let s = live.first(where: {
                   let last = $0.workBranch.split(separator: "/").last.map(String.init) ?? ""
                   return last == t.key || last.hasPrefix("\(t.key)-")
               }) { return (server.id, s.name) }
        }
        return nil
    }

    /// Waiting in a review queue for anybody, with the ticket to pick it by.
    private func pickable(_ p: PullRequestSummary) -> Bool {
        p.relation == "matched" && p.ticket != nil
    }

    /// Pick it by its ticket, then read again: it moves to waiting on you.
    private func pick(_ p: PullRequestSummary) {
        guard let t = p.ticket, let stored = trackers.tracker(named: t.tracker) else { return }
        picking = nil
        Task {
            do {
                try await TrackerCore.reviewPick(stored, key: t.key)
                await trackers.refresh()
            } catch {
                picking = error.userMessage
            }
        }
    }

    private func pullSession(_ p: PullRequestSummary) -> (server: String, name: String)? {
        model.pullSession(p).map { ($0.server.id, $0.name) }
    }
}

/// A ticket, as the desktop's inbox draws one (docs/design/inbox.html,
/// layout 3): its mark ringed in the colour of where it stands, the title on
/// one line with how long since it changed, and under them its key and its
/// status as a word in that colour, then the rest as marks in fixed places so
/// they line up down the list: the worktree on it, the comments. On the
/// canvas with a hairline, as a server's sessions are.
struct TicketRow: View {
    let task: TrackerTask
    let session: String?

    var body: some View {
        let tone = statusTone(task.status)
        InboxLine(
            lead: {
                Image(glyph: .tracker)
                    .font(.footnote)
                    .foregroundStyle(tone)
                    .frame(width: 30, height: 30)
                    .overlay(Circle().strokeBorder(tone, lineWidth: 1.5))
            },
            title: task.title,
            age: ago(task.updated),
            said: {
                Text(task.key)
                Text("·").foregroundStyle(.dimmer)
                Text(task.status).fontWeight(.semibold).foregroundStyle(tone)
            },
            marks: {
                Slot { if let session { OnWorktree(name: session) } }
                Slot(width: 34, alignment: .leading) {
                    if let n = task.comments, n > 0 {
                        // Somebody else's last word is what you would open it for.
                        Label("\(n)", glyph: task.lastCommentMine ? .comment : .commentNew)
                            .labelStyle(.tight)
                            .foregroundStyle(task.lastCommentMine ? Color.dim : Color.ink)
                            .accessibilityLabel(task.lastCommentMine ? "\(n) comments" : "\(n) comments, the last by \(task.lastCommenter ?? "someone else")")
                    }
                }
            }
        )
    }
}

/// A pull request, as the desktop's inbox draws one: who opened it, with the
/// forge's mark on their initials in the colour of where it stands; the title
/// on one line and its age; and under them its number and where its reviews
/// stand as a word in that colour, then the marks in fixed places: the
/// worktree on it, conflicts, the checks, the comments.
/// Who opened a pull request: their picture, read through its tracker as
/// the pull request's own screen reads it, and their initials until then and
/// where there is none.
private struct AuthorCircle: View {
    let name: String
    let avatar: String?
    let tracker: String
    @Environment(TrackersModel.self) private var trackers
    @State private var image: UIImage?

    var body: some View {
        Group {
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
            } else {
                Text(initials(name))
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.dim)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Color.surface2)
            }
        }
        .frame(width: 30, height: 30)
        .clipShape(Circle())
        .task(id: avatar.map(TrackerCore.avatarKey)) {
            guard let avatar, let stored = trackers.tracker(named: tracker) else { return }
            if let read = await PersonPictures.image(stored, url: avatar) { image = read }
        }
    }
}

struct PullRow: View {
    let pull: PullRequestSummary
    let session: String?
    /// Where it is in a stack, if it is in one.
    var stack: Stacked? = nil
    /// How far under the pull request it is stacked on it is drawn, when
    /// that one is just above it in the same group, and the lines to it.
    var depth = 0
    var lines = StackLines()
    /// The pull request it is stacked on, tapped.
    var onParent: ((PullRequestSummary) -> Void)? = nil

    var body: some View {
        line
            .padding(.leading, CGFloat(min(depth, 3)) * StackLines.step)
            .background { lines.drawn(depth: min(depth, 3)) }
    }

    private var line: some View {
        InboxLine(
            lead: {
                AuthorCircle(name: pull.author, avatar: pull.authorAvatar, tracker: pull.tracker)
                    .overlay(alignment: .bottomTrailing) {
                        Image(glyph: .pullRequest)
                            .font(.system(size: 9, weight: .bold))
                            .foregroundStyle(pull.draft ? Color.dim : Color.ok)
                            .padding(2.5)
                            .background(Color.canvas, in: Circle())
                            .offset(x: 3, y: 3)
                    }
                    .accessibilityLabel("By \(pull.author)")
            },
            title: pull.title,
            age: ago(pull.updated),
            said: {
                Text(pull.key)
                if let word = reviewSaid {
                    Text("·").foregroundStyle(.dimmer)
                    Text(word.0).fontWeight(.semibold).foregroundStyle(word.1)
                }
                // Where it is in a stack: what it is opened onto, a tap
                // away, or for the bottom of one, how many wait on it.
                if let parent = stack?.parent {
                    Text("·").foregroundStyle(.dimmer)
                    Button("on \(parent.key)") { onParent?(parent) }
                        .buttonStyle(.borderless)
                        .foregroundStyle(.dim)
                        .accessibilityLabel("Stacked on \(parent.key) \(parent.title)")
                } else if let n = stack?.above, n > 0 {
                    Text("·").foregroundStyle(.dimmer)
                    Text("\(n) stacked on it").foregroundStyle(.dimmer)
                }
            },
            marks: {
                Slot { if let session { OnWorktree(name: session) } }
                Slot {
                    if pull.conflicts {
                        Image(glyph: .warning).foregroundStyle(Color.bad).accessibilityLabel("Conflicts")
                    }
                }
                Slot { ChecksMark(checks: pull.checks) }
                Slot(width: 34, alignment: .leading) {
                    if let n = pull.comments, n > 0 {
                        Label("\(n)", glyph: .comment).labelStyle(.tight).accessibilityLabel("\(n) comments")
                    }
                }
            }
        )
    }

    /// Where its reviews stand, in a word: the desktop's.
    private var reviewSaid: (String, Color)? {
        if pull.relation == "matched" { return ("To pick", .attention) }
        if pull.relation == "assigned" { return (pull.reviewRequested ? "Review" : "Assigned", .attention) }
        switch pull.review {
        case "approved": return ("Approved", .ok)
        case "changes-requested": return ("Changes", .bad)
        case .some: return ("In review", .dim)
        case nil: return nil
        }
    }
}

/// The lines of a stack, as the desktop draws them: each stacked pull
/// request set in by a picture's width, with a hairline from the picture of
/// the one it is on down to its own. Each row draws its own piece of them, so
/// they run on from row to row.
struct StackLines {
    /// The line goes on down from this row's picture, to one stacked on it.
    var stub = false
    /// The line comes in from above to this row's picture.
    var elbow = false
    /// Depths whose line passes straight through this row, on its way to one
    /// further down.
    var rails: Set<Int> = []

    /// How far each step of a stack is set in.
    static let step: CGFloat = 24
    /// Where a row's picture is: its centre across at depth 0, and down.
    private static let across: CGFloat = 21
    private static let centre: CGFloat = 26
    private static let bottom: CGFloat = 43

    /// Each row's piece, from the rows in the order they are drawn.
    static func of(_ rows: [StackRow]) -> [StackLines] {
        var out = Array(repeating: StackLines(), count: rows.count)
        for (i, row) in rows.enumerated() where row.depth > 0 {
            // The one it is drawn under: the nearest above it, one shallower.
            guard let j = rows[..<i].lastIndex(where: { $0.depth == row.depth - 1 }) else { continue }
            out[j].stub = true
            out[i].elbow = true
            for k in (j + 1)..<i { out[k].rails.insert(min(row.depth - 1, 2)) }
        }
        return out
    }

    func drawn(depth: Int) -> some View {
        Canvas { ctx, size in
            let x = { (d: Int) in CGFloat(d) * Self.step + Self.across }
            var path = Path()
            if stub {
                path.move(to: CGPoint(x: x(depth), y: Self.bottom))
                path.addLine(to: CGPoint(x: x(depth), y: size.height))
            }
            for d in rails {
                path.move(to: CGPoint(x: x(d), y: 0))
                path.addLine(to: CGPoint(x: x(d), y: size.height))
            }
            if elbow, depth > 0 {
                let from = x(depth - 1)
                let to = CGFloat(depth) * Self.step + 3
                path.move(to: CGPoint(x: from, y: 0))
                path.addLine(to: CGPoint(x: from, y: Self.centre - 6))
                path.addQuadCurve(to: CGPoint(x: from + 6, y: Self.centre), control: CGPoint(x: from, y: Self.centre))
                path.addLine(to: CGPoint(x: to, y: Self.centre))
            }
            ctx.stroke(path, with: .color(.lineStrong), lineWidth: 1.5)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// The shape a ticket and a pull request share: the lead, the title and its
/// age, and one line of what it is and where it stands, the marks in fixed
/// places at its end; a hairline under it.
private struct InboxLine<Lead: View, Said: View, Marks: View>: View {
    @ViewBuilder var lead: Lead
    let title: String
    let age: String
    @ViewBuilder var said: Said
    @ViewBuilder var marks: Marks

    var body: some View {
        HStack(alignment: .top, spacing: 11) {
            lead.padding(.top, 1)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(title)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(.ink)
                        .lineLimit(1)
                    Spacer(minLength: 8)
                    Text(age)
                        .font(.footnote.monospacedDigit())
                        .foregroundStyle(.dimmer)
                        .accessibilityLabel("Changed \(age) ago")
                }
                HStack(spacing: 6) {
                    HStack(spacing: 5) { said }
                        .lineLimit(1)
                    Spacer(minLength: 6)
                    HStack(spacing: 6) { marks }
                }
                .font(.footnote)
                .foregroundStyle(.dim)
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Color.line).frame(height: 0.5).padding(.leading, 47)
        }
        .contentShape(Rectangle())
    }
}

/// One of the marks' fixed places: as wide as a mark, or `width`, whether
/// the row has one there or not, so each kind lines up down the list.
private struct Slot<Content: View>: View {
    var width: CGFloat = 16
    var alignment: Alignment = .center
    @ViewBuilder var content: Content

    var body: some View {
        content.frame(width: width, alignment: alignment)
    }
}

/// Where a ticket stands, from its status's words, as the desktop colours
/// it: under way blue, waiting on a review amber, done green, blocked red,
/// anything else grey.
func statusTone(_ status: String) -> Color {
    let s = status.lowercased()
    if s.contains("block") { return .bad }
    if ["done", "closed", "resolved", "complete", "merged"].contains(where: s.contains) { return .ok }
    if ["review", "qa", "test", "verif"].contains(where: s.contains) { return .attention }
    if ["progress", "doing", "develop", "active", "started", "working"].contains(where: s.contains) { return .working }
    return .dim
}

/// Up to two letters of a name or a login: `tobias-wadseth` is TW.
func initials(_ name: String) -> String {
    let words = name.split(whereSeparator: { " ._-".contains($0) }).prefix(2)
    let letters = words.compactMap(\.first).map { String($0).uppercased() }.joined()
    return letters.isEmpty ? "?" : letters
}

/// A pull request's review in a word, in the colour of what it means for
/// its author: approved, changes asked for, or still to come.
struct ReviewWord: View {
    let review: String

    var body: some View {
        Text(reviewWord(review))
            .foregroundStyle(review == "approved" ? Color.ok : review == "changes-requested" ? Color.bad : Color.dim)
    }
}

/// The worktree already on a ticket or a pull request, as a mark in its
/// place: the branch, the name in its accessibility label.
private struct OnWorktree: View {
    let name: String

    var body: some View {
        Image(glyph: .branch)
            .foregroundStyle(.ink)
            .accessibilityLabel("Worktree \(name) is on it")
    }
}

extension LabelStyle where Self == TightLabelStyle {
    /// A glyph and its words close together, as a card's second line has
    /// them, rather than a list row's wide gap.
    static var tight: TightLabelStyle { TightLabelStyle() }
}

struct TightLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 3) {
            configuration.icon.font(.caption2)
            configuration.title
        }
    }
}

/// A pull request's checks as one mark, as the desktop's `ChecksMark`; none
/// where the forge didn't say.
struct ChecksMark: View {
    let checks: String?

    var body: some View {
        switch checks {
        case "passing": Image(glyph: .passing).font(.caption2).foregroundStyle(Color.ok).accessibilityLabel("Checks passed")
        case "failing": Image(glyph: .failing).font(.caption2).foregroundStyle(Color.bad).accessibilityLabel("Checks failed")
        case "pending": Image(glyph: .pending).font(.caption2).foregroundStyle(Color.working).accessibilityLabel("Checks running")
        default: EmptyView()
        }
    }
}

func reviewWord(_ r: String) -> String {
    switch r {
    case "approved": "approved"
    case "changes-requested": "changes requested"
    default: "review pending"
    }
}

extension WorkOrigin: Identifiable {
    var id: String {
        switch self {
        case let .ticket(t): "t:\(t.tracker):\(t.key)"
        case let .pull(p, review): "p:\(p.tracker):\(p.repo):\(p.id):\(review)"
        }
    }
}

/// Where a ticket's or a pull request's worktree starts: a server, and one of
/// its projects. A pull request offers only the clones of its repository.
struct StartWorkView: View {
    let origin: WorkOrigin
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var chosen: Chosen?

    struct Chosen: Identifiable {
        var server: Server
        var project: Project
        var id: String { "\(server.id):\(project.name)" }
    }

    private var repoURL: String? {
        if case let .pull(p, _) = origin { p.repoURL } else { nil }
    }

    var body: some View {
        NavigationStack {
            CanvasForm {
                ForEach(model.servers) { server in
                    let projects = server.projects.filter { p in repoURL.map { bareRepo(p.repo) == bareRepo($0) } ?? true }
                    Section {
                        if server.state != .online {
                            Text(server.state.label).foregroundStyle(.dim)
                        } else if projects.isEmpty {
                            Text(repoURL == nil ? "No projects" : "No project clones this repository").foregroundStyle(.dim)
                        }
                        ForEach(projects) { p in
                            Button {
                                chosen = Chosen(server: server, project: p)
                            } label: {
                                HStack(spacing: 12) {
                                    ProjectMonogram(name: p.name, size: 28)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(p.name).foregroundStyle(.ink)
                                        Text(p.repo).font(.caption).foregroundStyle(.dim).lineLimit(1).truncationMode(.middle)
                                    }
                                }
                            }
                            .disabled(server.state != .online)
                        }
                    } header: {
                        HStack(spacing: 6) {
                            Text(server.record.name)
                            ServerDot(state: server.state)
                        }
                    }
                }
            }
            .sheet(item: $chosen) { c in
                NewWorktreeView(server: c.server, project: c.project, origin: origin) { on, name in
                    dismiss()
                    model.pendingRoute = [.server(on.id), .session(serverID: on.id, name: name)]
                }
            }
            .navigationTitle("Start Where?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            }
        }
    }
}

/// Signed out, in place of the inbox and the trackers: they are kept in a
/// hura account, so there are none without one.
struct SignInForTrackers: View {
    @Environment(TrackersModel.self) private var trackers
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ContentUnavailableView {
            Label("Sign in for trackers", glyph: .account)
        } description: {
            Text("Your tickets and pull requests from GitHub, Azure DevOps, Jira and Fizzy come through your hura account, which keeps the trackers and reads them for you, so they are the same on every device and you hear when something changes.")
        } actions: {
            Button("Sign In") {
                trackers.showAccount = true
                dismiss()
            }
            .prominentButton()
        }
    }
}
