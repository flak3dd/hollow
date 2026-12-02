//
//  WalletView.swift
//  Hollow
//
//  Saved payment cards and personal-details presets that a profile's agent
//  can fill into forms. Hollow fills them itself, after you approve each
//  fill; the agent only ever sees a card's label, brand, last four digits
//  and expiry, and a preset's name.
//
//  Card numbers and security codes are write-only: this pane can replace
//  them but never shows them, because the server never returns them.
//

import SwiftUI

// MARK: - Pane

struct WalletView: View {
    @Bindable var model: AppModel

    @State private var listing = WalletListing(cards: [], presets: [])
    @State private var loadError: String?
    @State private var cardEditor: CardDraft?
    @State private var presetEditor: PresetDraft?
    @State private var confirmingDelete: DeleteTarget?

    private struct DeleteTarget: Identifiable {
        let id: String
        let label: String
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                header
                if let loadError {
                    Text(loadError)
                        .font(Typo.small)
                        .foregroundStyle(Palette.failed)
                }
                cardsSection
                presetsSection
            }
            .padding(24)
            .frame(maxWidth: 760, alignment: .leading)
        }
        .task(id: model.serverState.isRunning) { await reload() }
        .sheet(item: $cardEditor) { draft in
            CardEditor(draft: draft, presets: listing.presets, profiles: model.profiles) { input in
                try await saveCard(id: draft.id, input: input)
            } onClose: {
                cardEditor = nil
            }
        }
        .sheet(item: $presetEditor) { draft in
            PresetEditor(draft: draft, profiles: model.profiles) { input in
                try await savePreset(id: draft.id, input: input)
            } onClose: {
                presetEditor = nil
            }
        }
        .confirmationDialog(
            "Delete \(confirmingDelete?.label ?? "this item")?",
            isPresented: Binding(get: { confirmingDelete != nil }, set: { if !$0 { confirmingDelete = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                if let target = confirmingDelete {
                    Task { await delete(target.id) }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The agent can no longer fill it. This cannot be undone.")
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Wallet").font(Typo.title).foregroundStyle(Palette.text)
            Text("Cards and personal details an agent can fill into forms. Hollow fills them itself after you approve each fill, and never submits the form. The agent sees only labels, the card brand, last four digits and expiry.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var cardsSection: some View {
        section(title: "Cards", addTitle: "Add card", onAdd: { cardEditor = CardDraft() }) {
            if listing.cards.isEmpty {
                empty("No saved cards.")
            }
            ForEach(listing.cards) { card in
                row(
                    icon: "creditcard",
                    title: card.label,
                    detail: cardDetail(card),
                    onEdit: { Task { await editCard(card) } },
                    onDelete: { confirmingDelete = DeleteTarget(id: card.id, label: card.label) }
                )
            }
        }
    }

    private var presetsSection: some View {
        section(title: "Personal details", addTitle: "Add preset", onAdd: { presetEditor = PresetDraft() }) {
            if listing.presets.isEmpty {
                empty("No saved presets, such as Personal or Work.")
            }
            ForEach(listing.presets) { preset in
                row(
                    icon: "person.text.rectangle",
                    title: preset.label,
                    detail: presetDetail(preset),
                    onEdit: { Task { await editPreset(preset) } },
                    onDelete: { confirmingDelete = DeleteTarget(id: preset.id, label: preset.label) }
                )
            }
        }
    }

    private func cardDetail(_ card: WalletCard) -> String {
        var parts = ["\(card.masked)", "exp \(card.expiry)"]
        parts.append(card.hasCvc ? "code saved" : "no code saved")
        if let pid = card.billingDetailsId, let p = listing.presets.first(where: { $0.id == pid }) {
            parts.append("billing: \(p.label)")
        } else if card.hasBillingAddress {
            parts.append("billing address saved")
        }
        parts.append(scope(card.allowedDomains, profileId: card.profileId))
        return parts.joined(separator: " · ")
    }

    private func presetDetail(_ preset: WalletPreset) -> String {
        var parts = ["\(preset.fields.count) field\(preset.fields.count == 1 ? "" : "s")"]
        parts.append(preset.requireApproval ? "asks before filling" : "fills without asking")
        parts.append(scope(preset.allowedDomains, profileId: preset.profileId))
        return parts.joined(separator: " · ")
    }

    private func scope(_ domains: [String], profileId: String?) -> String {
        var s = domains.isEmpty ? "any site" : domains.joined(separator: ", ")
        if let pid = profileId {
            s += " · only \(model.profiles.first(where: { $0.id == pid })?.name ?? "one profile")"
        }
        return s
    }

    @ViewBuilder
    private func section<Content: View>(
        title: String,
        addTitle: String,
        onAdd: @escaping () -> Void,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(title).font(Typo.heading).foregroundStyle(Palette.text)
                Spacer()
                Button(addTitle, systemImage: "plus", action: onAdd)
                    .disabled(model.server.api == nil)
            }
            VStack(spacing: 0) { content() }
                .background(RoundedRectangle(cornerRadius: 8).fill(Palette.panel))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(Palette.stroke))
        }
    }

    private func empty(_ text: String) -> some View {
        Text(text)
            .font(Typo.small)
            .foregroundStyle(Palette.textFaint)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
    }

    private func row(
        icon: String,
        title: String,
        detail: String,
        onEdit: @escaping () -> Void,
        onDelete: @escaping () -> Void
    ) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).foregroundStyle(Palette.accent).frame(width: 22)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(Typo.value).foregroundStyle(Palette.text)
                Text(detail).font(Typo.small).foregroundStyle(Palette.textDim).lineLimit(2)
            }
            Spacer()
            Button("Edit", action: onEdit)
            Button(role: .destructive, action: onDelete) {
                Image(systemName: "trash")
            }
            .help("Delete")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
    }

    // MARK: Actions

    private func reload() async {
        guard let api = model.server.api else {
            listing = WalletListing(cards: [], presets: [])
            return
        }
        do {
            listing = try await api.listWallet()
            loadError = nil
        } catch {
            loadError = "Could not load the wallet: \(error.localizedDescription)"
        }
    }

    private func editCard(_ card: WalletCard) async {
        guard let api = model.server.api else { return }
        do {
            let editable = try await api.walletCardEditable(id: card.id)
            cardEditor = CardDraft(editable)
        } catch {
            loadError = "Could not open \(card.label): \(error.localizedDescription)"
        }
    }

    private func editPreset(_ preset: WalletPreset) async {
        guard let api = model.server.api else { return }
        do {
            let editable = try await api.walletPresetEditable(id: preset.id)
            presetEditor = PresetDraft(editable)
        } catch {
            loadError = "Could not open \(preset.label): \(error.localizedDescription)"
        }
    }

    private func saveCard(id: String?, input: WalletCardInput) async throws {
        guard let api = model.server.api else { return }
        if let id {
            _ = try await api.updateWalletCard(id: id, input: input)
        } else {
            _ = try await api.createWalletCard(input)
        }
        await reload()
    }

    private func savePreset(id: String?, input: WalletPresetInput) async throws {
        guard let api = model.server.api else { return }
        if let id {
            _ = try await api.updateWalletPreset(id: id, input: input)
        } else {
            _ = try await api.createWalletPreset(input)
        }
        await reload()
    }

    private func delete(_ id: String) async {
        guard let api = model.server.api else { return }
        do {
            try await api.deleteWalletItem(id: id)
            loadError = nil
        } catch {
            loadError = "Could not delete: \(error.localizedDescription)"
        }
        await reload()
    }
}

