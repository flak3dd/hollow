//
//  ThemedEngineInstaller.swift
//  Hollow
//
//  Inspects, pins, imports, or downloads Hollow Engine (`hollow-engine.json`
//  Chromium fork) and Chrome for Testing builds under `<dataRoot>/engines/`.
//

import AppKit
import Foundation

struct HollowEngineManifest: Codable, Equatable, Sendable {
    let fork: String
    let specSchema: Int
    let chromium: String

    enum CodingKeys: String, CodingKey {
        case fork
        case specSchema = "spec_schema"
        case chromium
    }
}

struct InstalledEngineStatus: Equatable, Sendable {
    struct HollowInstall: Equatable, Sendable, Identifiable {
        var id: String { version }
        let version: String
        let manifest: HollowEngineManifest
    }

    var pinnedVersion: String?
    var pinnedHollowManifest: HollowEngineManifest?
    var installedHollowVersions: [HollowInstall]
    var installedStockVersions: [String]
    var localHollowSource: URL?

    var isPinnedHollow: Bool { pinnedHollowManifest != nil }
    var hasHollowInstalled: Bool { !installedHollowVersions.isEmpty }
}

enum ThemedEngineError: LocalizedError {
    case localBundleNotFound
    case metadataInvalid
    case unsupportedArchitecture
    case unpackFailed(String)
    case copyFailed(String)
    case invalidHollowManifest(String)
    case hollowReleaseUnavailable(String)

    var errorDescription: String? {
        switch self {
        case .localBundleNotFound:
            "Google Chrome for Testing.app was not found in /Applications."
        case .metadataInvalid:
            "Could not read the latest Chrome for Testing version metadata."
        case .unsupportedArchitecture:
            "Unsupported Mac architecture for this browser engine."
        case let .unpackFailed(detail):
            "Could not unpack engine archive: \(detail)"
        case let .copyFailed(detail):
            "Could not install engine into engines directory: \(detail)"
        case let .invalidHollowManifest(detail):
            "Invalid hollow-engine.json manifest: \(detail)"
        case let .hollowReleaseUnavailable(detail):
            "Could not download Hollow Engine release: \(detail)"
        }
    }
}

enum ThemedEngineInstaller {
    static let expectedSpecSchema = 1
    static let defaultHollowVersion = "146.0.7680.31-hollow.1"
    private static let markerFilename = "hollow-engine.json"
    private static let metadataURL = URL(
        string: "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json"
    )!
    private static let downloadBase = "https://storage.googleapis.com/chrome-for-testing-public"
    private static let hollowGitHubReleasesBase = "https://github.com/flak3dd/hollow-engine/releases/download"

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

    /// Reads and validates `hollow-engine.json` directly inside `versionDir` or
    /// one subdirectory level down (matching Rust's `read_hollow_marker`).
    static func readHollowMarker(in versionDir: URL) -> HollowEngineManifest? {
        let fm = FileManager.default
        let direct = versionDir.appendingPathComponent(markerFilename)
        var candidate: URL? = fm.fileExists(atPath: direct.path) ? direct : nil
        if candidate == nil,
           let children = try? fm.contentsOfDirectory(
               at: versionDir,
               includingPropertiesForKeys: [.isDirectoryKey],
               options: [.skipsHiddenFiles]
           )
        {
            for child in children {
                let nested = child.appendingPathComponent(markerFilename)
                if fm.fileExists(atPath: nested.path) {
                    candidate = nested
                    break
                }
            }
        }
        guard let markerURL = candidate,
              let data = try? Data(contentsOf: markerURL),
              let manifest = try? JSONDecoder().decode(HollowEngineManifest.self, from: data),
              !manifest.fork.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !manifest.chromium.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              manifest.specSchema == expectedSpecSchema
        else {
            return nil
        }
        return manifest
    }

