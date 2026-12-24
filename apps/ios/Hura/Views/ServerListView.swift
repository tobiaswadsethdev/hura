import HuraKit
import SwiftUI

/// The paired servers: the app's first screen.
struct ServerListView: View {
    @Environment(AppModel.self) private var model
    @Binding var pendingPairURL: String?
    @State private var pairing = false
    @State private var path = NavigationPath()
    @State private var removing: Server?
    @State private var error: String?

    var body: some View {
        NavigationStack(path: $path) {
            List {
                ForEach(model.servers) { s in
                    ServerRow(server: s)
                        // Behind the row, so the list draws no chevron, as
                        // a server's own list has it.
                        .background { NavigationLink(value: Route.server(s.id)) { EmptyView() }.opacity(0) }
                        // Asks first, in the dialog on the row below.
                        .cardSwipe(trailing: [
                            CardAction(label: "Remove", systemImage: "trash", tint: .bad) { removing = s },
                        ])
                        // On the row, not the list, so it opens over the
                        // server it is about.
                        .confirmationDialog("Remove \(s.record.name)?", isPresented: Binding(
                            get: { removing?.id == s.id },
                            set: { if !$0 { removing = nil } }
                        ), titleVisibility: .visible) {
                            Button("Remove", role: .destructive) {
                                removing = nil
                                Task {
                                    do {
                                        try await model.remove(s)
                                    } catch {
                                        self.error = error.userMessage
                                    }
                                }
                            }
                        } message: {
                            Text("The token is deleted from this phone's Keychain. To stop the server accepting it, run `hurad revoke` there.")
                        }
                        .canvasRow(.row)
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .groveCanvas()
            .overlay {
                if model.servers.isEmpty {
                    ContentUnavailableView {
                        Label("No servers", glyph: .server)
                    } description: {
                        Text("Run `hurad pair phone --host <address>` on the machine running hurad, then scan the code it shows.")
                    } actions: {
                        Button("Pair a Server") { pairing = true }
                            .prominentButton()
                    }
                }
            }
            .navigationTitle("Servers")
            // A session has the whole screen, and is always second on the
            // path, behind its server. Said here, from the path, rather than
            // only by the session: the path is shorter the moment back is
            // tapped, so the tab bar comes back with the way back instead of
            // a beat after it.
            .toolbar(path.count > 1 ? .hidden : .visible, for: .tabBar)
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button { pairing = true } label: { Label("Pair", systemImage: "qrcode.viewfinder") }
                }
            }
            .navigationDestination(for: Route.self) { route in
                // Each screen is the route's own. A notification replaces the
                // whole path, and SwiftUI would otherwise keep the view in the
                // same place on it: a session opened over another got the new
                // name but kept the old one's chats.
                Group {
                    switch route {
                    case let .server(id):
                        if let s = model.server(id) { ServerView(server: s) }
                    case let .session(serverID, name):
                        if let s = model.server(serverID) { WorktreeView(server: s, name: name) }
                    case let .screen(serverID, screen):
                        if let s = model.server(serverID) { ServerScreenView(server: s, screen: screen) }
                    }
                }
                .id(route)
            }
            // A worktree's pull request, from its chat.
            .navigationDestination(for: PullRequestSummary.self) { LinkedPullView(pull: $0) }
            .sheet(isPresented: $pairing) {
                PairView(initialURL: pendingPairURL) { server in
                    pairing = false
                    path.append(Route.server(server.id))
                }
            }
            .onChange(of: model.pendingRoute) { _, route in
                // Tapping a notification.
                guard let route else { return }
                model.pendingRoute = nil
                pairing = false
                path = NavigationPath(route)
            }
            .onChange(of: pendingPairURL) { _, url in
                if url != nil { pairing = true }
            }
            .onChange(of: pairing) { _, open in
                if !open { pendingPairURL = nil }
            }
            .alert("Couldn't remove it", isPresented: .constant(error != nil)) {
                Button("OK") { error = nil }
            } message: {
                Text(error ?? "")
            }
        }
        // On the path, not a destination of the server's own, so the path
        // says the tab bar is hidden under it. On the stack, which is where
        // the screens pushed on it take their environment from.
        .environment(\.openPull) { path.append($0) }
        .environment(\.openRoute) { path.append($0) }
    }
}

extension EnvironmentValues {
    /// Opens a pull request over the screen, on the servers' path.
    @Entry var openPull: ((PullRequestSummary) -> Void)?
    /// Pushes a screen on the servers' path.
    @Entry var openRoute: ((Route) -> Void)?
}

enum Route: Hashable {
    case server(String)
    case session(serverID: String, name: String)
    /// A server's own screen: its settings, its usage, a project's defaults.
    case screen(serverID: String, ServerScreen)
}
