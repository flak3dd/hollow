import SwiftUI
import UIKit

/// Live Mac Browser Screen Preview sheet backed by `GET /profiles/{id}/viewport/frame`.
struct ViewportPreviewSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let profileId: String
    let profileName: String

    @State private var frame: ViewportFrame?
    @State private var image: UIImage?
    @State private var loading = false
    @State private var autoRefresh = true
    @State private var error: String?

    var body: some View {
        NavigationStack {
            ZStack {
                HollowBackdrop()
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        if store.isOffline {
                            HStack(alignment: .top, spacing: 10) {
                                Image(systemName: "wifi.slash")
                                    .foregroundStyle(Palette.starting)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text("Live screen needs your Mac")
                                        .font(Typo.body.weight(.semibold))
                                        .foregroundStyle(Palette.text)
                                    Text("\(store.serverHost) can't be reached. The screen streams live, so it can't be queued. It comes back on its own when the Mac does.")
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textSecondary)
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .card(padding: 12)
                        } else if let error {
                            ErrorBanner(message: error) { self.error = nil }
                        }

                        if let frame {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(frame.title.isEmpty ? profileName : frame.title)
                                    .font(Typo.headline)
                                    .foregroundStyle(Palette.text)
                                    .lineLimit(1)
                                Text(frame.url)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textSecondary)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .card(padding: 12)
                        }

                        if let image {
                            Image(uiImage: image)
                                .resizable()
                                .scaledToFit()
                                .clipShape(RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                                        .strokeBorder(Palette.stroke)
                                )
                        } else if loading {
                            VStack(spacing: 10) {
                                ProgressView()
                                Text("Capturing Mac viewport…")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textSecondary)
                            }
                            .frame(maxWidth: .infinity, minHeight: 220)
                            .card()
                        } else {
                            EmptyStateView(
                                icon: "macwindow",
                                title: "No frame yet",
                                message: "Launch the profile on your Mac to stream live viewport frames."
                            )
                            .card(padding: 0)
                        }

                        HStack(spacing: 10) {
                            Toggle("Auto-refresh (2.5s)", isOn: $autoRefresh)
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                                .tint(Palette.accent)
                            Spacer()
                            Button {
                                Task { await capture() }
                            } label: {
                                Label(loading ? "Refreshing…" : "Refresh", systemImage: "arrow.clockwise")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            .disabled(loading || store.isOffline)
                        }
                        .card(padding: 12)
                        .opacity(store.isOffline ? 0.45 : 1)
                        .disabled(store.isOffline)
                    }
                    .padding(16)
                }
            }
            .navigationTitle("\(profileName) · Mac Screen")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
            .task(id: autoRefresh) {
                await capture()
                while autoRefresh && !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(2.5))
                    if !Task.isCancelled && autoRefresh {
                        await capture()
                    }
                }
            }
        }
    }

    private func capture() async {
        guard !loading, !store.isOffline else { return }
        loading = true
        defer { loading = false }
        do {
            let captured = try await store.viewportFrame(profileId: profileId)
            frame = captured
            if let data = Data(base64Encoded: captured.imageBase64), let ui = UIImage(data: data) {
                image = ui
            }
            error = nil
        } catch {
            self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
        }
    }
}
