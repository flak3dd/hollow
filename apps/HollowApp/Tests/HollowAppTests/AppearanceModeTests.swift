import Foundation
import SwiftUI
import Testing

@testable import HollowApp

@Suite("Appearance mode")
struct AppearanceModeTests {
    private func scratchDefaults() -> (UserDefaults, String) {
        let name = "hollow-appearance-test-\(UUID().uuidString)"
        return (UserDefaults(suiteName: name)!, name)
    }

    @Test("a fresh install follows macOS")
    func freshInstallFollowsSystem() {
        let (defaults, name) = scratchDefaults()
        defer { defaults.removePersistentDomain(forName: name) }
        #expect(AppearanceMode.storedDefault(in: defaults) == "system")
        #expect(AppearanceMode.system.colorScheme == nil)
    }

    @Test("an explicit choice made with the old light switch is kept")
    func legacyChoiceIsKept() {
        let (defaults, name) = scratchDefaults()
        defer { defaults.removePersistentDomain(forName: name) }
        defaults.set(true, forKey: HollowPrefs.lightColorScheme)
        #expect(AppearanceMode.storedDefault(in: defaults) == "light")
        defaults.set(false, forKey: HollowPrefs.lightColorScheme)
        #expect(AppearanceMode.storedDefault(in: defaults) == "dark")
    }

    @Test("unknown stored values fall back to following macOS")
    func unknownFallsBack() {
        #expect(AppearanceMode.from("sepia") == .system)
        #expect(AppearanceMode.from("dark") == .dark)
        #expect(AppearanceMode.light.colorScheme == .light)
    }

    @Test("applySelection and resolvedColorScheme keep Preferences and legacy toggles in sync")
    func applySelectionAndResolution() {
        let (defaults, name) = scratchDefaults()
        defer { defaults.removePersistentDomain(forName: name) }

        #expect(
            AppearanceMode.resolvedColorScheme(
                appearanceModeRaw: AppearanceMode.system.rawValue,
                lightSchemePref: false,
                systemScheme: .light,
                defaults: defaults
            ) == .light
        )

        // Explicit light selection
        AppearanceMode.applySelection(.light, in: defaults)
        #expect(defaults.string(forKey: HollowPrefs.appearanceMode) == "light")
        #expect(defaults.bool(forKey: HollowPrefs.lightColorScheme) == true)
        #expect(
            AppearanceMode.resolvedColorScheme(
                appearanceModeRaw: "light",
                lightSchemePref: true,
                systemScheme: .dark,
                defaults: defaults
            ) == .light
        )

        // Explicit dark selection
        AppearanceMode.applySelection(.dark, in: defaults)
        #expect(defaults.string(forKey: HollowPrefs.appearanceMode) == "dark")
        #expect(defaults.bool(forKey: HollowPrefs.lightColorScheme) == false)
        #expect(
            AppearanceMode.resolvedColorScheme(
                appearanceModeRaw: "dark",
                lightSchemePref: false,
                systemScheme: .light,
                defaults: defaults
            ) == .dark
        )

        // System clears explicit override
        AppearanceMode.applySelection(.system, in: defaults)
        #expect(defaults.object(forKey: HollowPrefs.lightColorScheme) == nil)
        #expect(
            AppearanceMode.resolvedColorScheme(
                appearanceModeRaw: "system",
                lightSchemePref: false,
                systemScheme: .light,
                defaults: defaults
            ) == .light
        )
    }
}
