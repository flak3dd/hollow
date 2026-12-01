//
//  LaunchProgress.swift
//  Hollow
//
//  What a launch is doing right now, so the header and sidebar can say more
//  than "Working…". Only stages the app can actually observe are listed: the
//  server starts the proxy tunnel, the browser and the fingerprint inside one
//  request, so those are reported as one honest "Starting" stage with the
//  route it goes through and the time spent so far.
//

import Foundation

struct LaunchProgress: Equatable, Sendable {
    enum Stage: Equatable, Sendable {
        case saving
        case starting
    }

    var stage: Stage
    let startedAt: Date
    /// The proxy name the launch goes through, or nil for a direct launch.
    let via: String?

    func label(now: Date = Date()) -> String {
        let seconds = max(0, Int(now.timeIntervalSince(startedAt)))
        let elapsed = seconds > 0 ? " · \(seconds)s" : ""
        switch stage {
        case .saving:
            return "Saving changes…\(elapsed)"
        case .starting:
            if let via { return "Starting browser through \(via)…\(elapsed)" }
            return "Starting browser…\(elapsed)"
        }
    }
}

/// The exit route a running browser was seen on: the IP from the launch, and
/// the country only when the proxy's last test saw that same IP.
struct ExitRoute: Equatable, Sendable {
    let ip: String
    let country: String?

    static func resolve(ip: String?, lastTest: ProxyTestReport?) -> ExitRoute? {
        guard let ip, !ip.isEmpty else { return nil }
        let country = lastTest?.egress.flatMap { $0.ip == ip ? $0.country : nil }
        return ExitRoute(ip: ip, country: country?.isEmpty == true ? nil : country)
    }

    var label: String {
        if let country { return "\(ip) · \(country)" }
        return ip
    }
}