// MARK: - Drafts

private func domainsText(_ domains: [String]) -> String { domains.joined(separator: ", ") }

private func parseDomains(_ text: String) -> [String] {
    text.split(whereSeparator: { $0 == "," || $0 == " " || $0 == "\n" })
        .map { $0.trimmingCharacters(in: .whitespaces) }
        .filter { !$0.isEmpty }
}

private func trimmedOrNil(_ s: String) -> String? {
    let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
    return t.isEmpty ? nil : t
}

struct CardDraft: Identifiable {
    enum Billing: Hashable { case none, preset(String), address }

    /// nil for a new card.
    var id: String?
    var editorId = UUID()
    var label = ""
    var masked = ""
    var number = ""
    var expMonth = Calendar.current.component(.month, from: Date())
    var expYear = Calendar.current.component(.year, from: Date()) + 3
    var cvc = ""
    var hasCvc = false
    var clearCvc = false
    var holderName = ""
    var billing: Billing = .none
    var address = WalletAddress()
    var domains = ""
    var profileId: String?

    init() {}

    init(_ e: WalletCardEditable) {
        id = e.id
        label = e.label
        masked = "•••• \(e.last4)"
        expMonth = e.expMonth
        expYear = e.expYear
        hasCvc = e.hasCvc
        holderName = e.holderName ?? ""
        if let pid = e.billingDetailsId {
            billing = .preset(pid)
        } else if let a = e.billing, !a.isEmpty {
            billing = .address
            address = a
        }
        domains = domainsText(e.allowedDomains)
        profileId = e.profileId
    }

