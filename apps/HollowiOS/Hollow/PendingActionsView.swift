import SwiftUI

/// Everything waiting to reach the Mac: what it is, where it's going, its
/// status, and retry / cancel / confirm controls.
struct PendingActionsView: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var sending = false
    @State private var confirmTarget: OutboxAction?

    private var items: [OutboxAction] {
        Outbox.shared.all(scope: store.queueScope).sorted { $0.createdAt > $1.createdAt }
    }

    var body: some View {
        ZStack {
            HollowBackdrop()
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    statusCard
                    if items.isEmpty {
                        EmptyStateView(icon: "tray", title: "Nothing waiting",
                                       message: "When your Mac can't be reached, actions you take wait here and are sent, in order, as soon as it's back.")
                            .card(padding: 0)
                    } else {
                        SectionLabel(text: "Queue", trailing: "\(store.pendingCount) waiting")
                        VStack(spacing: 10) {
                            ForEach(items) { row($0) }
                        }
                    }
                    Text("Each action carries its own ID, so sending it again never runs it twice once your server supports Idempotency-Key. Deletes and cookie purges never run without your confirmation.")
                        .font(Typo.caption)
                        .foregroundStyle(Palette.textTertiary)
                }
                .padding(16)
                .animation(.snappy, value: items)
            }
        }
        .navigationTitle("Pending actions")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if items.contains(where: { $0.state == .done || $0.state == .failed }) {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Clear sent") { Outbox.shared.clearFinished(scope: store.queueScope) }
                }
            }
        }
        .confirmationDialog(confirmTarget?.label ?? "", isPresented: Binding(get: { confirmTarget != nil }, set: { if !$0 { confirmTarget = nil } }), titleVisibility: .visible) {
            Button(confirmTarget?.kind == .deleteProfile ? "Delete when the Mac is back" : "Purge when the Mac is back", role: .destructive) {
                if let a = confirmTarget { Outbox.shared.confirm(a.id); sendNow() }
            }
            Button("Discard", role: .cancel) {
                if let a = confirmTarget { Outbox.shared.cancel(a.id) }
            }
        } message: {
            Text("This can't be undone. It runs once, the next time \(store.serverHost) answers.")
        }
    }

    private var statusCard: some View {
        let offline = store.connection.needsRetry
        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Image(systemName: offline ? "wifi.slash" : "checkmark.icloud.fill")
                    .font(.title3)
                    .foregroundStyle(offline ? Palette.starting : Palette.live)
                VStack(alignment: .leading, spacing: 2) {
                    Text(offline ? "\(store.serverHost) is unreachable" : "Connected to \(store.serverHost)")
                        .font(Typo.headline)
                        .foregroundStyle(Palette.text)
                    Text(syncLine)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textSecondary)
                }
                Spacer(minLength: 0)
            }
            if let line = mailboxLine {
                Label(line, systemImage: "envelope.badge.shield.half.filled")
                    .font(Typo.caption)
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Button {
                sendNow()
            } label: {
                Label(sending ? "Trying…" : (store.pendingCount > 0 ? "Send now" : "Check connection"),
                      systemImage: "arrow.up.circle.fill")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true, fullWidth: true))
            .disabled(sending)
        }
        .card()
    }

    private var mailboxLine: String? {
        guard let m = store.activeMachine else { return nil }
        guard m.mailboxInfo != nil else {
            return store.connection.needsRetry ? "No mailbox for this machine, so actions wait on this iPhone until it's back." : nil
        }
        if let err = MailboxRelay.shared.status[m.id]?.lastError { return "Mailbox: \(err)" }
        return "Mailbox on: while \(m.name) is unreachable, waiting actions are encrypted into Hollow Cloud and run when it checks in."
    }

    private var syncLine: String {
        guard let last = store.lastRefresh else { return "Never synced on this iPhone" }
        return "Last synced \(last.formatted(.relative(presentation: .named)))"
    }

    private func sendNow() {
        sending = true
        Task {
            await store.refresh()
            if store.connection.needsRetry, let m = store.activeMachine, m.mailboxInfo != nil {
                await store.mailWaiting(for: m)
            }
            sending = false
        }
    }

    private func tint(_ s: OutboxAction.State) -> Color {
        switch s {
        case .queued: Palette.starting
        case .inFlight: Palette.accent
        case .done: Palette.live
        case .failed, .blocked: Palette.failed
        case .needsConfirmation: Palette.failed
        case .mailed: Palette.accent
        }
    }

    @ViewBuilder
    private func row(_ a: OutboxAction) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: a.kind.symbol)
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(tint(a.state))
                    .frame(width: 34, height: 34)
                    .background(tint(a.state).opacity(0.14), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                VStack(alignment: .leading, spacing: 3) {
                    Text(a.label)
                        .font(Typo.body.weight(.semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(2)
                    Text("\(a.method) \(a.path)")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Text("To \(a.host) · \(a.createdAt.formatted(.relative(presentation: .named)))\(a.attempts > 0 ? " · \(a.attempts) tr\(a.attempts == 1 ? "y" : "ies")" : "")")
                        .font(Typo.caption)
                        .foregroundStyle(Palette.textSecondary)
                }
                Spacer(minLength: 0)
                PillBadge(text: a.state.label, tint: tint(a.state))
            }
            if let err = a.lastError, a.state != .done {
                Text(err)
                    .font(Typo.caption)
                    .foregroundStyle(a.needsAttention ? Palette.failed : Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            actions(a)
        }
        .card(padding: 14)
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private func actions(_ a: OutboxAction) -> some View {
        switch a.state {
        case .needsConfirmation:
            HStack(spacing: 8) {
                Button("Confirm…") { confirmTarget = a }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, filled: true, compact: true))
                Button("Discard") { withAnimation(.snappy) { Outbox.shared.cancel(a.id) } }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
            }
        case .failed, .blocked:
            HStack(spacing: 8) {
                Button("Retry") { Outbox.shared.retry(a.id); sendNow() }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                Button("Remove") { withAnimation(.snappy) { Outbox.shared.cancel(a.id) } }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
            }
        case .queued:
            Button("Cancel") { withAnimation(.snappy) { Outbox.shared.cancel(a.id) } }
                .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
        case .mailed:
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "envelope.badge.shield.half.filled")
                    .foregroundStyle(Palette.accent)
                Text("Encrypted in Hollow Cloud as #\(a.mailSeq ?? 0)\(a.mailedAt.map { ", \($0.formatted(.relative(presentation: .named)))" } ?? ""). It runs when \(a.host) checks its mailbox, and clears here when its receipt arrives.")
                    .font(Typo.caption)
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .accessibilityElement(children: .combine)
        case .inFlight, .done:
            EmptyView()
        }
    }
}
