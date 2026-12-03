import SwiftUI
import AVFoundation

// MARK: - What a QR code can carry

/// A scanned code: either a Hollow pairing link
/// `hollow://pair?server=<url>&token=<token>&proxy=<proxy url>&proxy=…`
/// (or Hollow Desktop's `hollow://pair?origin=<url>&token=hlw_tok_…&label=…`)
/// or a single proxy line from any provider (`host:port:user:pass`, `socks5://user:pass@host:port`, …).
struct HollowPairing {
    var server: String?
    var token: String?
    var label: String?
    var proxies: [ParsedProxy]
    var link: MachineLinkInfo = .none

    static func parse(_ raw: String) -> HollowPairing? {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.lowercased().hasPrefix("hollow:"), let c = URLComponents(string: text) {
            let items = c.queryItems ?? []
            let server = items.first { ["server", "origin", "url"].contains($0.name.lowercased()) }?.value?.nilIfEmpty
            let token = items.first { $0.name.lowercased() == "token" }?.value?.nilIfEmpty
            let label = items.first { ["label", "host", "name"].contains($0.name.lowercased()) }?.value?.nilIfEmpty
            let proxies = items.filter { $0.name.lowercased() == "proxy" }.compactMap { item -> ParsedProxy? in
                guard let v = item.value else { return nil }
                return ParsedProxy.parse(v)
            }
            guard server != nil || !proxies.isEmpty else { return nil }
            let link = MachineLinkInfo.parse(items, token: token)
            return HollowPairing(server: server, token: token, label: link.nodeName ?? label, proxies: proxies, link: link)
        }
        if let p = ParsedProxy.parse(text) { return HollowPairing(server: nil, token: nil, label: nil, proxies: [p]) }
        return nil
    }

    struct Outcome {
        var connectedTo: String?
        var matched: [String] = []     // server proxies the iPhone can now use like the Mac does
        var added: [String] = []       // new proxies kept on this iPhone
        var profilesRouted = 0
    }

    /// Connects (when the code carries a server) and wires every proxy up:
    /// one that matches a server proxy becomes that proxy's iPhone sign-in,
    /// so profiles open through the same exit as the Mac browser.
    func apply(to store: WorkspaceStore) async throws -> Outcome {
        var outcome = Outcome()
        if let server {
            try await store.connect(urlString: server, token: token, hostDisplayName: label, link: link)
            outcome.connectedTo = store.serverHost
        }
        var matchedIds: Set<String> = []
        for p in proxies {
            let match = store.proxies.first {
                $0.kind != .wireGuard && $0.host.caseInsensitiveCompare(p.host) == .orderedSame && $0.port == p.port
                    && (p.kind == nil || p.kind == $0.kind)
            }
            if let match, !store.isSample {
                if let user = p.username, !user.isEmpty {
                    ProxyCredentialStore.write(ProxyCredential(username: user, password: p.password ?? ""),
                                               proxyId: match.id, scope: store.phoneScope)
                }
                matchedIds.insert(match.id)
                outcome.matched.append(match.name)
            } else {
                let existing = PhoneProxyStore.shared.proxies.first {
                    $0.host.caseInsensitiveCompare(p.host) == .orderedSame && $0.port == p.port
                }
                let view = ProxyView(id: existing?.id ?? UUID().uuidString, name: existing?.name ?? "\(p.host):\(p.port)",
                                     kind: p.kind ?? existing?.kind ?? .http, host: p.host, port: p.port,
                                     expectedCountry: existing?.expectedCountry)
                PhoneProxyStore.shared.save(view, credential: ProxyCredential(username: p.username ?? "", password: p.password ?? ""))
                outcome.added.append(view.name)
            }
        }
        for profile in store.profiles where profile.proxyId.map(matchedIds.contains) == true {
            PhoneRoute.save(.server, scope: store.phoneScope, profileId: profile.id)
            outcome.profilesRouted += 1
        }
        return outcome
    }
}

// MARK: - Scanner sheet

