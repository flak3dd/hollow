//
//  AutofillVaultView.swift
//  Hollow
//
//  Unified encrypted Cards & Personal Detail Presets settings pane:
//  - Saved Cards ({{card:...}}) with spend cap, merchant allowlist & non-submit guarantee
//  - Personal Detail Presets ({{preset:...}})
//  - Profile-Locked Business / Tax Entity Packs ({{entity:...}})
//  - Blind Document Presets ({{doc:...}})
//  - Per-Fill Approval Queue with per-field checkboxes
//  - Immutable Metadata-Only Fill Audit Receipts
//  - Offline Loopback Practice Sandbox quick launchers
//

import SwiftUI
import AppKit
import UniformTypeIdentifiers

enum AutofillVaultTab: String, CaseIterable, Identifiable {
    case card
    case personal
    case entity
    case document

    var id: String { rawValue }

    var label: String {
        switch self {
        case .card: "Saved Cards"
        case .personal: "Personal Details"
        case .entity: "Business Entities"
        case .document: "Blind Documents"
        }
    }

    var icon: String {
        switch self {
        case .card: "creditcard"
        case .personal: "person.text.rectangle"
        case .entity: "building.2"
        case .document: "doc.badge.lock"
        }
    }

    /// Maps the tab to a CSV preset kind. Document presets hold binary files
    /// and are never importable, so they have no CSV kind.
    var detectedKind: VaultCsvDetectedKind? {
        switch self {
        case .card: .card
        case .personal: .personal
        case .entity: .entity
        case .document: nil
        }
    }
}

struct AutofillVaultSection: View {
    var model: AppModel
    @Environment(\.openURL) private var openURL

    @State private var selectedTab: AutofillVaultTab = .card
    /// Always open by default (matching Saved Logins) so the Save Card button is immediately visible.
    @State private var showAddForm = true
    @State private var editingPresetId: String? = nil
    @State private var isSaving = false
    @State private var showCardLimitsDisclosure = false
    @State private var revealCardSecrets = false
    @State private var formValidationHint: String? = nil
    @State private var checkedFieldsByApproval: [String: Set<String>] = [:]
    @State private var csvDuplicateMode: VaultCsvDuplicateMode = .skip
    @State private var isImportingCsv = false
    @State private var lastCsvResult: AutofillCsvImportResultModel? = nil
    /// Local verdict on the file the user picked or dropped, shown before upload.
    @State private var csvPreflight: VaultCsvPreflight? = nil
    /// File name of the pending upload, so the user can confirm what will seal.
    @State private var csvPendingFilename: String? = nil
    @State private var csvIsDropTargeted = false

    // Shared preset fields
    @State private var alias = ""
    @State private var label = ""
    @State private var profileId: String? = nil
    @State private var countryCode = ""

    // Card fields (cleared immediately after sealing)
    @State private var cardNumber = ""
    @State private var cardCvv = ""
    @State private var cardExpMonth = ""
    @State private var cardExpYear = ""
    @State private var cardholderName = ""
    @State private var billingPostal = ""
    @State private var billingCity = ""
    @State private var billingRegion = ""
    @State private var issuerCountry = ""
    @State private var txOrigin = "https://checkout.example"
    @State private var txOutcome = "approved"
    @State private var txThreeDs = "challenge_passed"
    @State private var maxAmountDollars = ""
    @State private var allowedCurrencies = ""
    @State private var allowedMerchants = ""
    @State private var requireKnownPsp = true

    // Personal fields
    @State private var fullName = ""
    @State private var email = ""
    @State private var phone = ""
    @State private var addressLine1 = ""
    @State private var addressLine2 = ""
    @State private var city = ""
    @State private var stateRegion = ""
    @State private var postalCode = ""
    @State private var country = ""
    @State private var dateOfBirth = ""
    @State private var shippingNotes = ""

    // Business entity fields
    @State private var legalName = ""
    @State private var tradeName = ""
    @State private var taxId = ""
    @State private var billingEmail = ""
    @State private var billingPhone = ""
    @State private var iban = ""
    @State private var bsbAccount = ""

    // Document fields
    @State private var docFilename = ""
    @State private var docMime = "application/pdf"
    @State private var docType = "id_verification"
    @State private var docBase64 = ""
    @State private var docByteCount = 0

    private var filteredPresets: [AutofillPresetViewModel] {
        model.autofillPresets.filter { $0.kind == selectedTab.rawValue }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if !model.pendingFillApprovals.isEmpty {
                pendingApprovalsCard
            }

            HStack(spacing: 8) {
                Picker("Preset type", selection: $selectedTab) {
                    ForEach(AutofillVaultTab.allCases) { tab in
                        Text(tab.label).tag(tab)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .onChange(of: selectedTab) { _, _ in
                    editingPresetId = nil
                    formValidationHint = nil
                    showAddForm = true
                }

                Button {
                    Task { await model.refreshAutofillVault() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }

            // Primary Add / Edit Card Form — always visible with an explicit Save button
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Text(editingPresetId == nil ? "Add a \(shortSingular.lowercased())" : "Update \(shortSingular.lowercased())")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Spacer()
                        if !filteredPresets.isEmpty {
                            Button(showAddForm ? "Hide form" : "New \(shortSingular)") {
                                showAddForm.toggle()
                            }
                            .font(Typo.small)
                            .foregroundStyle(Palette.accentInk)
                            .buttonStyle(.plain)
                        }
                    }

                    if showAddForm || filteredPresets.isEmpty {
                        addPresetForm
                    }
                }
            }

            if selectedTab != .document {
                bulkCsvImportCard
            }

            // Saved Presets List
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(
                        text: selectedTab.label,
                        trailing: filteredPresets.isEmpty ? "0" : "\(filteredPresets.count)"
                    )

                    if filteredPresets.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: selectedTab.icon)
                                .foregroundStyle(Palette.textFaint)
                            Text("No \(selectedTab.label.lowercased()) saved yet — fill out the form above and click Save \(shortSingular).")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        .padding(.vertical, 4)
                    } else {
                        VStack(spacing: 8) {
                            ForEach(filteredPresets) { preset in
                                presetRow(preset)
                                if preset.id != filteredPresets.last?.id {
                                    HairlineDivider()
                                }
                            }
                        }
                    }

