import SwiftUI

/// Coherence & hygiene audit for one profile, with automatic fixes.
struct ChecksPane: View {
    @Environment(WorkspaceStore.self) private var store
    let profileId: String
    var onFixed: ((Profile) -> Void)? = nil

    @State private var report: CoherenceReport?
    @State private var loading = false
    @State private var fixing = false
    @State private var purging = false
    @State private var error: String?
    @State private var notice: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            if let error { ErrorBanner(message: error) { self.error = nil } }
            if let notice {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.seal.fill").foregroundStyle(Palette.live)
                    Text(notice).font(Typo.small).foregroundStyle(Palette.text)
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.live.opacity(0.10), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                .transition(.opacity)
            }

            if let report {
                scoreCard(report)
                if let cleanip = report.cleanip {
                    cleanIpCard(cleanip)
                }
                gates(report)
                findings(report)
            } else if loading {
                VStack(spacing: 12) {
                    ProgressView()
                    Text("Auditing network, hardware and storage…").font(Typo.small).foregroundStyle(Palette.textSecondary)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 40)
                .card()
            } else {
                VStack(spacing: 14) {
                    EmptyStateView(icon: "checklist", title: "Check a profile before you launch it",
                                   message: "The audit compares IP, timezone, language, hardware and storage, and flags what doesn't add up.")
                    Button { Task { await load() } } label: { Label("Run checks", systemImage: "waveform.path.ecg") }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .padding(.bottom, 18)
                }
                .card(padding: 0)
            }

            PhoneChecksSection(profileId: profileId)

