import AuthenticationServices
import HuraKit
import StoreKit
import SwiftUI

/// The Account tab: signing in to hura cloud when signed out, and the
/// account and its devices when signed in. Servers and sessions need no
/// account; the trackers are kept in one.
struct AccountView: View {
    @Environment(AccountModel.self) private var account
    @Environment(TrackersModel.self) private var trackers
    @State private var showingSettings = false

    var body: some View {
        NavigationStack {
            Group {
                if account.session == nil {
                    SignInForm()
                } else {
                    SignedIn()
                }
            }
            .navigationTitle("Account")
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button { showingSettings = true } label: { Label("Settings", glyph: .settings) }
                }
            }
            .sheet(isPresented: $showingSettings) { AppSettingsView() }
        }
        .task { await account.load() }
    }
}

/// An address, then the code emailed to it.
private struct SignInForm: View {
    @Environment(AccountModel.self) private var account
    @Environment(TrackersModel.self) private var trackers
    @State private var email = ""
    @State private var code = ""
    @State private var nonce = ""
    @FocusState private var focused: Bool
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        CanvasForm {
            Section {
                if let sentTo = account.codeSentTo {
                    LabeledContent("Sent to", value: sentTo)
                    TextField("Six-digit code", text: $code)
                        .keyboardType(.numberPad)
                        .textContentType(.oneTimeCode)
                        .focused($focused)
                    Button("Sign In", action: verify)
                        .disabled(account.busy || code.filter(\.isNumber).count != 6)
                } else {
                    TextField("you@example.com", text: $email)
                        .keyboardType(.emailAddress)
                        .textContentType(.emailAddress)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focused)
                        .onSubmit(send)
                    Button("Email Me a Code", action: send)
                        .disabled(account.busy || !email.contains("@"))
                }
            } header: {
                Text("Sign in to hura cloud")
            } footer: {
                if account.codeSentTo != nil {
                    Text("The code works for ten minutes, once.")
                } else {
                    Text("Your trackers and their filters, kept in one place, the same on every device you sign in on, and read for you so you hear when something changes: hourly on the free plan, every minute on Pro. Servers and sessions work without an account.")
                }
            }
            if account.codeSentTo == nil {
                Section {
                    SignInWithAppleButton(.signIn) { request in
                        request.requestedScopes = [.email]
                        let n = account.appleNonce()
                        nonce = n.nonce
                        request.nonce = n.hashed
                    } onCompletion: { result in
                        Task { await account.signInWithApple(result, nonce: nonce, trackers: trackers) }
                    }
                    .signInWithAppleButtonStyle(colorScheme == .dark ? .white : .black)
                    .frame(height: 44)
                    .clipShape(Capsule())
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(Color.clear)
                    .disabled(account.busy)
                }
            }
            if account.codeSentTo != nil {
                Section {
                    Button("Send Another Code") { Task { await account.sendCode(to: account.codeSentTo ?? email) } }
                        .disabled(account.busy)
                    Button("Use Another Address") {
                        code = ""
                        account.startOver()
                    }
                }
            }
            if account.busy {
                Section { WaitingRow() }
            }
            if let error = account.error {
                Section { Text(error).foregroundStyle(Color.bad).font(.callout) }
            }
        }
    }

    private func send() {
        guard email.contains("@") else { return }
        Task {
            await account.sendCode(to: email)
            focused = account.codeSentTo != nil
        }
    }

    private func verify() {
        Task {
            await account.verify(code: code.filter(\.isNumber), trackers: trackers)
            if account.session != nil { code = "" }
        }
    }
}

/// The account and its devices.
private struct SignedIn: View {
    @Environment(AccountModel.self) private var account
    @Environment(TrackersModel.self) private var trackers
    @State private var confirmSignOut = false
    @State private var confirmDelete = false
    /// The export, once it has been fetched, to share or save.
    @State private var exported: URL?

