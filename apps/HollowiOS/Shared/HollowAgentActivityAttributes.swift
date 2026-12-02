//
//  HollowAgentActivityAttributes.swift
//  HollowiOS & HollowLiveActivity
//
//  Shared ActivityKit contract powering Dynamic Island and Lock Screen live
//  updates for running agents and Face ID `human_gate` approvals.
//

import ActivityKit
import Foundation

public struct HollowAgentActivityAttributes: ActivityAttributes, Sendable {
    public struct ContentState: Codable, Hashable, Sendable {
        public var status: String          // "running" | "awaiting_human" | "done" | "failed"
        public var stepCount: Int
        public var currentAction: String
        public var gateReason: String?
        public var progress: Double        // 0.0 ... 1.0

        public init(
            status: String,
            stepCount: Int,
            currentAction: String,
            gateReason: String? = nil,
            progress: Double = 0.5
        ) {
            self.status = status
            self.stepCount = stepCount
            self.currentAction = currentAction
            self.gateReason = gateReason
            self.progress = progress
        }

        public var isHumanGate: Bool { status == "awaiting_human" }
    }

    public var taskId: String
    public var profileName: String
    public var taskSummary: String

    public init(taskId: String, profileName: String, taskSummary: String) {
        self.taskId = taskId
        self.profileName = profileName
        self.taskSummary = taskSummary
    }
}
