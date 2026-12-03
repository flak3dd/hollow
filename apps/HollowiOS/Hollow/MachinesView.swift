import SwiftUI

// MARK: - Scope lock note

/// Shown under an action the open machine's token can't perform.
struct ScopeLockNote: View {
    @Environment(WorkspaceStore.self) private var store
    let kind: OutboxAction.Kind

    var body: some View {
        if let reason = store.refusalReason(kind) {
            Label(reason, systemImage: "lock.fill")
                .font(Typo.caption)
                .foregroundStyle(Palette.textTertiary)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityLabel("Not available: \(reason)")
        }
    }
}

// MARK: - Switcher (top of Workspace)

/// The open machine, its health, and a sheet to switch to another one.
struct MachineSwitcher: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var showList = false

    var body: some View {
        let registry = store.machines
        let open = store.activeMachine
        let health = open.flatMap { registry.health[$0.id] } ?? MachineHealth()
        Button {
            UISelectionFeedbackGenerator().selectionChanged()
            showList = true
        } label: {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(Palette.raised)
                        .frame(width: 38, height: 38)
                    Image(systemName: "desktopcomputer")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.accent)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(open?.name ?? store.serverHost)
                        .font(Typo.headline)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    HStack(spacing: 6) {
                        StatusDot(color: health.tint, pulsing: health.isUp, size: 6)
                        Text(statusLine(health))
                            .font(Typo.caption)
                            .foregroundStyle(Palette.textSecondary)
                            .lineLimit(1)
                            .contentTransition(.numericText())
                    }
                }
                Spacer(minLength: 8)
                if registry.machines.count > 1 {
                    Text("\(registry.machines.count) machines")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textTertiary)
                }
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 12, weight: .bold))
                    .foregroundStyle(Palette.textTertiary)
            }
            .padding(12)
            .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.surface))
            .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.stroke))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel("Machine: \(open?.name ?? store.serverHost), \(health.label)")
        .accessibilityHint("Switch to another paired machine")
        .sheet(isPresented: $showList) { MachinePickerSheet() }
    }

    private func statusLine(_ h: MachineHealth) -> String {
        var parts = [h.label]
        if let ms = h.latencyMs, h.isUp { parts.append("\(ms) ms") }
        if let r = h.running, h.isUp { parts.append("\(r) running") }
        if store.activeMachine?.pinned(in: store.machines) == true { parts.append("pinned") }
        return parts.joined(separator: " · ")
    }
}

private extension Machine {
    @MainActor func pinned(in registry: MachineRegistry) -> Bool { registry.pinnedId == id }
}

/// Sheet listing every paired machine with health, latency and running count.
struct MachinePickerSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var showScanner = false
    @State private var showManual = false

    var body: some View {
        let registry = store.machines
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(registry.machines) { m in
                        MachineRow(machine: m, isOpen: m.url == store.serverURL && store.mode == .live) {
                            Task {
                                await store.open(m)
                                dismiss()
                            }
                        }
                    }
                    if registry.machines.isEmpty {
                        EmptyStateView(icon: "desktopcomputer", title: "No machines yet",
                                       message: "Scan the pairing code in Hollow on your Mac, NAS or server.")
                    }
                    HStack(spacing: 10) {
                        Button { showScanner = true } label: {
                            Label("Scan pairing code", systemImage: "qrcode.viewfinder")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true, fullWidth: true))
                        Button { showManual = true } label: {
                            Label("Enter address", systemImage: "keyboard")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: false, compact: true, fullWidth: true))
                    }
                    .padding(.top, 6)
                    Text(routingFootnote(registry))
                        .font(Typo.caption)
                        .foregroundStyle(Palette.textTertiary)
                        .padding(.top, 4)
                }
                .padding(18)
            }
            .background(Palette.base)
            .navigationTitle("Machines")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .primaryAction) {
                    NavigationLink { MachinesView() } label: { Label("Manage", systemImage: "slider.horizontal.3") }
                }
            }
            .task { await store.checkMachines() }
            .refreshable { await store.checkMachines() }
            .fullScreenCover(isPresented: $showScanner) { PairingScannerSheet() }
            .sheet(isPresented: $showManual) { AddMachineManualSheet() }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(Palette.base)
    }

    private func routingFootnote(_ r: MachineRegistry) -> String {
        if let p = r.machine(id: r.pinnedId) { return "Always opens \(p.name). Change this in Settings › Machines." }
        return "Automatic: if the open machine goes offline, Hollow opens the fastest one that's up. Each machine keeps its own saved copy and queue."
    }
}

struct MachineRow: View {
    @Environment(WorkspaceStore.self) private var store
    let machine: Machine
    let isOpen: Bool
    var action: () -> Void

