//
//  MCPConnectionStatus.swift
//  Hollow
//
//  "Connected · last seen …" for AI apps using hollow-mcp. The server reads
//  what each hollow-mcp recorded (client name, version, times) and serves it
//  at GET /mcp/clients; this turns that into labels.
//

import Foundation

/// One AI app hollow-mcp has seen (`GET /mcp/clients`).
struct MCPClientSeen: Decodable, Equatable, Sendable, Identifiable {
    let name: String
    let version: String?
    let firstSeen: UInt64
    let lastSeen: UInt64
    let connected: Bool

    var id: String { name }
}

struct MCPClientList: Decodable, Equatable, Sendable {
    let clients: [MCPClientSeen]
}

enum MCPConnectionStatus {
    /// Which install target a self-reported client name belongs to.
    /// Claude Desktop reports "claude-ai"; Cursor reports "cursor-vscode".
    static func client(for name: String) -> MCPClientInstaller.Client? {
        let n = name.lowercased()
        if n.contains("claude") { return .claudeDesktop }
        if n.contains("cursor") { return .cursor }
        return nil
    }

    /// The most recent record for an install target, if any.
    static func latest(for client: MCPClientInstaller.Client, in seen: [MCPClientSeen]) -> MCPClientSeen? {
        seen.filter { Self.client(for: $0.name) == client }.max { $0.lastSeen < $1.lastSeen }
    }

    /// Records that match neither install target, shown by their own name.
    static func others(in seen: [MCPClientSeen]) -> [MCPClientSeen] {
        seen.filter { Self.client(for: $0.name) == nil }
    }

    static func ago(_ seconds: UInt64, now: UInt64) -> String {
        let d = now > seconds ? now - seconds : 0
        switch d {
        case ..<60: return "just now"
        case ..<3600: return "\(d / 60) min ago"
        case ..<86_400: return "\(d / 3600) h ago"
        default: return "\(d / 86_400) d ago"
        }
    }

    /// "Connected · last seen just now" or "Last seen 3 h ago".
    static func label(_ seen: MCPClientSeen, now: UInt64) -> String {
        let when = ago(seen.lastSeen, now: now)
        return seen.connected ? "Connected · last seen \(when)" : "Last seen \(when)"
    }

    static func nowSeconds() -> UInt64 { UInt64(max(0, Date().timeIntervalSince1970)) }
}
