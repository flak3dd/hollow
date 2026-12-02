//
//  HollowPairing.swift
//  HollowKit
//
//  QR / Deep-link pairing payload (`hollow://pair?...` or JSON) and optional
//  SHA-256 TLS certificate pinning for LAN / Tailscale Companion Bridges.
//

import CryptoKit
import Foundation
import Security

public struct CompanionPairingPayload: Codable, Equatable, Sendable {
    public let v: Int
    public let baseUrl: String
    public let token: String
    public let hostName: String
    public let certSha256: String?
    public let expiresAt: String?

    public init(
        v: Int = 1,
        baseUrl: String,
        token: String,
        hostName: String,
        certSha256: String? = nil,
        expiresAt: String? = nil
    ) {
        self.v = v
        self.baseUrl = baseUrl
        self.token = token
        self.hostName = hostName
        self.certSha256 = certSha256
        self.expiresAt = expiresAt
    }

    /// Encodes as a compact `hollow://pair?...` URI suitable for QR codes.
    public func toPairingURI() -> String {
        var comps = URLComponents()
        comps.scheme = "hollow"
        comps.host = "pair"
        var items: [URLQueryItem] = [
            URLQueryItem(name: "v", value: String(v)),
            URLQueryItem(name: "url", value: baseUrl),
            URLQueryItem(name: "token", value: token),
            URLQueryItem(name: "host", value: hostName)
        ]
        if let certSha256, !certSha256.isEmpty {
            items.append(URLQueryItem(name: "pin", value: certSha256))
        }
        if let expiresAt, !expiresAt.isEmpty {
            items.append(URLQueryItem(name: "exp", value: expiresAt))
        }
        comps.queryItems = items
        return comps.string ?? ""
    }

    /// Parses either a `hollow://pair?...` URI or raw JSON emitted by `POST /companion/pair`.
    public static func parse(_ raw: String) -> CompanionPairingPayload? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }

        if trimmed.lowercased().hasPrefix("hollow://pair"),
           let comps = URLComponents(string: trimmed),
           let items = comps.queryItems {
            func value(_ name: String) -> String? {
                items.first(where: { $0.name == name })?.value
            }
            guard let rawUrl = value("url"), !rawUrl.isEmpty,
                  let token = value("token"), !token.isEmpty else {
                return nil
            }
            let normalizedUrl = rawUrl.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            let version = Int(value("v") ?? "1") ?? 1
            let host = value("host") ?? URL(string: normalizedUrl)?.host ?? "Hollow Desktop"
            return CompanionPairingPayload(
                v: version,
                baseUrl: normalizedUrl,
                token: token,
                hostName: host,
                certSha256: value("pin"),
                expiresAt: value("exp")
            )
        }

        if let data = trimmed.data(using: .utf8),
           let decoded = try? HollowWireCoding.makeDecoder().decode(CompanionPairingPayload.self, from: data),
           !decoded.baseUrl.isEmpty, !decoded.token.isEmpty {
            let normalizedUrl = decoded.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            return CompanionPairingPayload(
                v: decoded.v,
                baseUrl: normalizedUrl,
                token: decoded.token,
                hostName: decoded.hostName,
                certSha256: decoded.certSha256,
                expiresAt: decoded.expiresAt
            )
        }

        return nil
    }
}

public struct PairedHost: Codable, Identifiable, Hashable, Sendable {
    public let id: UUID
    public var name: String
    public var baseUrl: String
    public var certSha256: String?
    public let pairedAt: Date
    public var lastSeenAt: Date?

    public init(
        id: UUID = UUID(),
        name: String,
        baseUrl: String,
        certSha256: String? = nil,
        pairedAt: Date = Date(),
        lastSeenAt: Date? = nil
    ) {
        self.id = id
        self.name = name
        self.baseUrl = baseUrl
        self.certSha256 = certSha256
        self.pairedAt = pairedAt
        self.lastSeenAt = lastSeenAt
    }

    public var keychainAccount: String {
        "companion.host.token.\(id.uuidString)"
    }

    public var transportKind: CompanionTransportKind {
        CompanionTransportKind.detect(baseUrl: baseUrl, certSha256: certSha256)
    }
}

public enum CompanionTransportKind: String, Sendable, Equatable {
    case cloudflareTunnel
    case tailscaleHttps
    case pinnedHttps
    case httpsTunnel
    case localHttp

    public var label: String {
        switch self {
        case .cloudflareTunnel: "Cloudflare HTTPS Tunnel"
        case .tailscaleHttps: "Tailscale HTTPS"
        case .pinnedHttps: "Pinned LAN TLS"
        case .httpsTunnel: "HTTPS Tunnel · Verified TLS"
        case .localHttp: "Local HTTP"
        }
    }

    public var isEncrypted: Bool {
        self != .localHttp
    }

    public static func detect(baseUrl: String, certSha256: String?) -> CompanionTransportKind {
        guard let url = URL(string: baseUrl),
              let scheme = url.scheme?.lowercased() else {
            return .localHttp
        }
        guard scheme == "https" else { return .localHttp }
        let host = (url.host ?? "").lowercased()
        if host.hasSuffix(".trycloudflare.com") {
            return .cloudflareTunnel
        }
        if host.hasSuffix(".ts.net") {
            return .tailscaleHttps
        }
        if let pin = certSha256, !pin.isEmpty {
            return .pinnedHttps
        }
        return .httpsTunnel
    }
}

/// Optional leaf-certificate SHA-256 pinning delegate for self-signed LAN / Tailscale TLS hosts.
public final class PinnedHostSessionDelegate: NSObject, URLSessionDelegate, @unchecked Sendable {
    private let expectedSha256Hex: String?

    public init(expectedSha256Hex: String?) {
        self.expectedSha256Hex = expectedSha256Hex?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
            .replacingOccurrences(of: ":", with: "")
    }

    public func urlSession(
        _ session: URLSession,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let trust = challenge.protectionSpace.serverTrust else {
            completionHandler(.performDefaultHandling, nil)
            return
        }

        guard let expected = expectedSha256Hex, !expected.isEmpty else {
            completionHandler(.performDefaultHandling, nil)
            return
        }

        guard let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate],
              let leaf = chain.first else {
            completionHandler(.cancelAuthenticationChallenge, nil)
            return
        }

        let der = SecCertificateCopyData(leaf) as Data
        let digest = SHA256.hash(data: der)
        let actualHex = digest.map { String(format: "%02x", $0) }.joined()
        if actualHex == expected {
            completionHandler(.useCredential, URLCredential(trust: trust))
        } else {
            completionHandler(.cancelAuthenticationChallenge, nil)
        }
    }
}