    var isNew: Bool { id == nil }

    func input() -> WalletCardInput {
        let digits = number.filter(\.isNumber)
        return WalletCardInput(
            label: label.trimmingCharacters(in: .whitespaces),
            number: digits.isEmpty ? nil : digits,
            expMonth: expMonth,
            expYear: expYear,
            cvc: trimmedOrNil(cvc),
            clearCvc: clearCvc && trimmedOrNil(cvc) == nil,
            holderName: trimmedOrNil(holderName),
            billing: billing == .address ? address.cleaned : nil,
            billingDetailsId: { if case let .preset(id) = billing { return id } else { return nil } }(),
            allowedDomains: parseDomains(domains),
            profileId: profileId
        )
    }
}

struct PresetDraft: Identifiable {
    var id: String?
    var editorId = UUID()
    var label = ""
    var givenName = ""
    var middleName = ""
    var familyName = ""
    var email = ""
    var phone = ""
    var company = ""
    var address = WalletAddress()
    var hasBirthDate = false
    var birthDate = Calendar.current.date(byAdding: .year, value: -30, to: Date()) ?? Date()
    var custom: [WalletCustomField] = []
    var domains = ""
    var profileId: String?
    var requireApproval = true

    init() {}

    init(_ e: WalletPresetEditable) {
        id = e.id
        label = e.label
        let v = e.values
        givenName = v.givenName ?? ""
        middleName = v.middleName ?? ""
        familyName = v.familyName ?? ""
        email = v.email ?? ""
        phone = v.phone ?? ""
        company = v.company ?? ""
        address = v.address ?? WalletAddress()
        if let b = v.birthDate, let d = Self.isoDay.date(from: b) {
            hasBirthDate = true
            birthDate = d
        }
        custom = v.custom ?? []
        domains = domainsText(e.allowedDomains)
        profileId = e.profileId
        requireApproval = e.requireApproval
    }

    static let isoDay: DateFormatter = {
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(secondsFromGMT: 0)
        f.dateFormat = "yyyy-MM-dd"
        return f
    }()

    func input() -> WalletPresetInput {
        let fields = custom
            .map { WalletCustomField(key: $0.key.trimmingCharacters(in: .whitespaces), value: $0.value) }
            .filter { !$0.key.isEmpty && !$0.value.isEmpty }
        return WalletPresetInput(
            label: label.trimmingCharacters(in: .whitespaces),
            values: WalletPresetValues(
                givenName: trimmedOrNil(givenName),
                middleName: trimmedOrNil(middleName),
                familyName: trimmedOrNil(familyName),
                email: trimmedOrNil(email),
                phone: trimmedOrNil(phone),
                company: trimmedOrNil(company),
                address: address.cleaned,
                birthDate: hasBirthDate ? Self.isoDay.string(from: birthDate) : nil,
                custom: fields.isEmpty ? nil : fields
            ),
            allowedDomains: parseDomains(domains),
            profileId: profileId,
            requireApproval: requireApproval
        )
    }
}

// MARK: - Editors

private struct CardEditor: View {
    @State var draft: CardDraft
    let presets: [WalletPreset]
    let profiles: [Profile]
    let onSave: (WalletCardInput) async throws -> Void
    let onClose: () -> Void

    @State private var error: String?
    @State private var saving = false