    /// Inspects `<dataRoot>/engines/` for installed Hollow Engine forks, stock
    /// Chrome for Testing versions, the active pin, and any local Hollow Engine build.
    static func inspectEngineStatus(in dataRoot: URL) -> InstalledEngineStatus {
        let fm = FileManager.default
        let enginesDir = dataRoot.appendingPathComponent("engines", isDirectory: true)
        let pinned = pinnedVersion(in: dataRoot)
        var pinnedManifest: HollowEngineManifest?
        var hollowList: [InstalledEngineStatus.HollowInstall] = []
        var stockList: [String] = []

        if let entries = try? fm.contentsOfDirectory(
            at: enginesDir,
            includingPropertiesForKeys: [.isDirectoryKey],
            options: [.skipsHiddenFiles]
        ) {
            let dirs = entries
                .filter { (try? $0.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true }
                .sorted { $0.lastPathComponent > $1.lastPathComponent }

            for dir in dirs {
                let version = dir.lastPathComponent
                if let manifest = readHollowMarker(in: dir) {
                    hollowList.append(.init(version: version, manifest: manifest))
                    if version == pinned {
                        pinnedManifest = manifest
                    }
                } else if hasExecutable(in: dir) {
                    stockList.append(version)
                }
            }
        }

        return InstalledEngineStatus(
            pinnedVersion: pinned,
            pinnedHollowManifest: pinnedManifest,
            installedHollowVersions: hollowList,
            installedStockVersions: stockList,
            localHollowSource: localHollowBuildArtifact()
        )
    }

    /// Checks common developer/local paths for a packaged `hollow-engine-mac-arm64.zip`
    /// or `/Applications/Hollow Chromium.app`.
    static func localHollowBuildArtifact(searchCandidates: [URL]? = nil) -> URL? {
        let fm = FileManager.default
        var candidates = searchCandidates ?? []
        if searchCandidates == nil {
            #if arch(arm64)
            let platform = "mac-arm64"
            #else
            let platform = "mac-x64"
            #endif
            // Locate sibling `<repo_parent>/hollow-engine/dist/...` relative to `#filePath`.
            var repoRoot = URL(fileURLWithPath: #filePath)
            for _ in 0..<5 { repoRoot = repoRoot.deletingLastPathComponent() }
            let siblingDist = repoRoot
                .deletingLastPathComponent()
                .appendingPathComponent("hollow-engine/dist", isDirectory: true)
            if let dirs = try? fm.contentsOfDirectory(
                at: siblingDist,
                includingPropertiesForKeys: [.isDirectoryKey],
                options: [.skipsHiddenFiles]
            ).sorted(by: { $0.lastPathComponent > $1.lastPathComponent }) {
                for dir in dirs {
                    candidates.append(dir.appendingPathComponent("hollow-engine-\(platform).zip"))
                }
            }
            candidates.append(URL(fileURLWithPath: "/Applications/Hollow Chromium.app"))
            candidates.append(
                fm.homeDirectoryForCurrentUser.appendingPathComponent("Applications/Hollow Chromium.app")
            )
        }
        return candidates.first { fm.fileExists(atPath: $0.path) }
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

    /// Switches `engines/current` atomically to an already-installed engine version.
    static func pinInstalledVersion(_ version: String, in dataRoot: URL) throws {
        let enginesDir = dataRoot.appendingPathComponent("engines", isDirectory: true)
        let targetDir = enginesDir.appendingPathComponent(version, isDirectory: true)
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: targetDir.path, isDirectory: &isDir),
              isDir.boolValue
        else {
            throw ThemedEngineError.copyFailed("Engine version directory \(version) does not exist.")
        }
        try writePinAtomically(version: version, enginesDir: enginesDir)
    }

    /// Imports and validates a packaged Hollow Engine `.zip` archive or `.app`
    /// bundle (with adjacent `hollow-engine.json`), installs it into
    /// `<dataRoot>/engines/<chromium>-<fork>/`, and pins `engines/current`.
    static func installHollowArchive(_ sourceURL: URL, into dataRoot: URL) throws -> (version: String, manifest: HollowEngineManifest) {
        let fm = FileManager.default
        let enginesDir = dataRoot.appendingPathComponent("engines", isDirectory: true)

        var workDir: URL?
        defer {
            if let workDir {
                try? fm.removeItem(at: workDir)
            }
        }

        let stagingRoot: URL
        if sourceURL.pathExtension.lowercased() == "app" {
            stagingRoot = sourceURL.deletingLastPathComponent()
        } else {
            let temp = fm.temporaryDirectory.appendingPathComponent("hollow-fork-\(UUID().uuidString)", isDirectory: true)
            try fm.createDirectory(at: temp, withIntermediateDirectories: true)
            workDir = temp
            let unpackDir = temp.appendingPathComponent("out", isDirectory: true)
            try fm.createDirectory(at: unpackDir, withIntermediateDirectories: true)

            let ext = sourceURL.pathExtension.lowercased()
            let status: Int32
            if ext == "gz" || ext == "tgz" {
                status = runProcess("/usr/bin/tar", ["-xzf", sourceURL.path, "-C", unpackDir.path])
            } else {
                status = runProcess("/usr/bin/unzip", ["-q", sourceURL.path, "-d", unpackDir.path])
            }
            guard status == 0 else {
                throw ThemedEngineError.unpackFailed("archive tool exited with status \(status)")
            }
            stagingRoot = unpackDir
        }

        guard let markerURL = findFile(named: markerFilename, in: stagingRoot) else {
            throw ThemedEngineError.invalidHollowManifest("Archive is missing hollow-engine.json.")
        }
        let markerData = try Data(contentsOf: markerURL)
        let manifest: HollowEngineManifest
        do {
            manifest = try JSONDecoder().decode(HollowEngineManifest.self, from: markerData)
        } catch {
            throw ThemedEngineError.invalidHollowManifest(error.localizedDescription)
        }
        let fork = manifest.fork.trimmingCharacters(in: .whitespacesAndNewlines)
        let chromium = manifest.chromium.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !fork.isEmpty, !chromium.isEmpty else {
            throw ThemedEngineError.invalidHollowManifest("`fork` and `chromium` must be non-empty.")
        }
        guard manifest.specSchema == expectedSpecSchema else {
            throw ThemedEngineError.invalidHollowManifest(
                "spec_schema=\(manifest.specSchema), expected v\(expectedSpecSchema)."
            )
        }

        guard let appBundle = findAppBundle(in: stagingRoot), hasExecutable(in: appBundle) else {
            throw ThemedEngineError.unpackFailed("No executable .app bundle found alongside hollow-engine.json.")
        }

        let version = "\(chromium)-\(fork)"
        let targetDir = enginesDir.appendingPathComponent(version, isDirectory: true)
        let destApp = targetDir.appendingPathComponent(appBundle.lastPathComponent, isDirectory: true)

        try fm.createDirectory(at: targetDir, withIntermediateDirectories: true)
        if fm.fileExists(atPath: destApp.path) {
            try fm.removeItem(at: destApp)
        }

        // Prefer APFS clone / ditto to preserve Chromium `.framework` symlinks.
        if runProcess("/usr/bin/ditto", [appBundle.path, destApp.path]) != 0 {
            throw ThemedEngineError.copyFailed("ditto failed copying \(appBundle.lastPathComponent)")
        }

        let destMarker = targetDir.appendingPathComponent(markerFilename)
        if fm.fileExists(atPath: destMarker.path) {
            try fm.removeItem(at: destMarker)
        }
        try fm.copyItem(at: markerURL, to: destMarker)

        try writePinAtomically(version: version, enginesDir: enginesDir)
        return (version, manifest)
    }

    /// Downloads Hollow Engine from configured `HOLLOW_ENGINE_DOWNLOAD_BASE`
    /// or GitHub Releases (`flak3dd/hollow-engine`), falling back to a clear error
    /// if no release asset is hosted yet.
    static func downloadHollowRelease(
        version: String = defaultHollowVersion,
        into dataRoot: URL
    ) async throws -> (version: String, manifest: HollowEngineManifest) {
        #if arch(arm64)
        let platform = "mac-arm64"
        #elseif arch(x86_64)
        let platform = "mac-x64"
        #else
        throw ThemedEngineError.unsupportedArchitecture
        #endif

        var bases: [String] = []
        if let custom = ProcessInfo.processInfo.environment["HOLLOW_ENGINE_DOWNLOAD_BASE"], !custom.isEmpty {
            bases.append("\(custom)/\(version)/hollow-engine-\(platform).zip")
        }
        bases.append("\(hollowGitHubReleasesBase)/v\(version)/hollow-engine-\(platform).zip")
        bases.append("\(hollowGitHubReleasesBase)/\(version)/hollow-engine-\(platform).zip")

        var lastError: String = "No release asset available."
        for rawURL in bases {
            guard let url = URL(string: rawURL) else { continue }
            do {
                let (tempZip, response) = try await URLSession.shared.download(from: url)
                if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
                    try? FileManager.default.removeItem(at: tempZip)
                    lastError = "HTTP \(http.statusCode) from \(rawURL)"
                    continue
                }
                defer { try? FileManager.default.removeItem(at: tempZip) }
                return try await Task.detached(priority: .userInitiated) {
                    try installHollowArchive(tempZip, into: dataRoot)
                }.value
            } catch {
                lastError = error.localizedDescription
            }
        }
        throw ThemedEngineError.hollowReleaseUnavailable(
            "\(lastError). Import a local hollow-engine-\(platform).zip bundle instead."
        )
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

        // Prefer APFS clone (`cp -cR`) for instant zero-extra-space copy; fall back to `ditto`.
        if runProcess("/bin/cp", ["-cR", appBundle.path, targetDir.path]) != 0 {
            let status = runProcess("/usr/bin/ditto", [appBundle.path, destApp.path])
            if status != 0 {
                throw ThemedEngineError.copyFailed("ditto exited with status \(status)")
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

    private static func hasExecutable(in dir: URL) -> Bool {
        guard let enumerator = FileManager.default.enumerator(
            at: dir,
            includingPropertiesForKeys: [.isRegularFileKey, .isExecutableKey],
            options: [.skipsHiddenFiles]
        ) else {
            return false
        }
        let validNames: Set<String> = [
            "Hollow Chromium",
            "Google Chrome for Testing",
            "Chromium",
            "chrome",
        ]
        for case let url as URL in enumerator {
            if validNames.contains(url.lastPathComponent),
               FileManager.default.isExecutableFile(atPath: url.path)
            {
                return true
            }
        }
        return false
    }

    private static func findFile(named filename: String, in root: URL) -> URL? {
        guard let enumerator = FileManager.default.enumerator(
            at: root,
            includingPropertiesForKeys: [.isRegularFileKey],
            options: [.skipsHiddenFiles]
        ) else {
            return nil
        }
        for case let url as URL in enumerator {
            if url.lastPathComponent == filename {
                return url
            }
        }
        return nil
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
