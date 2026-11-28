//
//  ThemedEngineInstallerTests.swift
//  HollowAppTests
//

import Foundation
import Testing

@testable import HollowApp

@Suite("Themed engine installer")
struct ThemedEngineInstallerTests {
    @Test("Reads comments and whitespace in engines/current identically to hollow-api")
    func parsesPinnedVersionAndVerifiesDirectory() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent("hollow-engine-test-\(UUID().uuidString)", isDirectory: true)
        defer { try? fm.removeItem(at: root) }

        #expect(ThemedEngineInstaller.pinnedVersion(in: root) == nil)

        let enginesDir = root.appendingPathComponent("engines", isDirectory: true)
        try fm.createDirectory(at: enginesDir, withIntermediateDirectories: true)
        try "# Pinned for themed launch\n\n  146.0.7680.31  \n".write(
            to: enginesDir.appendingPathComponent("current"),
            atomically: true,
            encoding: .utf8
        )

        // Pin without matching version directory returns nil so stale pins are caught.
        #expect(ThemedEngineInstaller.pinnedVersion(in: root) == nil)

        try fm.createDirectory(
            at: enginesDir.appendingPathComponent("146.0.7680.31", isDirectory: true),
            withIntermediateDirectories: true
        )
        #expect(ThemedEngineInstaller.pinnedVersion(in: root) == "146.0.7680.31")
    }

    @Test("Clones a mock Chrome for Testing bundle and writes engines/current atomically")
    func clonesLocalBundleAndPinsVersion() throws {
        let fm = FileManager.default
        let work = fm.temporaryDirectory.appendingPathComponent("hollow-cft-mock-\(UUID().uuidString)", isDirectory: true)
        defer { try? fm.removeItem(at: work) }

        let fakeApp = work.appendingPathComponent("Google Chrome for Testing.app", isDirectory: true)
        let macosDir = fakeApp.appendingPathComponent("Contents/MacOS", isDirectory: true)
        try fm.createDirectory(at: macosDir, withIntermediateDirectories: true)

        let binary = macosDir.appendingPathComponent("Google Chrome for Testing")
        try "#!/bin/sh\nexit 0\n".write(to: binary, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: binary.path)

        let plist: NSDictionary = ["CFBundleShortVersionString": "146.0.7680.31"]
        plist.write(to: fakeApp.appendingPathComponent("Contents/Info.plist"), atomically: true)

        let detected = ThemedEngineInstaller.localChromeForTestingBundle(searchCandidates: [fakeApp])
        #expect(detected?.version == "146.0.7680.31")

        let dataRoot = work.appendingPathComponent("data", isDirectory: true)
        let installedVersion = try ThemedEngineInstaller.installBundle(fakeApp, version: "146.0.7680.31", into: dataRoot)
        #expect(installedVersion == "146.0.7680.31")
        #expect(ThemedEngineInstaller.pinnedVersion(in: dataRoot) == "146.0.7680.31")

        let installedBin = dataRoot
            .appendingPathComponent("engines/146.0.7680.31/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing")
        #expect(fm.isExecutableFile(atPath: installedBin.path))
    }
}