    private var canSave: Bool {
        !draft.label.trimmingCharacters(in: .whitespaces).isEmpty
            && (!draft.isNew || draft.number.filter(\.isNumber).count >= 12)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(draft.isNew ? "Add card" : "Edit \(draft.label)")
                .font(Typo.title)
                .padding([.horizontal, .top], 20)
            Form {
                Section("Card") {
                    TextField("Label", text: $draft.label, prompt: Text("Personal Visa"))
                    SecureField(
                        "Card number",
                        text: $draft.number,
                        prompt: Text(draft.isNew ? "Card number" : "\(draft.masked) (leave blank to keep)")
                    )
                    HStack {
                        Picker("Expires", selection: $draft.expMonth) {
                            ForEach(1...12, id: \.self) { Text(String(format: "%02d", $0)).tag($0) }
                        }
                        Picker("", selection: $draft.expYear) {
                            let now = Calendar.current.component(.year, from: Date())
                            ForEach(Array(Set((now - 1)...(now + 15)).union([draft.expYear])).sorted(), id: \.self) {
                                Text(String($0)).tag($0)
                            }
                        }
                        .labelsHidden()
                    }
                    SecureField(
                        "Security code",
                        text: $draft.cvc,
                        prompt: Text(draft.hasCvc ? "Saved (leave blank to keep)" : "Optional")
                    )
                    if draft.hasCvc {
                        Toggle("Forget the saved security code", isOn: $draft.clearCvc)
                    }
                    TextField("Name on card", text: $draft.holderName, prompt: Text("Optional"))
                }
                Section("Billing address") {
                    Picker("Billing address", selection: $draft.billing) {
                        Text("None").tag(CardDraft.Billing.none)
                        ForEach(presets) { p in
                            Text("From \(p.label)").tag(CardDraft.Billing.preset(p.id))
                        }
                        Text("Enter an address").tag(CardDraft.Billing.address)
                    }
                    if draft.billing == .address {
                        AddressFields(address: $draft.address)
                    }
                }
                LimitsSection(domains: $draft.domains, profileId: $draft.profileId, profiles: profiles)
            }
            .formStyle(.grouped)
            footer
        }
        .frame(width: 520, height: 640)
    }

    private var footer: some View {
        HStack {
            if let error {
                Text(error).font(Typo.small).foregroundStyle(Palette.failed).lineLimit(3)
            }
            Spacer()
            Button("Cancel", role: .cancel, action: onClose).keyboardShortcut(.cancelAction)
            Button(saving ? "Saving…" : "Save") {
                saving = true
                Task {
                    defer { saving = false }
                    do {
                        try await onSave(draft.input())
                        onClose()
                    } catch {
                        self.error = error.localizedDescription
                    }
                }
            }
            .keyboardShortcut(.defaultAction)
            .disabled(!canSave || saving)
        }
        .padding(16)
    }
}

private struct PresetEditor: View {
    @State var draft: PresetDraft
    let profiles: [Profile]
    let onSave: (WalletPresetInput) async throws -> Void
    let onClose: () -> Void

