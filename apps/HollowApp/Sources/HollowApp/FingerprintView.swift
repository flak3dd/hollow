//
//  FingerprintView.swift
//  Hollow
//
//  What a running profile's browser gives away about itself.
//
//  This reports, and it never says "looks fine" unless a browser was actually
//  inspected. The three states — checked and clean, checked and dirty, not
//  checked — are rendered as three different things, because a green badge on a
//  profile that was never probed is the most confidently wrong thing this app
//  could put on screen.
//

import SwiftUI

struct FingerprintView: View {
    let profileId: String
    let isRunning: Bool
    let isChecking: Bool
    let report: FingerprintReport?
    let onCheck: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Fingerprint",
                trailing: report.map { "\($0.fatalCount) fatal · \($0.warningCount) warning" }
            )

            Card {
                VStack(alignment: .leading, spacing: 12) {
                    header

                    if isChecking {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text("Probing the browser…")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                    } else if let report {
                        if report.isCoherent {
                            clean
                        } else {
                            findings(report)
                        }
                    } else {
                        neverChecked
                    }
                }
            }
        }
    }

    // MARK: - Header

    private var header: some View {
        HStack(spacing: 8) {
            Text("Consistency check")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Spacer(minLength: 4)
            Button(action: onCheck) {
                Label(isChecking ? "Checking" : "Check", systemImage: "checkmark.shield")
            }
            .buttonStyle(SlabButtonStyle(tint: isRunning ? Palette.accent : Palette.textDim, filled: isRunning))
            .disabled(isChecking || !isRunning)
        }
    }

    /// The three-line explanation of what the check is and is not.
    ///
    /// Shown before the first run so the user knows what they are about to
    /// trigger: a probe that evaluates script in the running page, on this
    /// profile's own browser, reporting only. It never sends anything anywhere.
    private var neverChecked: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Not checked yet.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            Text(
                "Runs a read-only probe in this profile's own browser and reports which of its "
                    + "signals contradict each other. Nothing is sent anywhere, and nothing is changed."
            )
            .font(Typo.small)
            .foregroundStyle(Palette.textFaint)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var clean: some View {
        HStack(spacing: 8) {
            Image(systemName: "checkmark.seal.fill")
                .foregroundStyle(Palette.live)
            Text("Nothing inconsistent found.")
                .font(Typo.body)
                .foregroundStyle(Palette.text)
        }
    }

    // MARK: - Findings

    private func findings(_ report: FingerprintReport) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if !report.verified {
                Label("The probe did not complete, so this is not a clean result.", systemImage: "exclamationmark.triangle.fill")
                    .font(Typo.small)
                    .foregroundStyle(Palette.starting)
            }
            ForEach(report.findings) { finding in
                findingRow(finding)
            }
        }
    }

    private func findingRow(_ finding: Finding) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 7) {
                badge(finding.severity)
                Text(finding.summary)
                    .font(Typo.body)
                    .foregroundStyle(Palette.text)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }

            // Observed against expected is the whole of the finding. A
            // difference the user cannot see is a difference they cannot fix.
            if let observed = finding.observed, let expected = finding.expected {
                pair("Says", observed)
                pair("Should", expected)
            } else if let observed = finding.observed {
                pair("Says", observed)
            }

            if let remedy = finding.remedy {
                Text(remedy)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 2)
            }
        }
        .padding(.vertical, 2)
    }

    private func pair(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 6) {
            Text(label)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 46, alignment: .leading)
            Text(value)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func badge(_ severity: Severity) -> some View {
        Text(severity.label.uppercased())
            .font(Typo.monoSmall)
            .tracking(0.6)
            .foregroundStyle(tint(for: severity))
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .background(tint(for: severity).opacity(0.14), in: RoundedRectangle(cornerRadius: 4))
    }

    private func tint(for severity: Severity) -> Color {
        switch severity {
        case .fatal: Palette.failed
        case .warning: Palette.starting
        case .info: Palette.textDim
        }
    }
}
