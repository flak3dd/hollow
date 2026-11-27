//
//  ThemedEngineInstaller.swift
//  Hollow
//
//  Inspects, pins, or downloads Chrome for Testing under `<dataRoot>/engines/`
//  so themed launches (`--load-extension`) work on Chrome 137+.
//

import AppKit
import Foundation

enum ThemedEngineError: LocalizedError {
    case localBundleNotFound
    case metadataInvalid
    case unsupportedArchitecture
    case unpackFailed(String)
    case copyFailed(String)

    var errorDescription: String? {
        switch self {
        case .localBundleNotFound:
            "Google Chrome for Testing.app was not found in /Applications."
        case .metadataInvalid:
            "Could not read the latest Chrome for Testing version metadata."
        case .unsupportedArchitecture:
            "Unsupported Mac architecture for Chrome for Testing."
        case let .unpackFailed(detail):
            "Could not unpack Chrome for Testing archive: \(detail)"
        case let .copyFailed(detail):
            "Could not install Chrome for Testing into engines directory: \(detail)"
        }
    }
}

enum ThemedEngineInstaller {
    private static let metadataURL = URL(
        string: "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json"
    )!
    private static let downloadBase = "https://storage.googleapis.com/chrome-for-testing-public"

    /// Mirrors `hollow_api::launch::pinned_engine_version`: reads the first
    /// non-blank, non-comment line of `<dataRoot>/engines/current` and confirms
    /// the version directory exists.
    static func pinnedVersion(in dataRoot: URL) -> String? {
        let currentURL = dataRoot.appendingPathComponent("engines/current")
        guard let raw = try? String(contentsOf: currentURL, encoding: .utf8) else {
            return nil
        }
        guard let version = raw
            .split(whereSeparator: \.isNewline)
            .map({ $0.trimmingCharacters(in: .whitespaces) })
            .first(where: { !$0.isEmpty && !$0.hasPrefix("#") })
        else {
            return nil
        }
        let versionDir = dataRoot.appendingPathComponent("engines").appendingPathComponent(version)
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: versionDir.path, isDirectory: &isDir),
              isDir.boolValue
        else {
            return nil
        }
        return version
    }

    /// Detects an already-installed `Google Chrome for Testing.app` bundle on macOS.
    static func localChromeForTestingBundle(searchCandidates: [URL]? = nil) -> (bundle: URL, version: String)? {
        let candidates = searchCandidates ?? [
            URL(fileURLWithPath: "/Applications/Google Chrome for Testing.app"),
            FileManager.default.homeDirectoryForCurrentUser
                .appendingPathComponent("Applications/Google Chrome for Testing.app"),
        ]
        for appURL in candidates {
            let binaryURL = appURL.appendingPathComponent("Contents/MacOS/Google Chrome for Testing")
            guard FileManager.default.isExecutableFile(atPath: binaryURL.path) else { continue }
            let plistURL = appURL.appendingPathComponent("Contents/Info.plist")
            if let dict = NSDictionary(contentsOf: plistURL),
               let version = (dict["CFBundleShortVersionString"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
               !version.isEmpty
            {
                return (appURL, version)
            }
        }
        return nil
    }

    /// Clones a local `Google Chrome for Testing.app` bundle into `<dataRoot>/engines/<version>/`
    /// (using APFS copy-on-write `-cR` when on the same volume) and updates `engines/current`.
    static func installBundle(_ appBundle: URL, version: String, into dataRoot: URL) throws -> String {
        let fm = FileManager.default
        let enginesDir = dataRoot.appendingPathComponent("engines", isDirectory: true)
        let targetDir = enginesDir.appendingPathComponent(version, isDirectory: true)
        let destApp = targetDir.appendingPathComponent(appBundle.lastPathComponent, isDirectory: true)

        try fm.createDirectory(at: targetDir, withIntermediateDirectories: true)
        if fm.fileExists(atPath: destApp.path) {
            try fm.removeItem(at: destApp)
        }

        // Prefer APFS clone (`cp -cR`) for instant zero-extra-space copy; fall back to `cp -R`.
        if runProcess("/bin/cp", ["-cR", appBundle.path, targetDir.path]) != 0 {
            let status = runProcess("/bin/cp", ["-R", appBundle.path, targetDir.path])
            if status != 0 {
                throw ThemedEngineError.copyFailed("cp exited with status \(status)")
            }
        }

        try writePinAtomically(version: version, enginesDir: enginesDir)
        return version
    }

    /// Downloads the latest Stable Chrome for Testing build for this Mac and pins it.
    static func downloadAndInstallLatest(into dataRoot: URL) async throws -> String {
        let (metaBytes, _) = try await URLSession.shared.data(from: metadataURL)
        guard let root = try JSONSerialization.jsonObject(with: metaBytes) as? [String: Any],
              let channels = root["channels"] as? [String: Any]
        else {
            throw ThemedEngineError.metadataInvalid
        }

        var resolvedVersion: String?
        for name in ["Stable", "Beta", "Dev"] {
            if let ch = channels[name] as? [String: Any],
               let v = ch["version"] as? String,
               !v.isEmpty
            {
                resolvedVersion = v
                break
            }
        }
        guard let version = resolvedVersion else {
            throw ThemedEngineError.metadataInvalid
        }

        #if arch(arm64)
        let platform = "mac-arm64"
        #elseif arch(x86_64)
        let platform = "mac-x64"
        #else
        throw ThemedEngineError.unsupportedArchitecture
        #endif

        guard let archiveURL = URL(string: "\(downloadBase)/\(version)/\(platform)/chrome-\(platform).zip") else {
            throw ThemedEngineError.metadataInvalid
        }

        let (tempZip, _) = try await URLSession.shared.download(from: archiveURL)
        let fm = FileManager.default
        let workDir = fm.temporaryDirectory.appendingPathComponent("hollow-cft-\(UUID().uuidString)", isDirectory: true)
        try fm.createDirectory(at: workDir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: workDir) }

        let zipCopy = workDir.appendingPathComponent("chrome.zip")
        try fm.moveItem(at: tempZip, to: zipCopy)

        let unpackDir = workDir.appendingPathComponent("out", isDirectory: true)
        try fm.createDirectory(at: unpackDir, withIntermediateDirectories: true)

        let unzipStatus = await Task.detached(priority: .utility) {
            runProcess("/usr/bin/unzip", ["-q", zipCopy.path, "-d", unpackDir.path])
        }.value
        guard unzipStatus == 0 else {
            throw ThemedEngineError.unpackFailed("unzip exited with status \(unzipStatus)")
        }

        guard let appBundle = findAppBundle(in: unpackDir) else {
            throw ThemedEngineError.unpackFailed("no .app bundle found inside archive")
        }

        return try await Task.detached(priority: .userInitiated) {
            try installBundle(appBundle, version: version, into: dataRoot)
        }.value
    }

    static func revealEnginesFolder(in dataRoot: URL) {
        let enginesDir = dataRoot.appendingPathComponent("engines", isDirectory: true)
        try? FileManager.default.createDirectory(at: enginesDir, withIntermediateDirectories: true)
        NSWorkspace.shared.activateFileViewerSelecting([enginesDir])
    }

    private static func writePinAtomically(version: String, enginesDir: URL) throws {
        try FileManager.default.createDirectory(at: enginesDir, withIntermediateDirectories: true)
        let tmp = enginesDir.appendingPathComponent("current.tmp")
        let dest = enginesDir.appendingPathComponent("current")
        try "\(version)\n".write(to: tmp, atomically: true, encoding: .utf8)
        if FileManager.default.fileExists(atPath: dest.path) {
            _ = try FileManager.default.replaceItemAt(dest, withItemAt: tmp)
        } else {
            try FileManager.default.moveItem(at: tmp, to: dest)
        }
    }

    private static func findAppBundle(in root: URL) -> URL? {
        guard let enumerator = FileManager.default.enumerator(
            at: root,
            includingPropertiesForKeys: [.isDirectoryKey],
            options: [.skipsHiddenFiles]
        ) else {
            return nil
        }
        for case let url as URL in enumerator {
            if url.pathExtension.lowercased() == "app" {
                return url
            }
        }
        return nil
    }

    @discardableResult
    private static func runProcess(_ executable: String, _ arguments: [String]) -> Int32 {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: executable)
        proc.arguments = arguments
        proc.standardOutput = Pipe()
        proc.standardError = Pipe()
        do {
            try proc.run()
            proc.waitUntilExit()
            return proc.terminationStatus
        } catch {
            return -1
        }
    }
}