                    HairlineDivider()
                    practiceSandboxRow

                    if !model.autofillReceipts.isEmpty {
                        HairlineDivider()
                        receiptsList
                    }

                    if selectedTab == .card {
                        HairlineDivider()
                        cardTransactionsSection
                    }
                }
            }
        }
        .task {
            await model.refreshAutofillVault()
        }
    }

    private var shortSingular: String {
        switch selectedTab {
        case .card: "Card"
        case .personal: "Details"
        case .entity: "Entity"
        case .document: "Document"
        }
    }

    private var saveButtonTitle: String {
        if isSaving { return "Saving…" }
        let verb = editingPresetId == nil ? "Save" : "Update"
        return "\(verb) \(shortSingular)"
    }

    // MARK: - Pending Approvals Queue

    private var pendingApprovalsCard: some View {
        Card {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 8) {
                    Image(systemName: "hand.raised.fill")
                        .foregroundStyle(Palette.startingInk)
                    Text("Pending Fill Approvals (\(model.pendingFillApprovals.count))")
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                    Spacer()
                    PillBadge(text: "FILL ONLY · NEVER SUBMITS", tint: Palette.starting)
                }

                ForEach(model.pendingFillApprovals) { approval in
                    pendingApprovalRow(approval)
                }
            }
        }
    }

    private func pendingApprovalRow(_ approval: PendingFillApprovalViewModel) -> some View {
        let selected = selectedFieldSet(for: approval)
        return VStack(alignment: .leading, spacing: 8) {
            pendingApprovalHeader(approval)
            if !approval.guardrails.isEmpty {
                pendingApprovalGuardrails(approval.guardrails)
            }
            pendingApprovalFields(approval, selected: selected)
            pendingApprovalActions(approval, selected: selected)
        }
        .padding(10)
        .background(
            RoundedRectangle(cornerRadius: 8)
                .fill(Palette.surface)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(Palette.stroke, lineWidth: 1))
        )
    }

    private func selectedFieldSet(for approval: PendingFillApprovalViewModel) -> Set<String> {
        if let existing = checkedFieldsByApproval[approval.id] {
            return existing
        }
        return Set(approval.fields.filter(\.selectedByDefault).map(\.fieldKey))
    }

    private func pendingApprovalHeader(_ approval: PendingFillApprovalViewModel) -> some View {
        HStack(spacing: 8) {
            Text(approval.presetLabel)
                .font(Typo.value)
                .foregroundStyle(Palette.text)
            PillBadge(text: approval.presetSummary, tint: Palette.accent)
            if let total = approval.visibleTotal, !total.isEmpty {
                PillBadge(text: "TOTAL \(total)", tint: Palette.live)
            }
            Spacer()
            Text(approval.origin)
                .font(Typo.mono)
                .foregroundStyle(Palette.textDim)
        }
    }

    private func pendingApprovalGuardrails(_ guardrails: [AutofillGuardrailModel]) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(guardrails) { g in
                let iconName = g.severity == "block"
                    ? "xmark.shield.fill"
                    : (g.severity == "warning" ? "exclamationmark.triangle.fill" : "checkmark.shield.fill")
                let tint = g.severity == "block"
                    ? Palette.failed
                    : (g.severity == "warning" ? Palette.starting : Palette.live)
                HStack(spacing: 6) {
                    Image(systemName: iconName)
                        .font(.system(size: 11))
                        .foregroundStyle(tint)
                    Text(g.message)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            }
        }
    }

    private func pendingApprovalFields(
        _ approval: PendingFillApprovalViewModel,
        selected: Set<String>
    ) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(approval.fields) { field in
                Toggle(isOn: Binding(
                    get: { selected.contains(field.fieldKey) },
                    set: { on in
                        var next = selected
                        if on { next.insert(field.fieldKey) } else { next.remove(field.fieldKey) }
                        checkedFieldsByApproval[approval.id] = next
                    }
                )) {
                    HStack(spacing: 6) {
                        Text(field.label)
                            .font(Typo.small)
                            .foregroundStyle(Palette.text)
                        if let preview = field.maskedPreview, !preview.isEmpty {
                            Text(preview)
                                .font(Typo.mono)
                                .foregroundStyle(Palette.textFaint)
                        }
                        if field.required {
                            PillBadge(text: "REQUIRED", tint: Palette.textDim)
                        }
                    }
                }
                .toggleStyle(.checkbox)
            }
        }
    }

    private func pendingApprovalActions(
        _ approval: PendingFillApprovalViewModel,
        selected: Set<String>
    ) -> some View {
        HStack(spacing: 8) {
            Button {
                let chosen = Array(selected)
                Task { _ = await model.approvePendingFill(approval, selectedFields: chosen) }
            } label: {
                Label("Approve Fill Only (Never Submit)", systemImage: "checkmark.shield")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
            .disabled(approval.hardBlocked || selected.isEmpty)

            Button {
                Task { await model.rejectPendingFill(approval) }
            } label: {
                Label("Reject", systemImage: "xmark")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
        }
    }

    // MARK: - Preset List Row

    private func presetRow(_ preset: AutofillPresetViewModel) -> some View {
        HStack(alignment: .center, spacing: 10) {
            Image(systemName: iconForKind(preset.kind))
                .font(.system(size: 14))
                .foregroundStyle(Palette.accentInk)
                .frame(width: 22)

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(preset.label)
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                    PillBadge(text: preset.handle, tint: Palette.accent)
                    if let summary = preset.metadata.maskedSummary, !summary.isEmpty {
                        Text(summary)
                            .font(Typo.mono)
                            .foregroundStyle(Palette.textDim)
                    }
                }
                HStack(spacing: 8) {
                    if let cap = preset.metadata.maxAmountCents {
                        Text(String(format: "Cap: $%.2f", Double(cap) / 100.0))
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                    if !preset.metadata.allowedMerchants.isEmpty {
                        Text("Merchants: \(preset.metadata.allowedMerchants.joined(separator: ", "))")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                    if preset.profileId != nil {
                        PillBadge(text: "PROFILE LOCKED", tint: Palette.live)
                    }
                    if preset.kind == "card" {
                        let status = (preset.metadata.cardStatus ?? "ready").uppercased()
                        let statusTint: Color = status == "BURNED" ? Palette.failed : (status == "COOLDOWN" ? Palette.starting : Palette.live)
                        PillBadge(text: status, tint: statusTint)
                        if let cc = preset.metadata.billingCountry ?? preset.countryCode, !cc.isEmpty {
                            let reg = preset.metadata.billingRegion.map { "·\($0)" } ?? ""
                            PillBadge(text: "GEO \(cc)\(reg)", tint: Palette.accent)
                        }
                        if let bin = preset.metadata.binPrefix {
                            Text("BIN \(bin)")
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.textFaint)
                        }
                    }
                }
            }
            Spacer()
            if preset.kind == "card", preset.metadata.cardStatus == "cooldown" {
                Button("Reset Cooldown") {
                    Task { await model.resetCardVelocityCooldown(cardId: preset.id, profileId: preset.profileId) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
            }
            Button("Edit") {
                beginEditing(preset)
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

            Button {
                Task { await model.deleteAutofillPreset(id: preset.id) }
            } label: {
                Image(systemName: "trash")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            .help("Delete encrypted preset")
        }
        .padding(.vertical, 4)
    }

    private func beginEditing(_ preset: AutofillPresetViewModel) {
        editingPresetId = preset.id
        alias = preset.alias
        label = preset.label
        profileId = preset.profileId
        countryCode = preset.countryCode ?? preset.metadata.billingCountry ?? ""
        billingCity = preset.metadata.billingCity ?? ""
        billingRegion = preset.metadata.billingRegion ?? ""
        issuerCountry = preset.metadata.issuerCountry ?? ""
        if let m = preset.metadata.effectiveExpMonth {
            cardExpMonth = String(format: "%02d", m)
        }
        if let y = preset.metadata.effectiveExpYear {
            cardExpYear = "\(y)"
        }
        maxAmountDollars = preset.metadata.maxAmountCents.map { String(format: "%.2f", Double($0) / 100.0) } ?? ""
        allowedCurrencies = preset.metadata.allowedCurrencies.joined(separator: ", ")
        allowedMerchants = preset.metadata.allowedMerchants.joined(separator: ", ")
        requireKnownPsp = preset.metadata.requireKnownPspIframe
        cardNumber = ""
        cardCvv = ""
        formValidationHint = nil
        showAddForm = true
    }

    private func iconForKind(_ kind: String) -> String {
        switch kind {
        case "card": "creditcard.fill"
        case "personal": "person.text.rectangle.fill"
        case "entity": "building.2.fill"
        default: "doc.badge.lock.fill"
        }
    }

    // MARK: - Add / Edit Preset Form

    @ViewBuilder
    private var addPresetForm: some View {
        VStack(alignment: .leading, spacing: 12) {
            TwoColumnRow(spacing: 12) {
                FieldRow(label: "\(shortSingular) nickname") {
                    MonoField(
                        placeholder: selectedTab == .card ? "e.g. Personal Visa (optional)" : "e.g. Home Address",
                        text: $label
                    )
                }
            } trailing: {
                FieldRow(label: "Profile lock") {
                    Picker("Profile lock", selection: $profileId) {
                        Text("Any profile").tag(String?.none)
                        ForEach(model.profiles) { p in
                            Text(p.name).tag(String?.some(p.id))
                        }
                    }
                    .labelsHidden()
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }

            switch selectedTab {
            case .card:
                VStack(alignment: .leading, spacing: 10) {
                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "Cardholder name") {
                            MonoField(placeholder: "Name on card", text: $cardholderName)
                        }
                    } trailing: {
                        FieldRow(label: "Billing postcode / ZIP (optional)") {
                            MonoField(placeholder: "e.g. 3000", text: $billingPostal)
                        }
                    }

                    HStack(alignment: .bottom, spacing: 10) {
                        FieldRow(label: editingPresetId == nil ? "Card number" : "Card number (leave blank to keep existing)") {
                            if revealCardSecrets {
                                MonoField(placeholder: "1234 5678 9012 3456", text: $cardNumber)
                            } else {
                                SecureMonoField(placeholder: "1234 5678 9012 3456", text: $cardNumber)
                            }
                        }

                        FieldRow(label: "Exp MM") {
                            MonoField(placeholder: "08", text: $cardExpMonth)
                        }
                        .frame(width: 82)

                        FieldRow(label: "Exp YY/YYYY") {
                            MonoField(placeholder: "29 or 2029", text: $cardExpYear)
                        }
                        .frame(width: 112)

                        FieldRow(label: "CVV") {
                            if revealCardSecrets {
                                MonoField(placeholder: "123", text: $cardCvv)
                            } else {
                                SecureMonoField(placeholder: "•••", text: $cardCvv)
                            }
                        }
                        .frame(width: 86)

                        Button {
                            revealCardSecrets.toggle()
                        } label: {
                            Image(systemName: revealCardSecrets ? "eye.slash" : "eye")
                                .frame(height: 22)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                        .help(revealCardSecrets ? "Hide card digits" : "Show card digits while typing")
                    }

                    CalmDisclosure(
                        title: "Spend cap, merchant rules & handle (optional)",
                        detail: showCardLimitsDisclosure ? "Hide" : "Show",
                        isExpanded: $showCardLimitsDisclosure
                    ) {
                        VStack(alignment: .leading, spacing: 10) {
                            TwoColumnRow(spacing: 12) {
                                FieldRow(label: "Per-fill spend cap ($)") {
                                    MonoField(placeholder: "No limit (e.g. 250.00)", text: $maxAmountDollars)
                                }
                            } trailing: {
                                FieldRow(label: "Allowed currencies") {
                                    MonoField(placeholder: "Any currency (or AUD, USD)", text: $allowedCurrencies)
                                }
                            }
                            TwoColumnRow(spacing: 12) {
                                FieldRow(label: "Allowed merchant domains") {
                                    MonoField(placeholder: "Any site (or stripe.com, example.com)", text: $allowedMerchants)
                                }
                            } trailing: {
                                FieldRow(label: "Custom handle alias & billing geo (G8)") {
                                    HStack(spacing: 8) {
                                        MonoField(placeholder: "Auto handle (e.g. work_visa)", text: $alias)
                                        MonoField(placeholder: "Country (AU/US)", text: $countryCode)
                                            .frame(width: 108)
                                        MonoField(placeholder: "State (VIC/NY)", text: $billingRegion)
                                            .frame(width: 98)
                                        MonoField(placeholder: "BIN CC", text: $issuerCountry)
                                            .frame(width: 74)
                                    }
                                }
                            }
                            Toggle("Warn when card iframe is outside recognized PCI payment processors", isOn: $requireKnownPsp)
                                .toggleStyle(.checkbox)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        .padding(.top, 8)
                    }
                }

            case .personal:
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        MonoField(placeholder: "Full name", text: $fullName)
                        MonoField(placeholder: "Email", text: $email)
                        MonoField(placeholder: "Phone", text: $phone)
                    }
                    HStack(spacing: 8) {
                        MonoField(placeholder: "Street address", text: $addressLine1)
                        MonoField(placeholder: "Apt / Unit", text: $addressLine2).frame(maxWidth: 140)
                    }
                    HStack(spacing: 8) {
                        MonoField(placeholder: "City", text: $city)
                        MonoField(placeholder: "State", text: $stateRegion).frame(maxWidth: 90)
                        MonoField(placeholder: "Postal code", text: $postalCode).frame(maxWidth: 110)
                        MonoField(placeholder: "Country", text: $country).frame(maxWidth: 110)
                    }
                    HStack(spacing: 8) {
                        MonoField(placeholder: "Date of birth (optional, YYYY-MM-DD)", text: $dateOfBirth)
                        MonoField(placeholder: "Delivery notes (optional)", text: $shippingNotes)
                    }
                }

            case .entity:
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        MonoField(placeholder: "Legal entity name", text: $legalName)
                        MonoField(placeholder: "Trade / DBA name", text: $tradeName)
                    }
                    HStack(spacing: 8) {
                        SecureMonoField(placeholder: "Tax ID / ABN / EIN / VAT", text: $taxId)
                        MonoField(placeholder: "Billing email", text: $billingEmail)
                        MonoField(placeholder: "Billing phone", text: $billingPhone)
                    }
                    HStack(spacing: 8) {
                        SecureMonoField(placeholder: "IBAN (optional)", text: $iban)
                        SecureMonoField(placeholder: "BSB / Account (optional)", text: $bsbAccount)
                    }
                }

            case .document:
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        MonoField(placeholder: "Doc type (passport, invoice, cert)", text: $docType)
                        Button {
                            pickDocumentFile()
                        } label: {
                            Label(docFilename.isEmpty ? "Choose File (<= 8 MB)" : "\(docFilename) (\(docByteCount / 1024) KB)", systemImage: "doc.badge.plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    }
                    Text("Encrypted at rest inside Hollow’s vault. At approved upload time Hollow writes a 0600 ephemeral temp file, attaches via CDP, then immediately zeros and unlinks it.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }

            if let hint = formValidationHint {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(Palette.startingInk)
                    Text(hint)
                        .font(Typo.small)
                        .foregroundStyle(Palette.startingInk)
                }
            }

            HStack(spacing: 10) {
                Text("Encrypted locally with XChaCha20-Poly1305 · AI never sees raw card numbers")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)

                Spacer()

                if editingPresetId != nil {
                    Button("Cancel") {
                        clearForm()
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                } else {
                    Button("Clear") {
                        clearForm()
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                }

                Button {
                    Task { await submitNewPreset() }
                } label: {
                    Label(saveButtonTitle, systemImage: "lock.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(isSaving || !model.serverState.isRunning)
            }
        }
    }

    // MARK: - Practice Sandbox & Audit Receipts

    private var practiceSandboxRow: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Offline Practice Sandbox (Loopback Only)")
                .font(Typo.value)
                .foregroundStyle(Palette.text)
            Text("Test card fills, dynamic total-change abort, personal detail presets, and blind KYC uploads safely on 127.0.0.1 without touching real checkout sites.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            HStack(spacing: 8) {
                practiceButton("Practice Checkout", path: "/practice/checkout", icon: "cart")
                practiceButton("Personal Form", path: "/practice/personal-form", icon: "person.text.rectangle")
                practiceButton("KYC Upload", path: "/practice/kyc-upload", icon: "doc.badge.lock")
            }
        }
    }

    private func practiceButton(_ title: String, path: String, icon: String) -> some View {
        Button {
            if let base = model.server.api?.baseURL, let url = URL(string: path, relativeTo: base) {
                openURL(url.absoluteURL)
            }
        } label: {
            Label(title, systemImage: icon)
        }
        .buttonStyle(SlabButtonStyle())
        .disabled(model.server.api == nil)
    }

    private var cardTransactionsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Card Layer Ledger · Gates G8 (Billing Geo), G9 (Velocity) & G10 (3DS / Cadence)")
                .font(Typo.value)
                .foregroundStyle(Palette.text)

            if let firstCard = filteredPresets.first {
                HStack(spacing: 8) {
                    MonoField(placeholder: "https://merchant.example", text: $txOrigin)
                    Picker("Outcome", selection: $txOutcome) {
                        Text("Approved").tag("approved")
                        Text("Soft Decline").tag("soft_decline")
                        Text("3DS Failed").tag("3ds_failed")
                        Text("Hard Decline").tag("hard_decline")
                    }
                    .frame(width: 132)
                    Picker("3DS", selection: $txThreeDs) {
                        Text("3DS Passed").tag("challenge_passed")
                        Text("Frictionless").tag("frictionless")
                        Text("None").tag("none")
                        Text("3DS Failed").tag("challenge_failed")
                    }
                    .frame(width: 132)
                    Button("Log Outcome") {
                        Task {
                            await model.recordCardTransactionOutcome(
                                CardTransactionInputModel(
                                    cardPresetId: firstCard.id,
                                    profileId: firstCard.profileId,
                                    merchantOrigin: txOrigin,
                                    outcome: txOutcome,
                                    threeDsStatus: txThreeDs,
                                    fillToSubmitMs: 3200,
                                    submittedByHuman: true
                                )
                            )
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                }
            }

            if model.cardTransactions.isEmpty {
                Text("No card transactions recorded yet — approved card fills and logged checkout outcomes populate G9 velocity and G10 3DS/cadence telemetry.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            } else {
                ForEach(model.cardTransactions.prefix(6)) { tx in
                    HStack(spacing: 8) {
                        let tint: Color = tx.outcome == "approved" ? Palette.live : (tx.outcome == "hard_decline" ? Palette.failed : Palette.starting)
                        PillBadge(text: tx.outcome.uppercased(), tint: tint)
                        Text(tx.cardLabel)
                            .font(Typo.small)
                            .foregroundStyle(Palette.text)
                        Text(tx.merchantOrigin)
                            .font(Typo.mono)
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                        Spacer()
                        if tx.threeDsStatus != "none" {
                            PillBadge(text: "3DS: \(tx.threeDsStatus.uppercased())", tint: Palette.accent)
                        }
                        if let ms = tx.fillToSubmitMs {
                            Text("\(ms)ms")
                                .font(Typo.monoMicro)
                                .foregroundStyle(ms < 1500 ? Palette.startingInk : Palette.textFaint)
                        }
                    }
                }
            }
        }
    }

    private var receiptsList: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Recent Fill Audit Receipts (Metadata Only)")
                .font(Typo.value)
                .foregroundStyle(Palette.text)
            ForEach(model.autofillReceipts.prefix(6)) { r in
                HStack(spacing: 8) {
                    PillBadge(
                        text: r.status.uppercased(),
                        tint: r.status == "filled" ? Palette.live : (r.status == "aborted_mutated" ? Palette.failed : Palette.textDim)
                    )
                    Text(r.presetLabel)
                        .font(Typo.small)
                        .foregroundStyle(Palette.text)
                    Text(r.origin)
                        .font(Typo.mono)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                    Spacer()
                    Text(r.approvalSource)
                        .font(Typo.mono)
                        .foregroundStyle(Palette.textFaint)
                    Text("\(r.fieldsFilled.count) field(s)")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private func pickDocumentFile() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.allowedContentTypes = [.pdf, .png, .jpeg, .plainText, .data]
        if panel.runModal() == .OK, let url = panel.url, let data = try? Data(contentsOf: url) {
            docFilename = url.lastPathComponent
            docByteCount = data.count
            docBase64 = data.base64EncodedString()
            if url.pathExtension.lowercased() == "png" {
                docMime = "image/png"
            } else if ["jpg", "jpeg"].contains(url.pathExtension.lowercased()) {
                docMime = "image/jpeg"
            } else {
                docMime = "application/pdf"
            }
        }
    }

    private static func slugifyAlias(_ raw: String, fallback: String) -> String {
        let lowered = raw.lowercased()
        var slug = ""
        var prevUnderscore = false
        for scalar in lowered.unicodeScalars {
            if CharacterSet.alphanumerics.contains(scalar) {
                slug.unicodeScalars.append(scalar)
                prevUnderscore = false
            } else if !prevUnderscore && !slug.isEmpty {
                slug.append("_")
                prevUnderscore = true
            }
        }
        slug = slug.trimmingCharacters(in: CharacterSet(charactersIn: "_"))
        if let first = slug.first, first.isNumber {
            slug = "c_\(slug)"
        }
        return slug.isEmpty ? fallback : String(slug.prefix(40))
    }

    private func parseExpiryFields() -> (month: Int?, year: Int?) {
        let rawMonth = cardExpMonth.trimmingCharacters(in: .whitespacesAndNewlines)
        let rawYear = cardExpYear.trimmingCharacters(in: .whitespacesAndNewlines)

        // Support users typing "08/29" or "08/2029" into Exp MM
        if rawYear.isEmpty, rawMonth.contains("/") {
            let parts = rawMonth.split(separator: "/").map { $0.trimmingCharacters(in: .whitespaces) }
            if parts.count == 2 {
                let m = Int(parts[0])
                let y = Int(parts[1]).map { $0 >= 24 && $0 <= 99 ? 2000 + $0 : $0 }
                return (m, y)
            }
        }
        let m = Int(rawMonth)
        let y = Int(rawYear).map { $0 >= 24 && $0 <= 99 ? 2000 + $0 : $0 }
        return (m, y)
    }

    private func submitNewPreset() async {
        formValidationHint = nil
        let digits = cardNumber.filter(\.isNumber)
        let parsedExp = parseExpiryFields()

        // Validate clearly in plain English instead of keeping the Save button silently disabled
        switch selectedTab {
        case .card:
            if editingPresetId == nil && digits.count < 12 {
                formValidationHint = "Enter a valid 12 to 19 digit card number."
                return
            }
            guard let m = parsedExp.month, (1...12).contains(m) else {
                formValidationHint = "Enter expiry month (01–12)."
                return
            }
            guard let y = parsedExp.year, (2024...2099).contains(y) else {
                formValidationHint = "Enter expiry year (e.g. 28 or 2028)."
                return
            }
            if cardholderName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && editingPresetId == nil {
                formValidationHint = "Enter the cardholder name shown on the card."
                return
            }
        case .personal:
            if fullName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && email.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && addressLine1.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                formValidationHint = "Enter at least a name, email, or street address."
                return
            }
        case .entity:
            if legalName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && tradeName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                formValidationHint = "Enter a legal or trade entity name."
                return
            }
        case .document:
            if editingPresetId == nil && docBase64.isEmpty {
                formValidationHint = "Choose a document file (<= 8 MB) first."
                return
            }
        }

        let resolvedLabel: String = {
            let trimmed = label.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty { return trimmed }
            switch selectedTab {
            case .card:
                let last4 = digits.count >= 4 ? String(digits.suffix(4)) : "Card"
                return digits.count >= 4 ? "Card •••• \(last4)" : cardholderName.trimmingCharacters(in: .whitespacesAndNewlines)
            case .personal:
                let n = fullName.trimmingCharacters(in: .whitespacesAndNewlines)
                return n.isEmpty ? "Personal Details" : n
            case .entity:
                let n = legalName.trimmingCharacters(in: .whitespacesAndNewlines)
                return n.isEmpty ? tradeName.trimmingCharacters(in: .whitespacesAndNewlines) : n
            case .document:
                return docFilename.isEmpty ? "Document" : docFilename
            }
        }()

        let resolvedAlias: String = {
            let trimmed = alias.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                return Self.slugifyAlias(trimmed, fallback: "preset_\(Int.random(in: 100...999))")
            }
            if selectedTab == .card, digits.count >= 4 {
                let base = Self.slugifyAlias(label, fallback: "card_\(digits.suffix(4))")
                let existingAliases = Set(model.autofillPresets.filter { $0.id != editingPresetId }.map(\.alias))
                if !existingAliases.contains(base) { return base }
                return "\(base)_\(digits.suffix(4))"
            }
            return Self.slugifyAlias(resolvedLabel, fallback: "\(selectedTab.rawValue)_\(Int.random(in: 100...999))")
        }()

        isSaving = true
        defer { isSaving = false }

        var input = AutofillPresetInputModel(
            kind: selectedTab.rawValue,
            alias: resolvedAlias,
            label: resolvedLabel,
            profileId: profileId,
            countryCode: countryCode.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : countryCode.trimmingCharacters(in: .whitespacesAndNewlines)
        )

        switch selectedTab {
        case .card:
            if !digits.isEmpty {
                input.cardNumber = digits
            }
            if !cardCvv.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                input.cardCvv = cardCvv.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            input.cardExpMonth = parsedExp.month
            input.cardExpYear = parsedExp.year
            if !cardholderName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                input.cardholderName = cardholderName.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            if !billingPostal.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                input.billingPostalCode = billingPostal.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            if !countryCode.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                input.billingCountry = countryCode.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
            }
            if !billingRegion.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                input.billingRegion = billingRegion.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            if !billingCity.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                input.billingCity = billingCity.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            if !issuerCountry.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                input.issuerCountry = issuerCountry.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
            }
            if let dollars = Double(maxAmountDollars.trimmingCharacters(in: .whitespaces)), dollars > 0 {
                input.maxAmountCents = UInt64((dollars * 100.0).rounded())
            }
            input.allowedCurrencies = allowedCurrencies
                .split(separator: ",")
                .map { $0.trimmingCharacters(in: .whitespaces).uppercased() }
                .filter { !$0.isEmpty }
            input.allowedMerchants = allowedMerchants
                .split(separator: ",")
                .map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
                .filter { !$0.isEmpty }
            input.requireKnownPspIframe = requireKnownPsp

        case .personal:
            input.fullName = fullName
            input.email = email
            input.phone = phone
            input.addressLine1 = addressLine1
            input.addressLine2 = addressLine2
            input.city = city
            input.state = stateRegion
            input.postalCode = postalCode
            input.country = country
            input.dateOfBirth = dateOfBirth
            input.shippingNotes = shippingNotes

        case .entity:
            input.legalName = legalName
            input.tradeName = tradeName
            input.taxId = taxId
            input.billingEmail = billingEmail
            input.billingPhone = billingPhone
            input.iban = iban
            input.bsbAccount = bsbAccount

        case .document:
            input.docFilename = docFilename
            input.docMime = docMime
            input.docType = docType
            if !docBase64.isEmpty {
                input.docBase64 = docBase64
            }
        }

        if await model.saveAutofillPreset(input, existingId: editingPresetId) {
            clearForm()
        }
    }

    private func clearForm() {
        editingPresetId = nil
        formValidationHint = nil
        alias = ""
        label = ""
        countryCode = ""
        billingCity = ""
        billingRegion = ""
        issuerCountry = ""
        cardNumber = ""
        cardCvv = ""
        cardExpMonth = ""
        cardExpYear = ""
        cardholderName = ""
        billingPostal = ""
        maxAmountDollars = ""
        allowedCurrencies = ""
        allowedMerchants = ""
        fullName = ""
        email = ""
        phone = ""
        addressLine1 = ""
        addressLine2 = ""
        city = ""
        stateRegion = ""
        postalCode = ""
        country = ""
        dateOfBirth = ""
        shippingNotes = ""
        legalName = ""
        tradeName = ""
        taxId = ""
        billingEmail = ""
        billingPhone = ""
        iban = ""
        bsbAccount = ""
        docFilename = ""
        docBase64 = ""
        docByteCount = 0
    }

    // MARK: - Bulk CSV Import & Template Download

    private var bulkCsvImportCard: some View {
        Card {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .center, spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Bulk Import (CSV)")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text("One file can mix saved cards, personal details and business entities — add a `kind` column, or let Hollow work each row out from the columns you fill.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer()
                    Picker("Duplicates", selection: $csvDuplicateMode) {
                        ForEach(VaultCsvDuplicateMode.allCases) { mode in
                            Text(mode.label).tag(mode)
                        }
                    }
                    .labelsHidden()
                    .frame(width: 195)
                }

                csvDropZone

                HStack(spacing: 10) {
                    Button {
                        Task { await downloadAutofillTemplate(kind: selectedTab.rawValue) }
                    } label: {
                        Label("Download \(shortSingular) Template…", systemImage: "arrow.down.doc")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    Button {
                        Task { await downloadAutofillTemplate(kind: nil) }
                    } label: {
                        Label("Download All-in-One Template…", systemImage: "doc.on.doc")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    Spacer()

                    if csvPreflight?.isBlocking == true {
                        Button("Choose Another…") {
                            Task { await pickAutofillCsvForReview() }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }

                    Button {
                        Task { await pickAutofillCsvForReview() }
                    } label: {
                        Label(isImportingCsv ? "Importing…" : "Choose CSV…", systemImage: "square.and.arrow.up")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                    .disabled(isImportingCsv || !model.serverState.isRunning)

                    Spacer()
                }

                if let report = csvPreflight {
                    csvPreflightPanel(report)
                }

                if let summary = lastCsvResult {
                    VaultCsvImportSummaryBox(
                        totalRows: summary.totalRows,
                        createdCount: summary.created.count,
                        updatedCount: summary.updated.count,
                        skipped: summary.skipped,
                        errors: summary.errors,
                        onDismiss: { lastCsvResult = nil },
                        kindBreakdown: csvLastResultBreakdown
                    )
                }
            }
        }
    }

    /// Per-kind tally of the last import, read back from the sealed presets so
    /// the numbers report what actually landed rather than what was parsed.
    private var csvLastResultBreakdown: String? {
        guard let summary = lastCsvResult else { return nil }
        let presets = summary.created + summary.updated
        guard !presets.isEmpty else { return nil }
        let parts = VaultCsvDetectedKind.allCases.compactMap { kind -> String? in
            let count = presets.filter { $0.kind == kind.rawValue }.count
            guard count > 0 else { return nil }
            return "\(count) \(kind.singularLabel)"
        }
        guard !parts.isEmpty else { return nil }
        return "Sealed: " + parts.joined(separator: ", ")
    }

    /// Drop target that accepts a CSV from Finder.
    private var csvDropZone: some View {
        VStack(spacing: 6) {
            Image(systemName: csvIsDropTargeted ? "arrow.down.doc.fill" : "doc.badge.plus")
                .font(.system(size: 18))
                .foregroundStyle(csvIsDropTargeted ? Palette.accent : Palette.textFaint)
            Text(csvIsDropTargeted ? "Drop to check the file" : "Drag a CSV here, or use Choose CSV…")
                .font(Typo.small)
                .foregroundStyle(csvIsDropTargeted ? Palette.text : Palette.textDim)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 14)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(
                    csvIsDropTargeted ? Palette.accent : Palette.stroke,
                    style: StrokeStyle(lineWidth: 1, dash: [5, 4])
                )
        )
        .animation(.easeOut(duration: 0.12), value: csvIsDropTargeted)
        .onDrop(of: [.fileURL], isTargeted: $csvIsDropTargeted) { providers in
            handleCsvDrop(providers)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("CSV drop target")
        .accessibilityHint("Drop a CSV file to check it before importing.")
    }

    /// Pre-flight verdict: what the file holds, or exactly what blocks it.
    @ViewBuilder
    private func csvPreflightPanel(_ report: VaultCsvPreflight) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: report.isBlocking ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(report.isBlocking ? Palette.startingInk : Palette.live)
                Text(csvPendingFilename ?? "Selected file")
                    .font(Typo.small.weight(.semibold))
                    .foregroundStyle(Palette.text)
                Spacer()
                if !report.isBlocking {
                    Text(csvDuplicateMode == .update ? "Will seal on upload" : "Ready to upload")
                        .font(Typo.monoMicro)
                        .foregroundStyle(Palette.textDim)
                }
            }

            Text(VaultCsvPreflightChecker.summaryLine(for: report))
                .font(Typo.monoMicro)
                .foregroundStyle(Palette.textDim)

            if report.isMixed {
                Text("Mixed file: each row seals as the kind its columns describe.")
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textDim)
            }

            ForEach(report.problems.prefix(4)) { problem in
                Text("Line \(problem.line): \(problem.message)")
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.failed)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if report.problems.count > 4 {
                Text("…and \(report.problems.count - 4) more problem(s).")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }

            // Duplicate aliases only matter under the skip and error modes.
            if !report.duplicateAliases.isEmpty, csvDuplicateMode != .update {
                ForEach(report.duplicateAliases.prefix(3)) { duplicate in
                    Text("Line \(duplicate.line): \(duplicate.message)")
                        .font(Typo.monoMicro)
                        .foregroundStyle(Palette.startingInk)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if report.duplicateAliases.count > 3 {
                    Text("…and \(report.duplicateAliases.count - 3) more duplicate alias(es).")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            }
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
    }

    @MainActor
    private func downloadAutofillTemplate(kind: String?) async {
        guard let data = await model.autofillTemplateCsvData(kind: kind) else { return }
        let filename: String = switch kind {
        case "card": "hollow-vault-cards-template.csv"
        case "personal": "hollow-vault-personal-template.csv"
        case "entity": "hollow-vault-entities-template.csv"
        default: "hollow-vault-autofill-template.csv"
        }
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        panel.isExtensionHidden = false
        panel.title = "Save Autofill Vault CSV Template"
        panel.nameFieldStringValue = filename
        panel.allowedContentTypes = [.commaSeparatedText, .plainText]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try data.write(to: url, options: .atomic)
            model.banner = Banner(level: .success, text: "Saved CSV template to \(url.lastPathComponent).")
        } catch {
            model.banner = Banner(level: .failure, text: "Could not save CSV template: \(error.localizedDescription)")
        }
    }

    @MainActor
    private func pickAutofillCsvForReview() async {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.allowedContentTypes = [.commaSeparatedText, .plainText]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        await reviewAutofillCsv(at: url)
    }

    /// Reads a CSV, shows the local verdict, and uploads only when it is clean.
    /// A file with blocking problems is left in the panel for the user to fix,
    /// so nothing half-valid reaches the sealing path.
    @MainActor
    private func reviewAutofillCsv(at url: URL) async {
        guard let csv = try? String(contentsOf: url, encoding: .utf8) else {
            csvPreflight = nil
            csvPendingFilename = nil
            model.banner = Banner(level: .failure, text: "Could not read \(url.lastPathComponent) as UTF-8 CSV.")
            return
        }

        // The file is mixed or carries its own `kind` column whenever the
        // pre-flight finds more than one kind, so the selected tab must not be
        // forced onto it. Sending it only as a fallback keeps `kind`-less
        // single-kind sheets working from whichever tab the user is on.
        let report = VaultCsvPreflightChecker.check(csv, defaultKind: selectedTab.detectedKind)
        csvPreflight = report
        csvPendingFilename = url.lastPathComponent

        guard !report.isBlocking else {
            model.banner = Banner(
                level: .failure,
                text: "\(url.lastPathComponent) has \(report.problems.count) problem\(report.problems.count == 1 ? "" : "s") — fix them and choose it again."
            )
            return
        }

        isImportingCsv = true
        defer { isImportingCsv = false }
        lastCsvResult = await model.importAutofillPresetsCsv(
            csv: csv,
            // Only a single-kind file with no `kind` column needs the tab hint.
            defaultKind: report.isMixed ? nil : selectedTab.detectedKind?.rawValue,
            duplicateMode: csvDuplicateMode
        )
    }

    /// Handles a CSV dropped onto the drop zone.
    private func handleCsvDrop(_ providers: [NSItemProvider]) -> Bool {
        guard let provider = providers.first(where: { $0.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) }) else {
            return false
        }
        provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
            let url: URL?
            if let data = item as? Data {
                url = URL(dataRepresentation: data, relativeTo: nil)
            } else if let direct = item as? URL {
                url = direct
            } else {
                url = nil
            }
            guard let url, url.pathExtension.lowercased() == "csv" else {
                Task { @MainActor in
                    model.banner = Banner(level: .failure, text: "Drop a .csv file — other formats are not read.")
                }
                return
            }
            Task { @MainActor in
                await reviewAutofillCsv(at: url)
            }
        }
        return true
    }
}
