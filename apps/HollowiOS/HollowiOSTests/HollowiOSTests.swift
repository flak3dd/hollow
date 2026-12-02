import Foundation
import HollowKit
import WebKit
import XCTest
@testable import HollowiOS

@MainActor
final class HollowiOSTests: XCTestCase {
    func testDemoWorkspaceInitializesAndAutoFixesVeto() async {
        let store = HollowAppStore()
        store.switchToDemoMode()

        XCTAssertTrue(store.isDemoMode)
        XCTAssertEqual(store.profiles.count, 4)
        XCTAssertNotNil(store.pendingHumanGateTask)

        guard let vetoProfile = store.profiles.first(where: { $0.id == "prof-frankfurt-03" }) else {
            return XCTFail("Expected demo veto profile")
        }
        XCTAssertEqual(store.coherenceByProfile[vetoProfile.id]?.band, .veto)

        await store.autoFix(profile: vetoProfile)
        XCTAssertEqual(store.coherenceByProfile[vetoProfile.id]?.band, .ready)
        XCTAssertEqual(Int(store.coherenceByProfile[vetoProfile.id]?.score ?? 0), 89)
    }

    func testMobileProfilesCreateIsolatedDataStoreIdentifiers() {
        let store = HollowAppStore()
        let initialCount = store.mobileProfiles.count
        store.createMobileProfile(
            name: "Tokyo Isolated QA",
            regionCode: "JP",
            timezone: "Asia/Tokyo",
            homepage: "https://hollowbrowser.com",
            proxyKind: .socks5,
            proxyHost: "127.0.0.1",
            proxyPort: 1080,
            proxyUsername: "jpuser",
            proxyPassword: "secret",
            autoPurgeWaf: true
        )
        XCTAssertEqual(store.mobileProfiles.count, initialCount + 1)
        let created = store.mobileProfiles.first!
        XCTAssertEqual(created.name, "Tokyo Isolated QA")
        XCTAssertEqual(created.proxy?.kind, .socks5)
        XCTAssertEqual(created.proxy?.port, 1080)

        let ds = WKWebsiteDataStore(forIdentifier: created.id)
        XCTAssertEqual(ds.identifier, created.id)
    }

    func testLiveSteerAndCancelInDemoMode() async {
        let store = HollowAppStore()
        store.switchToDemoMode()
        guard let gateTask = store.pendingHumanGateTask else {
            return XCTFail("Expected pending human gate task")
        }
        let beforeSteps = gateTask.steps.count
        await store.steerTask(gateTask, message: "Capture tax_id before checkout")
        let updated = store.tasks.first(where: { $0.id == gateTask.id })
        XCTAssertEqual(updated?.steps.count, beforeSteps + 1)

        await store.cancelTask(gateTask)
        let cancelled = store.tasks.first(where: { $0.id == gateTask.id })
        XCTAssertEqual(cancelled?.state, "cancelled")
    }

    func testLocalVaultGeneratesLiveTOTP() {
        let store = HollowAppStore()
        store.addLocalVaultItem(
            alias: "unit_test_2fa",
            origin: "https://example.com",
            username: "tester",
            password: "pw",
            totpSecret: "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        )
        guard let item = store.localVaultItems.first(where: { $0.alias == "unit_test_2fa" }) else {
            return XCTFail("Missing vault item")
        }
        let code = store.totpCode(for: item, at: Date(timeIntervalSince1970: 59))
        XCTAssertEqual(code?.code, "287082")
        store.deleteLocalVaultItem(item)
    }
}
