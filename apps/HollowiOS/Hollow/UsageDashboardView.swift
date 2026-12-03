import Charts
import SwiftUI

// MARK: - Usage maths

struct UsageDay: Identifiable, Hashable {
    let day: Date
    var cost: Double
    var tokens: Int
    var runs: Int
    var id: Date { day }
}

struct ProfileUsage: Identifiable, Hashable {
    let profileId: String
    var cost: Double
    var tokens: Int
    var runs: Int
    var id: String { profileId }
}

extension WorkspaceStore {
    /// Last `days` days, oldest first, from each task's server-estimated usage.
    func usageByDay(days: Int = 7) -> [UsageDay] {
        let cal = Calendar.current
        let today = cal.startOfDay(for: .now)
        var buckets: [Date: UsageDay] = [:]
        for offset in 0..<days {
            if let d = cal.date(byAdding: .day, value: -offset, to: today) {
                buckets[d] = UsageDay(day: d, cost: 0, tokens: 0, runs: 0)
            }
        }
        for t in tasks {
            guard let created = WorkspaceStore.date(t.createdAt) else { continue }
            let d = cal.startOfDay(for: created)
            guard var bucket = buckets[d] else { continue }
            bucket.cost += t.usage?.estimatedCostUsd ?? 0
            bucket.tokens += t.usage?.totalTokens ?? 0
            bucket.runs += 1
            buckets[d] = bucket
        }
        return buckets.values.sorted { $0.day < $1.day }
    }

    var spendToday: Double { usageByDay(days: 1).first?.cost ?? 0 }

    func usageByProfile(days: Int = 7) -> [ProfileUsage] {
        let start = Calendar.current.date(byAdding: .day, value: -(days - 1), to: Calendar.current.startOfDay(for: .now)) ?? .distantPast
        var map: [String: ProfileUsage] = [:]
        for t in tasks {
            guard let created = WorkspaceStore.date(t.createdAt), created >= start else { continue }
            var u = map[t.profileId] ?? ProfileUsage(profileId: t.profileId, cost: 0, tokens: 0, runs: 0)
            u.cost += t.usage?.estimatedCostUsd ?? 0
            u.tokens += t.usage?.totalTokens ?? 0
            u.runs += 1
            map[t.profileId] = u
        }
        return map.values.sorted { $0.cost == $1.cost ? $0.runs > $1.runs : $0.cost > $1.cost }
    }

    /// A step limit with headroom: the 90th percentile of steps in finished
    /// runs on this profile, plus 25%, rounded up to a preset. Needs 3 runs.
    func suggestedMaxSteps(profileId: String) -> (steps: Int, runs: Int)? {
        let counts = tasks
            .filter { $0.profileId == profileId && $0.state == "done" && !$0.steps.isEmpty }
            .map(\.steps.count)
            .sorted()
        guard counts.count >= 3 else { return nil }
        let index = min(counts.count - 1, Int((Double(counts.count - 1) * 0.9).rounded(.up)))
        let target = Int((Double(counts[index]) * 1.25).rounded(.up))
        let preset = [12, 24, 40, 75, 120, 200].first { $0 >= target } ?? 200
        return (preset, counts.count)
    }

