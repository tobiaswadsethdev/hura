import AuthenticationServices
import HuraKit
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
                    Text("Your trackers and their filters, kept in one place, the same on every device you sign in on, and read all day so you hear about a change on time. Servers and sessions work without an account.")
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
            Text("This deletes the account, its trackers and their tokens, and signs out every device. It can't be undone.")
        }
        .alert("Sign out of hura cloud?", isPresented: $confirmSignOut) {
            Button("Cancel", role: .cancel) {}
            Button("Sign Out", role: .destructive) { Task { await account.signOut(trackers: trackers) } }
        } message: {
            Text("This iPhone stops showing your trackers until you sign in again.")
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
