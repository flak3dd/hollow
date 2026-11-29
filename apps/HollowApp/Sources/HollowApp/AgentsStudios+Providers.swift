//
//  AgentsStudios+Providers.swift
//  Hollow
//
//  Providers & Cloud studio tab (#4, #6, #7, #8, #10):
//  - Local OpenAI-compatible endpoint catalogue with v2 controls (per-call timeout,
//    context window, structured JSON mode, vision on demand, and $/1M cost rates)
//  - Clear side-by-side guidance distinguishing Local Profile Agent vs Browser Use Cloud
//  - Hosted Browser Use Cloud (`bu-ultra`) runner & SDK snippets
//  - Advisory Agent Presets
//

import SwiftUI
import AppKit

extension AgentsView {
    // MARK: - Local Agentic Automation

    var localAgentCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Local profile agent (OpenAI-compatible)",
                trailing: (model.agentConfig?.endpoints.isEmpty == false)
                    ? "\(model.agentConfig?.endpoints.count ?? 0) endpoint\((model.agentConfig?.endpoints.count ?? 0) == 1 ? "" : "s")"
                    : nil
            )
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .center, spacing: 12) {
                        Image(systemName: "brain.head.profile")
                            .font(.system(size: 15, weight: .medium))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 34, height: 34)
                            .background(Palette.accent.opacity(0.12))
                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .accessibilityHidden(true)

                        VStack(alignment: .leading, spacing: 3) {
                            Text("Model provider")
                                .font(Typo.value)
                                .foregroundStyle(Palette.text)
                            Text("Drives Hollow's local stealth browser directly (preserving proxies, cookies, Vault handles, and human gates). Point at DGX Spark, Ollama, LM Studio, OpenRouter, or OpenAI.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        Spacer(minLength: 0)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    HStack(spacing: 8) {
                        Text("SAVED ENDPOINTS")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)
                        Spacer(minLength: 8)
                        let hasKey = model.agentConfig?.hasApiKey
                        HStack(spacing: 6) {
                            StatusDot(color: hasKey == true ? Palette.live : Palette.textFaint, size: 6)
                            Text(hasKey.map { $0 ? "Active key configured" : "No key on active endpoint" } ?? "Key status unavailable")
                                .font(Typo.monoSmall)
                                .foregroundStyle(hasKey == true ? Palette.live : Palette.textDim)
                        }
                    }

                    if let endpoints = model.agentConfig?.endpoints, !endpoints.isEmpty {
                        VStack(spacing: 8) {
                            ForEach(endpoints) { ep in
                                let isActive = ep.id == model.agentConfig?.activeEndpointId
                                let isEditing = editingEndpointId == ep.id
                                HStack(spacing: 10) {
                                    StatusDot(
                                        color: isActive ? Palette.live : Palette.textFaint,
                                        size: 7,
                                        glow: isActive
                                    )
                                    VStack(alignment: .leading, spacing: 3) {
                                        HStack(spacing: 6) {
                                            Text(ep.name)
                                                .font(Typo.small.weight(.semibold))
                                                .foregroundStyle(Palette.text)
                                                .lineLimit(1)
                                            PillBadge(
                                                text: isActive ? "ACTIVE" : "SAVED",
                                                tint: isActive ? Palette.live : Palette.textDim
                                            )
                                            if ep.hasApiKey {
                                                PillBadge(text: "KEY STORED", tint: Palette.live)
                                            }
                                            if ep.visionEnabled == true {
                                                PillBadge(text: "VISION", tint: Palette.accent)
                                            }
                                            if let ctx = ep.contextWindowTokens {
                                                PillBadge(text: "\(ctx / 1024)K CTX", tint: Palette.textDim)
                                            }
                                            if isEditing {
                                                PillBadge(text: "EDITING", tint: Palette.accent)
                                            }
                                        }
                                        Text("\(ep.model.isEmpty ? "(unset model)" : ep.model) · \(ep.baseUrl.isEmpty ? "(unset url)" : ep.baseUrl)")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textDim)
                                            .lineLimit(1)
                                            .truncationMode(.middle)
                                    }

                                    Spacer(minLength: 8)

                                    HStack(spacing: 6) {
                                        if !isActive {
                                            Button {
                                                selectActiveEndpoint(id: ep.id)
                                            } label: {
                                                Label("Use", systemImage: "checkmark.circle")
                                            }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                            .disabled(!model.serverState.isRunning)
                                            .accessibilityLabel("Set \(ep.name) as active endpoint")
                                        }

                                        Button {
                                            loadEndpointIntoForm(ep)
                                        } label: {
                                            Label("Edit", systemImage: "pencil")
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: isEditing ? Palette.accent : Palette.textDim, compact: true))
                                        .accessibilityLabel("Edit endpoint \(ep.name)")

                                        Button {
                                            deleteEndpoint(id: ep.id)
                                        } label: {
                                            Label("Delete", systemImage: "trash")
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                        .accessibilityLabel("Delete endpoint \(ep.name)")
                                        .disabled(endpoints.count <= 1 || !model.serverState.isRunning)
                                    }
                                }
                                .padding(.horizontal, 11)
                                .padding(.vertical, 9)
                                .background(Palette.inset)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .strokeBorder(
                                            isActive ? Palette.live.opacity(0.42)
                                                : (isEditing ? Palette.accent.opacity(0.45) : Palette.stroke),
                                            lineWidth: 1
                                        )
                                )
                                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            }
                        }
                    } else {
                        Text(model.serverState.isRunning ? "No endpoints loaded. Add an endpoint below." : "Start the server to load saved endpoints.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    HStack(spacing: 8) {
                        Text(editingEndpointId == nil ? "NEW ENDPOINT" : "EDIT ENDPOINT")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)
                        PillBadge(
                            text: editingEndpointId == nil ? "CREATE" : "EDITING",
                            tint: Palette.accent
                        )
                        Spacer(minLength: 0)
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        HStack(alignment: .top, spacing: 12) {
                            VStack(alignment: .leading, spacing: 5) {
                                Text("Name")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "e.g. DGX Spark", text: $agentEndpointNameInput)
                                    .accessibilityLabel("Endpoint name")
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("Model")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "e.g. qwen2.5-vl:32b", text: $agentModelInput)
                                    .accessibilityLabel("Model name")
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }

                        HStack(alignment: .top, spacing: 12) {
                            VStack(alignment: .leading, spacing: 5) {
                                Text("Base URL")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "http://100.67.13.78:9999/v1", text: $agentBaseUrlInput)
                                    .accessibilityLabel("Endpoint base URL")
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("API Key")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                HStack(spacing: 8) {
                                    if showAgentKey {
                                        TextField("Leave blank to keep stored key", text: $agentApiKeyInput)
                                            .textFieldStyle(.plain)
                                            .focused($agentKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                    } else {
                                        SecureField("Leave blank to keep stored key", text: $agentApiKeyInput)
                                            .textFieldStyle(.plain)
                                            .focused($agentKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                    }
                                    Button {
                                        showAgentKey.toggle()
                                    } label: {
                                        Image(systemName: showAgentKey ? "eye.slash" : "eye")
                                            .font(.system(size: 11))
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    .buttonStyle(.plain)
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .strokeBorder(agentKeyFocused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                                )
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }

                        // Phase 1 v2 controls: timeout, context window, cost rates, structured JSON, vision
                        HStack(alignment: .top, spacing: 12) {
                            VStack(alignment: .leading, spacing: 5) {
                                Text("Call Timeout (s)")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "120 (5–600)", text: $agentTimeoutSecsInput)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("Context Window (tok)")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "32768", text: $agentContextWindowInput)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("Input $/1M tok")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "Auto ($0 LAN)", text: $agentCostInputPer1m)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("Output $/1M tok")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "Auto ($0 LAN)", text: $agentCostOutputPer1m)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }

                        HStack(spacing: 16) {
                            Toggle("Structured JSON mode (auto-fallback on 400/422)", isOn: $agentStructuredOutputs)
                                .toggleStyle(.checkbox)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                            Toggle("Vision on demand (attach step screenshots)", isOn: $agentVisionEnabled)
                                .toggleStyle(.checkbox)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                            Spacer()
                        }
                    }

                    Text("Stored keys are never echoed back. Transient 429/5xx errors retry automatically with backoff; malformed replies trigger one corrective JSON re-ask.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                        .fixedSize(horizontal: false, vertical: true)

                    HStack(spacing: 10) {
                        Button {
                            saveAgentConfig()
                        } label: {
                            Label(
                                editingEndpointId == nil ? "Add endpoint" : "Save endpoint",
                                systemImage: editingEndpointId == nil ? "plus" : "checkmark"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(!model.serverState.isRunning)

                        Button {
                            beginNewEndpoint()
                        } label: {
                            Label(
                                editingEndpointId == nil ? "Reset fields" : "New endpoint",
                                systemImage: editingEndpointId == nil ? "arrow.counterclockwise" : "plus.square"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                        .disabled(!model.serverState.isRunning)

                        Button {
                            Task { await model.checkAgentConfigHealth() }
                        } label: {
                            HStack(spacing: 6) {
                                if model.checkingAgentHealth {
                                    ProgressView().scaleEffect(0.55).frame(width: 11, height: 11)
                                } else {
                                    Image(systemName: "antenna.radiowaves.left.and.right")
                                        .font(.system(size: 11))
                                }
                                Text(model.checkingAgentHealth ? "Testing…" : "Test active")
                            }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        .disabled(!model.serverState.isRunning || model.checkingAgentHealth)

                        Spacer(minLength: 0)

                        if let health = model.agentConfigHealth {
                            PillBadge(
                                text: health.reachable
                                    ? "OK · \(health.latencyMs) ms"
                                    : (health.statusCode.map { "HTTP \($0)" } ?? "UNREACHABLE"),
                                tint: health.reachable ? Palette.live : Palette.failed
                            )
                        }
                    }

                    if let health = model.agentConfigHealth, !health.reachable, let err = health.error {
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(Palette.failed)
                                .padding(.top, 1)
                            Text(err)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.failed)
                                .fixedSize(horizontal: false, vertical: true)
                                .textSelection(.enabled)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.failed.opacity(0.08))
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(Palette.failed.opacity(0.32), lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    HStack(alignment: .center, spacing: 10) {
                        Image(systemName: "arrow.right.circle.fill")
                            .font(.system(size: 14))
                            .foregroundStyle(Palette.accent)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Run tasks from Profile → Agent")
                                .font(Typo.small.weight(.semibold))
                                .foregroundStyle(Palette.text)
                            Text("Select a profile in the sidebar and open its Agent tab to compose, nudge, and replay runs.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 8)
                        if let pid = model.selectedProfileId,
                           model.profiles.contains(where: { $0.id == pid }) {
                            Button {
                                model.openProfileAgent(profileId: pid)
                            } label: {
                                Label("Open profile Agent", systemImage: "arrow.right")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        }
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 9)
                    .background(Palette.elevated.opacity(0.45))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            }
        }
    }

    // MARK: - Browser Use Cloud

    var browserUseUltraCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Browser Use Cloud · Hosted Runtime")

            Card {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .center, spacing: 12) {
                        Image(systemName: "sparkles.rectangle.stack")
                            .font(.system(size: 15, weight: .medium))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 34, height: 34)
                            .background(Palette.accent.opacity(0.12))
                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .accessibilityHidden(true)

                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text("Hosted browser tasks")
                                    .font(Typo.value)
                                    .foregroundStyle(Palette.text)
                                PillBadge(text: "API V4", tint: Palette.accent)
                            }
                            Text("When to choose Hosted vs Local: Use Local Profile Agent above whenever you need your Hollow profile's proxy, cookies, fingerprint, or Vault secrets. Use Browser Use Cloud here for disposable cloud-hosted research runs.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        Spacer(minLength: 0)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    VStack(alignment: .leading, spacing: 12) {
                        VStack(alignment: .leading, spacing: 5) {
                            Text("BROWSER USE API KEY")
                                .font(Typo.monoSmall)
                                .tracking(0.6)
                                .foregroundStyle(Palette.textFaint)

                            HStack(spacing: 8) {
                                HStack(spacing: 8) {
                                    if showApiKey {
                                        TextField("Enter BROWSER_USE_API_KEY", text: $buApiKeyInput)
                                            .textFieldStyle(.plain)
                                            .focused($buKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                    } else {
                                        SecureField("Enter BROWSER_USE_API_KEY", text: $buApiKeyInput)
                                            .textFieldStyle(.plain)
                                            .focused($buKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                    }

                                    Button {
                                        showApiKey.toggle()
                                    } label: {
                                        Image(systemName: showApiKey ? "eye.slash" : "eye")
                                            .font(.system(size: 11))
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    .buttonStyle(.plain)
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .strokeBorder(buKeyFocused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                                )
                                .frame(maxWidth: 420)

                                Button {
                                    buConfig.apiKey = buApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
                                    saveBuConfig()
                                } label: {
                                    Label("Save key", systemImage: "key.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

                                Spacer(minLength: 0)
                            }

                            Text("Stored securely in macOS Keychain.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }

                        HStack(alignment: .top, spacing: 14) {
                            VStack(alignment: .leading, spacing: 5) {
                                Text("MODEL TIER")
                                    .font(Typo.monoSmall)
                                    .tracking(0.6)
                                    .foregroundStyle(Palette.textFaint)
                                Picker("Model Tier", selection: $buConfig.selectedModel) {
                                    ForEach(BrowserUseModelTier.allCases) { tier in
                                        Text(tier.label).tag(tier)
                                    }
                                }
                                .labelsHidden()
                                .tint(Palette.accent)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .onChange(of: buConfig.selectedModel) { _, _ in saveBuConfig() }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("CDP SNIPPET PROFILE")
                                    .font(Typo.monoSmall)
                                    .tracking(0.6)
                                    .foregroundStyle(Palette.textFaint)
                                Picker("Profile for CDP snippet", selection: $buConfig.targetProfileId) {
                                    Text("None (example port)").tag(String?.none)
                                    ForEach(model.profiles) { profile in
                                        let isRunning = model.running[profile.id] != nil
                                        Text("\(profile.name) \(isRunning ? "(Running)" : "")").tag(String?.some(profile.id))
                                    }
                                }
                                .labelsHidden()
                                .tint(Palette.accent)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .onChange(of: buConfig.targetProfileId) { _, _ in saveBuConfig() }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    VStack(alignment: .leading, spacing: 10) {
                        Text("HOSTED TASK PROMPT")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)

                        TextField("Describe the browser automation task...", text: $buTaskPrompt, axis: .vertical)
                            .textFieldStyle(.plain)
                            .focused($buTaskFocused)
                            .font(Typo.body)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...5)
                            .padding(.horizontal, 11)
                            .padding(.vertical, 9)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(buTaskFocused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                            )

                        HStack(spacing: 10) {
                            Button {
                                executeBrowserUseTask()
                            } label: {
                                HStack(spacing: 6) {
                                    if isBuExecuting {
                                        ProgressView().scaleEffect(0.6).frame(width: 12, height: 12)
                                    } else {
                                        Image(systemName: "play.fill").font(.system(size: 10))
                                    }
                                    Text(isBuExecuting ? "Hosted task in progress…" : "Run hosted task")
                                }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                            .disabled(isBuExecuting || buTaskPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                            if isBuExecuting {
                                Button {
                                    cancelBrowserUseTask()
                                } label: {
                                    Label("Request cancellation", systemImage: "stop.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                            }

                            Spacer(minLength: 0)
                        }

                        recipeApplyBar(prompt: buTaskPrompt)

                        if let status = buStatusText {
                            Text(status)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        if let run = buCurrentRun {
                            let runTint = run.isCompleted ? Palette.live : (run.isFailed ? Palette.failed : Palette.starting)
                            VStack(alignment: .leading, spacing: 8) {
                                HStack(spacing: 8) {
                                    Text("RUN \(run.id.prefix(12))…")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                    PillBadge(
                                        text: "\(isBuExecuting ? "STATUS" : "LAST REPORTED") · \(run.status.uppercased())",
                                        tint: runTint
                                    )
                                    if let modelUsed = run.model {
                                        PillBadge(text: modelUsed, tint: Palette.accent)
                                    }
                                    Spacer()
                                    if let res = run.result, !res.isEmpty {
                                        Button {
                                            NSPasteboard.general.clearContents()
                                            NSPasteboard.general.setString(res, forType: .string)
                                            copiedBuResult = true
                                            Task {
                                                try? await Task.sleep(for: .seconds(2))
                                                copiedBuResult = false
                                            }
                                        } label: {
                                            Label(
                                                copiedBuResult ? "Copied" : "Copy result",
                                                systemImage: copiedBuResult ? "checkmark" : "doc.on.doc"
                                            )
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: copiedBuResult ? Palette.live : Palette.textDim, compact: true))
                                    }
                                }

                                if let res = run.result, !res.isEmpty {
                                    Text(res)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.text)
                                        .padding(10)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(Palette.inset)
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                                        )
                                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                        .textSelection(.enabled)
                                }

                                if let err = run.error, !err.isEmpty {
                                    Text(err)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.failed)
                                        .padding(10)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(Palette.failed.opacity(0.08))
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                                .strokeBorder(Palette.failed.opacity(0.32), lineWidth: 1)
                                        )
                                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                }
                            }
                            .padding(.top, 4)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    VStack(alignment: .leading, spacing: 8) {
                        Text("Integration recipes")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        Picker("Integration recipe", selection: $selectedRecipeTab) {
                            Text("Python SDK").tag(0)
                            Text("CDP Bridge").tag(1)
                            Text("cURL").tag(2)
                            Text("TypeScript").tag(3)
                        }
                        .labelsHidden()
                        .pickerStyle(.segmented)
                        .frame(maxWidth: 400)

                        Group {
                            switch selectedRecipeTab {
                            case 0:
                                configSnippet(
                                    title: "Browser Use Cloud SDK (Python)",
                                    subtitle: "Install with `pip install --upgrade browser-use-sdk`",
                                    content: pythonSdkSnippet,
                                    id: "bu-python-sdk"
                                )
                            case 1:
                                configSnippet(
                                    title: "Hollow Local CDP Bridge",
                                    subtitle: "Connect Browser Use directly to a running Hollow profile's CDP port",
                                    content: cdpBridgeSnippet,
                                    id: "bu-cdp-bridge"
                                )
                            case 2:
                                configSnippet(
                                    title: "Browser Use Cloud REST API v4",
                                    subtitle: "Direct HTTP call with bu-ultra model",
                                    content: buCurlSnippet,
                                    id: "bu-curl"
                                )
                            default:
                                configSnippet(
                                    title: "Browser Use Cloud TypeScript SDK",
                                    subtitle: "Install with `npm install browser-use-sdk@latest`",
                                    content: tsSdkSnippet,
                                    id: "bu-ts-sdk"
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - Snippets & Endpoint Helpers

    private var pythonSdkSnippet: String {
        let modelArg = buConfig.selectedModel == .auto ? "" : ",\n    model=\"\(buConfig.selectedModel.rawValue)\""
        let safeTask = escapedStringLiteral(buTaskPrompt)
        return """
        import os
        from browser_use_sdk.v4 import BrowserUse

        client = BrowserUse(api_key=os.environ["BROWSER_USE_API_KEY"])
        run = client.runs.create(
            task="\(safeTask)"\(modelArg)
        )
        result = client.runs.wait_for_completion(run.id)
        print(result.result)
        """
    }

    private var cdpBridgeSnippet: String {
        let port: Int
        if let targetId = buConfig.targetProfileId, let runningPort = model.running[targetId] {
            port = runningPort
        } else {
            port = 9222
        }
        let safeTask = escapedStringLiteral(buTaskPrompt)
        return """
        from browser_use import Agent, Browser

        browser = Browser(cdp_url="http://127.0.0.1:\(port)")
        agent = Agent(
            task="\(safeTask)",
            browser=browser
        )
        agent.run()
        """
    }

    private var buCurlSnippet: String {
        let modelLine = buConfig.selectedModel == .auto ? "" : ",\n    \"model\": \"\(buConfig.selectedModel.rawValue)\""
        let safeTask = escapedStringLiteral(buTaskPrompt)
        let payload = """
        {
          "task": "\(safeTask)"\(modelLine)
        }
        """
        return """
        curl https://api.browser-use.com/api/v4/runs \\
          -H "X-Browser-Use-API-Key: $BROWSER_USE_API_KEY" \\
          -H "Content-Type: application/json" \\
          -d \(shellSingleQuoted(payload))
        """
    }

    private var tsSdkSnippet: String {
        let modelArg = buConfig.selectedModel == .auto ? "" : ",\n  model: \"\(buConfig.selectedModel.rawValue)\""
        let safeTask = escapedStringLiteral(buTaskPrompt)
        return """
        import { BrowserUse } from "browser-use-sdk/v4";

        const client = new BrowserUse({ apiKey: process.env.BROWSER_USE_API_KEY ?? "" });
        const run = await client.runs.create({
          task: "\(safeTask)"\(modelArg)
        });
        const result = await client.runs.waitForCompletion(run.id);
        console.log(result.result);
        """
    }

    func loadAgentConfig() {
        Task {
            await model.loadAgentConfig()
            applyAgentConfigToForm()
        }
    }

    func applyAgentConfigToForm() {
        guard let cfg = model.agentConfig else {
            agentEndpointNameInput = "Default"
            agentModelInput = ""
            agentBaseUrlInput = ""
            agentApiKeyInput = ""
            agentTimeoutSecsInput = "120"
            agentContextWindowInput = "32768"
            agentStructuredOutputs = true
            agentVisionEnabled = false
            agentCostInputPer1m = ""
            agentCostOutputPer1m = ""
            editingEndpointId = "default"
            return
        }
        let activeId = cfg.activeEndpointId
        let active = cfg.endpoints.first(where: { $0.id == activeId }) ?? cfg.endpoints.first
        if let active {
            loadEndpointIntoForm(active)
        } else {
            agentEndpointNameInput = "Default"
            agentModelInput = cfg.model
            agentBaseUrlInput = cfg.baseUrl
            agentApiKeyInput = ""
            editingEndpointId = activeId
        }
    }

    func loadEndpointIntoForm(_ ep: LocalEndpointView) {
        editingEndpointId = ep.id
        agentEndpointNameInput = ep.name
        agentModelInput = ep.model
        agentBaseUrlInput = ep.baseUrl
        agentApiKeyInput = ""
        agentTimeoutSecsInput = "\(ep.timeoutSecs ?? 120)"
        agentContextWindowInput = "\(ep.contextWindowTokens ?? 32_768)"
        agentStructuredOutputs = ep.structuredOutputs ?? true
        agentVisionEnabled = ep.visionEnabled ?? false
        agentCostInputPer1m = ep.costPer1mInputUsd.map { String($0) } ?? ""
        agentCostOutputPer1m = ep.costPer1mOutputUsd.map { String($0) } ?? ""
    }

    func beginNewEndpoint() {
        editingEndpointId = nil
        agentEndpointNameInput = ""
        agentModelInput = ""
        agentBaseUrlInput = "http://"
        agentApiKeyInput = ""
        agentTimeoutSecsInput = "120"
        agentContextWindowInput = "32768"
        agentStructuredOutputs = true
        agentVisionEnabled = false
        agentCostInputPer1m = ""
        agentCostOutputPer1m = ""
    }

    func selectActiveEndpoint(id: String) {
        Task {
            await model.setActiveAgentEndpoint(id: id)
            applyAgentConfigToForm()
        }
    }

    func deleteEndpoint(id: String) {
        guard let cfg = model.agentConfig else { return }
        let remaining = cfg.endpoints.filter { $0.id != id }
        guard !remaining.isEmpty else { return }
        let inputs = remaining.map {
            LocalEndpointInput(
                id: $0.id,
                name: $0.name,
                baseUrl: $0.baseUrl,
                model: $0.model,
                apiKey: nil,
                timeoutSecs: $0.timeoutSecs,
                structuredOutputs: $0.structuredOutputs,
                visionEnabled: $0.visionEnabled,
                contextWindowTokens: $0.contextWindowTokens,
                costPer1mInputUsd: $0.costPer1mInputUsd,
                costPer1mOutputUsd: $0.costPer1mOutputUsd
            )
        }
        let nextActive = (cfg.activeEndpointId == id)
            ? remaining.first?.id
            : cfg.activeEndpointId
        Task {
            await model.saveAgentEndpoints(endpoints: inputs, activeEndpointId: nextActive)
            applyAgentConfigToForm()
        }
    }

    func saveAgentConfig() {
        let name = agentEndpointNameInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let modelName = agentModelInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let base = agentBaseUrlInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !modelName.isEmpty, !base.isEmpty else {
            model.banner = Banner(level: .failure, text: "Name, model, and base URL are required.")
            return
        }
        let parsedTimeout = Int(agentTimeoutSecsInput.trimmingCharacters(in: .whitespacesAndNewlines))
        let parsedCtx = Int(agentContextWindowInput.trimmingCharacters(in: .whitespacesAndNewlines))
        let parsedInCost = Double(agentCostInputPer1m.trimmingCharacters(in: .whitespacesAndNewlines))
        let parsedOutCost = Double(agentCostOutputPer1m.trimmingCharacters(in: .whitespacesAndNewlines))

        Task {
            var list: [LocalEndpointInput] = (model.agentConfig?.endpoints ?? []).compactMap { existing in
                if existing.id != editingEndpointId
                    && existing.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    return nil
                }
                return LocalEndpointInput(
                    id: existing.id,
                    name: existing.name,
                    baseUrl: existing.baseUrl,
                    model: existing.model,
                    apiKey: nil,
                    timeoutSecs: existing.timeoutSecs,
                    structuredOutputs: existing.structuredOutputs,
                    visionEnabled: existing.visionEnabled,
                    contextWindowTokens: existing.contextWindowTokens,
                    costPer1mInputUsd: existing.costPer1mInputUsd,
                    costPer1mOutputUsd: existing.costPer1mOutputUsd
                )
            }
            let updatedEntry = LocalEndpointInput(
                id: editingEndpointId ?? UUID().uuidString,
                name: name,
                baseUrl: base,
                model: modelName,
                apiKey: agentApiKeyInput.isEmpty ? nil : agentApiKeyInput,
                timeoutSecs: parsedTimeout.map { min(max($0, 5), 600) },
                structuredOutputs: agentStructuredOutputs,
                visionEnabled: agentVisionEnabled,
                contextWindowTokens: parsedCtx.map { min(max($0, 4096), 2_000_000) },
                costPer1mInputUsd: parsedInCost,
                costPer1mOutputUsd: parsedOutCost
            )
            if let editingId = editingEndpointId,
               let idx = list.firstIndex(where: { $0.id == editingId }) {
                list[idx] = updatedEntry
                await model.saveAgentEndpoints(endpoints: list, activeEndpointId: editingId)
            } else {
                let targetId = updatedEntry.id ?? UUID().uuidString
                list.append(updatedEntry)
                await model.saveAgentEndpoints(endpoints: list, activeEndpointId: targetId)
                editingEndpointId = targetId
            }
            applyAgentConfigToForm()
            agentApiKeyInput = ""
        }
    }

    func recipeApplyBar(prompt: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("SEND TO LOCAL PROFILE AGENT")
                .font(Typo.monoSmall)
                .tracking(0.6)
                .foregroundStyle(Palette.textFaint)
            HStack(spacing: 8) {
                Picker("Profile for prompt", selection: $recipeApplyProfileId) {
                    Text("Select a profile").tag(String?.none)
                    ForEach(model.profiles) { profile in
                        Text(profile.name).tag(String?.some(profile.id))
                    }
                }
                .labelsHidden()
                .tint(Palette.accent)
                .frame(maxWidth: 240)

                Button {
                    applyRecipePrompt(prompt)
                } label: {
                    Label("Open local agent", systemImage: "arrow.up.right.square")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                .disabled(
                    recipeApplyProfileId == nil
                        || prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                )

                Button {
                    copyRecipePrompt(prompt)
                } label: {
                    Label(
                        recipeCopiedHint ? "Copied" : "Copy prompt",
                        systemImage: recipeCopiedHint ? "checkmark" : "doc.on.doc"
                    )
                }
                .buttonStyle(SlabButtonStyle(tint: recipeCopiedHint ? Palette.live : Palette.textDim, compact: true))
                .disabled(prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .background(Palette.elevated.opacity(0.4))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    private func applyRecipePrompt(_ prompt: String) {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let pid = recipeApplyProfileId, !trimmed.isEmpty else {
            copyRecipePrompt(prompt)
            model.banner = Banner(
                level: .info,
                text: "Prompt copied — open a profile’s Agent tab to paste."
            )
            return
        }
        model.openProfileAgent(profileId: pid, prompt: trimmed)
    }

    private func copyRecipePrompt(_ prompt: String) {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(trimmed, forType: .string)
        recipeCopiedHint = true
        Task {
            try? await Task.sleep(for: .seconds(2))
            recipeCopiedHint = false
        }
    }

    private func executeBrowserUseTask() {
        let trimmedInput = buApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedInput.isEmpty && trimmedInput != buConfig.apiKey {
            buConfig.apiKey = trimmedInput
            saveBuConfig()
        }

        let apiKey = buConfig.apiKey
        guard !apiKey.isEmpty else {
            buStatusText = "Please enter and save your Browser Use API key first."
            return
        }

        buPollingTask?.cancel()
        buPollingTask = nil
        isBuExecuting = true
        buStatusText = "Dispatching task to Browser Use Cloud…"
        buCurrentRun = nil

        let client = BrowserUseClient(apiKey: apiKey)
        let task = buTaskPrompt
        let modelChoice = buConfig.selectedModel == .auto ? nil : buConfig.selectedModel.rawValue

        buPollingTask = Task {
            do {
                var run = try await client.createRun(task: task, model: modelChoice)
                guard !Task.isCancelled else { return }
                await MainActor.run {
                    self.buCurrentRun = run
                    self.buStatusText = "Run created (\(run.id.prefix(8))…). Checking status…"
                }

                while run.isRunning && !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(2))
                    if Task.isCancelled { break }
                    let updated = try await client.getRun(id: run.id)
                    guard !Task.isCancelled else { return }
                    run = updated
                    await MainActor.run {
                        self.buCurrentRun = run
                    }
                }

                guard !Task.isCancelled else { return }
                await MainActor.run {
                    self.isBuExecuting = false
                    if run.isCompleted {
                        self.buStatusText = "Task completed successfully."
                    } else if run.isFailed {
                        self.buStatusText = run.error.map { "Run ended (\(run.status)): \($0)" }
                            ?? "Run ended with status: \(run.status)."
                    } else {
                        self.buStatusText = "Monitoring stopped. The last reported status is shown below."
                    }
                }
            } catch {
                guard !Task.isCancelled else { return }
                await MainActor.run {
                    self.isBuExecuting = false
                    self.buStatusText = self.buCurrentRun == nil
                        ? "Could not confirm the hosted run: \(error.localizedDescription)."
                        : "Monitoring error: \(error.localizedDescription)."
                }
            }
        }
    }

    private func cancelBrowserUseTask() {
        buPollingTask?.cancel()
        buPollingTask = nil
        isBuExecuting = false
        if let run = buCurrentRun {
            let apiKey = buConfig.apiKey
            let runId = run.id
            buStatusText = "Sending cancellation request to Browser Use Cloud…"
            Task {
                let client = BrowserUseClient(apiKey: apiKey)
                do {
                    try await client.cancelRun(id: runId)
                    await MainActor.run {
                        self.buStatusText = "Cancellation confirmed by Browser Use Cloud."
                        self.buCurrentRun?.status = "cancelled"
                    }
                } catch {
                    await MainActor.run {
                        self.buStatusText = "Could not cancel run on Browser Use Cloud: \(error.localizedDescription)."
                    }
                }
            }
        } else {
            buStatusText = "Monitoring stopped before a run ID was available."
        }
    }

    // MARK: - Agent Presets

    var presetsSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Agent Presets", trailing: presets.isEmpty ? nil : "\(presets.count)")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Presets are local notes about an agent’s provider, profile access, and default prompts.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)

                    HStack(spacing: 8) {
                        Button {
                            let preset = AgentPreset(name: "bu-ultra Automation Agent", provider: .browserUse)
                            presets.append(preset)
                            selectedPresetId = preset.id
                        } label: {
                            Label("Add preset", systemImage: "plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

                        Spacer()
                    }

                    if presets.isEmpty {
                        Text("No presets yet.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    } else {
                        VStack(spacing: 0) {
                            ForEach(Array(presets.enumerated()), id: \.element.id) { offset, preset in
                                presetRow(preset, isLast: offset == presets.count - 1)
                            }
                        }
                        .background(Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(Palette.stroke, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }
                }
            }

            if let preset = selectedPreset {
                presetEditor(preset: preset)
            }
        }
    }

    private func presetRow(_ preset: AgentPreset, isLast: Bool) -> some View {
        let isSelected = selectedPresetId == preset.id
        return HStack(spacing: 10) {
            Button {
                selectedPresetId = isSelected ? nil : preset.id
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: preset.provider.icon)
                        .font(.system(size: 12))
                        .foregroundStyle(isSelected ? Palette.accent : Palette.textDim)
                        .frame(width: 18)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(preset.name.isEmpty ? "Untitled" : preset.name)
                            .font(Typo.body.weight(isSelected ? .medium : .regular))
                            .foregroundStyle(isSelected ? Palette.text : Palette.textDim)
                            .lineLimit(1)
                        Text(preset.provider.rawValue)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                    Spacer(minLength: 8)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            Button {
                withAnimation {
                    presets.removeAll { $0.id == preset.id }
                    if selectedPresetId == preset.id { selectedPresetId = nil }
                }
            } label: {
                Label("Delete", systemImage: "trash")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(isSelected ? Palette.accent.opacity(0.12) : .clear)
        .overlay(alignment: .bottom) {
            if !isLast {
                Rectangle().fill(Palette.stroke).frame(height: 0.5)
            }
        }
    }

    private func presetEditor(preset: Binding<AgentPreset>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Configure: \(preset.wrappedValue.name.isEmpty ? "Untitled" : preset.wrappedValue.name)")
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .top, spacing: 12) {
                        VStack(alignment: .leading, spacing: 5) {
                            Text("NAME").font(Typo.monoSmall).foregroundStyle(Palette.textFaint)
                            MonoField(placeholder: "Agent name", text: preset.name)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)

                        VStack(alignment: .leading, spacing: 5) {
                            Text("PROVIDER").font(Typo.monoSmall).foregroundStyle(Palette.textFaint)
                            Picker("Provider", selection: preset.provider) {
                                ForEach(AgentProvider.allCases, id: \.self) { p in
                                    Label(p.rawValue, systemImage: p.icon).tag(p)
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        Text("NOTES / DEFAULT PROMPT")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                        TextField("Optional notes / task prompt for this agent", text: preset.notes, axis: .vertical)
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...4)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                            .overlay(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                            )
                    }

                    recipeApplyBar(prompt: preset.wrappedValue.notes)
                }
            }
        }
    }
}