    var body: some View {
        let h = store.machines.health[machine.id] ?? MachineHealth()
        let queued = Outbox.shared.activeCount(scope: machine.url)
        Button(action: action) {
            HStack(spacing: 12) {
                StatusDot(color: h.tint, pulsing: h.isUp && isOpen, size: 8)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(machine.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                        if store.machines.pinnedId == machine.id {
                            Image(systemName: "pin.fill").font(.system(size: 10)).foregroundStyle(Palette.accent)
                        }
                    }
                    Text(machine.host).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary).lineLimit(1)
                }
                Spacer(minLength: 8)
                VStack(alignment: .trailing, spacing: 3) {
                    Text(h.isUp ? "\(h.latencyMs ?? 0) ms" : h.label)
                        .font(Typo.monoSmall.weight(.semibold))
                        .foregroundStyle(h.tint)
                    HStack(spacing: 6) {
                        if let r = h.running, h.isUp { Text("\(r) running") }
                        if queued > 0 { Text("\(queued) queued").foregroundStyle(Palette.starting) }
                    }
                    .font(Typo.caption)
                    .foregroundStyle(Palette.textSecondary)
                }
                if isOpen {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(Palette.accent)
                }
            }
            .padding(14)
            .background(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous)
                .fill(isOpen ? Palette.raised : Palette.surface))
            .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous)
                .strokeBorder(isOpen ? Palette.accent.opacity(0.5) : Palette.stroke))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .sensoryFeedback(.selection, trigger: isOpen)
        .accessibilityLabel("\(machine.name), \(h.label)\(isOpen ? ", open" : "")")
    }
}

/// Typed address and token, for machines without a pairing code to scan.
struct AddMachineManualSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView { ConnectForm().padding(18) }
                .background(Palette.base)
                .navigationTitle("Add machine")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
        .onChange(of: store.serverURL) { dismiss() }
    }
}

// MARK: - Settings › Machines

struct MachinesView: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var showScanner = false
    @State private var showManual = false

    var body: some View {
        let registry = store.machines
        List {
            Section {
                ForEach(registry.machines) { m in
                    NavigationLink { MachineDetailView(machineId: m.id) } label: {
                        MachineListLine(machine: m, isOpen: m.url == store.serverURL && store.mode == .live)
                    }
                }
                Button { showScanner = true } label: { Label("Scan pairing code", systemImage: "qrcode.viewfinder") }
                Button { showManual = true } label: { Label("Add by address and token", systemImage: "keyboard") }
            } header: {
                Text("Paired machines")
            } footer: {
                Text("Adding a machine keeps the others paired. Each one has its own token in the Keychain, its own saved copy and its own queue.")
            }

            Section {
                Picker(selection: Binding(
                    get: { registry.pinnedId ?? "" },
                    set: { registry.pin($0.isEmpty ? nil : $0) }
                )) {
                    Text("Automatic").tag("")
                    ForEach(registry.machines) { m in Text("Always \(m.name)").tag(m.id) }
                } label: {
                    Label("Open on launch", systemImage: "arrow.triangle.branch")
                }
                Button {
                    Task { await store.checkMachines() }
                } label: {
                    HStack {
                        Label("Check all now", systemImage: "waveform.path.ecg")
                        Spacer()
                        if registry.isChecking { ProgressView() }
                    }
                }
                .disabled(registry.isChecking)
            } header: {
                Text("Routing")
            } footer: {
                Text("Automatic checks every machine about every 30 seconds while Hollow is open. If the open one goes offline, it switches to the fastest one that's up. A pinned machine always stays open.")
            }
        }
        .scrollContentBackground(.hidden)
        .background(HollowBackdrop())
        .navigationTitle("Machines")
        .task { await store.checkMachines() }
        .refreshable { await store.checkMachines() }
        .fullScreenCover(isPresented: $showScanner) { PairingScannerSheet() }
        .sheet(isPresented: $showManual) { AddMachineManualSheet() }
    }
}

private struct MachineListLine: View {
    @Environment(WorkspaceStore.self) private var store
    let machine: Machine
    let isOpen: Bool

    var body: some View {
        let h = store.machines.health[machine.id] ?? MachineHealth()
        HStack(spacing: 10) {
            StatusDot(color: h.tint, pulsing: false, size: 7)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(machine.name).font(Typo.body.weight(.medium)).lineLimit(1)
                    if isOpen { PillBadge(text: "Open", tint: Palette.accent) }
                    if machine.mailboxInfo != nil {
                        Image(systemName: "envelope.badge.shield.half.filled")
                            .font(.system(size: 11))
                            .foregroundStyle(Palette.textTertiary)
                            .accessibilityLabel("Mailbox on")
                    }
                }
                Text(h.isUp ? "\(h.latencyMs ?? 0) ms · \(h.running ?? 0) running" : h.label)
                    .font(Typo.caption).foregroundStyle(Palette.textSecondary)
            }
        }
        .padding(.vertical, 2)
    }
}

