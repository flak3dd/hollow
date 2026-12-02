//
//  WalletModels.swift
//  Hollow
//
//  Wire types for the wallet: saved payment cards and personal-details
//  presets the agent can fill into forms. The server never returns a card
//  number or security code; `number` and `cvc` are write-only here too.
//

import Foundation

struct WalletAddress: Codable, Hashable, Sendable {
    var line1: String?
    var line2: String?
    var city: String?
    var region: String?
    var postcode: String?
    var country: String?

    var isEmpty: Bool {
        [line1, line2, city, region, postcode, country].allSatisfy { ($0 ?? "").trimmingCharacters(in: .whitespaces).isEmpty }
    }

    /// Blank strings become nil so the server stores nothing for them.
    var cleaned: WalletAddress? {
        func c(_ s: String?) -> String? {
            let t = (s ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            return t.isEmpty ? nil : t
        }
        let a = WalletAddress(line1: c(line1), line2: c(line2), city: c(city), region: c(region), postcode: c(postcode), country: c(country))
        return a.isEmpty ? nil : a
    }
}

struct WalletCard: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var label: String
    var profileId: String?
    var allowedDomains: [String]
    var createdAt: String
    var updatedAt: String
    var brand: String
    var last4: String
    var expMonth: Int
    var expYear: Int
    var hasCvc: Bool
    var hasHolderName: Bool
    var hasBillingAddress: Bool
    var billingDetailsId: String?

    var brandName: String {
        switch brand {
        case "visa": "Visa"
        case "mastercard": "Mastercard"
        case "amex": "American Express"
        case "discover": "Discover"
        case "jcb": "JCB"
        case "diners": "Diners Club"
        case "unionpay": "UnionPay"
        default: "Card"
        }
    }

    var masked: String { "\(brandName) •••• \(last4)" }
    var expiry: String { String(format: "%02d/%02d", expMonth, expYear % 100) }
}

struct WalletPreset: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var label: String
    var profileId: String?
    var allowedDomains: [String]
    var createdAt: String
    var updatedAt: String
    /// Names of the fields that hold a value, never the values.
    var fields: [String]
    var requireApproval: Bool
}

struct WalletListing: Codable, Sendable {
    var cards: [WalletCard]
    var presets: [WalletPreset]
}

struct WalletCustomField: Codable, Hashable, Sendable {
    var key: String
    var value: String
}

struct WalletCardInput: Encodable, Sendable {
    var label: String
    /// Omit on update to keep the stored number.
    var number: String?
    var expMonth: Int
    var expYear: Int
    /// Omit on update to keep the stored code.
    var cvc: String?
    var clearCvc: Bool
    var holderName: String?
    var billing: WalletAddress?
    var billingDetailsId: String?
    var allowedDomains: [String]
    var profileId: String?
}

struct WalletCardEditable: Decodable, Sendable {
    let id: String
    var label: String
    var profileId: String?
    var allowedDomains: [String]
    var brand: String
    var last4: String
    var expMonth: Int
    var expYear: Int
    var hasCvc: Bool
    var billingDetailsId: String?
    var holderName: String?
    var billing: WalletAddress?
}

struct WalletPresetValues: Codable, Hashable, Sendable {
    var givenName: String?
    var middleName: String?
    var familyName: String?
    var email: String?
    var phone: String?
    var company: String?
    var address: WalletAddress?
    /// `YYYY-MM-DD`.
    var birthDate: String?
    var custom: [WalletCustomField]?
}

struct WalletPresetInput: Encodable, Sendable {
    var label: String
    var values: WalletPresetValues
    var allowedDomains: [String]
    var profileId: String?
    var requireApproval: Bool

    private enum CodingKeys: String, CodingKey {
        case label, allowedDomains, profileId, requireApproval
    }

    /// The server flattens the values into the top level.
    func encode(to encoder: Encoder) throws {
        try values.encode(to: encoder)
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(label, forKey: .label)
        try c.encode(allowedDomains, forKey: .allowedDomains)
        try c.encodeIfPresent(profileId, forKey: .profileId)
        try c.encode(requireApproval, forKey: .requireApproval)
    }
}

struct WalletPresetEditable: Decodable, Sendable {
    let id: String
    var label: String
    var profileId: String?
    var allowedDomains: [String]
    var requireApproval: Bool
    var values: WalletPresetValues
}

struct WalletApproval: Codable, Identifiable, Hashable, Sendable {
    let id: String
    /// `card` or `details`.
    var kind: String
    var itemId: String
    var summary: String
    var domain: String
    var profileId: String?
    var requestedBy: String
    var taskId: String?
    var status: String
    var createdAt: String
    var expiresAt: String
}

struct WalletApprovalAnswer: Encodable, Sendable {
    var approve: Bool
}
