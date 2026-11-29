//
//  AgentsStudios+PlaybooksVault.swift
//  Hollow
//
//  Playbooks & Heals studio tab + Origin-Pinned Secret Vault & Scoped Tokens tab (#10).
//

import SwiftUI
import AppKit

extension AgentsView {
    // MARK: - Playbooks & Quarantined Selector Heals

    var playbooksStudioSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                SectionLabel(
                    text: "Hybrid Playbooks & Quarantined Selector Heals",
                    trailing: model.savedPlaybooks.isEmpty ? nil : "\(model.savedPlaybooks.count)"
                )
                Spacer()
                Picker("Target profile", selection: $playbookRunProfileId) {
                    Text("Select profile to run").tag(String?.none)
                    ForEach(model.profiles) { p in
                        Text(p.name).tag(String?.some(p.id))
                    }
                }
                .labelsHidden()
                .tint(Palette.accent)
                .frame(maxWidth: 220)
            }

            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Record parameterized recipes directly inside any running browser via ⌘K → Record workflow as Playbook, or author hybrid deterministic + agent_step playbooks via MCP/HTTP. Role-matched selector self-heals are quarantined until you explicitly promote or discard them.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    if model.savedPlaybooks.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: "play.square.stack")
                                .font(.system(size: 13))
                                .foregroundStyle(Palette.textFaint)
                            Text("No saved playbooks yet. Press ⌘K inside a launched profile to record a demonstration, or create one via MCP.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                    } else {
                        VStack(spacing: 10) {
                            ForEach(model.savedPlaybooks) { pb in
                                playbookStudioRow(pb)
                            }
                        }
                    }
                }
            }
        }
    }

    private func playbookStudioRow(_ pb: PlaybookSummaryView) -> some View {
        let isExpanded = expandedPlaybookIds.contains(pb.id)
        let heals = pb.pendingHeals ?? []
        let params = pb.parameters ?? []
        let steps = pb.steps ?? []
        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Button {
                    if isExpanded {
                        expandedPlaybookIds.remove(pb.id)
                    } else {
                        expandedPlaybookIds.insert(pb.id)
                    }
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(Palette.textFaint)
                        Text(pb.name)
                            .font(Typo.value)
                            .foregroundStyle(Palette.text)
                        PillBadge(text: "v\(pb.version)", tint: Palette.textDim)
                        PillBadge(text: "\(steps.count) STEPS", tint: Palette.accent)
                        if let miss = pb.onLocatorMiss {
                            PillBadge(text: miss.uppercased(), tint: Palette.textDim)
                        }
                        if !params.isEmpty {
                            PillBadge(text: "\(params.count) PARAM\(params.count == 1 ? "" : "S")", tint: Palette.accent)
                        }
                        if !heals.isEmpty {
                            PillBadge(text: "\(heals.count) QUARANTINED HEAL\(heals.count == 1 ? "" : "S")", tint: Palette.starting)
                        }
                    }
                }
                .buttonStyle(.plain)

                Spacer(minLength: 8)

                Button {
                    guard let pid = playbookRunProfileId ?? model.selectedProfileId ?? model.profiles.first?.id else { return }
                    let bound = studioPlaybookParams[pb.id] ?? [:]
                    Task {
                        await model.runSavedPlaybook(profileId: pid, playbook: pb, params: bound)
                    }
                } label: {
                    Label("Run", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                .disabled(!model.serverState.isRunning || model.profiles.isEmpty)

                Button {
                    Task { await model.deletePlaybook(id: pb.id) }
                } label: {
                    Image(systemName: "trash")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                .help("Delete playbook")
            }

            if !pb.description.isEmpty {
                Text(pb.description)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }

            if !params.isEmpty {
                HStack(spacing: 8) {
                    ForEach(params, id: \.name) { p in
                        HStack(spacing: 4) {
                            Text("{{\(p.name)}}")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.accent)
                            MonoField(
                                placeholder: p.defaultValue ?? (p.required ? "required" : "optional"),
                                text: Binding(
                                    get: { studioPlaybookParams[pb.id]?[p.name] ?? p.defaultValue ?? "" },
                                    set: { val in
                                        var map = studioPlaybookParams[pb.id] ?? [:]
                                        map[p.name] = val
                                        studioPlaybookParams[pb.id] = map
                                    }
                                )
                            )
                            .frame(maxWidth: 180)
                        }
                    }
                }
            }

            if !heals.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Label("Quarantined Selector Self-Heals (role-verified)", systemImage: "bandage.fill")
                            .font(Typo.small.weight(.semibold))
                            .foregroundStyle(Palette.starting)
                        Spacer()
                        Button("Promote All") {
                            Task {
                                await model.promotePlaybookHeals(
                                    playbookId: pb.id,
                                    healIds: heals.map(\.healId)
                                )
                            }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                        Button("Discard") {
                            Task { await model.discardPlaybookHeals(playbookId: pb.id) }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                    }
                    ForEach(heals) { h in
                        Text("Step #\(h.stepIndex + 1) [\(h.matchedRole)] \(h.originalLocator) → \(h.proposedLocator)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }
                }
                .padding(9)
                .background(Palette.starting.opacity(0.09))
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            }

            if isExpanded && !steps.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(steps.enumerated()), id: \.offset) { idx, st in
                        Text("#\(idx + 1)  \(st.summaryLabel)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.elevated.opacity(0.5))
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            }
        }
        .padding(11)
        .background(Palette.inset)
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    // MARK: - Origin-Pinned Secret Vault

    var vaultStudioSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Origin-Pinned Secret Vault (@vault:alias)",
                trailing: model.vaultSecretChips.isEmpty ? nil : "\(model.vaultSecretChips.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Secrets are sealed at rest with AES-256-GCM and injected exclusively at the CDP fill boundary after verifying exact scheme+host+port origin and input[type=password] sink. Plaintext never transits the model prompt or task logs.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "Alias") {
                            MonoField(placeholder: "github-prod", text: $vaultAliasInput)
                        }
                    } trailing: {
                        FieldRow(label: "Primary origin") {
                            MonoField(placeholder: "https://github.com", text: $vaultPrimaryOriginInput)
                        }
                    }

                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "Username") {
                            MonoField(placeholder: "operator@example.com", text: $vaultUsernameInput)
                        }
                    } trailing: {
                        FieldRow(label: "Password") {
                            SecureMonoField(placeholder: "Write-only password", text: $vaultPasswordInput)
                        }
                    }

                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "TOTP Base32") {
                            SecureMonoField(placeholder: "Optional RFC 6238 secret", text: $vaultTotpInput)
                        }
                    } trailing: {
                        FieldRow(label: "API Token") {
                            SecureMonoField(placeholder: "Optional bearer/API token", text: $vaultTokenInput)
                        }
                    }

                    FieldRow(label: "Extra origins") {
                        MonoField(placeholder: "Comma-separated https://sso.example.com (optional)", text: $vaultAllowedOriginsCsv)
                    }

                    HStack(spacing: 12) {
                        Toggle("Allow non-password input sink (e.g. OTP / token field)", isOn: $vaultAllowNonPassword)
                            .toggleStyle(.switch)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .controlSize(.small)
                        Spacer()
                        if vaultEditingId != nil {
                            Button("Cancel edit") {
                                resetVaultForm()
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                        }
                        Button {
                            let extra = vaultAllowedOriginsCsv
                                .split(separator: ",")
                                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                                .filter { !$0.isEmpty }
                            let input = VaultSecretInputModel(
                                alias: vaultAliasInput.trimmingCharacters(in: .whitespacesAndNewlines),
                                primaryOrigin: vaultPrimaryOriginInput.trimmingCharacters(in: .whitespacesAndNewlines),
                                allowedOrigins: extra,
                                profileId: nil,
                                allowNonPasswordInput: vaultAllowNonPassword,
                                username: vaultUsernameInput.isEmpty ? nil : vaultUsernameInput,
                                password: vaultPasswordInput.isEmpty ? nil : vaultPasswordInput,
                                totpSecret: vaultTotpInput.isEmpty ? nil : vaultTotpInput,
                                apiToken: vaultTokenInput.isEmpty ? nil : vaultTokenInput
                            )
                            Task {
                                if await model.saveVaultSecret(editingId: vaultEditingId, input: input) {
                                    resetVaultForm()
                                }
                            }
                        } label: {
                            Label(vaultEditingId == nil ? "Save to Vault" : "Update Vault Secret", systemImage: "lock.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(
                            !model.serverState.isRunning
                                || vaultAliasInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                || vaultPrimaryOriginInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        )
                    }

                    if !model.vaultSecretChips.isEmpty {
                        Rectangle().fill(Palette.stroke).frame(height: 1)
                        VStack(spacing: 8) {
                            ForEach(model.vaultSecretChips) { chip in
                                HStack(spacing: 8) {
                                    VStack(alignment: .leading, spacing: 3) {
                                        HStack(spacing: 6) {
                                            Text("@vault:\(chip.alias)")
                                                .font(Typo.mono.weight(.semibold))
                                                .foregroundStyle(Palette.accent)
                                            Text(chip.primaryOrigin)
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textDim)
                                            if chip.hasUsername == true { PillBadge(text: "USER", tint: Palette.live) }
                                            if chip.hasPassword == true { PillBadge(text: "PASS", tint: Palette.live) }
                                            if chip.hasTotp == true { PillBadge(text: "TOTP", tint: Palette.accent) }
                                            if chip.hasToken == true { PillBadge(text: "TOKEN", tint: Palette.accent) }
                                        }
                                        Text(chip.handles.joined(separator: "  "))
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                            .lineLimit(1)
                                    }
                                    Spacer()
                                    Button("Copy @vault") {
                                        NSPasteboard.general.clearContents()
                                        NSPasteboard.general.setString("@vault:\(chip.alias)", forType: .string)
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                                    Button("Edit") {
                                        vaultEditingId = chip.id
                                        vaultAliasInput = chip.alias
                                        vaultPrimaryOriginInput = chip.primaryOrigin
                                        vaultAllowedOriginsCsv = (chip.allowedOrigins ?? []).joined(separator: ", ")
                                        vaultAllowNonPassword = chip.allowNonPasswordInput ?? false
                                        vaultUsernameInput = ""
                                        vaultPasswordInput = ""
                                        vaultTotpInput = ""
                                        vaultTokenInput = ""
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                                    Button {
                                        Task { await model.deleteVaultSecret(id: chip.id) }
                                    } label: {
                                        Image(systemName: "trash")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                }
                                .padding(9)
                                .background(Palette.inset)
                                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                            }
                        }
                    }
                }
            }
        }
    }

    private func resetVaultForm() {
        vaultEditingId = nil
        vaultAliasInput = ""
        vaultPrimaryOriginInput = "https://"
        vaultAllowedOriginsCsv = ""
        vaultAllowNonPassword = false
        vaultUsernameInput = ""
        vaultPasswordInput = ""
        vaultTotpInput = ""
        vaultTokenInput = ""
    }

    // MARK: - Scoped Automation Tokens

    var scopedTokensSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Scoped Automation Tokens (hlw_tok_…)",
                trailing: model.scopedTokens.isEmpty ? nil : "\(model.scopedTokens.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Mint least-privilege bearer tokens with per-minute rate limits, TTLs, and optional profile ACLs instead of sharing the root api.token.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    if let minted = model.lastMintedScopedToken {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Label("Copy new scoped token now — shown only once", systemImage: "key.horizontal.fill")
                                    .font(Typo.small.weight(.semibold))
                                    .foregroundStyle(Palette.live)
                                Spacer()
                                Button("Copy token") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(minted, forType: .string)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                                Button("Dismiss") {
                                    model.lastMintedScopedToken = nil
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }
                            Text(minted)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.text)
                                .textSelection(.enabled)
                        }
                        .padding(10)
                        .background(Palette.live.opacity(0.1))
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }

                    HStack(spacing: 10) {
                        MonoField(placeholder: "Token label (e.g. ci-smoke-runner)", text: $tokenNameInput)
                        MonoField(placeholder: "RPM (120)", text: $tokenRateLimitInput)
                            .frame(width: 110)
                        MonoField(placeholder: "TTL days (30)", text: $tokenTtlDaysInput)
                            .frame(width: 120)
                        Button {
                            let rpm = Int(tokenRateLimitInput) ?? 120
                            let days = max(1, Int(tokenTtlDaysInput) ?? 30)
                            let input = ScopedTokenInputModel(
                                name: tokenNameInput.trimmingCharacters(in: .whitespacesAndNewlines),
                                allowedProfiles: Array(tokenAllowedProfiles).sorted(),
                                capabilities: tokenCapabilities,
                                rateLimitPerMin: rpm,
                                ttlSeconds: days * 86400
                            )
                            Task {
                                await model.mintScopedAutomationToken(input)
                                tokenNameInput = ""
                            }
                        } label: {
                            Label("Mint Token", systemImage: "plus.circle.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(!model.serverState.isRunning || tokenNameInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }

                    LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible()), GridItem(.flexible())], alignment: .leading, spacing: 6) {
                        capToggle("Observe DOM & tabs", isOn: $tokenCapabilities.observe)
                        capToggle("Run agent tasks", isOn: $tokenCapabilities.runTasks)
                        capToggle("Run playbooks", isOn: $tokenCapabilities.runPlaybooks)
                        capToggle("Session act verbs", isOn: $tokenCapabilities.sessionAct)
                        capToggle("Fleet batches", isOn: $tokenCapabilities.runBatches)
                        capToggle("Manage cookies", isOn: $tokenCapabilities.manageCookies)
                        capToggle("Fingerprint & audit", isOn: $tokenCapabilities.fingerprint)
                        capToggle("Manage profiles", isOn: $tokenCapabilities.manageProfiles)
                        capToggle("Manage Vault", isOn: $tokenCapabilities.manageVault)
                    }

                    if !model.scopedTokens.isEmpty {
                        Rectangle().fill(Palette.stroke).frame(height: 1)
                        VStack(spacing: 6) {
                            ForEach(model.scopedTokens) { tok in
                                HStack(spacing: 8) {
                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 6) {
                                            Text(tok.name)
                                                .font(Typo.small.weight(.semibold))
                                                .foregroundStyle(Palette.text)
                                            PillBadge(text: "\(tok.tokenPrefix)…", tint: Palette.accent)
                                            PillBadge(text: "\(tok.rateLimitPerMin)/min", tint: Palette.textDim)
                                            if !tok.allowedProfiles.isEmpty {
                                                PillBadge(text: "\(tok.allowedProfiles.count) PROFILE ACL", tint: Palette.starting)
                                            }
                                        }
                                        if let exp = tok.expiresAt {
                                            Text("Expires \(exp.prefix(19))")
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textFaint)
                                        }
                                    }
                                    Spacer()
                                    Button("Revoke") {
                                        Task { await model.revokeScopedAutomationToken(id: tok.id) }
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                }
                                .padding(8)
                                .background(Palette.inset)
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                            }
                        }
                    }
                }
            }
        }
    }
}
