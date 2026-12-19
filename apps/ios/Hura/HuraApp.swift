import HuraKit
import SwiftUI

@main
struct HuraApp: App {
    @UIApplicationDelegateAdaptor private var delegate: AppDelegate
    private var model: AppModel { delegate.model }
    @State private var lock = AppLock()
    @State private var account = AccountModel()
    private var trackers: TrackersModel { delegate.trackers }
    @State private var tab = 0
    @State private var pendingPairURL: String?
    /// A ticket or pull request a tapped link opened, over every tab.
    @State private var linked: OpenedLink?
    @AppStorage(Appearance.key) private var appearance: Appearance = .system
    @Environment(\.scenePhase) private var scenePhase

    /// The four tabs. From iOS 18 in `Tab`s, so search can take the search
    /// role, which iOS 26 draws as its own glass button beside the bar; and
    /// the bar folds away as a list scrolls down. On 17, the same four as
    /// items.
    @ViewBuilder private var tabs: some View {
        if #available(iOS 18, *) {
            TabView(selection: $tab) {
                Tab(value: 0) { ServerListView(pendingPairURL: $pendingPairURL) } label: { Label("Servers", glyph: .server) }
                Tab(value: 1) { InboxView() } label: { Label("Inbox", glyph: .inbox) }
                    .badge(trackers.unseenCount)
                Tab(value: 2) { AccountView() } label: { Label("Account", glyph: .account) }
                Tab(value: 3, role: .search) { SearchView() } label: { Label("Search", glyph: .search) }
            }
            .minimizingTabBar()
        } else {
            TabView(selection: $tab) {
                ServerListView(pendingPairURL: $pendingPairURL)
                    .tabItem { Label("Servers", glyph: .server) }
                    .tag(0)
                InboxView()
                    .tabItem { Label("Inbox", glyph: .inbox) }
                    .badge(trackers.unseenCount)
                    .tag(1)
                AccountView()
                    .tabItem { Label("Account", glyph: .account) }
                    .tag(2)
                SearchView()
                    .tabItem { Label("Search", glyph: .search) }
                    .tag(3)
            }
        }
    }

    var body: some Scene {
        WindowGroup {
            ZStack {
                tabs
                .onChange(of: tab) { if tab == 1 { trackers.markSeen() } }
                .onChange(of: trackers.inbox) {
                    if tab == 1 { trackers.markSeen() }
                    ReviewToAgent.sendAll(trackers.inbox, model: model, trackers: trackers)
                }
                // A notification, or a worktree started from a ticket, goes
                // to the servers.
                .onChange(of: model.pendingRoute) { _, route in
                    if route != nil {
                        tab = 0
                        linked = nil
                    }
                }
                // A notification about a ticket or pull request.
                .onChange(of: trackers.showInbox) { _, show in
                    if show {
                        tab = 1
                        trackers.showInbox = false
                    }
                }
                .onChange(of: trackers.showAccount) { _, show in
                    if show {
                        tab = 2
                        trackers.showAccount = false
                    }
                }
                // Inside the link handler below, so a link in what it opens
                // opens the same way.
                .sheet(item: $linked) { LinkedView(opened: $0) }
                // A link to a ticket or a pull request one of the trackers
                // reads opens in the app; any other goes to the system.
                .environment(\.openURL, OpenURLAction { url in
                    let sources = trackers.trackers.map(\.source)
                    guard let link = TrackerLink.resolve(url.absoluteString, trackers: sources) else {
                        return .systemAction
                    }
                    linked = OpenedLink(link: link, url: url)
                    return .handled
                })
                // Covers the content while locked, and whenever the app isn't
                // active so the app switcher snapshot shows nothing.
                if lock.isLocked || scenePhase != .active {
                    LockView(lock: lock)
                        .transition(.opacity)
                }
            }
            .animation(.default, value: lock.isLocked)
            .environment(model)
            .environment(lock)
            .environment(trackers)
            .environment(account)
            .task {
                // Launch: scenePhase may already be .active, so onChange
                // wouldn't fire.
                appearance.apply()
                model.resumeAll()
                trackers.resume()
                await lock.unlock()
                #if DEBUG
                await pairFromLaunchArguments()
                #endif
            }
            .onOpenURL { url in
                // A Live Activity, tapped, opens its session. Any other
                // hura:// is a pairing string, which opens the pairing
                // screen; nothing is sent until the user confirms.
                if let target = SessionActivity.target(of: url) {
                    model.open(NotificationTarget(serverID: target.serverID, session: target.session))
                } else if url.scheme == "hura" {
                    pendingPairURL = url.absoluteString
                }
            }
        }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .active:
                delegate.liveActivities.resumed()
                model.resumeAll()
                trackers.resume()
                Task { await lock.unlock() }
            case .background:
                lock.lock()
                model.suspendAll()
                trackers.suspend()
            default:
                break
            }
        }
    }
}

