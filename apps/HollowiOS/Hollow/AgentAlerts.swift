import Foundation
import UserNotifications

/// Local alerts raised from Hollow's own live updates: an agent needs your OK,
/// is close to its step limit, has finished, or today's spend is near your limit.
/// They fire while Hollow is open or for a short while after it leaves the screen.
final class AgentAlerts: NSObject, UNUserNotificationCenterDelegate {
    static let shared = AgentAlerts()
    static let enabledKey = "hollow.alerts.enabled"
    static let spendLimitKey = "hollow.spend.dailyLimitUsd"
    private static let spendAlertDayKey = "hollow.spend.alertedDay"

    private enum Category {
        static let approval = "HOLLOW_APPROVAL"
        static let stepLimit = "HOLLOW_STEP_LIMIT"
        static let finished = "HOLLOW_FINISHED"
    }

    private enum ActionId {
        static let approve = "APPROVE"
        static let skip = "SKIP"
        static let addSteps = "ADD_STEPS"
    }

    private var notified: Set<String> = []

    var isEnabled: Bool { UserDefaults.standard.object(forKey: Self.enabledKey) as? Bool ?? true }

    func install() {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        let approve = UNNotificationAction(identifier: ActionId.approve, title: "Approve",
                                           options: [.authenticationRequired],
                                           icon: UNNotificationActionIcon(systemImageName: "checkmark.circle"))
        let skip = UNNotificationAction(identifier: ActionId.skip, title: "Skip this step",
                                        options: [.authenticationRequired, .destructive],
                                        icon: UNNotificationActionIcon(systemImageName: "forward.end"))
        let more = UNNotificationAction(identifier: ActionId.addSteps, title: "+\(AgentCommands.extraSteps) steps",
                                        options: [.authenticationRequired],
                                        icon: UNNotificationActionIcon(systemImageName: "plus.circle"))
        center.setNotificationCategories([
            UNNotificationCategory(identifier: Category.approval, actions: [approve, skip], intentIdentifiers: []),
            UNNotificationCategory(identifier: Category.stepLimit, actions: [more], intentIdentifiers: []),
            UNNotificationCategory(identifier: Category.finished, actions: [], intentIdentifiers: []),
        ])
    }

    /// Asks once, the first time it matters (a task starts, or the Settings toggle).
    func requestPermissionIfNeeded() async -> Bool {
        let center = UNUserNotificationCenter.current()
        let settings = await center.notificationSettings()
        switch settings.authorizationStatus {
        case .notDetermined:
            return (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) ?? false
        case .denied: return false
        default: return true
        }
    }

    // MARK: Diffing

    func observe(old: [AgentTaskView], new: [AgentTaskView], profileName: (String) -> String) {
        // First load after launch or a reconnect: remember what is already there, alert on nothing.
        if old.isEmpty {
            for t in new {
                if t.state == "awaiting_human" { notified.insert(approvalKey(t)) }
                if nearLimit(t) { notified.insert(limitKey(t)) }
            }
            return
        }
        let before = Dictionary(old.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        for t in new {
            let prev = before[t.id]
            if t.state == "awaiting_human", prev?.state != "awaiting_human" {
                let key = approvalKey(t)
                if notified.insert(key).inserted, isEnabled {
                    let detail = t.pendingApproval?.label ?? t.humanGate?.reason ?? t.task
                    post(id: "approval.\(t.id)", title: "\(profileName(t.profileId)) needs your OK",
                         body: detail, category: Category.approval, taskId: t.id)
                }
            }
            if prev?.state == "awaiting_human", t.state != "awaiting_human" {
                UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: ["approval.\(t.id)"])
            }
            if nearLimit(t), !(prev.map(nearLimit) ?? false) {
                let key = limitKey(t)
                if notified.insert(key).inserted, isEnabled {
                    post(id: "limit.\(t.id)", title: "Close to the step limit",
                         body: "Step \(t.steps.count) of \(t.maxSteps) · \(t.task)",
                         category: Category.stepLimit, taskId: t.id)
                }
            }
            if let prev, prev.isLive, !t.isLive, t.state == "done" || t.state == "failed" {
                UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: ["limit.\(t.id)", "approval.\(t.id)"])
                if notified.insert("finished.\(t.id)").inserted, isEnabled {
                    let done = t.state == "done"
                    post(id: "finished.\(t.id)", title: done ? "Agent finished" : "Agent failed",
                         body: done ? (t.result ?? t.task) : (t.errorMessage ?? t.error ?? t.task),
                         category: Category.finished, taskId: t.id)
                }
            }
        }
    }

    /// Fires once a day when estimated spend reaches 80% of the limit set in Usage.
    func checkSpend(today: Double) {
        let limit = UserDefaults.standard.double(forKey: Self.spendLimitKey)
        guard isEnabled, limit > 0, today >= limit * 0.8 else { return }
        let day = Self.dayStamp()
        guard UserDefaults.standard.string(forKey: Self.spendAlertDayKey) != day else { return }
        UserDefaults.standard.set(day, forKey: Self.spendAlertDayKey)
        let spent = today.formatted(.currency(code: "USD"))
        let cap = limit.formatted(.currency(code: "USD"))
        post(id: "spend.\(day)", title: today >= limit ? "Daily spend limit reached" : "80% of today's spend limit",
             body: "Agents have used about \(spent) of your \(cap) limit today.", category: Category.finished, taskId: nil)
    }

    private static func dayStamp() -> String {
        let c = Calendar.current.dateComponents([.year, .month, .day], from: .now)
        return "\(c.year ?? 0)-\(c.month ?? 0)-\(c.day ?? 0)"
    }

    private func nearLimit(_ t: AgentTaskView) -> Bool {
        t.isLive && t.maxSteps > 0 && Double(t.steps.count) >= Double(t.maxSteps) * 0.8
    }

    private func approvalKey(_ t: AgentTaskView) -> String { "approval.\(t.id).\(t.steps.count)" }
    private func limitKey(_ t: AgentTaskView) -> String { "limit.\(t.id).\(t.maxSteps)" }

    private func post(id: String, title: String, body: String, category: String, taskId: String?) {
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        content.categoryIdentifier = category
        if let taskId {
            content.userInfo = ["taskId": taskId]
            content.threadIdentifier = taskId
        }
        let request = UNNotificationRequest(identifier: id, content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request)
    }

    // MARK: Delegate

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            didReceive response: UNNotificationResponse) async {
        let action = response.actionIdentifier
        let taskId = response.notification.request.content.userInfo["taskId"] as? String
        await Self.handle(action: action, taskId: taskId)
    }

    private static func handle(action: String, taskId: String?) async {
        switch action {
        case ActionId.approve: _ = try? await AgentCommands.perform(.approve, taskId: taskId)
        case ActionId.skip: _ = try? await AgentCommands.perform(.skip, taskId: taskId)
        case ActionId.addSteps: _ = try? await AgentCommands.perform(.addSteps, taskId: taskId)
        default:
            if let taskId { WorkspaceStore.current?.openTaskRequest = taskId }
        }
    }
}