    var body: some View {
        CanvasForm {
            // Who is signed in, as a server's row says what it is.
            Section {
                HStack(spacing: 12) {
                    GlyphTile(glyph: .account)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(account.name).font(.headline).foregroundStyle(.ink).lineLimit(1)
                        Text((account.account?.plan).map { "hura cloud · \($0.capitalized)" } ?? "hura cloud")
                            .font(.subheadline)
                            .foregroundStyle(.dim)
                    }
                }
                .padding(.vertical, 2)
                .accessibilityElement(children: .combine)
            }
            PlanSection()
            Section("Devices") {
                ForEach(account.devices) { d in
                    DeviceRow(device: d)
                        .swipeActions {
                            if !d.current {
                                Button("Sign Out", role: .destructive) { Task { await account.signOut(device: d) } }
                            }
                        }
                }
            }
            Section {
                Button("Sign Out", role: .destructive) { confirmSignOut = true }
            } footer: {
                Text("This iPhone stops showing your trackers. Your account keeps them for your other devices.")
            }
            Section {
                if let exported {
                    ShareLink(item: exported) { Label("Share Export", systemImage: "square.and.arrow.up") }
                } else {
                    Button("Export My Data") { Task { exported = await account.export() } }
                        .disabled(account.busy)
                }
                Button("Delete Account", role: .destructive) { confirmDelete = true }
                    .disabled(account.busy)
            } header: {
                Text("Your Data")
            } footer: {
                Text("The export is everything hura cloud keeps about you, as JSON. Tokens are never included.")
            }
            if let error = account.error {
                Section { Text(error).foregroundStyle(Color.bad).font(.callout) }
            }
        }
        .refreshable { await account.load() }
        .alert("Delete your hura cloud account?", isPresented: $confirmDelete) {
            Button("Cancel", role: .cancel) {}
            Button("Delete for Good", role: .destructive) {
                Task { await account.deleteAccount(trackers: trackers) }
            }
        } message: {
            if account.account?.appStore?.isLive == true {
                Text("This deletes the account, its trackers and their tokens, and signs out every device. It can't be undone.\n\nYour App Store subscription is Apple's to cancel: cancel it in Settings first, or it goes on renewing.")
            } else {
                Text("This deletes the account, its trackers and their tokens, and signs out every device. It can't be undone.")
            }
        }
        .alert("Sign out of hura cloud?", isPresented: $confirmSignOut) {
            Button("Cancel", role: .cancel) {}
            Button("Sign Out", role: .destructive) { Task { await account.signOut(trackers: trackers) } }
        } message: {
            Text("This iPhone stops showing your trackers until you sign in again.")
        }
    }
}

/// The plan: hura cloud Pro to buy through the App Store, or the
/// subscription that pays for it, managed where it was bought.
private struct PlanSection: View {
    @Environment(AccountModel.self) private var account
    @Environment(StoreModel.self) private var store
    @State private var managing = false

    var body: some View {
        Group {
            if let me = account.account {
                if let apple = me.appStore, apple.isLive {
                    subscribed(apple)
                } else if me.subscription?.isLive == true {
                    Section {
                        LabeledContent("Plan", value: me.plan.capitalized)
                    } footer: {
                        Text("Paid for outside the App Store. Change or cancel it in hura on your computer.")
                    }
                } else if me.appStoreProduct != nil, let product = store.product {
                    offer(product)
                }
            }
        }
        .task(id: account.account?.appStoreProduct) { await store.load(account.account?.appStoreProduct) }
        // Signed in, or back: what was bought while signed out or offline.
        .task(id: account.account?.account) {
            if account.account != nil { await store.handOverUnfinished() }
        }
        .manageSubscriptionsSheet(isPresented: $managing)
    }

    private func subscribed(_ apple: CloudAccount.AppStoreSubscription) -> some View {
        Section {
            if let end = apple.expiresAt {
                LabeledContent(apple.autoRenew ? "Renews" : "Ends", value: end.formatted(date: .abbreviated, time: .omitted))
            }
            Button("Manage Subscription") { managing = true }
        } header: {
            Text("hura cloud \(account.account?.plan.capitalized ?? "Pro")")
        } footer: {
            if apple.status == "grace_period" {
                Text("The App Store couldn't take the last payment. Update your payment method in Settings to keep your plan.")
                    .foregroundStyle(Color.bad)
            }
        }
    }

    private func offer(_ product: Product) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 3) {
                Text(product.displayName).font(.headline).foregroundStyle(.ink)
                if !product.description.isEmpty {
                    Text(product.description).font(.subheadline).foregroundStyle(.dim)
                }
            }
            .padding(.vertical, 2)
            Button {
                Task { await store.buy() }
            } label: {
                if let period = product.subscription?.subscriptionPeriod {
                    Text("Subscribe for \(product.displayPrice) a \(period.words)")
                } else {
                    Text("Subscribe for \(product.displayPrice)")
                }
            }
            .disabled(store.busy || !AppStore.canMakePayments)
            Button("Restore Purchases") { Task { await store.restore() } }
                .disabled(store.busy)
            if store.busy {
                WaitingRow()
            }
            if let error = store.error {
                Text(error).foregroundStyle(Color.bad).font(.callout)
            }
        } header: {
            Text("Upgrade")
        } footer: {
            Text("Pro reads your trackers every minute, and at once when GitHub or Jira says something changed, with no limit on trackers or filters. Free reads one tracker, with up to three filters, once an hour.\n\nPaid through your Apple Account. Renews automatically until you cancel it in Settings, at least a day before it renews. [Terms of Use](https://www.apple.com/legal/internet-services/itunes/dev/stdeula/) · [Privacy Policy](https://gethura.app/privacy.html)")
        }
    }
}

private struct DeviceRow: View {
    let device: CloudDevice

    var body: some View {
        HStack(spacing: 12) {
            GlyphTile(glyph: icon, size: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text(device.name).foregroundStyle(.ink)
                Text(device.current ? "This device" : "Last seen \(device.lastSeenAt.formatted(.relative(presentation: .named)))")
                    .font(.caption).foregroundStyle(.dim)
            }
        }
    }

    private var icon: Glyph {
        switch device.platform {
        case "ios": .phone
        case "macos": .laptop
        default: .desktop
        }
    }
}
