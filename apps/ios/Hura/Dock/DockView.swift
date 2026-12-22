import HuraKit
import SwiftUI

/// Everything about a worktree that isn't one of its tabs, as the desktop
/// window's dock has it: files and git to work from, and the events, policy
/// and facts that say what is true about it. Events and policy are a tap
/// away on purpose: the isolation being visible is the point.
struct DockView: View {
    enum Pane: String, CaseIterable, Identifiable {
        case files = "Files"
        case git = "Git"
        case events = "Events"
        case policy = "Policy"
        case ports = "Ports"
        case facts = "Facts"

        var id: String { rawValue }
        var icon: Glyph {
            switch self {
            case .files: .files
            case .git: .branch
            case .events: .events
            case .policy: .policy
            case .ports: .ports
            case .facts: .info
            }
        }
    }

    let server: Server
    let name: String
    @State var pane: Pane = .files

    /// A worktree on the server has no proxy deciding its requests, no policy
    /// and no ports of its own, so it has no panes for them.
    private var panes: [Pane] {
        guard server.session(named: name)?.isWorktree == true else { return Pane.allCases }
        return Pane.allCases.filter { ![.events, .policy, .ports].contains($0) }
    }

    var body: some View {
        VStack(spacing: 0) {
            Picker("Pane", selection: $pane) {
                ForEach(panes) { p in
                    Image(glyph: p.icon).accessibilityLabel(p.rawValue).tag(p)
                }
            }
            .pickerStyle(.segmented)
            .padding(.horizontal)
            .padding(.vertical, 8)
            switch pane {
            case .files: DirView(server: server, name: name, path: "")
            case .git: GitPane(server: server, name: name)
            case .events: EventsPane(server: server, name: name)
            case .policy: PolicyPane(server: server, name: name)
            case .ports: PortsPane(server: server, name: name)
            case .facts: FactsPane(server: server, name: name)
            }
        }
        // Grove's canvas under every pane, which draw nothing of their own
        // behind them: a pane's list on the system's background flashed the
        // canvas while it loaded and was black once it had.
        .groveCanvas()
        .navigationTitle(pane.rawValue)
        .toolbar(.hidden, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// Runs an action and keeps its failure for an alert.
struct Failure: ViewModifier {
    @Binding var message: String?

    func body(content: Content) -> some View {
        content.alert("Couldn't do that", isPresented: Binding(get: { message != nil }, set: { if !$0 { message = nil } })) {
            Button("OK") { message = nil }
        } message: {
            Text(message ?? "")
        }
    }
}

extension View {
    func failure(_ message: Binding<String?>) -> some View { modifier(Failure(message: message)) }
}

/// Something read once, with its loading and failure states.
struct Loaded<T, Content: View>: View {
    let value: T?
    let error: String?
    /// Whether waiting and failing are drawn on a canvas of their own. On, as
    /// the screen they stand in for is: bare, they were the system's black or
    /// white under a Grove bar. Off where the screen already has one under
    /// everything (`DockView`), whose light a canvas of their own hid until
    /// the pane had loaded.
    var canvas = true
    @ViewBuilder let content: (T) -> Content

    var body: some View {
        if let value {
            content(value)
        } else if let error {
            ContentUnavailableView("Couldn't read it", image: Glyph.warning.name, description: Text(error))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(canvas ? Color.canvas : .clear, ignoresSafeAreaEdges: .all)
        } else {
            Sprout(size: Sprout.screen).foregroundStyle(Color.dim).frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(canvas ? Color.canvas : .clear, ignoresSafeAreaEdges: .all)
        }
    }
}

/// Still asking, as a row of a form or a list: centred across it, the way
/// `Loaded` centres in a whole pane. A bare `ProgressView` in a row sits at
/// the leading edge, and some sections did that while others centred.
struct WaitingRow: View {
    var body: some View {
        Sprout(size: Sprout.section).foregroundStyle(Color.dim).frame(maxWidth: .infinity)
    }
}
