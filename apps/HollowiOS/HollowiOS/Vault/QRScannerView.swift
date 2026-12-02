//
//  QRScannerView.swift
//  HollowiOS
//
//  Native AVCaptureSession QR code scanner for instant desktop-to-iOS pairing,
//  with graceful Simulator fallback.
//

import AVFoundation
import HollowKit
import SwiftUI

struct QRScannerSheet: View {
    let onScanned: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var pasteDraft = ""

    var body: some View {
        NavigationStack {
            ZStack {
                HollowPalette.void.ignoresSafeArea()

                #if targetEnvironment(simulator)
                VStack(spacing: 16) {
                    Image(systemName: "qrcode.viewfinder")
                        .font(.system(size: 56))
                        .foregroundStyle(HollowPalette.accent)
                    Text("Camera Unavailable on Simulator")
                        .font(.headline)
                        .foregroundStyle(HollowPalette.text)
                    Text("Paste a hollow://pair?... URI copied from Hollow Desktop (Preferences → Pair iPhone).")
                        .font(.subheadline)
                        .foregroundStyle(HollowPalette.textDim)
                        .multilineTextAlignment(.center)
                    TextField("hollow://pair?v=1&url=…", text: $pasteDraft)
                        .textFieldStyle(.roundedBorder)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    Button("Pair Now") {
                        onScanned(pasteDraft)
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(pasteDraft.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                .padding(24)
                #else
                CameraQRPreview(onScanned: onScanned)
                    .ignoresSafeArea()
                VStack {
                    Spacer()
                    Text("Point at the QR code in Hollow Desktop → Server → Pair iPhone")
                        .font(.caption.weight(.medium))
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .background(.ultraThinMaterial)
                        .clipShape(Capsule())
                        .padding(.bottom, 32)
                }
                #endif
            }
            .navigationTitle("Scan Pairing QR")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
        }
    }
}

#if !targetEnvironment(simulator)
private struct CameraQRPreview: UIViewControllerRepresentable {
    let onScanned: (String) -> Void

    func makeUIViewController(context: Context) -> QRScannerController {
        let vc = QRScannerController()
        vc.onScanned = onScanned
        return vc
    }

    func updateUIViewController(_ uiViewController: QRScannerController, context: Context) {}
}

private final class QRScannerController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onScanned: ((String) -> Void)?
    private let session = AVCaptureSession()
    private var delivered = false

    override func viewDidLoad() {
        super.viewDidLoad()
        guard let device = AVCaptureDevice.default(for: .video),
              let input = try? AVCaptureDeviceInput(device: device),
              session.canAddInput(input) else { return }
        session.addInput(input)

        let output = AVCaptureMetadataOutput()
        if session.canAddOutput(output) {
            session.addOutput(output)
            output.setMetadataObjectsDelegate(self, queue: .main)
            output.metadataObjectTypes = [.qr]
        }

        let preview = AVCaptureVideoPreviewLayer(session: session)
        preview.frame = view.bounds
        preview.videoGravity = .resizeAspectFill
        view.layer.addSublayer(preview)

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            self?.session.startRunning()
        }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        if session.isRunning { session.stopRunning() }
    }

    func metadataOutput(
        _ output: AVCaptureMetadataOutput,
        didOutput metadataObjects: [AVMetadataObject],
        from connection: AVCaptureConnection
    ) {
        guard !delivered,
              let obj = metadataObjects.first as? AVMetadataMachineReadableCodeObject,
              let value = obj.stringValue else { return }
        delivered = true
        session.stopRunning()
        onScanned?(value)
    }
}
#endif