#if DEBUG
extension HuraApp {
    /// Debug builds only: pair with the server a launch argument names, and
    /// sign in to the hura cloud another names, with no screen to confirm
    /// either on --
    ///
    ///     xcrun simctl launch <device> dev.tobiaswadseth.hura.ios \
    ///         -HuraPair 'hura://127.0.0.1:18555/<token>#<fingerprint>' \
    ///         -HuraCloud http://127.0.0.1:18556 -HuraNoLock YES
    ///
    /// so the app can be looked at in a simulator against stand-ins
    /// (`scripts/fake-hurad.py` is both) with nothing to tap; `-HuraName`
    /// names the server, which is otherwise called by its address. The pairing is the
    /// real one -- the certificate is pinned and the token checked -- only the
    /// confirmation is skipped; the sign-in is the emailed-code one, with a
    /// code the stand-in takes.
    ///
    /// `-HuraActivity permission` (or any other phase) puts a made-up
    /// session's Live Activity on the Lock Screen, in that phase, with no
    /// relay: how it looks, and whether Allow and Deny reach the app.
    ///
    /// `-HuraOpen inbox`, `account` or `search` opens that tab, searching for
    /// `-HuraSearch` when it is given; `server` the first server's list, and
    /// a session's name that session, by the same route a tapped
    /// notification takes; on the first server, or on the one `-HuraServer`
    /// names when a simulator has others paired from before. `-HuraDock Git`
    /// opens that session's dock on that pane.
    @MainActor
    func pairFromLaunchArguments() async {
        let defaults = UserDefaults.standard
        if let raw = defaults.string(forKey: "HuraPair"),
           let pairing = try? PairingString(raw),
           let record = try? await Pairing.pair(pairing, name: defaults.string(forKey: "HuraName")) {
            _ = try? model.add(record)
        }
        if let raw = defaults.string(forKey: "HuraCloud"), let base = URL(string: raw),
           await Cloud.shared.current?.base != base {
            await Cloud.shared.signOut()
            _ = try? await Cloud.shared.verify(email: "you@example.com", code: "000000",
                                              deviceName: UIDevice.current.name, base: base)
            await account.load()
            await trackers.refresh()
        }
        if let phase = defaults.string(forKey: "HuraActivity").flatMap(SessionPhase.init(rawValue:)) {
            LiveActivities.demo(phase)
        }
        guard let open = defaults.string(forKey: "HuraOpen") else { return }
        // After the first frame: a screen only hears a change made while it is
        // on screen, and at launch it is not yet.
        try? await Task.sleep(for: .milliseconds(500))
        switch open {
        case "inbox": tab = 1
        case "account": tab = 2
        case "search": tab = 3
        default:
            let named = defaults.string(forKey: "HuraServer")
            guard let server = named.map({ n in model.servers.first { $0.record.name == n } }) ?? model.servers.first
            else { return }
            let id = server.record.serverID
            model.pendingRoute = switch open {
            case "server": [.server(id)]
            case "about": [.server(id), .screen(serverID: id, .about)]
            default: [.server(id), .session(serverID: id, name: open)]
            }
        }
    }
}
#endif

struct LockView: View {
    let lock: AppLock

    var body: some View {
        // On the system background, as the launch screen is, so opening the
        // app goes from one to the other without a change of colour: the
        // app's icon and the way in.
        ZStack {
            Color(.systemBackground).ignoresSafeArea()
            VStack(spacing: 28) {
                Image("Logo")
                    .resizable()
                    .frame(width: 112, height: 112)
                    .clipShape(RoundedRectangle(cornerRadius: 25, style: .continuous))
                    // A hairline, as iOS draws round a dark icon on black,
                    // or its edge is lost; nothing on white.
                    .overlay(RoundedRectangle(cornerRadius: 25, style: .continuous)
                        .strokeBorder(.white.opacity(0.12), lineWidth: 0.5))
                    .shadow(color: .black.opacity(0.25), radius: 12, y: 4)
                    .accessibilityLabel("hura")
                if lock.isLocked {
                    VStack(spacing: 12) {
                        Button {
                            Task { await lock.unlock() }
                        } label: {
                            Label("Unlock", systemImage: "faceid")
                                .frame(minWidth: 180)
                        }
                        .prominentButton()
                        .buttonBorderShape(.capsule)
                        .controlSize(.large)
                        .disabled(lock.isAuthenticating)
                        if let error = lock.lastError {
                            Text(error)
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .multilineTextAlignment(.center)
                                .padding(.horizontal)
                        }
                    }
                }
            }
        }
    }
}
