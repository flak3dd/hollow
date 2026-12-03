import SwiftUI

struct WelcomeView: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var showHelp = false
    @State private var showScanner = false
    @State private var appeared = false

    var body: some View {
        ZStack {
            HollowBackdrop()
            ScrollView {
                VStack(spacing: 28) {
                    hero
                    Button {
                        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                        showScanner = true
                    } label: {
                        Label("Scan pairing code from your Mac", systemImage: "qrcode.viewfinder")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, fullWidth: true))
                    ConnectForm(showsScanButton: false, title: "Or enter it by hand")
                        .card(padding: 18)
                    VStack(spacing: 12) {
                        Button {
                            UIImpactFeedbackGenerator(style: .soft).impactOccurred()
                            store.useSample()
                        } label: {
                            Label("Explore the sample workspace", systemImage: "flask")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, fullWidth: true))

                        Button {
                            showHelp = true
                        } label: {
                            Text("Where do I find the address and token?")
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .font(Typo.small)
                        .foregroundStyle(Palette.accent)
                    }
                }
                .padding(.horizontal, 20)
                .padding(.top, 40)
                .padding(.bottom, 32)
                .frame(maxWidth: 520)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .fullScreenCover(isPresented: $showScanner) { PairingScannerSheet() }
        .sheet(isPresented: $showHelp) {
            NavigationStack {
                HelpView()
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { showHelp = false }
                        }
                    }
            }
                .presentationDetents([.large])
        }
    }

    private var hero: some View {
        VStack(spacing: 16) {
            Image("HollowMark")
                .resizable()
                .scaledToFit()
                .frame(width: 92, height: 92)
                .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous).strokeBorder(.white.opacity(0.12)))
                .shadow(color: Palette.accent.opacity(0.55), radius: appeared ? 28 : 8)
                .scaleEffect(appeared ? 1 : 0.85)
                .accessibilityHidden(true)
            VStack(spacing: 6) {
                Text("BROWSER WORKSPACE")
                    .font(Typo.label)
                    .tracking(2)
                    .foregroundStyle(Palette.accent)
                Text("Hollow")
                    .font(.system(size: 44, weight: .bold))
                    .foregroundStyle(Palette.text)
                Text("Browser profiles, in focus. Launch, check and hand them to an agent from your iPhone.")
                    .font(Typo.body)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Palette.textSecondary)
            }
            .opacity(appeared ? 1 : 0)
            .offset(y: appeared ? 0 : 8)
        }
        .onAppear {
            withAnimation(.spring(duration: 0.9, bounce: 0.3)) { appeared = true }
        }
    }
}

/// Server address + token form, shared by Welcome and Settings › Server.
struct ConnectForm: View {
    /// Off where the screen already has its own big scan button (Welcome).
    var showsScanButton: Bool = true
    var title: String = "Connect to your Mac"
    @Environment(WorkspaceStore.self) private var store
    @State private var address = ""
    @State private var token = ""
    @State private var error: String?
    @State private var working = false
    @State private var showQRScanner = false
    @FocusState private var focus: Field?

    enum Field { case address, token }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                SectionLabel(text: title)
                Spacer()
                if showsScanButton {
                    Button {
                        showQRScanner = true
                    } label: {
                        Label("Scan Mac QR", systemImage: "qrcode.viewfinder")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                    .disabled(working)
                }
            }
            VStack(spacing: 10) {
                field(icon: "server.rack") {
                    TextField("hollow://pair?... or https://tunnel.trycloudflare.com", text: $address)
                        .keyboardType(.URL)
                        .textContentType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focus, equals: .address)
                        .submitLabel(.next)
                        .onSubmit { focus = .token }
                }
                field(icon: "key.fill") {
                    SecureField(store.hasToken ? "Saved token (leave empty to keep)" : "Companion token (hlw_tok_... or embedded in pair URI)", text: $token)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        // Not a password: keep iOS from offering to save it in Passwords.
                        .textContentType(.oneTimeCode)
                        .focused($focus, equals: .token)
                        .submitLabel(.go)
                        .onSubmit { connect() }
                }
            }
            if let error {
                ErrorBanner(message: error) { withAnimation { self.error = nil } }
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
            Button(action: connect) {
                HStack(spacing: 8) {
                    if working {
                        ProgressView().tint(Palette.ink(on: .dark))
                    } else {
                        Image(systemName: "bolt.horizontal.fill")
                    }
                    Text(working ? "Checking server…" : "Connect")
                }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, fullWidth: true))
            .disabled(working || address.trimmingCharacters(in: .whitespaces).isEmpty)
            .sensoryFeedback(.success, trigger: store.connection == .online && store.mode == .live)

            Text("Your token is kept in the iPhone Keychain and sent only to this server.")
                .font(Typo.caption)
                .foregroundStyle(Palette.textTertiary)
        }
        .onAppear { if address.isEmpty { address = store.serverURL } }
        .fullScreenCover(isPresented: $showQRScanner) {
            PairingScannerSheet()
        }
    }

    private func field<Content: View>(icon: String, @ViewBuilder content: () -> Content) -> some View {
        HStack(spacing: 10) {
            Image(systemName: icon)
                .font(.footnote)
                .foregroundStyle(Palette.textTertiary)
                .frame(width: 18)
            content()
                .font(Typo.mono)
                .foregroundStyle(Palette.text)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 12)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous).strokeBorder(Palette.stroke))
    }

    private func connect() {
        guard !working else { return }
        focus = nil
        working = true
        withAnimation { error = nil }
        Task {
            do {
                try await store.connect(urlString: address, token: token)
                token = ""
            } catch {
                UINotificationFeedbackGenerator().notificationOccurred(.error)
                withAnimation { self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription }
            }
            working = false
        }
    }
}