struct PairingScannerSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss

    enum Phase { case scanning, applying, done(HollowPairing.Outcome), failed(String) }

    @State private var phase: Phase = .scanning
    @State private var cameraState: CameraState = .starting
    @State private var hint: String?
    @State private var pasted = ""
    @State private var showPaste = false

    enum CameraState: Equatable { case starting, running, denied, unavailable }

    var body: some View {
        NavigationStack {
            ZStack {
                Palette.deep.ignoresSafeArea()
                switch phase {
                case .scanning: scanner
                case .applying:
                    VStack(spacing: 14) {
                        ProgressView().controlSize(.large)
                        Text("Setting up…").font(Typo.headline).foregroundStyle(Palette.text)
                    }
                case .done(let o): result(o)
                case .failed(let m): failure(m)
                }
            }
            .navigationTitle("Scan QR code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } }
            }
            .alert("Paste a code", isPresented: $showPaste) {
                TextField("hollow://pair?… or host:port:user:pass", text: $pasted)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("Use") { handle(pasted) }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("Paste the pairing link or a proxy line instead of scanning.")
            }
        }
        .tint(Palette.accent)
    }

    // MARK: Scanning

    private var scanner: some View {
        VStack(spacing: 18) {
            ZStack {
                switch cameraState {
                case .denied:
                    cameraMessage(icon: "camera.fill", title: "Camera access is off",
                                  text: "Allow Hollow to use the camera in Settings to scan the code.",
                                  action: ("Open Settings", {
                                      if let u = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(u) }
                                  }))
                case .unavailable:
                    cameraMessage(icon: "camera.metering.unknown", title: "No camera found",
                                  text: "Paste the code instead.", action: ("Paste code", { showPaste = true }))
                default:
                    QRCameraView(state: $cameraState) { handle($0) }
                    viewfinder
                }
            }
            .frame(maxWidth: 420)
            .aspectRatio(1, contentMode: .fit)
            .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous).strokeBorder(Palette.stroke))

            if let hint {
                Label(hint, systemImage: "exclamationmark.triangle.fill")
                    .font(Typo.small).foregroundStyle(Palette.starting)
                    .transition(.opacity)
            }

            VStack(spacing: 8) {
                Text("Scan the pairing code from your Mac").font(Typo.headline).foregroundStyle(Palette.text)
                Text("The iPhone connects to your server and uses the same proxies as the Mac browser. A proxy line from your provider works too.")
                    .font(Typo.small).multilineTextAlignment(.center).foregroundStyle(Palette.textSecondary)
            }
            .padding(.horizontal, 12)

            Button { showPaste = true } label: { Label("Paste instead", systemImage: "doc.on.clipboard") }
                .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
            Spacer(minLength: 0)
        }
        .padding(20)
    }

    private var viewfinder: some View {
        GeometryReader { geo in
            let side = min(geo.size.width, geo.size.height) * 0.62
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(Palette.accent, style: StrokeStyle(lineWidth: 3, lineCap: .round, dash: [side * 0.22, side * 0.56]))
                .frame(width: side, height: side)
                .shadow(color: Palette.accent.opacity(0.6), radius: 10)
                .position(x: geo.size.width / 2, y: geo.size.height / 2)
                .phaseAnimator([1.0, 1.04]) { v, s in v.scaleEffect(s) } animation: { _ in .easeInOut(duration: 1.1) }
        }
        .allowsHitTesting(false)
    }

    private func cameraMessage(icon: String, title: String, text: String, action: (String, () -> Void)) -> some View {
        VStack(spacing: 12) {
            Image(systemName: icon).font(.system(size: 34, weight: .light)).foregroundStyle(Palette.textTertiary)
            Text(title).font(Typo.headline).foregroundStyle(Palette.text)
            Text(text).font(Typo.small).multilineTextAlignment(.center).foregroundStyle(Palette.textSecondary)
            Button(action.0, action: action.1).buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.surface)
    }

    private func handle(_ code: String) {
        guard case .scanning = phase else { return }
        guard let pairing = HollowPairing.parse(code) else {
            withAnimation { hint = "That code isn't a Hollow pairing code or a proxy." }
            UINotificationFeedbackGenerator().notificationOccurred(.warning)
            return
        }
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        withAnimation(.snappy) { phase = .applying }
        Task {
            do {
                let o = try await pairing.apply(to: store)
                withAnimation(.snappy) { phase = .done(o) }
            } catch {
                withAnimation(.snappy) { phase = .failed(describe(error)) }
            }
        }
    }

    // MARK: Results

    private func result(_ o: HollowPairing.Outcome) -> some View {
        VStack(spacing: 18) {
            Image(systemName: "checkmark.seal.fill")
                .font(.system(size: 54))
                .foregroundStyle(Palette.live)
                .symbolEffect(.bounce, value: true)
            Text("All set").font(Typo.title).foregroundStyle(Palette.text)
            VStack(alignment: .leading, spacing: 12) {
                if let host = o.connectedTo { line("server.rack", "Connected to \(host)") }
                if !o.matched.isEmpty {
                    line("arrow.triangle.merge", "Same proxy as your Mac: \(o.matched.joined(separator: ", "))")
                }
                if o.profilesRouted > 0 {
                    line("iphone", "\(o.profilesRouted) profile\(o.profilesRouted == 1 ? "" : "s") will open on this iPhone through it")
                }
                if !o.added.isEmpty {
                    line("plus.circle", "Saved on this iPhone: \(o.added.joined(separator: ", "))")
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .card()
            Button("Done") { dismiss() }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, fullWidth: true))
            Spacer(minLength: 0)
        }
        .padding(20)
        .frame(maxWidth: 520)
    }

    private func line(_ icon: String, _ text: String) -> some View {
        Label { Text(text).font(Typo.body).foregroundStyle(Palette.text) } icon: {
            Image(systemName: icon).foregroundStyle(Palette.accent)
        }
    }

    private func failure(_ message: String) -> some View {
        VStack(spacing: 16) {
            Image(systemName: "xmark.octagon.fill").font(.system(size: 48)).foregroundStyle(Palette.failed)
            Text("Couldn't pair").font(Typo.title).foregroundStyle(Palette.text)
            Text(message).font(Typo.body).multilineTextAlignment(.center).foregroundStyle(Palette.textSecondary)
            Button("Scan again") { withAnimation(.snappy) { hint = nil; phase = .scanning } }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
        }
        .padding(28)
    }
}