    /// Finished runs over the past week so the sample's Usage screen and
    /// suggested limits have something to show.
    static func sampleHistory(profileIds: [String]) -> [AgentTaskView] {
        guard !profileIds.isEmpty else { return [] }
        let jobs: [(String, Int, Int, Double)] = [
            ("Summarise the top stories on Hacker News.", 1, 9, 0.041),
            ("Check restock status on the store page.", 1, 6, 0.022),
            ("Download last week's orders CSV.", 2, 14, 0.066),
            ("Verify exit IP and geo for this profile.", 2, 5, 0.017),
            ("Compare pricing tiers on example.com.", 3, 11, 0.052),
            ("Summarise the top stories on Hacker News.", 3, 10, 0.044),
            ("Check restock status on the store page.", 4, 7, 0.025),
            ("Run the checkout smoke test on staging.", 5, 18, 0.089),
            ("Summarise the top stories on Hacker News.", 5, 8, 0.038),
            ("Download last week's orders CSV.", 6, 13, 0.061),
        ]
        let f = ISO8601DateFormatter()
        return jobs.enumerated().map { i, job in
            let created = Date.now.addingTimeInterval(-Double(job.1) * 86_400 - Double(i) * 1_900)
            let steps = (0..<job.2).map { n in
                AgentStep(index: n, action: AgentAction(action: n == 0 ? "navigate" : "click"), outcome: "ok")
            }
            var t = AgentTaskView(id: "task_hist\(i)", profileId: profileIds[i % profileIds.count], state: "done",
                                  task: job.0, maxSteps: 24, steps: steps,
                                  result: "Finished.", createdAt: f.string(from: created),
                                  updatedAt: f.string(from: created.addingTimeInterval(240)))
            let tokens = job.2 * 1_630
            t.usage = TaskUsage(promptTokens: job.2 * 1_450, completionTokens: job.2 * 180, totalTokens: tokens, estimatedCostUsd: job.3)
            return t
        }
    }
}

// MARK: - Screen

struct UsageRoute: Hashable {}

struct UsageDashboardView: View {
    @Environment(WorkspaceStore.self) private var store
    @AppStorage(AgentAlerts.spendLimitKey) private var dailyLimit: Double = 0

    private let limitChoices: [Double] = [0, 1, 2, 5, 10, 25, 50]