            VStack(alignment: .leading, spacing: 8) {
                SectionLabel(text: "Cookies")
                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Purge WAF tokens").font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                        Text("Clears cf_clearance, _abck, datadome and friends. Logins stay.")
                            .font(Typo.caption).foregroundStyle(Palette.textTertiary)
                    }
                    Spacer()
                    Button { purge() } label: {
                        if purging { ProgressView().controlSize(.small) } else { Text("Purge") }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.starting, compact: true))
                    .disabled(purging || !store.can(.purgeWaf))
                    .opacity(store.can(.purgeWaf) ? 1 : 0.45)
                }
                .card(padding: 14)
                ScopeLockNote(kind: .purgeWaf)
            }
        }
        .animation(.snappy, value: report)
        .animation(.snappy, value: notice)
    }

    private func bandColor(_ band: String) -> Color {
        switch band {
        case "ready": Palette.live
        case "veto": Palette.failed
        default: Palette.starting
        }
    }

    private func scoreCard(_ r: CoherenceReport) -> some View {
        let tint = bandColor(r.band)
        return HStack(spacing: 18) {
            ZStack {
                Circle().stroke(Palette.elevated, lineWidth: 9)
                Circle()
                    .trim(from: 0, to: max(0.02, min(1, r.scoreUnit)))
                    .stroke(tint, style: StrokeStyle(lineWidth: 9, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .shadow(color: tint.opacity(0.5), radius: 6)
                VStack(spacing: 0) {
                    Text("\(r.scorePercent)")
                        .font(.system(size: 28, weight: .bold, design: .rounded))
                        .foregroundStyle(Palette.text)
                        .contentTransition(.numericText())
                    Text("SCORE").font(.system(size: 8, weight: .bold, design: .monospaced)).tracking(1).foregroundStyle(Palette.textTertiary)
                }
            }
            .frame(width: 96, height: 96)

            VStack(alignment: .leading, spacing: 8) {
                PillBadge(text: r.bandLabel.uppercased(), tint: tint, filled: true)
                Text(r.shortReport.isEmpty ? "Audit complete." : r.shortReport)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 8) {
                    Button { Task { await load() } } label: {
                        if loading { ProgressView().controlSize(.small) } else { Label("Re-run", systemImage: "arrow.clockwise") }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
                    if r.autoFixableCount > 0 {
                        Button { fix() } label: {
                            if fixing { ProgressView().controlSize(.small) } else { Label("Fix \(r.autoFixableCount)", systemImage: "wand.and.stars") }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        .disabled(!store.can(.fixCoherence))
                        .opacity(store.can(.fixCoherence) ? 1 : 0.45)
                    }
                }
                .disabled(loading || fixing)
                if r.autoFixableCount > 0 { ScopeLockNote(kind: .fixCoherence) }
            }
            Spacer(minLength: 0)
        }
        .card()
    }

    private func cleanIpCard(_ assessment: CleanIpAssessment) -> some View {
        let tint: Color = switch assessment.status {
        case "pass": Palette.live
        case "warn": Palette.starting
        case "fail": Palette.failed
        default: Palette.textTertiary
        }
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Text("cleanip.io").font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                PillBadge(text: assessment.statusLabel.uppercased(), tint: tint)
                Spacer(minLength: 4)
                if let score = assessment.score {
                    Text("\(score)/100").font(Typo.monoSmall).foregroundStyle(Palette.text)
                }
                if let grade = assessment.grade {
                    Text(grade).font(Typo.monoSmall.weight(.semibold)).foregroundStyle(tint)
                }
            }
            Text(assessment.summary).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            if let flags = assessment.flagsSummary, !flags.isEmpty {
                Text(flags).font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let url = assessment.safeReportURL {
                Link(destination: url) {
                    Text(assessment.linkTitle).font(Typo.caption.weight(.medium))
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .card()
    }

    private func gates(_ r: CoherenceReport) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Gates", trailing: "\(r.gates.filter { $0.status == "pass" }.count)/\(r.gates.count) pass")
            VStack(spacing: 0) {
                ForEach(r.gates) { g in
                    let tint = g.status == "pass" ? Palette.live : (g.status == "veto" ? Palette.failed : Palette.starting)
                    HStack(alignment: .top, spacing: 12) {
                        Image(systemName: g.status == "pass" ? "checkmark.circle.fill" : (g.status == "veto" ? "xmark.octagon.fill" : "exclamationmark.triangle.fill"))
                            .foregroundStyle(tint)
                            .font(.body)
                        VStack(alignment: .leading, spacing: 3) {
                            HStack {
                                Text(g.name).font(Typo.body.weight(.medium)).foregroundStyle(Palette.text)
                                Spacer()
                                Text(String(format: "×%.2f", g.multiplier)).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                            }
                            Text(g.summary).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                            if let remedy = g.remedy, g.status != "pass" {
                                Text(remedy).font(Typo.caption).foregroundStyle(tint)
                            }
                        }
                    }
                    .padding(14)
                    if g.id != r.gates.last?.id { Divider().overlay(Palette.stroke).padding(.leading, 44) }
                }
            }
            .card(padding: 0)
        }
    }

    @ViewBuilder
    private func findings(_ r: CoherenceReport) -> some View {
        if !r.auditFindings.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                SectionLabel(text: "Findings", trailing: "\(r.autoFixableCount) auto-fixable")
                VStack(spacing: 0) {
                    ForEach(r.auditFindings) { f in
                        HStack(alignment: .top, spacing: 12) {
                            let sevTint: Color = (f.severity == "fatal" || f.severity == "high")
                                ? Palette.failed
                                : ((f.severity == "warning" || f.severity == "medium") ? Palette.starting : Palette.textTertiary)
                            PillBadge(text: f.severity.uppercased(), tint: sevTint)
                            VStack(alignment: .leading, spacing: 3) {
                                Text(f.title).font(Typo.body.weight(.medium)).foregroundStyle(Palette.text)
                                Text(f.detail).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                                if f.autoFixable {
                                    Label("Auto-fixable", systemImage: "wand.and.stars").font(Typo.caption).foregroundStyle(Palette.accent)
                                }
                            }
                            Spacer(minLength: 0)
                        }
                        .padding(14)
                        if f.id != r.auditFindings.last?.id { Divider().overlay(Palette.stroke).padding(.leading, 14) }
                    }
                }
                .card(padding: 0)
            }
        }
    }

    private func load() async {
        loading = true
        error = nil
        do { report = try await store.coherence(profileId: profileId) } catch { self.error = message(error) }
        loading = false
    }

    private func fix() {
        fixing = true
        Task {
            do {
                let result = try await store.fixCoherence(profileId: profileId)
                report = result.report
                if let fixedProfile = result.profile ?? store.profile(profileId) {
                    onFixed?(fixedProfile)
                }
                let beforePct = CoherenceReport.normalizePercent(result.beforeScore)
                let afterPct = CoherenceReport.normalizePercent(result.afterScore)
                notice = "Applied \(result.appliedFixes.count) fix\(result.appliedFixes.count == 1 ? "" : "es"): score \(beforePct) → \(afterPct)."
                UINotificationFeedbackGenerator().notificationOccurred(.success)
            } catch let queued as ActionQueuedError {
                notice = queued.message
            } catch { self.error = message(error) }
            fixing = false
        }
    }

    private func purge() {
        purging = true
        Task {
            do {
                let r = try await store.purgeWaf(profileId: profileId)
                notice = "Purged \(r.purged.count) WAF token\(r.purged.count == 1 ? "" : "s"), kept \(r.preservedCookieCount) other cookies."
                UINotificationFeedbackGenerator().notificationOccurred(.success)
            } catch let queued as ActionQueuedError {
                notice = queued.message
            } catch { self.error = message(error) }
            purging = false
        }
    }

    private func message(_ error: Error) -> String {
        (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
    }
}
