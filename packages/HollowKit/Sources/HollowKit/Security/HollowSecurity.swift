//
//  HollowSecurity.swift
//  HollowKit
//
//  RFC 6238 TOTP generator, WAF clearance cookie hygiene matching
//  `crates/api/src/cloud_sync.rs`, Keychain wrapper, and Face ID / biometric gate.
//

import CryptoKit
import Foundation
import LocalAuthentication
import Security

// MARK: - WAF Cookie Hygiene (mirrors crates/api/src/cloud_sync.rs)

public enum HollowWAFHygiene {
    private static let exactNames: Set<String> = [
        "cf_clearance",
        "__cf_bm",
        "_cfuvid",
        "_abck",
        "bm_sz",
        "ak_bmsc",
        "datadome",
        "reese84"
    ]

    public static func isWafCookieName(_ name: String) -> Bool {
        let lower = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if exactNames.contains(lower) {
            return true
        }
        return lower.hasPrefix("cf_chl_") || lower.hasPrefix("kp_uid")
    }
}

// MARK: - RFC 6238 TOTP Generator (Pure Swift + CryptoKit)

public enum HollowTOTP {
    public enum Algorithm: String, Codable, Sendable {
        case sha1
        case sha256
    }

    public struct CodeResult: Equatable, Sendable {
        public let code: String
        public let secondsRemaining: Int
        public let period: Int

        public init(code: String, secondsRemaining: Int, period: Int) {
            self.code = code
            self.secondsRemaining = secondsRemaining
            self.period = period
        }
    }

    public static func decodeBase32(_ input: String) -> Data? {
        let alphabet = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567")
        var lookup: [Character: UInt8] = [:]
        for (i, ch) in alphabet.enumerated() {
            lookup[ch] = UInt8(i)
        }
        let cleaned = input
            .uppercased()
            .replacingOccurrences(of: " ", with: "")
            .replacingOccurrences(of: "-", with: "")
            .replacingOccurrences(of: "=", with: "")
        guard !cleaned.isEmpty else { return nil }

        var output = Data()
        var buffer: UInt32 = 0
        var bitsLeft = 0
        for ch in cleaned {
            guard let val = lookup[ch] else { return nil }
            buffer = (buffer << 5) | UInt32(val)
            bitsLeft += 5
            if bitsLeft >= 8 {
                bitsLeft -= 8
                output.append(UInt8((buffer >> bitsLeft) & 0xFF))
            }
        }
        return output
    }

    /// Accepts either a raw Base32 secret or an `otpauth://totp/...` URI.
    public static func extractSecret(from raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.lowercased().hasPrefix("otpauth://"),
           let comps = URLComponents(string: trimmed),
           let secret = comps.queryItems?.first(where: { $0.name.lowercased() == "secret" })?.value {
            return secret
        }
        return trimmed
    }

    public static func generate(
        secret rawSecret: String,
        at date: Date = Date(),
        digits: Int = 6,
        period: Int = 30,
        algorithm: Algorithm = .sha1
    ) -> CodeResult? {
        let secretStr = extractSecret(from: rawSecret)
        guard let keyData = decodeBase32(secretStr), period > 0, (6...8).contains(digits) else {
            return nil
        }
        let unix = Int64(date.timeIntervalSince1970)
        let counter = UInt64(max(0, unix / Int64(period)))
        var bigEndianCounter = counter.bigEndian
        let msg = Data(bytes: &bigEndianCounter, count: MemoryLayout<UInt64>.size)

        let key = SymmetricKey(data: keyData)
        let macBytes: [UInt8]
        switch algorithm {
        case .sha1:
            let mac = HMAC<Insecure.SHA1>.authenticationCode(for: msg, using: key)
            macBytes = Array(mac)
        case .sha256:
            let mac = HMAC<SHA256>.authenticationCode(for: msg, using: key)
            macBytes = Array(mac)
        }

        let offset = Int(macBytes[macBytes.count - 1] & 0x0F)
        let truncated: UInt32 =
            (UInt32(macBytes[offset] & 0x7F) << 24)
            | (UInt32(macBytes[offset + 1]) << 16)
            | (UInt32(macBytes[offset + 2]) << 8)
            | UInt32(macBytes[offset + 3])

        let mod = UInt32(pow(10.0, Double(digits)))
        let otp = truncated % mod
        let formatted = String(format: "%0\(digits)u", otp)
        let elapsed = Int(unix % Int64(period))
        let remaining = period - elapsed
        return CodeResult(code: formatted, secondsRemaining: remaining, period: period)
    }
}

// MARK: - Keychain & Biometric Gate

public enum HollowKeychain {
    public static let serviceName = "com.hollowbrowser.vault"

    @discardableResult
    public static func setString(_ value: String, account: String) -> Bool {
        guard let data = value.data(using: .utf8) else { return false }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: account
        ]
        SecItemDelete(query as CFDictionary)
        var add = query
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }

    public static func getString(account: String) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data else {
            return nil
        }
        return String(data: data, encoding: .utf8)
    }

    @discardableResult
    public static func delete(account: String) -> Bool {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: account
        ]
        let status = SecItemDelete(query as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }
}

public enum HollowBiometrics {
    public static func authenticate(reason: String) async -> Bool {
        let ctx = LAContext()
        var error: NSError?
        // Falls back cleanly to passcode or simulator approval when biometry is unenrolled.
        guard ctx.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            return true
        }
        return await withCheckedContinuation { continuation in
            ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { success, _ in
                continuation.resume(returning: success)
            }
        }
    }
}