    var body: some View {
        let days = store.usageByDay(days: 7)
        let today = days.last ?? UsageDay(day: .now, cost: 0, tokens: 0, runs: 0)
        let weekCost = days.reduce(0) { $0 + $1.cost }
        let weekTokens = days.reduce(0) { $0 + $1.tokens }

        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                SampleBanner()

                HStack(spacing: 12) {
                    MetricTile(label: "Today", value: money(today.cost), icon: "dollarsign.circle.fill", tint: Palette.accent)
                    MetricTile(label: "7 days", value: money(weekCost), icon: "calendar", tint: Palette.live)
                    MetricTile(label: "Tokens", value: compact(weekTokens), icon: "text.word.spacing", tint: Palette.starting)
                }

                if dailyLimit > 0 { limitCard(today: today.cost) }

                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(text: "Spend per day")
                    if weekCost == 0 {
                        Text("No spend reported yet. Your Hollow Mac estimates each task's cost from the model's token prices.")
                            .font(Typo.small).foregroundStyle(Palette.textSecondary)
                    }
                    Chart(days) { d in
                        BarMark(x: .value("Day", d.day, unit: .day), y: .value("Spend", d.cost))
                            .foregroundStyle(Calendar.current.isDateInToday(d.day) ? Palette.accent : Palette.accent.opacity(0.45))
                            .cornerRadius(4)
                        if dailyLimit > 0 {
                            RuleMark(y: .value("Limit", dailyLimit))
                                .foregroundStyle(Palette.starting.opacity(0.7))
                                .lineStyle(StrokeStyle(lineWidth: 1, dash: [4, 4]))
                        }
                    }
                    .chartXAxis {
                        AxisMarks(values: .stride(by: .day)) { _ in
                            AxisValueLabel(format: .dateTime.weekday(.narrow))
                        }
                    }
                    .chartYAxis {
                        AxisMarks(position: .leading) { value in
                            AxisGridLine().foregroundStyle(Palette.stroke)
                            AxisValueLabel { if let v = value.as(Double.self) { Text(money(v)) } }
                        }
                    }
                    .frame(height: 180)
                    .accessibilityLabel("Spend over the last seven days, \(money(weekCost)) in total")
                }
                .card()

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "By profile · 7 days")
                    let rows = store.usageByProfile(days: 7)
                    if rows.isEmpty {
                        Text("No runs this week.").font(Typo.small).foregroundStyle(Palette.textTertiary)
                    }
                    ForEach(rows) { row in
                        let p = store.profile(row.profileId)
                        HStack(spacing: 10) {
                            ProfileLamp(name: p?.name ?? "?", color: p?.color ?? "#7496FF", size: 24)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(p?.name ?? "Removed profile").font(Typo.small.weight(.semibold)).foregroundStyle(Palette.text)
                                Text("\(row.runs) run\(row.runs == 1 ? "" : "s") · \(compact(row.tokens)) tokens")
                                    .font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                            }
                            Spacer()
                            Text(money(row.cost)).font(Typo.mono.weight(.semibold)).foregroundStyle(Palette.text)
                        }
                        .frame(minHeight: 44)
                    }
                }
                .card()

                if let budget = store.cognitiveOverview?.initiativeBudget {
                    VStack(alignment: .leading, spacing: 10) {
                        SectionLabel(text: "Proactive actions today", trailing: "\(budget.actionsUsed)/\(budget.dailyCap)")
                        ProgressView(value: Double(budget.actionsUsed), total: Double(max(budget.dailyCap, 1)))
                            .tint(budget.actionsUsed >= budget.dailyCap ? Palette.failed : Palette.live)
                        Text("Watchers and standing goals stop starting new work once this daily cap is used.")
                            .font(Typo.caption).foregroundStyle(Palette.textSecondary)
                    }
                    .card()
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Daily spend alert")
                    Picker("Alert me at", selection: $dailyLimit) {
                        ForEach(limitChoices, id: \.self) { v in
                            Text(v == 0 ? "Off" : money(v)).tag(v)
                        }
                    }
                    .pickerStyle(.menu)
                    .frame(minHeight: 44)
                    Text(dailyLimit > 0
                         ? "Hollow alerts you once a day when agents reach 80% of \(money(dailyLimit)). It does not stop agents."
                         : "Pick an amount to get an alert when today's estimated spend gets close to it.")
                        .font(Typo.caption).foregroundStyle(Palette.textSecondary)
                }
                .card()
            }
            .padding(.horizontal, 18)
            .padding(.bottom, 28)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
        }
        .background(HollowBackdrop())
        .navigationTitle("Usage & cost")
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: dailyLimit) { _, _ in AgentAlerts.shared.checkSpend(today: store.spendToday) }
    }

    private func limitCard(today: Double) -> some View {
        let ratio = min(today / max(dailyLimit, 0.0001), 1)
        let tint = ratio >= 1 ? Palette.failed : (ratio >= 0.8 ? Palette.starting : Palette.live)
        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Today vs your limit").font(Typo.small.weight(.semibold)).foregroundStyle(Palette.text)
                Spacer()
                Text("\(money(today)) / \(money(dailyLimit))").font(Typo.monoSmall).foregroundStyle(tint)
            }
            ProgressView(value: ratio).tint(tint)
        }
        .card(padding: 14)
    }

    private func money(_ v: Double) -> String {
        v.formatted(.currency(code: "USD").precision(.fractionLength(v > 0 && v < 1 ? 3 : 2)))
    }

    private func compact(_ n: Int) -> String {
        n.formatted(.number.notation(.compactName))
    }
}

/// Small entry row on the Agents tab.
struct UsageSummaryRow: View {
    @Environment(WorkspaceStore.self) private var store

    var body: some View {
        let days = store.usageByDay(days: 7)
        let today = days.last?.cost ?? 0
        let week = days.reduce(0) { $0 + $1.cost }
        HStack(spacing: 10) {
            Image(systemName: "chart.bar.fill")
                .foregroundStyle(Palette.accent)
            Text("Usage & cost").font(Typo.small.weight(.semibold)).foregroundStyle(Palette.text)
            Spacer()
            Text("Today \(today.formatted(.currency(code: "USD"))) · 7d \(week.formatted(.currency(code: "USD")))")
                .font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
                .lineLimit(1).minimumScaleFactor(0.8)
            Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.textTertiary)
        }
        .frame(minHeight: 44)
        .padding(.horizontal, 14)
        .padding(.vertical, 4)
        .background(Palette.raised, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
        .contentShape(Rectangle())
    }
}
