//
//  CheckWording.swift
//  Hollow
//
//  Plain-English labels for check results. The server speaks in severities
//  (fatal, warning) and gate codes; people want to know whether something
//  stops them and what to do about it.
//

import Foundation

enum CheckWording {
    static func severityLabel(_ severity: String) -> String {
        switch severity.lowercased() {
        case "fatal": "Blocks launch"
        case "warning": "Worth fixing"
        default: "Note"
        }
    }

    /// A whole-number score; a decimal implies precision the audit doesn't have.
    static func score(_ value: Double) -> String {
        String(Int(value.rounded()))
    }

    /// What to do about a finding the app can't fix by itself.
    static func manualFix(id: String, category: String) -> String {
        switch id {
        case "socks_remote_dns_disabled":
            "Open Proxies, edit this proxy and turn on remote DNS (SOCKS5h)."
        case "geo_timezone_mismatch":
            "Set the time zone to match the identity, or turn on Match language & timezone to proxy country."
        case "geo_language_mismatch":
            "Set the browser language to the identity's language on the Browser tab."
        case "timezone_language_mismatch":
            "Pick a language spoken in the time zone's country on the Browser tab."
        case "os_webgl_mismatch", "incomplete_webgl_pair":
            "On the Browser tab, pick a GPU preset for the profile's OS, or use Randomize Common."
        case "invalid_hardware_specs":
            "On the Browser tab, choose a standard CPU core count and memory, or use Randomize Common."
        case "screen_bounds_incoherent":
            "On the Browser tab, set a screen size at least as large as the window."
        case "ua_host_os_mismatch":
            "Use a User-Agent for this Mac's OS, or route the profile through a proxy and identity that match the claimed OS."
        default:
            switch category {
            case "network": "Check this profile's proxy on the Proxies screen."
            case "geo": "Review the identity and locale settings on the Overview tab."
            case "browser": "Review the Browser tab."
            case "storage": "Review the Cookies tab."
            default: "Review this profile's settings."
            }
        }
    }
}
