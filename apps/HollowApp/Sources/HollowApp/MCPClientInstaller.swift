//
//  MCPClientInstaller.swift
//  Hollow
//
//  "Add to Claude Desktop / Cursor": merges a `hollow` entry into the AI app's
//  MCP config. Nothing is written until the user has seen the exact result
//  and confirmed; the previous file is copied aside first. Every path hangs
//  off an injected home folder, so tests run against a temp directory and
//  never touch the real ~/Library or ~/.cursor.
//

import Foundation

struct MCPClientInstaller {
    enum Client: String, CaseIterable, Identifiable {
        case claudeDesktop = "Claude Desktop"
        case cursor = "Cursor"
        var id: String { rawValue }

        func configURL(home: URL) -> URL {
            switch self {
            case .claudeDesktop:
                home.appending(path: "Library/Application Support/Claude/claude_desktop_config.json")
            case .cursor:
                home.appending(path: ".cursor/mcp.json")
            }
        }
    }

    struct Plan: Equatable, Identifiable {
        var id: String { client.rawValue }
        let client: Client
        let url: URL
        let existed: Bool
        let alreadyInstalled: Bool
        /// The full file as it will be written.
        let newContents: String
    }

    enum InstallError: LocalizedError, Equatable {
        case unreadable(String)
        var errorDescription: String? {
            switch self {
            case let .unreadable(path):
                "The existing config at \(path) isn't valid JSON, so Hollow won't change it. Fix or remove it, then try again."
            }
        }
    }

    let home: URL
    let mcpBinary: String
    let dataRoot: String

    var entry: [String: Any] {
        ["command": mcpBinary, "args": [String](), "env": ["HOLLOW_DATA_DIR": dataRoot]]
    }

    func isInstalled(_ client: Client) -> Bool {
        guard let root = try? readRoot(client.configURL(home: home)) else { return false }
        return (root["mcpServers"] as? [String: Any])?["hollow"] != nil
    }

    /// Works out what the file would look like with Hollow added. Writes nothing.
    func plan(for client: Client) throws -> Plan {
        let url = client.configURL(home: home)
        let existed = FileManager.default.fileExists(atPath: url.path)
        var root = try readRoot(url) ?? [:]
        var servers = root["mcpServers"] as? [String: Any] ?? [:]
        let already = servers["hollow"] != nil
        servers["hollow"] = entry
        root["mcpServers"] = servers
        let data = try JSONSerialization.data(withJSONObject: root, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        return Plan(client: client, url: url, existed: existed, alreadyInstalled: already, newContents: String(decoding: data, as: UTF8.self) + "\n")
    }

    /// Writes a confirmed plan, copying the old file to `<name>.hollow-backup-<time>` first.
    /// Returns the backup's URL, or nil when there was no file to back up.
    @discardableResult
    func apply(_ plan: Plan, now: Date = Date()) throws -> URL? {
        let fm = FileManager.default
        try fm.createDirectory(at: plan.url.deletingLastPathComponent(), withIntermediateDirectories: true)
        var backup: URL?
        if fm.fileExists(atPath: plan.url.path) {
            let stamp = Int(now.timeIntervalSince1970)
            let b = plan.url.deletingLastPathComponent().appending(path: "\(plan.url.lastPathComponent).hollow-backup-\(stamp)")
            try? fm.removeItem(at: b)
            try fm.copyItem(at: plan.url, to: b)
            backup = b
        }
        try Data(plan.newContents.utf8).write(to: plan.url, options: .atomic)
        return backup
    }

    private func readRoot(_ url: URL) throws -> [String: Any]? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        if data.allSatisfy({ $0 == 0x20 || $0 == 0x0A || $0 == 0x0D || $0 == 0x09 }) { return [:] }
        guard let obj = try? JSONSerialization.jsonObject(with: data), let dict = obj as? [String: Any] else {
            throw InstallError.unreadable(url.path)
        }
        return dict
    }
}

/// Wraps a plan for `.sheet(item:)`.
struct IdentifiedPlan: Identifiable {
    let plan: MCPClientInstaller.Plan
    var id: String { plan.url.path }
}
