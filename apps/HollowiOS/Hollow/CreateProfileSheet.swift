import SwiftUI

struct CreateProfileSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss

    @State private var name = ""
    @State private var color = BrowserSettingsPane.swatches.randomElement() ?? "#7496FF"
    @State private var proxyId: String?
    @State private var identityId: String?
    @State private var proxyRequired = false
    @State private var headless = false
    @State private var working = false
    @State private var error: String?
    @FocusState private var nameFocused: Bool

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    SampleBanner()

                    // Live preview of the lamp
                    HStack(spacing: 14) {
                        ProfileLamp(name: trimmed.isEmpty ? "?" : trimmed, color: color, size: 58)
                            .animation(.snappy, value: color)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(trimmed.isEmpty ? "New profile" : trimmed)
                                .font(Typo.title)
                                .foregroundStyle(Palette.text)
                                .lineLimit(1)
                            Text("Its own browser, cookies and fingerprint.")
                                .font(Typo.caption)
                                .foregroundStyle(Palette.textTertiary)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .card()

                    VStack(alignment: .leading, spacing: 10) {
                        SectionLabel(text: "Name")
                        TextField("e.g. Research, Shop EU, Client A", text: $name)
                            .font(Typo.body)
                            .focused($nameFocused)
                            .submitLabel(.done)
                            .padding(12)
                            .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous).strokeBorder(Palette.stroke))
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        SectionLabel(text: "Lamp color")
                        ScrollView(.horizontal, showsIndicators: false) {
                            ColorSwatchPicker(selection: $color, swatches: BrowserSettingsPane.swatches)
                                .padding(.vertical, 4)
                        }
                    }

                    VStack(alignment: .leading, spacing: 0) {
                        SectionLabel(text: "Network & identity").padding(.bottom, 10)
                        VStack(spacing: 0) {
                            pickerRow(icon: "network", title: "Proxy",
                                      value: store.proxy(proxyId)?.name ?? "Direct") {
                                Button("Direct (no proxy)") { proxyId = nil; proxyRequired = false }
                                ForEach(store.proxies) { p in
                                    Button { proxyId = p.id } label: { Text("\(p.name) · \(p.kind.label)") }
                                }
                            }
                            Divider().overlay(Palette.stroke)
                            pickerRow(icon: "globe.europe.africa", title: "Identity",
                                      value: store.identity(identityId)?.cityLabel ?? "None") {
                                Button("None") { identityId = nil }
                                ForEach(store.identities) { i in
                                    Button { identityId = i.id } label: { Text("\(i.cityLabel) · \(i.language)") }
                                }
                            }
                            Divider().overlay(Palette.stroke)
                            Toggle(isOn: $proxyRequired) {
                                rowLabel(icon: "lock.shield", title: "Require proxy",
                                         subtitle: "Refuse to launch if the proxy is down.")
                            }
                            .disabled(proxyId == nil)
                            .padding(.horizontal, 14).padding(.vertical, 12)
                            Divider().overlay(Palette.stroke)
                            Toggle(isOn: $headless) {
                                rowLabel(icon: "eye.slash", title: "Headless", subtitle: "Run without a visible window.")
                            }
                            .padding(.horizontal, 14).padding(.vertical, 12)
                        }
                        .card(padding: 0)
                    }

                    if let error { ErrorBanner(message: error) { self.error = nil } }
                }
                .padding(18)
            }
            .background(Palette.base)
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle("New profile")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if working { ProgressView() } else {
                        Button("Create") { create() }
                            .fontWeight(.semibold)
                            .disabled(trimmed.isEmpty)
                    }
                }
            }
            .onAppear { nameFocused = true }
        }
        .tint(Palette.accent)
    }

    private func rowLabel(icon: String, title: String, subtitle: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .foregroundStyle(Palette.accent)
                .frame(width: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(Typo.body).foregroundStyle(Palette.text)
                Text(subtitle).font(Typo.caption).foregroundStyle(Palette.textTertiary)
            }
        }
    }

    private func pickerRow<Content: View>(icon: String, title: String, value: String,
                                          @ViewBuilder content: () -> Content) -> some View {
        Menu {
            content()
        } label: {
            HStack(spacing: 12) {
                Image(systemName: icon).foregroundStyle(Palette.accent).frame(width: 24)
                Text(title).font(Typo.body).foregroundStyle(Palette.text)
                Spacer()
                Text(value).font(Typo.small).foregroundStyle(Palette.textSecondary).lineLimit(1)
                Image(systemName: "chevron.up.chevron.down").font(.caption2).foregroundStyle(Palette.textTertiary)
            }
            .padding(.horizontal, 14).padding(.vertical, 14)
            .contentShape(Rectangle())
        }
    }

    private func create() {
        working = true
        error = nil
        var settings = BrowserSettings()
        settings.headless = headless
        let spec = ProfileSpec(name: trimmed, color: color, settings: settings,
                               proxyId: proxyId, identityId: identityId, proxyRequired: proxyId == nil ? false : proxyRequired)
        Task {
            do {
                _ = try await store.createProfile(spec)
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                dismiss()
            } catch {
                self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
            }
            working = false
        }
    }
}