    @State private var error: String?
    @State private var saving = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(draft.isNewPreset ? "Add personal details" : "Edit \(draft.label)")
                .font(Typo.title)
                .padding([.horizontal, .top], 20)
            Form {
                Section("Preset") {
                    TextField("Name", text: $draft.label, prompt: Text("Personal, Work…"))
                }
                Section("Name and contact") {
                    TextField("First name", text: $draft.givenName)
                    TextField("Middle name", text: $draft.middleName)
                    TextField("Last name", text: $draft.familyName)
                    TextField("Email", text: $draft.email)
                    TextField("Phone", text: $draft.phone)
                    TextField("Company", text: $draft.company)
                    Toggle("Date of birth", isOn: $draft.hasBirthDate)
                    if draft.hasBirthDate {
                        DatePicker("Born", selection: $draft.birthDate, displayedComponents: .date)
                    }
                }
                Section("Address") {
                    AddressFields(address: $draft.address)
                }
                Section {
                    ForEach(draft.custom.indices, id: \.self) { i in
                        HStack {
                            TextField("Field", text: $draft.custom[i].key, prompt: Text("e.g. loyalty_id"))
                            TextField("Value", text: $draft.custom[i].value)
                            Button(role: .destructive) {
                                draft.custom.remove(at: i)
                            } label: {
                                Image(systemName: "minus.circle")
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                    Button("Add field", systemImage: "plus") {
                        draft.custom.append(WalletCustomField(key: "", value: ""))
                    }
                } header: {
                    Text("Custom fields")
                } footer: {
                    Text("Matched to a form field whose name, id or label is the same as the field name.")
                }
                LimitsSection(domains: $draft.domains, profileId: $draft.profileId, profiles: profiles)
                Section {
                    Toggle("Ask me before each fill", isOn: $draft.requireApproval)
                } footer: {
                    Text("Card fills always ask.")
                }
            }
            .formStyle(.grouped)
            HStack {
                if let error {
                    Text(error).font(Typo.small).foregroundStyle(Palette.failed).lineLimit(3)
                }
                Spacer()
                Button("Cancel", role: .cancel, action: onClose).keyboardShortcut(.cancelAction)
                Button(saving ? "Saving…" : "Save") {
                    saving = true
                    Task {
                        defer { saving = false }
                        do {
                            try await onSave(draft.input())
                            onClose()
                        } catch {
                            self.error = error.localizedDescription
                        }
                    }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(draft.label.trimmingCharacters(in: .whitespaces).isEmpty || saving)
            }
            .padding(16)
        }
        .frame(width: 520, height: 700)
    }
}

private extension PresetDraft {
    var isNewPreset: Bool { id == nil }
}

private struct AddressFields: View {
    @Binding var address: WalletAddress

    var body: some View {
        TextField("Address line 1", text: bind(\.line1))
        TextField("Address line 2", text: bind(\.line2))
        TextField("City or suburb", text: bind(\.city))
        TextField("State or region", text: bind(\.region))
        TextField("Postcode", text: bind(\.postcode))
        TextField("Country", text: bind(\.country), prompt: Text("AU or Australia"))
    }

    private func bind(_ key: WritableKeyPath<WalletAddress, String?>) -> Binding<String> {
        Binding(
            get: { address[keyPath: key] ?? "" },
            set: { address[keyPath: key] = $0 }
        )
    }
}

private struct LimitsSection: View {
    @Binding var domains: String
    @Binding var profileId: String?
    let profiles: [Profile]

    var body: some View {
        Section {
            TextField("Only on sites", text: $domains, prompt: Text("Any site (or e.g. shop.example, checkout.stripe.com)"))
            Picker("Only for profile", selection: $profileId) {
                Text("Any profile").tag(String?.none)
                ForEach(profiles) { p in
                    Text(p.name).tag(String?.some(p.id))
                }
            }
        } header: {
            Text("Limits")
        } footer: {
            Text("A site entry also covers its subdomains.")
        }
    }
}

// MARK: - Approvals

/// Polls for wallet fills waiting on an answer, so the approval appears
/// wherever you are in the app.
@MainActor
@Observable
final class WalletApprovalWatcher {
    private(set) var pending: [WalletApproval] = []
    /// Approvals put off with "Later"; they come back only if re-requested.
    private var snoozed: Set<String> = []
    var current: WalletApproval? {
        get { pending.first { !snoozed.contains($0.id) } }
        set { if newValue == nil, let c = current { snoozed.insert(c.id) } }
    }

    func run(model: AppModel) async {
        while !Task.isCancelled {
            if let api = model.server.api, let list = try? await api.pendingWalletApprovals() {
                pending = list
                snoozed.formIntersection(list.map(\.id))
            } else {
                pending = []
            }
            try? await Task.sleep(for: .seconds(1.5))
        }
    }

    func answer(_ approval: WalletApproval, approve: Bool, model: AppModel) async {
        guard let api = model.server.api else { return }
        _ = try? await api.answerWalletApproval(id: approval.id, approve: approve)
        pending.removeAll { $0.id == approval.id }
    }
}

struct WalletApprovalSheet: View {
    let approval: WalletApproval
    let onAnswer: (Bool) -> Void
    let onLater: () -> Void

    private var requester: String {
        switch approval.requestedBy {
        case "agent": "the profile's agent"
        case "mcp": "an MCP client"
        case "api": "an API client"
        default: approval.requestedBy
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Label(
                approval.kind == "card" ? "Fill a saved card?" : "Fill saved details?",
                systemImage: approval.kind == "card" ? "creditcard" : "person.text.rectangle"
            )
            .font(Typo.title)
            VStack(alignment: .leading, spacing: 6) {
                Text(approval.summary).font(Typo.value)
                Text("on \(approval.domain)").font(Typo.value).foregroundStyle(Palette.accent)
                Text("Asked by \(requester).")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
            Text("Hollow fills the fields itself; the agent does not see the values. Nothing is submitted.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Button("Later", action: onLater)
                Spacer()
                Button("Don't fill", role: .destructive) { onAnswer(false) }
                    .keyboardShortcut(.cancelAction)
                Button("Fill") { onAnswer(true) }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(22)
        .frame(width: 420)
    }
}
