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
}

struct AutofillVaultSection: View {
    var model: AppModel
    @Environment(\.openURL) private var openURL

    @State private var selectedTab: AutofillVaultTab = .card
    @State private var showAddForm = false
    @State private var isSaving = false
    @State private var checkedFieldsByApproval: [String: Set<String>] = [:]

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
    @State private var maxAmountDollars = ""
    @State private var allowedCurrencies = "USD"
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
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                SectionLabel(
                    text: "Cards & Presets (Encrypted Autofill Vault)",
                    trailing: model.autofillPresets.isEmpty ? nil : "\(model.autofillPresets.count)"
                )
                Spacer()
                Button {
                    Task { await model.refreshAutofillVault() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle())
            }

            if !model.pendingFillApprovals.isEmpty {
                pendingApprovalsCard
            }

            Card {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Cards, personal details, business entities, and KYC documents are sealed with XChaCha20-Poly1305. Agents only ever see a preset’s label, handle, and masked summary — every fill requires your explicit approval, and Hollow freezes clicks after card fills so orders are never submitted automatically.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    HStack(spacing: 8) {
                        Picker("Preset type", selection: $selectedTab) {
                            ForEach(AutofillVaultTab.allCases) { tab in
                                Text(tab.label).tag(tab)
                            }
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()

                        Button {
                            showAddForm.toggle()
                        } label: {
                            Label(showAddForm ? "Close" : "Add \(shortSingular)", systemImage: showAddForm ? "xmark" : "plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: !showAddForm))
                    }

                    if showAddForm {
                        Rectangle().fill(Palette.stroke).frame(height: 1)
                        addPresetForm
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    if filteredPresets.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: selectedTab.icon)
                                .foregroundStyle(Palette.textFaint)
                            Text("No \(selectedTab.label.lowercased()) saved yet.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                        .padding(.vertical, 4)
                    } else {
                        VStack(spacing: 8) {
                            ForEach(filteredPresets) { preset in
                                presetRow(preset)
                            }
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)
                    practiceSandboxRow

                    if !model.autofillReceipts.isEmpty {
                        Rectangle().fill(Palette.stroke).frame(height: 1)
                        receiptsList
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
        case .personal: "Preset"
        case .entity: "Entity"
        case .document: "Document"
        }
    }

    // MARK: - Pending Approvals Queue

    private var pendingApprovalsCard: some View {
        Card {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 8) {
                    Image(systemName: "hand.raised.fill")
                        .foregroundStyle(Palette.starting)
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
                .foregroundStyle(Palette.accent)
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
                    Text("Tier \(preset.tier)")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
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
                }
            }
            Spacer()
            Button {
                Task { await model.deleteAutofillPreset(id: preset.id) }
            } label: {
                Image(systemName: "trash")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
            .help("Delete encrypted preset")
        }
        .padding(.vertical, 4)
    }

    private func iconForKind(_ kind: String) -> String {
        switch kind {
        case "card": "creditcard.fill"
        case "personal": "person.text.rectangle.fill"
        case "entity": "building.2.fill"
        default: "doc.badge.lock.fill"
        }
    }

    // MARK: - Add Preset Form

    @ViewBuilder
    private var addPresetForm: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                MonoField(placeholder: "Alias (e.g. work_visa)", text: $alias)
                MonoField(placeholder: "Label (e.g. Work Visa)", text: $label)
                MonoField(placeholder: "Country (US/AU)", text: $countryCode)
                    .frame(maxWidth: 110)
            }

            HStack(spacing: 8) {
                Text("Profile lock")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                Picker("Profile lock", selection: $profileId) {
                    Text("Any profile").tag(String?.none)
                    ForEach(model.profiles) { p in
                        Text(p.name).tag(String?.some(p.id))
                    }
                }
                .labelsHidden()
                .frame(maxWidth: 220)
                Spacer()
            }

            switch selectedTab {
            case .card:
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        SecureField("Card number (Luhn verified, never shown again)", text: $cardNumber)
                            .textFieldStyle(.roundedBorder)
                        SecureField("CVV", text: $cardCvv)
                            .textFieldStyle(.roundedBorder)
                            .frame(maxWidth: 80)
                    }
                    HStack(spacing: 8) {
                        MonoField(placeholder: "Exp MM", text: $cardExpMonth).frame(maxWidth: 80)
                        MonoField(placeholder: "Exp YYYY", text: $cardExpYear).frame(maxWidth: 100)
                        MonoField(placeholder: "Cardholder name", text: $cardholderName)
                        MonoField(placeholder: "Billing ZIP", text: $billingPostal).frame(maxWidth: 110)
                    }
                    HStack(spacing: 8) {
                        MonoField(placeholder: "Per-fill cap USD (e.g. 150.00)", text: $maxAmountDollars)
                        MonoField(placeholder: "Currencies (USD,AUD)", text: $allowedCurrencies).frame(maxWidth: 150)
                        MonoField(placeholder: "Allowed merchants (comma-sep)", text: $allowedMerchants)
                    }
                    Toggle("Warn when card iframe is outside recognized PCI payment processors", isOn: $requireKnownPsp)
                        .font(Typo.small)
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
                        SecureField("Tax ID / ABN / EIN / VAT", text: $taxId).textFieldStyle(.roundedBorder)
                        MonoField(placeholder: "Billing email", text: $billingEmail)
                        MonoField(placeholder: "Billing phone", text: $billingPhone)
                    }
                    HStack(spacing: 8) {
                        SecureField("IBAN (optional)", text: $iban).textFieldStyle(.roundedBorder)
                        SecureField("BSB / Account (optional)", text: $bsbAccount).textFieldStyle(.roundedBorder)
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

            HStack {
                Button {
                    Task { await submitNewPreset() }
                } label: {
                    Label(isSaving ? "Sealing…" : "Seal & Save Encrypted \(shortSingular)", systemImage: "lock.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(isSaving || alias.trimmingCharacters(in: .whitespaces).isEmpty || label.trimmingCharacters(in: .whitespaces).isEmpty)

                Button("Reset") {
                    clearForm()
                }
                .buttonStyle(SlabButtonStyle())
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

    private func submitNewPreset() async {
        isSaving = true
        defer { isSaving = false }

        var input = AutofillPresetInputModel(
            kind: selectedTab.rawValue,
            alias: alias.trimmingCharacters(in: .whitespacesAndNewlines),
            label: label.trimmingCharacters(in: .whitespacesAndNewlines),
            profileId: profileId,
            countryCode: countryCode.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : countryCode.trimmingCharacters(in: .whitespacesAndNewlines)
        )

        switch selectedTab {
        case .card:
            input.cardNumber = cardNumber
            input.cardCvv = cardCvv
            input.cardExpMonth = Int(cardExpMonth.trimmingCharacters(in: .whitespaces))
            input.cardExpYear = Int(cardExpYear.trimmingCharacters(in: .whitespaces))
            input.cardholderName = cardholderName
            input.billingPostalCode = billingPostal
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
            input.docBase64 = docBase64
        }

        if await model.saveAutofillPreset(input) {
            clearForm()
            showAddForm = false
        }
    }

    private func clearForm() {
        alias = ""
        label = ""
        countryCode = ""
        cardNumber = ""
        cardCvv = ""
        cardExpMonth = ""
        cardExpYear = ""
        cardholderName = ""
        billingPostal = ""
        maxAmountDollars = ""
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
}
