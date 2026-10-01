//
//  AgentPromptHistoryTests.swift
//  HollowAppTests
//

import Foundation
import Testing
@testable import HollowApp

@Suite("Agent prompt history")
struct AgentPromptHistoryTests {
    @Test("skips blank and whitespace-only prompts")
    func skipsBlank() {
        let existing = ["keep"]
        #expect(AgentPromptHistoryLogic.recording("   ", into: existing) == existing)
        #expect(AgentPromptHistoryLogic.recording("", into: existing) == existing)
    }

    @Test("dedupes consecutive and moves prior matches to front")
    func dedupeAndMoveToFront() {
        let once = AgentPromptHistoryLogic.recording("open hn", into: [])
        #expect(once == ["open hn"])
        let twice = AgentPromptHistoryLogic.recording("open hn", into: once)
        #expect(twice == ["open hn"])
        let other = AgentPromptHistoryLogic.recording("summarize", into: twice)
        #expect(other == ["summarize", "open hn"])
        let again = AgentPromptHistoryLogic.recording("open hn", into: other)
        #expect(again == ["open hn", "summarize"])
    }

    @Test("trims before insert and caps length")
    func trimAndCap() {
        var list: [String] = []
        for i in 0..<50 {
            list = AgentPromptHistoryLogic.recording("  task \(i)  ", into: list, maxEntries: 40)
        }
        #expect(list.count == 40)
        #expect(list.first == "task 49")
        #expect(list.last == "task 10")
    }
}