// MARK: - Camera

struct QRCameraView: UIViewControllerRepresentable {
    @Binding var state: PairingScannerSheet.CameraState
    let onCode: (String) -> Void

    func makeUIViewController(context: Context) -> QRCameraController {
        let c = QRCameraController()
        c.onCode = onCode
        c.onState = { s in state = s }
        return c
    }

    func updateUIViewController(_ controller: QRCameraController, context: Context) {
        controller.onCode = onCode
    }
}

final class QRCameraController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onCode: (String) -> Void = { _ in }
    var onState: (PairingScannerSheet.CameraState) -> Void = { _ in }
    private let session = AVCaptureSession()
    private var preview: AVCaptureVideoPreviewLayer?
    private var lastCode: String?
    private var lastAt = Date.distantPast

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: configure()
        case .notDetermined:
            Task { [weak self] in
                let granted = await AVCaptureDevice.requestAccess(for: .video)
                if granted { self?.configure() } else { self?.onState(.denied) }
            }
        default: onState(.denied)
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        preview?.frame = view.bounds
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        let s = session
        DispatchQueue.global(qos: .userInitiated).async { if s.isRunning { s.stopRunning() } }
    }

    private func configure() {
        let discovery = AVCaptureDevice.DiscoverySession(
            deviceTypes: [.builtInWideAngleCamera, .builtInDualCamera, .builtInTripleCamera, .external],
            mediaType: .video, position: .unspecified)
        let device = discovery.devices.first { $0.position == .back } ?? discovery.devices.first
        guard let device, let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input) else {
            onState(.unavailable)
            return
        }
        session.beginConfiguration()
        session.addInput(input)
        let output = AVCaptureMetadataOutput()
        if session.canAddOutput(output) {
            session.addOutput(output)
            output.setMetadataObjectsDelegate(self, queue: .main)
            if output.availableMetadataObjectTypes.contains(.qr) { output.metadataObjectTypes = [.qr] }
        }
        session.commitConfiguration()

        let layer = AVCaptureVideoPreviewLayer(session: session)
        layer.videoGravity = .resizeAspectFill
        layer.frame = view.bounds
        view.layer.addSublayer(layer)
        preview = layer

        let s = session
        DispatchQueue.global(qos: .userInitiated).async { s.startRunning() }
        onState(.running)
    }

    nonisolated func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput metadataObjects: [AVMetadataObject],
                                    from connection: AVCaptureConnection) {
        let value = metadataObjects.compactMap { ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }.first
        MainActor.assumeIsolated {
            guard let value else { return }
            // The same code is seen many times a second; only act on it again after a pause.
            if value == lastCode, Date().timeIntervalSince(lastAt) < 2.5 { return }
            lastCode = value
            lastAt = Date()
            onCode(value)
        }
    }
}