struct MachineDetailView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let machineId: String
    @State private var renaming = false
    @State private var newName = ""
    @State private var confirmRemove = false
    @State private var checking = false
    @State private var waking = false
    @State private var wakeResult: MailboxRelay.WakeResult?

    var body: some View {
        let registry = store.machines
        if let m = registry.machine(id: machineId) {
            let h = registry.health[m.id] ?? MachineHealth()
            let isOpen = m.url == store.serverURL && store.mode == .live
            List {
                Section {
                    LabeledContent("Status") {
                        HStack(spacing: 6) {
                            StatusDot(color: h.tint, pulsing: false, size: 6)
                            Text(h.label).foregroundStyle(h.tint)
                        }
                    }
                    if let ms = h.latencyMs { LabeledContent("Response time") { Text("\(ms) ms").font(Typo.mono) } }
                    if let r = h.running { LabeledContent("Running browsers") { Text("\(r)").font(Typo.mono) } }
                    if let at = h.checkedAt {
                        LabeledContent("Checked") { Text(at, style: .relative).foregroundStyle(Palette.textSecondary) }
                    }
                    if let msg = h.message, !h.isUp {
                        Text(msg).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                    }
                    LabeledContent("Address") { Text(m.url).font(Typo.monoSmall).lineLimit(1).truncationMode(.middle) }
                    LabeledContent("Node ID") { Text(m.id).font(Typo.monoSmall).foregroundStyle(Palette.textSecondary) }
                    LabeledContent("Queued here") { Text("\(Outbox.shared.activeCount(scope: m.url))").font(Typo.mono) }
                }

                Section {
                    if !isOpen {
                        Button {
                            Task { await store.open(m); dismiss() }
                        } label: { Label("Open this machine", systemImage: "arrow.right.circle") }
                    }
                    if !h.isUp, m.mailboxInfo?.canBeWoken == true {
                        Button {
                            waking = true
                            Task {
                                let r = await store.wakeMachine(m)
                                withAnimation(.snappy) { wakeResult = r }
                                waking = false
                            }
                        } label: {
                            HStack {
                                Label("Wake \(m.name)", systemImage: "power")
                                Spacer()
                                if waking { ProgressView() }
                            }
                        }
                        .disabled(waking)
                        .sensoryFeedback(.success, trigger: wakeResult?.ok == true)
                        if let r = wakeResult {
                            Label(r.message, systemImage: r.ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                .font(Typo.caption)
                                .foregroundStyle(r.ok ? Palette.live : Palette.starting)
                        }
                    }
                    Button {
                        checking = true
                        Task { await registry.check(m); checking = false }
                    } label: {
                        HStack {
                            Label("Re-check health", systemImage: "waveform.path.ecg")
                            Spacer()
                            if checking { ProgressView() }
                        }
                    }
                    Button { newName = m.name; renaming = true } label: { Label("Rename", systemImage: "pencil") }
                    Button {
                        registry.pin(registry.pinnedId == m.id ? nil : m.id)
                    } label: {
                        Label(registry.pinnedId == m.id ? "Unpin (back to automatic)" : "Always open this machine",
                              systemImage: registry.pinnedId == m.id ? "pin.slash" : "pin")
                    }
                }

                Section {
                    ForEach(Capability.allCases) { cap in
                        let on = m.has(cap)
                        HStack(spacing: 10) {
                            Image(systemName: cap.symbol)
                                .frame(width: 22)
                                .foregroundStyle(on ? Palette.accent : Palette.textTertiary)
                            Text(cap.label).foregroundStyle(on ? Palette.text : Palette.textTertiary)
                            Spacer()
                            Image(systemName: on ? "checkmark" : "minus")
                                .font(.system(size: 12, weight: .bold))
                                .foregroundStyle(on ? Palette.live : Palette.textTertiary)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityLabel("\(cap.label): \(on ? "allowed" : "not allowed")")
                    }
                    if !m.refused.isEmpty {
                        Button { registry.clearRefusals(m.id) } label: {
                            Label("Re-check permissions", systemImage: "arrow.counterclockwise")
                        }
                    }
                } header: {
                    Text("What this token can do")
                } footer: {
                    Text(scopeFootnote(m))
                }

                Section {
                    LabeledContent("Paired") { Text(m.pairedAt, style: .date).foregroundStyle(Palette.textSecondary) }
                    if let exp = m.expiresAt { LabeledContent("Pairing expires") { Text(exp).font(Typo.monoSmall) } }
                    if let cert = m.certSHA256 {
                        LabeledContent("Certificate") {
                            Text(String(cert.prefix(16)) + "…").font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
                        }
                    }
                } header: { Text("Pairing") } footer: {
                    if m.certSHA256 != nil {
                        Text("The certificate fingerprint is saved but not yet enforced on connections.")
                    }
                }

                MailboxSection(machine: m)

                Section {
                    Button(role: .destructive) { confirmRemove = true } label: {
                        Label("Remove machine", systemImage: "trash")
                    }
                } footer: {
                    Text("Removes its token, saved copy and queued actions from this iPhone. The machine itself isn't changed.")
                }
            }
            .scrollContentBackground(.hidden)
            .background(HollowBackdrop())
            .navigationTitle(m.name)
            .navigationBarTitleDisplayMode(.inline)
            .alert("Rename machine", isPresented: $renaming) {
                TextField("Name", text: $newName)
                Button("Cancel", role: .cancel) {}
                Button("Save") { store.renameMachine(m, to: newName) }
            }
            .confirmationDialog("Remove \(m.name)?", isPresented: $confirmRemove, titleVisibility: .visible) {
                Button("Remove machine", role: .destructive) {
                    Task { await store.forgetMachine(m); dismiss() }
                }
            } message: {
                Text("You'll need to pair it again to use it from this iPhone.")
            }
        } else {
            EmptyStateView(icon: "desktopcomputer", title: "Machine removed", message: "It's no longer paired with this iPhone.")
        }
    }

    private struct MailboxSection: View {
        let machine: Machine
        @State private var checking = false

        var body: some View {
            let relay = MailboxRelay.shared
            let s = relay.status[machine.id]
            Section {
                if let info = machine.mailboxInfo {
                    LabeledContent("Status") {
                        Text(s?.lastError == nil ? "On" : "Having trouble")
                            .foregroundStyle(s?.lastError == nil ? Palette.live : Palette.starting)
                    }
                    LabeledContent("Stored at") { Text(info.host).font(Typo.monoSmall) }
                    LabeledContent("This iPhone") { Text(info.device).font(Typo.monoSmall).foregroundStyle(Palette.textSecondary) }
                    LabeledContent("Always on") { Text(info.alwaysOn ? "Yes, can wake others" : "No").foregroundStyle(Palette.textSecondary) }
                    LabeledContent("Wake-on-LAN") { Text(info.canBeWoken ? "Address saved" : "Not included").foregroundStyle(Palette.textSecondary) }
                    if let at = s?.lastMailedAt {
                        LabeledContent("Last mailed") { Text(at, style: .relative).foregroundStyle(Palette.textSecondary) }
                    }
                    if let at = s?.lastReceiptAt {
                        LabeledContent("Last receipt") { Text(at, style: .relative).foregroundStyle(Palette.textSecondary) }
                    }
                    if let err = s?.lastError {
                        Text(err).font(Typo.caption).foregroundStyle(Palette.starting)
                    }
                    LabeledContent("Encryption check") {
                        Text(MailboxCrypto.selfTestPassed ? "Passed" : "Failed")
                            .foregroundStyle(MailboxCrypto.selfTestPassed ? Palette.live : Palette.failed)
                    }
                    Button {
                        checking = true
                        Task { await relay.refreshReceipts(machine); checking = false }
                    } label: {
                        HStack {
                            Label("Check receipts", systemImage: "tray.and.arrow.down")
                            Spacer()
                            if checking { ProgressView() }
                        }
                    }
                    .disabled(checking)
                } else {
                    LabeledContent("Status") { Text("Off").foregroundStyle(Palette.textSecondary) }
                }
            } header: {
                Text("Encrypted mailbox")
            } footer: {
                Text(machine.mailboxInfo == nil
                     ? "Off until this machine's pairing link includes a mailbox from Hollow Cloud. Everything else works without it; actions just wait on this iPhone."
                     : "When \(machine.name) can't be reached, waiting actions are encrypted on this iPhone with a mailbox-only key and left in Hollow Cloud. Hollow Cloud can't read them. Deletes and purges are never mailed without your confirmation.")
            }
        }
    }

    private func scopeFootnote(_ m: Machine) -> String {
        switch m.scopeSource {
        case .link: return "From the pairing link. Actions outside these are greyed out."
        case .companionDefault: return "What a Hollow Desktop pairing code allows. Deleting profiles and managing cookies or the vault need a token with more access."
        case .unknown:
            return m.refused.isEmpty
                ? "This token didn't say what it allows, so everything is shown. Anything the machine refuses is greyed out after the first try."
                : "Learned from refusals: \(m.refused.count) action type\(m.refused.count == 1 ? "" : "s") greyed out. Re-check to try them again."
        }
    }
}
