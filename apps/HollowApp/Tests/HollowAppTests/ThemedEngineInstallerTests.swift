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

    @Test("Installs a packaged Hollow Engine zip, rejects schema mismatch, and switches pins")
    func installsHollowZipAndSwitchesPins() throws {
        let fm = FileManager.default
        let work = fm.temporaryDirectory.appendingPathComponent("hollow-fork-mock-\(UUID().uuidString)", isDirectory: true)
        defer { try? fm.removeItem(at: work) }

        let dataRoot = work.appendingPathComponent("data", isDirectory: true)

        // Create stock CfT directory alongside a packaged Hollow zip.
        let stockDir = dataRoot.appendingPathComponent("engines/154.0.8037.57/Google Chrome for Testing.app/Contents/MacOS", isDirectory: true)
        try fm.createDirectory(at: stockDir, withIntermediateDirectories: true)
        let stockBin = stockDir.appendingPathComponent("Google Chrome for Testing")
        try "#!/bin/sh\nexit 0\n".write(to: stockBin, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: stockBin.path)

        let stage = work.appendingPathComponent("stage/hollow-engine-mac-arm64", isDirectory: true)
        let appMacOS = stage.appendingPathComponent("Hollow Chromium.app/Contents/MacOS", isDirectory: true)
        try fm.createDirectory(at: appMacOS, withIntermediateDirectories: true)
        let forkBin = appMacOS.appendingPathComponent("Hollow Chromium")
        try "#!/bin/sh\nexit 0\n".write(to: forkBin, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: forkBin.path)
        try """
        {
          "fork": "hollow.1",
          "spec_schema": 1,
          "chromium": "146.0.7680.31"
        }
        """.write(to: stage.appendingPathComponent("hollow-engine.json"), atomically: true, encoding: .utf8)

        let zipURL = work.appendingPathComponent("hollow-engine-mac-arm64.zip")
        let zipProc = Process()
        zipProc.executableURL = URL(fileURLWithPath: "/usr/bin/zip")
        zipProc.currentDirectoryURL = stage.deletingLastPathComponent()
        zipProc.arguments = ["-qr", zipURL.path, "hollow-engine-mac-arm64"]
        try zipProc.run()
        zipProc.waitUntilExit()
        #expect(zipProc.terminationStatus == 0)

        let (version, manifest) = try ThemedEngineInstaller.installHollowArchive(zipURL, into: dataRoot)
        #expect(version == "146.0.7680.31-hollow.1")
        #expect(manifest.fork == "hollow.1")
        #expect(manifest.specSchema == 1)

        let status1 = ThemedEngineInstaller.inspectEngineStatus(in: dataRoot)
        #expect(status1.isPinnedHollow)
        #expect(status1.pinnedVersion == "146.0.7680.31-hollow.1")
        #expect(status1.installedHollowVersions.count == 1)
        #expect(status1.installedStockVersions == ["154.0.8037.57"])

        try ThemedEngineInstaller.pinInstalledVersion("154.0.8037.57", in: dataRoot)
        let status2 = ThemedEngineInstaller.inspectEngineStatus(in: dataRoot)
        #expect(!status2.isPinnedHollow)
        #expect(status2.pinnedVersion == "154.0.8037.57")

        // Unsupported schema v99 must be refused loudly.
        let badDir = work.appendingPathComponent("bad", isDirectory: true)
        let badMacOS = badDir.appendingPathComponent("Hollow Chromium.app/Contents/MacOS", isDirectory: true)
        try fm.createDirectory(at: badMacOS, withIntermediateDirectories: true)
        let badBin = badMacOS.appendingPathComponent("Hollow Chromium")
        try "#!/bin/sh\n".write(to: badBin, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: badBin.path)
        try "{\"fork\":\"hollow.9\",\"spec_schema\":99,\"chromium\":\"146.0.7680.31\"}".write(
            to: badDir.appendingPathComponent("hollow-engine.json"),
            atomically: true,
            encoding: .utf8
        )
        #expect(throws: ThemedEngineError.self) {
            _ = try ThemedEngineInstaller.installHollowArchive(badDir.appendingPathComponent("Hollow Chromium.app"), into: dataRoot)
        }
    }
}
