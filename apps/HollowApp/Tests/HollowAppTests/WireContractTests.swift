//
//  WireContractTests.swift
//  HollowAppTests
//
//  Decoding tests against responses captured from a running `hollow-api`.
//
//  These exist because the Swift side and the Rust side are separate
//  compilation units that never check each other. A field the server makes
//  nullable and the app declares required does not fail to build; it fails on
//  the first profile without an identity, in front of the user. Every payload
//  below is verbatim server output.
//

import Foundation
import SwiftUI
import Testing

@testable import HollowApp

private let decoder: JSONDecoder = HollowWireCoding.makeDecoder()

private let encoder: JSONEncoder = HollowWireCoding.makeEncoder()

/// Captured from `POST /profiles` on a profile created with a name, colour,
/// user agent, language and time zone, and no geometry.
private let profileJSON = """
{
  "id": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
  "name": "Work",
  "identity_id": null,
  "proxy_id": null,
  "color": "#4f8ef7",
  "geometry": { "max_width": 1512, "max_height": 982, "min_width": null, "min_height": null },
  "settings": {
    "headless": false,
    "user_agent": "Hollow/1.0",
    "accept_languages": "en-GB",
    "timezone": "Europe/London",
    "hide_automation": true,
    "extra_args": [],
    "extensions": []
  },
  "observed_egress_ip": null,
  "created_at": "2026-09-28T22:35:38.377482Z",
  "updated_at": "2026-09-28T22:35:38.377482Z"
}
"""

@Suite("Wire contract")
struct WireContractTests {
    @Test("a profile decodes with its nullable fields set to null")
    func decodesProfile() throws {
        let profile = try decoder.decode(Profile.self, from: Data(profileJSON.utf8))
        #expect(profile.id == "cbf061a8-5f42-45db-8b28-f29cbf343a86")
        #expect(profile.name == "Work")
        #expect(profile.color == "#4f8ef7")
        #expect(profile.geometry.maxWidth == 1512)
        #expect(profile.geometry.minWidth == nil)
        #expect(profile.settings.userAgent == "Hollow/1.0")
        #expect(profile.settings.hideAutomation)
        #expect(profile.settings.homepage == "about:blank")
        #expect(profile.settings.extraArgs.isEmpty)
        // The two that made a non-optional declaration wrong.
        #expect(profile.identityId == nil)
        #expect(profile.observedEgressIp == nil)
    }

    @Test("an empty list decodes")
    func decodesEmptyList() throws {
        #expect(try decoder.decode([Profile].self, from: Data("[]".utf8)).isEmpty)
    }

    @Test("the default settings match what the server sends when nothing is set")
    func defaultsRoundTrip() throws {
        let data = try encoder.encode(BrowserSettings.default)
        let json = String(decoding: data, as: UTF8.self)
        #expect(json.contains("\"headless\""))
        #expect(json.contains("\"hide_automation\""))
        #expect(json.contains("\"extra_args\""))
        let back = try decoder.decode(BrowserSettings.self, from: data)
        #expect(back == .default)
        #expect(!back.autoAdjustFromProxyGeo)
        #expect(back.homepage == "about:blank")
        #expect(json.contains("\"homepage\""))
        #expect(json.contains("\"auto_adjust_from_proxy_geo\""))
    }

    @Test("absent auto_adjust_from_proxy_geo decodes as off")
    func autoAdjustDefaultsOff() throws {
        let json = """
        {"headless":false,"hide_automation":true,"extra_args":[],"extensions":[]}
        """
        let back = try decoder.decode(BrowserSettings.self, from: Data(json.utf8))
        #expect(!back.autoAdjustFromProxyGeo)
        #expect(back.homepage == "about:blank")
    }


    @Test("recent archive export rows round-trip for local persistence")
    func recentArchivesRoundTrip() throws {
        let row = ArchiveExport(
            path: "/tmp/hollow-export.zip",
            bytes: 42,
            sourceProfileId: "cbf061a8-5f42-45db-8b28-f29cbf343a86"
        )
        let data = try JSONEncoder().encode([row])
        let back = try JSONDecoder().decode([ArchiveExport].self, from: data)
        #expect(back.count == 1)
        #expect(back[0].path == row.path)
        #expect(back[0].bytes == 42)
        #expect(back[0].sourceProfileId == row.sourceProfileId)
    }


    @Test("a spec encodes to the snake_case keys the server reads")
    func encodesSpec() throws {
        let spec = ProfileSpec(
            name: "Work",
            color: "#4f8ef7",
            geometry: WindowGeometry(maxWidth: 1280, maxHeight: 800, minWidth: nil, minHeight: nil),
            settings: .default,
            proxyId: nil
        )
        let json = String(decoding: try encoder.encode(spec), as: UTF8.self)
        #expect(json.contains("\"max_width\""))
        #expect(json.contains("\"hide_automation\""))
        #expect(json.contains("\"extra_args\""))

        // color/geometry/settings nils stay omitted (leave-on-omit / defaults).
        // Attachment ids are always encoded: nil → JSON null so PATCH can detach.
        #expect(json.contains("\"proxy_id\":null"))
        #expect(json.contains("\"identity_id\":null"))
        #expect(!json.contains("min_width"))
    }

    @Test("a draft that clears the proxy encodes null rather than omitting the key")
    func encodesProxyClear() throws {
        var draft = ProfileDraft(profile: try decoder.decode(Profile.self, from: Data(profileJSON.utf8)))
        draft.proxyId = nil
        let json = String(decoding: try encoder.encode(draft.spec), as: UTF8.self)
        #expect(json.contains("\"proxy_id\":null"))
        #expect(json.contains("\"proxy_required\":false"))
    }

    @Test("proxy_required decodes when present, defaults false when absent, and stays true when proxy detached unless cleared")
    func proxyRequiredWireContract() throws {
        let legacy = try decoder.decode(Profile.self, from: Data(profileJSON.utf8))
        #expect(!legacy.proxyRequired)

        let requiredJSON = profileJSON.replacingOccurrences(
            of: "\"proxy_id\": null,",
            with: "\"proxy_id\": null,\n  \"proxy_required\": true,"
        )
        let imported = try decoder.decode(Profile.self, from: Data(requiredJSON.utf8))
        #expect(imported.proxyRequired)
        #expect(imported.proxyId == nil)

        var draft = ProfileDraft(profile: imported)
        let blockedSpecJSON = String(decoding: try encoder.encode(draft.spec), as: UTF8.self)
        #expect(blockedSpecJSON.contains("\"proxy_required\":true"))

        draft.proxyRequired = false
        let allowedSpecJSON = String(decoding: try encoder.encode(draft.spec), as: UTF8.self)
        #expect(allowedSpecJSON.contains("\"proxy_required\":false"))
    }

    @Test("a launch response decodes")
    func decodesLaunched() throws {
        let json = #"{"profile_id":"abc","engine":"chrome","debug_port":9222,"themed":false}"#
        let launched = try decoder.decode(Launched.self, from: Data(json.utf8))
        #expect(launched.profileId == "abc")
        #expect(launched.engine == "chrome")
        #expect(launched.debugPort == 9222)
        #expect(!launched.themed)
    }

    @Test("a proxy decodes, including the credentials-present flag")
    func decodesProxy() throws {
        let json = """
        {
          "id": "9b2f1c40-0000-4000-8000-000000000000",
          "name": "Berlin",
          "kind": "socks5",
          "host": "10.0.0.1",
          "port": 1080,
          "socks_remote_dns": true,
          "expected_country": "DE",
          "expected_ip": null,
          "has_credentials": true
        }
        """
        let proxy = try decoder.decode(ProxyView.self, from: Data(json.utf8))
        #expect(proxy.kind == .socks5)
        #expect(proxy.socksRemoteDns)
        #expect(proxy.expectedCountry == "DE")
        #expect(proxy.hasCredentials)
    }

    @Test("a skin decodes and every enum case is spelled the server's way")
    func decodesSkin() throws {
        let json = #"{"theme":"auto","accent":"indigo","radius":"rounded","density":"comfortable"}"#
        let skin = try decoder.decode(Skin.self, from: Data(json.utf8))
        #expect(skin == .default)

        // `wire_guard` is the one that a naive camelCase conversion would get
        // wrong in both directions.
        #expect(ProxyKind.wireGuard.rawValue == "wire_guard")
        let kinds = try decoder.decode([ProxyKind].self, from: Data(#"["http","socks5","wire_guard"]"#.utf8))
        #expect(kinds == [.http, .socks5, .wireGuard])
    }

    @Test("an error body decodes to the server's message")
    func decodesError() throws {
        let body = try decoder.decode(ServerErrorBody.self, from: Data(#"{"error":"profile name must not be empty"}"#.utf8))
        #expect(body.error == "profile name must not be empty")
    }

    /// Captured from `POST /profiles/{id}/launch` after the proxy row's
    /// credentials were resealed under a different master key. The `error`
    /// sentence is the contract every older client reads; `code` / `subject_id`
    /// / `subject_name` are the additive keys that let the app open the right
    /// proxy editor instead of naming it in prose.
    @Test("a proxy-credential 409 decodes to a typed case with the fix target")
    func decodesProxyCredential409() throws {
        let json = """
        {
          "error": "the stored credentials for proxy 'residential' could not be opened with this installation's key; re-enter the proxy's password and try again",
          "code": "proxy_credential_unlock",
          "subject_id": "0d9a4c2e-6f0b-4c1a-9d3e-7b2f8a5c1d40",
          "subject_name": "residential"
        }
        """
        let body = try decoder.decode(ServerErrorBody.self, from: Data(json.utf8))
        #expect(body.error.contains("re-enter"))
        #expect(body.code == "proxy_credential_unlock")
        #expect(body.subjectId == "0d9a4c2e-6f0b-4c1a-9d3e-7b2f8a5c1d40")
        #expect(body.subjectName == "residential")

        // The same body through APIClient's error path — the exact mapping
        // `raw()` uses: the typed case carries the id (which editor to open)
        // and the name (button label).
        let apiErr = HollowAPIError.from(status: 409, body: body)
        guard case let .proxyCredential(status, message, proxyId, proxyName) = apiErr else {
            Issue.record("expected .proxyCredential, got \(apiErr)")
            return
        }
        #expect(status == 409)
        #expect(message == body.error)
        #expect(proxyId == body.subjectId)
        #expect(proxyName == "residential")
        #expect(apiErr.isConflict)
    }

    /// A 409 from a server that predates the additive keys — or any other
    /// error shape — must decode exactly as it always did, with no typed case
    /// invented for it.
    @Test("a plain conflict body decodes with no fix fields")
    func decodesPlainConflict() throws {
        let body = try decoder.decode(ServerErrorBody.self, from: Data(#"{"error":"proxy is used by 2 profile(s)"}"#.utf8))
        #expect(body.error == "proxy is used by 2 profile(s)")
        #expect(body.code == nil)
        #expect(body.subjectId == nil)
        #expect(body.subjectName == nil)
    }


    // MARK: - Cookies

    /// Captured shape from `GET /profiles/{id}/cookies` / import result items.
    /// Rust `Cookie` uses `#[serde(rename_all = "camelCase")]`; SameSite stays
    /// snake_case (`no_restriction`). The app decoder uses convertFromSnakeCase,
    /// which leaves already-camelCase keys alone.
    @Test("a cookie item decodes from the server's camelCase JSON")
    func decodesCookieItem() throws {
        let json = """
        {
          "name": "hollow_e2e",
          "value": "jar-probe",
          "domain": "example.com",
          "path": "/",
          "expirationDate": 4102444800,
          "session": false,
          "hostOnly": true,
          "httpOnly": false,
          "secure": false,
          "sameSite": "unspecified"
        }
        """
        let cookie = try decoder.decode(CookieItem.self, from: Data(json.utf8))
        #expect(cookie.name == "hollow_e2e")
        #expect(cookie.value == "jar-probe")
        #expect(cookie.domain == "example.com")
        #expect(cookie.path == "/")
        #expect(cookie.expirationDate == 4102444800)
        #expect(!cookie.session)
        #expect(cookie.hostOnly)
        #expect(!cookie.httpOnly)
        #expect(!cookie.secure)
        #expect(cookie.sameSite == .unspecified)
    }

    @Test("a cookie import result decodes accepted and skipped entries")
    func decodesCookieImportResult() throws {
        let json = """
        {
          "cookies": [
            {
              "name": "sid",
              "value": "abc",
              "domain": "example.com",
              "path": "/",
              "expirationDate": 1735689600,
              "session": false,
              "hostOnly": false,
              "httpOnly": true,
              "secure": true,
              "sameSite": "no_restriction"
            }
          ],
          "skipped": [
            { "line": 2, "name": "bad", "reason": "cookie name is empty" }
          ],
          "staged": false
        }
        """
        let result = try decoder.decode(CookieImportResult.self, from: Data(json.utf8))
        #expect(result.cookies.count == 1)
        #expect(result.cookies[0].sameSite == .noRestriction)
        #expect(result.cookies[0].httpOnly)
        #expect(result.skipped.count == 1)
        #expect(result.skipped[0].line == 2)
        #expect(result.skipped[0].name == "bad")
        #expect(result.skipped[0].reason == "cookie name is empty")
        #expect(!result.staged)
    }

    /// The stopped-profile shape: no cookies in a jar, and `staged` saying so.
    /// Captured from `POST /profiles/{id}/cookies/import` on a stopped profile.
    @Test("a staged cookie import result says it was staged")
    func decodesStagedCookieImportResult() throws {
        let json = """
        {
          "cookies": [],
          "skipped": [
            { "line": 3, "name": null, "reason": "expiry is not a number" }
          ],
          "staged": true
        }
        """
        let result = try decoder.decode(CookieImportResult.self, from: Data(json.utf8))
        #expect(result.staged)
        #expect(result.cookies.isEmpty)
        #expect(result.skipped.count == 1)
        #expect(result.skipped[0].line == 3)
        #expect(result.skipped[0].name == nil)
    }

    @Test("a not-running cookie error body matches the shared error shape")
    func decodesCookieNotRunningError() throws {
        let body = try decoder.decode(
            ServerErrorBody.self,
            from: Data(#"{"error":"this profile is not running; launch it first"}"#.utf8)
        )
        #expect(body.error.contains("not running"))
    }

    // MARK: - Proxy editing

    @Test("a proxy input encodes to the shape the server parses")
    func encodesProxyInput() throws {
        let input = ProxyInput(
            name: "Office",
            kind: .socks5,
            host: "proxy.example.com",
            port: 1080,
            username: "bot",
            password: "hunter2",
            socksRemoteDns: true,
            expectedCountry: "NL",
            expectedIp: nil
        )
        let json = String(decoding: try encoder.encode(input), as: UTF8.self)

        #expect(json.contains(#""kind":"socks5""#))
        #expect(json.contains(#""socks_remote_dns":true"#))
        #expect(json.contains(#""expected_country":"NL""#))
        #expect(json.contains(#""password":"hunter2""#))
        // Absent, not empty: the server distinguishes a missing password from
        // a blank one.
        #expect(!json.contains("expected_ip"))
    }

    @Test("a lone username is never sendable, stored password or not")
    func halfConfiguredCredentialsRejected() {
        var draft = ProxyDraft()
        draft.name = "Office"
        draft.host = "proxy.example.com"
        draft.port = "1080"
        draft.username = "bot"
        // `hadStoredCredentials` used to be the escape hatch that let a username
        // through on its own. The server has no such rule, so neither does this.
        draft.hadStoredCredentials = true

        #expect(draft.input == nil)
        #expect(draft.validationMessage == "A username needs a password to go with it.")
    }

    @Test("a lone password is never sendable")
    func passwordWithoutUsernameRejected() {
        var draft = ProxyDraft()
        draft.name = "Office"
        draft.host = "proxy.example.com"
        draft.port = "1080"
        draft.password = "hunter2"

        #expect(draft.input == nil)
        #expect(draft.validationMessage == "A password needs a username to go with it.")
    }

    @Test("a username and a password together are sendable")
    func pairedCredentialsAccepted() {
        var draft = ProxyDraft()
        draft.name = "Office"
        draft.host = "proxy.example.com"
        draft.port = "1080"
        draft.username = "bot"
        draft.password = "hunter2"

        #expect(draft.input?.username == "bot")
        #expect(draft.input?.password == "hunter2")
    }

    @Test("neither username nor password is sendable and clears nothing silently")
    func noCredentialsAccepted() {
        var draft = ProxyDraft()
        draft.name = "Office"
        draft.host = "proxy.example.com"
        draft.port = "1080"

        #expect(draft.input?.username == nil)
        #expect(draft.input?.password == nil)
        #expect(draft.validationMessage == nil)
    }

    @Test("editing a credentialed proxy without retyping the password is flagged as destructive")
    func clearingStoredCredentialIsFlagged() {
        var draft = ProxyDraft()
        draft.id = "8a1b0c3d-2e4f-4a6b-8c0d-1e2f3a4b5c6d"
        draft.name = "Office"
        draft.host = "new.example.com"
        draft.port = "1080"
        draft.hadStoredCredentials = true

        // The host changed, the password did not get retyped, and the server
        // replaces credentials wholesale — so this save destroys the secret and
        // the editor has to say so before it happens.
        #expect(draft.clearsStoredCredentials)
    }

    @Test("retyping the password means nothing is cleared")
    func retypedPasswordIsNotDestructive() {
        var draft = ProxyDraft()
        draft.name = "Office"
        draft.host = "new.example.com"
        draft.port = "1080"
        draft.hadStoredCredentials = true
        draft.username = "bot"
        draft.password = "hunter2"

        #expect(!draft.clearsStoredCredentials)
    }

    @Test("a new proxy cannot be clearing a credential it never had")
    func newProxyNeverClears() {
        var draft = ProxyDraft()
        draft.name = "Office"
        draft.host = "proxy.example.com"
        draft.port = "1080"
        draft.hadStoredCredentials = true

        #expect(draft.isNew)
        #expect(!draft.clearsStoredCredentials)
    }

    @Test("an incomplete draft is not reported as clearing anything")
    func incompleteDraftIsNotDestructive() {
        var draft = ProxyDraft()
        draft.host = "proxy.example.com"
        draft.port = "1080"
        draft.hadStoredCredentials = true

        #expect(draft.input == nil)
        #expect(!draft.clearsStoredCredentials)
    }

    @Test("an out of range port is not sendable")
    func rejectsBadPort() {
        var draft = ProxyDraft()
        draft.name = "Office"
        draft.host = "proxy.example.com"
        draft.port = "70000"

        #expect(draft.parsedPort == nil)
        #expect(draft.input == nil)

        draft.port = "1080"
        #expect(draft.parsedPort == 1080)
    }

    @Test("a blank name or host is not sendable")
    func rejectsMissingRequiredFields() {
        var draft = ProxyDraft()
        draft.name = "   "
        draft.host = "proxy.example.com"
        draft.port = "1080"
        #expect(draft.input == nil)

        draft.name = "Office"
        draft.host = ""
        #expect(draft.input == nil)

        draft.host = "proxy.example.com"
        #expect(draft.input != nil)
    }

    @Test("whitespace is trimmed out of what gets sent")
    func trimsOptionalAndRequiredText() {
        var draft = ProxyDraft()
        draft.name = "  Office  "
        draft.host = "  proxy.example.com  "
        draft.port = " 1080 "
        draft.expectedCountry = "   "
        draft.expectedIp = " 203.0.113.7 "

        let input = draft.input
        #expect(input?.name == "Office")
        #expect(input?.host == "proxy.example.com")
        #expect(input?.port == 1080)
        #expect(input?.expectedCountry == nil)
        #expect(input?.expectedIp == "203.0.113.7")
    }

    @Test("editing an existing proxy keeps its id so the save is an update")
    func draftFromProxyIsAnUpdate() {
        let json = """
        {
          "id": "8a1b0c3d-2e4f-4a6b-8c0d-1e2f3a4b5c6d",
          "name": "Office",
          "kind": "socks5",
          "host": "proxy.example.com",
          "port": 1080,
          "socks_remote_dns": true,
          "expected_country": "DE",
          "expected_ip": null,
          "has_credentials": true
        }
        """
        let proxy = try! decoder.decode(ProxyView.self, from: Data(json.utf8))
        let draft = ProxyDraft(proxy: proxy)

        #expect(!draft.isNew)
        #expect(draft.id == proxy.id)
        #expect(draft.kind == .socks5)
        #expect(draft.port == "1080")
        #expect(draft.hadStoredCredentials)
        // The username is readable and comes back empty here because the wire
        // shape has no username field at all.
        #expect(draft.username.isEmpty)
    }

    @Test("hex colours round trip through the display representation")
    func hexRoundTrip() throws {
        #expect(SwiftUI.Color(hex: "#4f8ef7") != nil)
        #expect(SwiftUI.Color(hex: "#abc") != nil)
        #expect(SwiftUI.Color(hex: "nonsense") == nil)
        #expect(SwiftUI.Color(hex: "#4f8ef7")?.hexString == "#4f8ef7")
        // #abc is #aabbcc, so the short form must widen to the long one.
        #expect(SwiftUI.Color(hex: "#abc")?.hexString == "#aabbcc")
    }

    @Test("server binary resolution finds hollow-api in the checkout")
    func serverBinaryResolution() throws {
        let binary = ServerController.resolveServerBinary()
        #expect(binary != nil)
        if let binary {
            #expect(FileManager.default.isExecutableFile(atPath: binary.path))
        }
    }

    @Test("Browser Use Cloud V4 run response decodes cleanly without date errors")
    func browserUseV4RunDecoding() throws {
        let createResponseJSON = """
        {
          "id": "3c90c3cc-0d44-4b50-8888-8dd25736052a",
          "status": "queued",
          "sessionId": "ses_998877",
          "model": "gpt-5.6-luna",
          "workspaceId": "ws_1234"
        }
        """
        let run = try JSONDecoder().decode(BrowserUseRun.self, from: Data(createResponseJSON.utf8))
        #expect(run.id == "3c90c3cc-0d44-4b50-8888-8dd25736052a")
        #expect(run.status == "queued")
        #expect(run.isRunning)
        #expect(!run.isCompleted)
        #expect(!run.isFailed)
        #expect(run.sessionId == "ses_998877")

        let getRunJSON = """
        {
          "id": "run_completed_123",
          "task": "Find top Hacker News story",
          "status": "completed",
          "result": "Top story is about Swift 6",
          "createdAt": "2026-02-23T15:00:00Z"
        }
        """
        let completed = try JSONDecoder().decode(BrowserUseRun.self, from: Data(getRunJSON.utf8))
        #expect(completed.id == "run_completed_123")
        #expect(completed.isCompleted)
        #expect(!completed.isRunning)
        #expect(completed.result == "Top story is about Swift 6")
        #expect(completed.createdAt == "2026-02-23T15:00:00Z")
    }

    @Test("Browser Use Config migrates legacy bu-ultra model without error")
    func browserUseConfigMigration() throws {
        let legacyJSON = """
        {
          "apiKey": "bu_test_secret_key_123",
          "selectedModel": "bu-ultra",
          "customCdpUrl": ""
        }
        """
        let config = try JSONDecoder().decode(BrowserUseConfig.self, from: Data(legacyJSON.utf8))
        #expect(config.apiKey == "bu_test_secret_key_123")
        #expect(config.selectedModel == .auto)
    }

    @Test("Browser Use API key validator accepts standard keys")
    func browserUseKeyValidation() {
        #expect(APIKeyValidator.validateBrowserUseKey("bu_1234567890abcdef").isValid)
        #expect(APIKeyValidator.validateBrowserUseKey("custom_key_for_bu").isValid)
        #expect(!APIKeyValidator.validateBrowserUseKey("").isValid)
        #expect(!APIKeyValidator.validateBrowserUseKey("short").isValid)
    }


    // MARK: - Identity / Archives (U0–U2 API parity)

    @Test("a geo identity decodes from snake_case server JSON")
    func decodesGeoIdentity() throws {
        let json = """
        {
          "id": "11111111-1111-4111-8111-111111111111",
          "timezone": "Australia/Melbourne",
          "timezone_offset_minutes": 600,
          "language": "en-AU",
          "languages": ["en-AU", "en"],
          "latitude": -37.8136,
          "longitude": 144.9631,
          "accuracy_metres": 100,
          "claimed_os": "macos"
        }
        """
        let identity = try decoder.decode(GeoIdentity.self, from: Data(json.utf8))
        #expect(identity.timezone == "Australia/Melbourne")
        #expect(identity.timezoneOffsetMinutes == 600)
        #expect(identity.claimedOs == .macos)
        #expect(identity.languages == ["en-AU", "en"])
    }

    @Test("a profile spec can attach an identity id")
    func encodesAttachedIds() throws {
        let spec = ProfileSpec(
            name: "Work",
            color: "#4f8ef7",
            geometry: nil,
            settings: nil,
            proxyId: nil,
            identityId: "11111111-1111-4111-8111-111111111111"
        )
        let json = String(decoding: try encoder.encode(spec), as: UTF8.self)
        #expect(json.contains("\"identity_id\""))
        #expect(json.contains("11111111-1111-4111-8111-111111111111"))
        #expect(!json.contains("persona"))
    }

    @Test("an archive export result decodes camelCase wire keys")
    func decodesArchiveExport() throws {
        let json = """
        {
          "path": "archives/abc.zip",
          "bytes": 4096,
          "sourceProfileId": "cbf061a8-5f42-45db-8b28-f29cbf343a86"
        }
        """
        let exported = try decoder.decode(ArchiveExport.self, from: Data(json.utf8))
        #expect(exported.path == "archives/abc.zip")
        #expect(exported.bytes == 4096)
        #expect(exported.sourceProfileId == "cbf061a8-5f42-45db-8b28-f29cbf343a86")
    }

    @Test("an archive inspect view decodes camelCase wire keys")
    func decodesArchiveInspect() throws {
        let json = """
        {
          "manifestVersion": 1,
          "profileName": "Work",
          "sourceProfileId": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
          "fileCount": 12,
          "hasIdentity": false
        }
        """
        let view = try decoder.decode(ArchiveInspectView.self, from: Data(json.utf8))
        #expect(view.profileName == "Work")
        #expect(view.fileCount == 12)
        #expect(!view.hasIdentity)
    }

    @Test("cookie export formats match the server query alphabet")
    func cookieExportFormats() {
        #expect(CookieExportFormat.netscape.rawValue == "netscape")
        #expect(CookieExportFormat.json.rawValue == "json")
        #expect(CookieExportFormat.netscape.fileExtension == "txt")
    }

    @Test("MCP binary resolution resolves hollow-mcp rather than hollow-api")
    func mcpBinaryResolution() {
        let mcpBinary = ServerController.resolveMcpBinary()
        #expect(mcpBinary?.lastPathComponent == "hollow-mcp")
    }

    @Test("MCP tool catalogue lists all 70 server tools")
    @MainActor
    func mcpToolsCatalogueParity() {
        let names = Set(AgentsView.mcpTools.map(\.0))
        #expect(AgentsView.mcpTools.count == 70)
        #expect(names.count == 70)
        for expected in [
            "list_profiles", "get_profile", "create_profile", "update_profile", "delete_profile",
            "launch_profile", "stop_profile", "list_running", "fingerprint_profile",
            "list_proxies", "get_proxy", "create_proxy", "update_proxy", "delete_proxy",
            "list_identities", "get_identity", "create_identity", "update_identity", "delete_identity",
            "list_cookies", "import_cookies", "delete_cookie", "clear_cookies", "export_cookies",
            "export_profile", "inspect_archive", "import_archive",
            "get_appearance", "set_appearance",
            "run_task", "list_tasks", "get_task", "cancel_task", "resume_task",
            "get_agent_config", "set_agent_config",
            "list_vault_secrets", "create_vault_secret", "update_vault_secret", "delete_vault_secret",
            "open_session", "list_sessions", "get_session", "close_session",
            "session_observe", "session_act", "session_tabs",
            "session_watch_network", "session_read_network",
            "session_start_recording", "session_stop_recording",
            "list_playbooks", "get_playbook", "create_playbook", "update_playbook", "delete_playbook",
            "run_playbook", "promote_playbook_heals", "discard_playbook_heals",
            "start_batch", "list_batches", "get_batch", "cancel_batch",
            "test_proxy", "profile_coherence_audit", "profile_coherence_fix",
            "profile_coherence_history", "profile_purge_waf_cookies",
            "inspect_cookies", "set_profile_lifecycle",
        ] {
            #expect(names.contains(expected), "missing \(expected)")
        }
    }

    @Test("decodes proxy wire telemetry, lifecycle state, matrix history, and cookie jar inspection")
    func decodesDiagnosticsLifecycleAndCookieGrading() throws {
        let probeJSON = """
        {
          "ok": true,
          "stage": "ok",
          "tcp_ms": 14,
          "total_ms": 112,
          "tcp_ok": true,
          "tunnel_ok": true,
          "auth_used": true,
          "egress": {
            "ip": "198.51.100.42",
            "country": "AU",
            "city": "Sydney",
            "asn": "AS1221 Telstra",
            "ip_class": "residential_or_isp"
          },
          "ip_class": "residential_or_isp",
          "wire": {
            "connect_ms": 14,
            "round_trip_ms": 96,
            "tls_version": "TLSv1_3",
            "alpn_protocol": "h2",
            "echo_ja4": "t13d1516h2_8daaf6152771_b186095e22b6",
            "multi_hop_rtt_suspect": false
          },
          "expectations_matched": true,
          "message": "Tunnel verified via 198.51.100.42 (Sydney, AU)"
        }
        """
        let probe = try decoder.decode(ProxyTestReport.self, from: Data(probeJSON.utf8))
        #expect(probe.ipClass == "residential_or_isp")
        #expect(probe.wire?.tlsVersion == "TLSv1_3")
        #expect(probe.wire?.echoJa4 == "t13d1516h2_8daaf6152771_b186095e22b6")
        #expect(probe.wire?.multiHopRttSuspect == false)

        let inspectionJSON = """
        {
          "format": "json",
          "grade": "B",
          "score": 82.0,
          "totalCookies": 5,
          "validCookies": 5,
          "skippedCount": 0,
          "expiredCount": 1,
          "sessionCookieCount": 1,
          "persistentCookieCount": 4,
          "distinctDomains": 2,
          "topDomains": ["example.com"],
          "wafTokens": [{"name": "cf_clearance", "domain": "example.com", "vendor": "Cloudflare"}],
          "uniformTtlBurstSuspect": false,
          "warnings": ["1 WAF clearance cookie(s) detected"],
          "sanitizedNetscape": "# Netscape HTTP Cookie File\\n",
          "skipped": []
        }
        """
        let inspection = try decoder.decode(CookieJarInspection.self, from: Data(inspectionJSON.utf8))
        #expect(inspection.grade == "B")
        #expect(inspection.wafTokens.count == 1)
        #expect(inspection.sanitizedNetscape != nil)

        let historyJSON = """
        [{
          "id": "mtx_01",
          "profile_id": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
          "created_at": "2026-11-27T10:00:00Z",
          "mode": "offline",
          "score": 91.5,
          "band": "ready",
          "l1": 95.0,
          "l2": 90.0,
          "l3": 92.0,
          "l4": 88.0,
          "gate_multiplier": 1.0,
          "card_term": 1.0,
          "short_report": "Score 91.5/100 (ready)"
        }]
        """
        let history = try decoder.decode([MatrixRunRow].self, from: Data(historyJSON.utf8))
        #expect(history.count == 1)
        #expect(history[0].band == "ready")
    }

    @Test("an agent task spec encodes max_steps when set")
    func encodesAgentTaskSpecWithMaxSteps() throws {
        let spec = AgentTaskSpec(
            task: "open example",
            url: "https://example.com",
            maxSteps: 15,
            credentials: []
        )
        let json = String(decoding: try encoder.encode(spec), as: UTF8.self)
        #expect(json.contains(#""max_steps":15"#))
        #expect(json.contains(#""url":"https:\/\/example.com""#) || json.contains(#""url":"https://example.com""#))
    }

    @Test("proxy quick-paste parser handles URI, user:pass@host:port, host:port:user:pass, and host:port")
    func proxyQuickPasteParsing() {
        var socks = ProxyDraft()
        let okSocks = socks.applyQuickPaste("socks5://alice:s3cret@198.51.100.12:1080")
        #expect(okSocks)
        #expect(socks.kind == .socks5)
        #expect(socks.socksRemoteDns)
        #expect(socks.host == "198.51.100.12")
        #expect(socks.port == "1080")
        #expect(socks.username == "alice")
        #expect(socks.password == "s3cret")
        #expect(socks.name == "198.51.100.12")
        #expect(socks.input != nil)

        var colonFormat = ProxyDraft()
        colonFormat.name = "Residential DE"
        let okColon = colonFormat.applyQuickPaste("de.proxy.example:8080:user123:pass:with:colons")
        #expect(okColon)
        #expect(colonFormat.name == "Residential DE")
        #expect(colonFormat.host == "de.proxy.example")
        #expect(colonFormat.port == "8080")
        #expect(colonFormat.username == "user123")
        #expect(colonFormat.password == "pass:with:colons")
        #expect(colonFormat.input != nil)

        var atFormat = ProxyDraft()
        let okAt = atFormat.applyQuickPaste("bob:hunter2@proxy.internal:3128")
        #expect(okAt)
        #expect(atFormat.host == "proxy.internal")
        #expect(atFormat.port == "3128")
        #expect(atFormat.username == "bob")
        #expect(atFormat.password == "hunter2")

        var slashInColonPass = ProxyDraft()
        let okSlashColon = slashInColonPass.applyQuickPaste("89.105.210.197:1080:user1:ab/cd/ef")
        #expect(okSlashColon)
        #expect(slashInColonPass.host == "89.105.210.197")
        #expect(slashInColonPass.port == "1080")
        #expect(slashInColonPass.username == "user1")
        #expect(slashInColonPass.password == "ab/cd/ef")

        var slashInUriPass = ProxyDraft()
        let okSlashUri = slashInUriPass.applyQuickPaste("socks5://user1:ab/cd@89.105.210.197:1080/ignored")
        #expect(okSlashUri)
        #expect(slashInUriPass.kind == .socks5)
        #expect(slashInUriPass.host == "89.105.210.197")
        #expect(slashInUriPass.port == "1080")
        #expect(slashInUriPass.username == "user1")
        #expect(slashInUriPass.password == "ab/cd")

        var hostPortOnly = ProxyDraft()
        let okWg = hostPortOnly.applyQuickPaste("wireguard://10.8.0.1:51820")
        #expect(okWg)
        #expect(hostPortOnly.kind == .wireGuard)
        #expect(hostPortOnly.host == "10.8.0.1")
        #expect(hostPortOnly.port == "51820")
        #expect(hostPortOnly.username.isEmpty)
        #expect(hostPortOnly.password.isEmpty)

        var invalid = ProxyDraft()
        let badEmpty = invalid.applyQuickPaste("")
        let badHost = invalid.applyQuickPaste("not-a-proxy")
        let badPort = invalid.applyQuickPaste("host:99999")
        let badScheme = invalid.applyQuickPaste("ftp://host:21")
        #expect(!badEmpty)
        #expect(!badHost)
        #expect(!badPort)
        #expect(!badScheme)
    }

    @Test("geo identity presets populate valid IdentityInput payloads")
    func geoIdentityPresetsValid() {
        #expect(GeoIdentityPreset.all.count == 10)
        for preset in GeoIdentityPreset.all {
            var draft = IdentityDraft()
            draft.applyPreset(preset)
            let input = draft.input
            #expect(input != nil, "preset \(preset.id) must produce a valid IdentityInput")
            #expect(input?.timezone == preset.timezone)
            #expect(input?.language == preset.language)
        }
    }

    @Test("ProfileDetailTab consolidates into 5 tabs")
    func profileDetailTabConsolidation() {
        #expect(ProfileDetailTab.allCases == [.overview, .agent, .browser, .cookies, .fingerprint])
    }

    @Test("HardwareFootprintPreset applies coherent settings and round-trips snake_case JSON")
    func hardwareFootprintPresetsRoundTrip() throws {
        #expect(HardwareFootprintPreset.macosPresets.count == 15)
        #expect(HardwareFootprintPreset.windowsPresets.count == 15)
        #expect(HardwareFootprintPreset.mobilePresets.count == 15)
        #expect(HardwareFootprintPreset.linuxPresets.count == 3)
        #expect(HardwareFootprintPreset.desktopPresets.count == 33)
        #expect(HardwareFootprintPreset.all.count == 48)
        #expect(HardwareFootprintPreset.commonPool.count == 30)
        let allIds = HardwareFootprintPreset.catalog.map(\.id)
        #expect(allIds.count == HardwareFootprintPreset.all.count + HardwareFootprintPreset.commonPool.count)
        for item in HardwareFootprintPreset.catalog {
            #expect(item.userAgent.contains("Chrome/146.0.0.0"))
            #expect(!item.userAgent.contains("Chrome/157"))
            #expect(!item.userAgent.contains("Chrome/158"))
            if item.userAgent.contains("Edg/") {
                #expect(item.userAgent.contains("Edg/146.0.0.0"))
            }
            #expect(item.hardwareConcurrency >= 4 && item.hardwareConcurrency <= 32)
            #expect(item.deviceMemory == 8)
            #expect(item.windowWidth > 0 && item.windowHeight > 0)
            switch item.platform {
            case "macOS":
                #expect(item.userAgent.contains("Macintosh"))
                #expect(item.webglRenderer.contains("Apple"))
            case "Windows":
                #expect(item.userAgent.contains("Windows NT"))
                #expect(item.webglRenderer.contains("Direct3D11"))
            case "Linux":
                #expect(item.userAgent.contains("Linux x86_64"))
                #expect(item.webglRenderer.contains("OpenGL"))
            case "Android":
                #expect(item.userAgent.contains("Android"))
                #expect(item.webglRenderer.contains("OpenGL ES"))
            default:
                Issue.record("Unexpected preset platform: \(item.platform)")
            }
        }
        var settings = BrowserSettings.default
        var geometry = WindowGeometry(maxWidth: nil, maxHeight: nil, minWidth: nil, minHeight: nil)
        #expect(!settings.hasHardwareFootprint)

        let preset = try #require(HardwareFootprintPreset.all.first { $0.id == "win11-rtx3060" })
        preset.apply(to: &settings, geometry: &geometry, enableNoise: true)

        #expect(settings.hasHardwareFootprint)
        #expect(settings.hardwareConcurrency == 8)
        #expect(settings.deviceMemory == 8)
        #expect(settings.webglVendor == "Google Inc. (NVIDIA)")
        #expect(settings.webglRenderer?.contains("RTX 3060") == true)
        #expect(settings.canvasNoise)
        #expect(settings.audioNoise)
        #expect(settings.clientRectsNoise)
        #expect(settings.mediaDevicesSpoof)
        #expect(settings.screenWidth == 1920)
        #expect(settings.screenHeight == 1080)
        #expect(settings.noiseSeed != nil)
        #expect(geometry.maxWidth == 1920)
        #expect(geometry.maxHeight == 1080)

        let data = try encoder.encode(settings)
        let jsonString = try #require(String(data: data, encoding: .utf8))
        #expect(jsonString.contains("\"hardware_concurrency\":8"))
        #expect(jsonString.contains("\"device_memory\":8"))
        #expect(jsonString.contains("\"webgl_vendor\":\"Google Inc. (NVIDIA)\""))
        #expect(jsonString.contains("\"canvas_noise\":true"))
        #expect(jsonString.contains("\"audio_noise\":true"))
        #expect(jsonString.contains("\"client_rects_noise\":true"))
        #expect(jsonString.contains("\"media_devices_spoof\":true"))
        #expect(jsonString.contains("\"screen_width\":1920"))
        #expect(jsonString.contains("\"screen_height\":1080"))

        let decoded = try decoder.decode(BrowserSettings.self, from: data)
        #expect(decoded == settings)

        #expect(HardwareFootprintPreset.defaultFor(claimedOs: .macos).id == "macos-m3-pro")
        #expect(HardwareFootprintPreset.defaultFor(claimedOs: .windows).id == "win11-rtx3060")
        #expect(HardwareFootprintPreset.defaultFor(claimedOs: .linux).id == "linux-radeon")

        // Verify randomCommon generates common 8GB/8-core fingerprints and never picks mobile for desktop
        for _ in 0..<25 {
            let winRandom = HardwareFootprintPreset.randomCommon(for: .windows)
            #expect(winRandom.platform == "Windows")
            #expect(winRandom.deviceMemory == 8)
            #expect(winRandom.hardwareConcurrency == 8)

            let macRandom = HardwareFootprintPreset.randomCommon(for: .macos)
            #expect(macRandom.platform == "macOS")
            #expect(macRandom.deviceMemory == 8)
            #expect(macRandom.hardwareConcurrency == 8)

            let anyDesktop = HardwareFootprintPreset.randomCommon(for: nil)
            #expect(anyDesktop.platform == "Windows" || anyDesktop.platform == "macOS")
            #expect(anyDesktop.deviceMemory == 8)
        }

        // Verify all UserAgentPresets are Chromium-compatible and carry 8GB common footprints
        for uaPreset in UserAgentPreset.all {
            #expect(uaPreset.userAgent.contains("Chrome/146.0.0.0"))
            #expect(!uaPreset.userAgent.contains("Chrome/157"))
            #expect(!uaPreset.userAgent.contains("Chrome/158"))
            #expect(uaPreset.footprint.userAgent.contains("Chrome/146.0.0.0"))
            #expect(uaPreset.footprint.deviceMemory == 8)
            #expect(uaPreset.footprint.hardwareConcurrency == 8)
        }

        settings.clearHardwareFootprint()
        #expect(!settings.hasHardwareFootprint)
        #expect(settings.screenWidth == nil)
        #expect(settings.screenHeight == nil)
        #expect(!settings.clientRectsNoise)
        #expect(!settings.mediaDevicesSpoof)
    }

    @Test("BrowserSettings encodes nil homepage as explicit null and preserves it on decode")
    func browserSettingsHomepageNullRoundTrip() throws {
        var settings = BrowserSettings.default
        settings.homepage = nil
        let encoded = try encoder.encode(settings)
        let json = try #require(String(data: encoded, encoding: .utf8))
        #expect(json.contains(#""homepage":null"#))

        let decoded = try decoder.decode(BrowserSettings.self, from: encoded)
        #expect(decoded.homepage == nil)

        // Legacy payload omitting `homepage` still defaults to about:blank.
        let legacy = try decoder.decode(BrowserSettings.self, from: Data(#"{}"#.utf8))
        #expect(legacy.homepage == "about:blank")
        #expect(!legacy.hideAutomation)
    }

    @Test("ProfileDraft validates geometry and defaults spec to 1512x982")
    func profileDraftDefaultsAndValidation() {
        var draft = ProfileDraft()
        draft.name = "Work"
        #expect(draft.isValid)
        #expect(draft.geometry.maxWidth == 1512)
        #expect(draft.geometry.maxHeight == 982)

        draft.geometry.maxWidth = nil
        draft.geometry.maxHeight = nil
        #expect(draft.spec.geometry?.maxWidth == 1512)
        #expect(draft.spec.geometry?.maxHeight == 982)

        draft.geometry.minWidth = 2000
        draft.geometry.maxWidth = 1200
        #expect(!draft.isValid)
    }

    @Test("ProxyDraft validates host characters and clears socksRemoteDns on non-SOCKS5")
    func proxyDraftValidationAndRemoteDns() {
        var draft = ProxyDraft()
        draft.name = "BadHost"
        draft.kind = .http
        draft.socksRemoteDns = true
        draft.host = "bad host"
        draft.port = "8080"
        #expect(draft.input == nil)
        #expect(draft.validationMessage?.contains("whitespace") == true)

        draft.host = "good.example"
        let input = draft.input
        #expect(input != nil)
        #expect(input?.socksRemoteDns == false)
    }

    @Test("IdentityDraft enforces coordinate and timezone offset bounds")
    func identityDraftBounds() {
        var draft = IdentityDraft()
        #expect(draft.input != nil)

        draft.latitude = "95"
        #expect(draft.input == nil)
        #expect(draft.validationMessage?.contains("90") == true)

        draft.latitude = "-37.8"
        draft.longitude = "-200"
        #expect(draft.input == nil)
        #expect(draft.validationMessage?.contains("180") == true)

        draft.longitude = "144.9"
        draft.timezoneOffsetMinutes = "900"
        #expect(draft.input == nil)
        #expect(draft.validationMessage?.contains("840") == true)
    }

    @Test("HardwareFootprintPreset preserves existing custom acceptLanguages")
    func presetPreservesAcceptLanguages() throws {
        var settings = BrowserSettings.default
        settings.acceptLanguages = "de-DE,de;q=0.9,en-US;q=0.8"
        var geometry = WindowGeometry(maxWidth: nil, maxHeight: nil, minWidth: nil, minHeight: nil)
        let preset = try #require(HardwareFootprintPreset.all.first)
        preset.apply(to: &settings, geometry: &geometry)
        #expect(settings.acceptLanguages == "de-DE,de;q=0.9,en-US;q=0.8")
    }

    @Test("FingerprintSnapshot decodes plugins array and screen_avail_width from validator payload")
    func fingerprintSnapshotDecodesPlugins() throws {
        let json = """
        {
          "user_agent": "Mozilla/5.0",
          "platform": "MacIntel",
          "plugins": ["PDF Viewer", "Chrome PDF Viewer"],
          "screen_avail_width": 1440
        }
        """
        let snap = try decoder.decode(FingerprintSnapshot.self, from: Data(json.utf8))
        #expect(snap.effectivePluginsCount == 2)
        #expect(snap.screenAvailWidth == 1440)
    }

    @Test("ProfileDraft.selectProxy atomically attaches proxy_id and enables proxy_required")
    func profileDraftSelectProxyAttachesAndEncodes() throws {
        final class DraftBox: @unchecked Sendable {
            var value: ProfileDraft?
            init(_ value: ProfileDraft) { self.value = value }
        }
        let initial = ProfileDraft(profile: Profile(
            id: "a96ec6ce-0d44-46cb-ba44-5bf05aac9747",
            name: "joe2",
            identityId: nil,
            proxyId: nil,
            proxyRequired: false,
            color: "#4f8ef7",
            geometry: WindowGeometry(maxWidth: 1512, maxHeight: 982, minWidth: nil, minHeight: nil),
            settings: .default,
            createdAt: "2026-11-23T00:00:00Z",
            updatedAt: "2026-11-23T00:00:00Z"
        ))
        let box = DraftBox(initial)
        let proxyId = "4daa8dfb-a7a5-4ee0-a265-9349fe32508f"

        // Simulate the live-backed draft binding used by ProfileDetailView.
        let binding = Binding<ProfileDraft>(
            get: { box.value ?? initial },
            set: { box.value = $0 }
        )
        var updated = binding.wrappedValue
        updated.selectProxy(proxyId)
        binding.wrappedValue = updated

        #expect(box.value?.proxyId == proxyId)
        #expect(box.value?.proxyRequired == true)

        let data = try encoder.encode(try #require(box.value).spec)
        let object = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        #expect(object["proxy_id"] as? String == proxyId)
        #expect(object["proxy_required"] as? Bool == true)

        // Detaching sets proxy_id to explicit JSON null while keeping proxyRequired until explicitly cleared.
        var detached = binding.wrappedValue
        detached.selectProxy(nil)
        binding.wrappedValue = detached
        #expect(box.value?.proxyId == nil)
        #expect(box.value?.proxyRequired == true)

        let detachData = try encoder.encode(try #require(box.value).spec)
        let detachObject = try #require(JSONSerialization.jsonObject(with: detachData) as? [String: Any])
        #expect(detachObject["proxy_id"] is NSNull)
    }

    @Test("AgentConfigHealth decodes healthy and non-JSON error snake_case server payloads")
    func agentConfigHealthDecodesSnakeCase() throws {
        let okJson = Data(#"""
        {
          "reachable": true,
          "configured": true,
          "base_url": "http://127.0.0.1:11434/v1",
          "model": "qwen2.5-vl:32b",
          "status_code": 200,
          "latency_ms": 42
        }
        """#.utf8)
        let healthy = try decoder.decode(AgentConfigHealth.self, from: okJson)
        #expect(healthy.reachable == true)
        #expect(healthy.configured == true)
        #expect(healthy.baseUrl == "http://127.0.0.1:11434/v1")
        #expect(healthy.model == "qwen2.5-vl:32b")
        #expect(healthy.statusCode == 200)
        #expect(healthy.latencyMs == 42)
        #expect(healthy.error == nil)

        let badJson = Data(#"""
        {
          "reachable": false,
          "configured": true,
          "base_url": "https://proxy.example/v1",
          "model": "gpt-4o",
          "status_code": 502,
          "latency_ms": 118,
          "error": "reply was not JSON (status 502 Bad Gateway, content-type text/html, body: \"<html>Bad Gateway</html>\")"
        }
        """#.utf8)
        let failed = try decoder.decode(AgentConfigHealth.self, from: badJson)
        #expect(failed.reachable == false)
        #expect(failed.statusCode == 502)
        #expect(failed.latencyMs == 118)
        #expect(failed.error?.contains("text/html") == true)
    }

    @Test("License verification wire contract, key normalization, and offline grace window")
    func licenseVerifyWireContractAndValidation() throws {
        #expect(LicenseClient.isValidEmail("Alice@HollowBrowser.com "))
        #expect(!LicenseClient.isValidEmail("not-an-email"))
        #expect(LicenseClient.normalizeAccessKey(" hlw-abcd-2345-efgh-6789 ") == "HLW-ABCD-2345-EFGH-6789")
        #expect(LicenseClient.isValidAccessKeyFormat("hlw-abcd-2345-efgh-6789"))
        #expect(!LicenseClient.isValidAccessKeyFormat("HLW-0000-1111-OOOO-IIII"))
        #expect(!LicenseClient.isValidAccessKeyFormat("invalid"))

        let okJson = Data(#"""
        {
          "valid": true,
          "status": "active",
          "message": null,
          "plan": "hollow-macos",
          "keyPrefix": "HLW-ABCD",
          "customerEmailMasked": "a***@example.com",
          "currentPeriodEnd": 1800000000,
          "cancelAtPeriodEnd": false,
          "verifiedAt": "2026-11-25T00:00:00.000Z"
        }
        """#.utf8)
        let ok = try JSONDecoder().decode(LicenseVerifyResponse.self, from: okJson)
        #expect(ok.valid)
        #expect(ok.status == "active")
        #expect(ok.keyPrefix == "HLW-ABCD")
        #expect(ok.plan == "hollow-macos")

        let mismatchJson = Data(#"""
        {
          "valid": false,
          "status": "email_mismatch",
          "message": "The billing email entered does not match this Access Key."
        }
        """#.utf8)
        let mismatch = try JSONDecoder().decode(LicenseVerifyResponse.self, from: mismatchJson)
        #expect(!mismatch.valid)
        #expect(mismatch.status == "email_mismatch")
        #expect(mismatch.message?.contains("billing email") == true)

        let fresh = LicenseSession(
            email: "alice@example.com",
            keyPrefix: "HLW-ABCD",
            plan: "hollow-macos",
            status: "active",
            customerEmailMasked: "a***@example.com",
            currentPeriodEnd: 1800000000,
            cancelAtPeriodEnd: false,
            lastVerifiedAt: Date()
        )
        #expect(fresh.isWithinOfflineGracePeriod)

        let stale = LicenseSession(
            email: "alice@example.com",
            keyPrefix: "HLW-ABCD",
            plan: "hollow-macos",
            status: "active",
            customerEmailMasked: "a***@example.com",
            currentPeriodEnd: 1800000000,
            cancelAtPeriodEnd: false,
            lastVerifiedAt: Date().addingTimeInterval(-(LicenseSession.offlineGraceInterval + 60))
        )
        #expect(!stale.isWithinOfflineGracePeriod)
    }

    @Test("CoherenceReport decodes 10-gate G1..G10 payload and card_term snake_case")
    func coherenceReportDecodesTenGatesAndCardTerm() throws {
        let json = Data(#"""
        {
          "score": 91.4,
          "band": "ready",
          "pillars": {
            "ip_network": 24.0,
            "transport_wire": 25.0,
            "browser_hardware": 24.4,
            "storage_maturity": 18.0,
            "additive_baseline": 91.4
          },
          "gate_product": 1.0,
          "gates": [
            {"id": "G1", "name": "Direct egress disabled", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "ok", "remedy": null},
            {"id": "G2", "name": "WebRTC protected", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "ok", "remedy": null},
            {"id": "G3", "name": "Geo-locale aligned", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "ok", "remedy": null},
            {"id": "G4", "name": "OS-GPU parity", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "ok", "remedy": null},
            {"id": "G5", "name": "Storage coherence", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "ok", "remedy": null},
            {"id": "G6", "name": "Workspace IP uniqueness", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "ok", "remedy": null},
            {"id": "G7", "name": "Automation concealed", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "ok", "remedy": null},
            {"id": "G8", "name": "Billing-geo alignment", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "neutral", "remedy": null},
            {"id": "G9", "name": "Card velocity cooldown", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "neutral", "remedy": null},
            {"id": "G10", "name": "3DS & human cadence", "multiplier": 1.0, "status": "pass", "remediation_code": "OK", "summary": "neutral", "remedy": null}
          ],
          "card_term": 1.0,
          "crowd_similarity_pct": 94.0,
          "storage": {
            "cookies_db_found": true,
            "total_cookies": 12,
            "distinct_hosts": 4,
            "cookie_age_span_hours": 48.0,
            "updated_cookie_count": 3,
            "partitioned_cookie_count": 1,
            "v20_abe_cookie_count": 0,
            "cookie_robot_burst_detected": false,
            "local_storage_present": true,
            "indexed_db_present": true,
            "storage_decoupled": false,
            "waf_tokens": [],
            "is_day_zero_cold": false
          },
          "workspace_collision": {
            "shared_endpoint": null,
            "colliding_profiles": [],
            "is_cgnat": false
          },
          "live_cdp_included": true,
          "amiunique": {
            "checked": true,
            "reachable": true,
            "url": "https://amiunique.org/fingerprint",
            "verdict": "Consistent desktop Chrome fingerprint",
            "is_unique": false,
            "http_user_agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            "js_user_agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            "http_accept_language": "en-US,en;q=0.9",
            "js_languages": ["en-US", "en"],
            "sec_ch_ua_platform": "\"macOS\"",
            "js_platform": "MacIntel",
            "timezone": "America/New_York",
            "webgl_vendor": "Google Inc. (Apple)",
            "webgl_renderer": "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            "screen_resolution": "1512×982 · 24-bit",
            "anomalies": []
          },
          "disclaimer": "Heuristic pre-flight."
        }
        """#.utf8)
        let report = try decoder.decode(CoherenceReport.self, from: json)
        #expect(report.band == .ready)
        #expect(report.gates.count == 10)
        #expect(report.gates.last?.id == "G10")
        #expect(report.cardTerm == 1.0)
        #expect(report.crowdSimilarityPct == 94.0)
        #expect(report.liveCdpIncluded == true)
        #expect(report.amiunique?.reachable == true)
        #expect(report.amiunique?.httpAcceptLanguage == "en-US,en;q=0.9")
        #expect(report.amiunique?.jsPlatform == "MacIntel")
        #expect(report.auditFindings.isEmpty)
        #expect(report.autoFixableCount == 0)
    }

    @Test("CoherenceFixResult decodes short_report, audit_findings, and before/after scores")
    func coherenceFixResultDecodesSnakeCase() throws {
        let json = Data(#"""
        {
          "profile": {
            "id": "a96ec6ce-0d44-46cb-ba44-5bf05aac9747",
            "name": "Alpha",
            "identity_id": null,
            "proxy_id": null,
            "proxy_required": true,
            "color": "#4f8ef7",
            "geometry": { "max_width": 1512, "max_height": 982 },
            "settings": { "hide_automation": true, "hardware_concurrency": 8, "device_memory": 8 },
            "created_at": "2026-11-24T00:00:00Z",
            "updated_at": "2026-11-24T00:00:01Z"
          },
          "applied_fixes": ["Enabled automation concealment (hide_automation)"],
          "purged_waf_tokens": 0,
          "before_score": 48.2,
          "after_score": 89.5,
          "report": {
            "score": 89.5,
            "band": "ready",
            "pillars": {
              "ip_network": 80.0,
              "transport_wire": 88.0,
              "browser_hardware": 96.0,
              "storage_maturity": 78.0,
              "additive_baseline": 89.5
            },
            "gate_product": 1.0,
            "gates": [],
            "card_term": 1.0,
            "storage": {
              "cookies_db_found": false,
              "total_cookies": 0,
              "distinct_hosts": 0,
              "cookie_age_span_hours": 0.0,
              "updated_cookie_count": 0,
              "partitioned_cookie_count": 0,
              "v20_abe_cookie_count": 0,
              "cookie_robot_burst_detected": false,
              "local_storage_present": false,
              "indexed_db_present": false,
              "storage_decoupled": false,
              "waf_tokens": [],
              "is_day_zero_cold": true
            },
            "workspace_collision": {
              "shared_endpoint": null,
              "colliding_profiles": [],
              "is_cgnat": false
            },
            "live_cdp_included": false,
            "disclaimer": "Diagnostic only.",
            "audit_findings": [
              {
                "id": "hide_automation_disabled",
                "category": "browser",
                "severity": "warning",
                "title": "Automation concealment is disabled",
                "detail": "navigator.webdriver remains exposed.",
                "auto_fixable": true,
                "fix_action": "Enable hide_automation."
              }
            ],
            "auto_fixable_count": 1,
            "short_report": "89.5/100 (READY · Offline Pre-Launch) — 0 fatal, 1 warning(s)."
          }
        }
        """#.utf8)
        let fix = try decoder.decode(CoherenceFixResult.self, from: json)
        #expect(fix.beforeScore == 48.2)
        #expect(fix.afterScore == 89.5)
        #expect(fix.appliedFixes.count == 1)
        #expect(fix.report.auditFindings.count == 1)
        #expect(fix.report.autoFixableCount == 1)
        #expect(fix.report.shortReport.contains("89.5/100"))
    }

    @Test("ProxyTestReport decodes full multi-stage probe payload")
    func decodesProxyTestReport() throws {
        let json = Data(#"""
        {
          "ok": true,
          "stage": "ok",
          "tcp_ms": 84,
          "total_ms": 412,
          "tcp_ok": true,
          "tunnel_ok": true,
          "auth_used": true,
          "egress": {
            "ip": "123.208.217.91",
            "country": "AU",
            "city": "Perth",
            "region": "Western Australia",
            "timezone": "Australia/Perth",
            "asn": "AS135887 Belong"
          },
          "expectations_matched": true,
          "message": "Verified via HTTP CONNECT + auth in 412 ms (TCP 84 ms) · Exit 123.208.217.91 (Perth, AU · Australia/Perth · AS135887 Belong)."
        }
        """#.utf8)
        let report = try decoder.decode(ProxyTestReport.self, from: json)
        #expect(report.ok)
        #expect(report.stage == "ok")
        #expect(report.tcpMs == 84)
        #expect(report.totalMs == 412)
        #expect(report.tcpOk)
        #expect(report.tunnelOk)
        #expect(report.authUsed)
        #expect(report.egress?.ip == "123.208.217.91")
        #expect(report.egress?.country == "AU")
        #expect(report.egress?.city == "Perth")
        #expect(report.egress?.region == "Western Australia")
        #expect(report.egress?.timezone == "Australia/Perth")
        #expect(report.egress?.asn == "AS135887 Belong")
        #expect(report.expectationsMatched == true)
    }

    @Test("editing a saved credentialed proxy preserves stored credentials by default")
    func savedCredentialedProxyPreservesCredentialsByDefault() throws {
        let json = """
        {
          "id": "8a1b0c3d-2e4f-4a6b-8c0d-1e2f3a4b5c6d",
          "name": "joefortune",
          "kind": "http",
          "host": "proxy.example.com",
          "port": 8080,
          "socks_remote_dns": false,
          "expected_country": "AU",
          "expected_ip": null,
          "has_credentials": true
        }
        """
        let proxy = try decoder.decode(ProxyView.self, from: Data(json.utf8))
        var draft = ProxyDraft(proxy: proxy)
        draft.expectedCountry = "US"

        #expect(draft.preserveStoredCredentials)
        #expect(!draft.clearsStoredCredentials)
        let input = try #require(draft.input)
        #expect(input.preserveCredentials)
        let encoded = String(decoding: try encoder.encode(input), as: UTF8.self)
        #expect(encoded.contains(#""preserve_credentials":true"#))

        draft.preserveStoredCredentials = false
        #expect(draft.clearsStoredCredentials)
        #expect(draft.input?.preserveCredentials == false)
    }

    @Test("quick-pasting a different host without credentials disables preserveStoredCredentials")
    func quickPasteDifferentHostDisablesPreserveCredentials() throws {
        let json = """
        {
          "id": "8a1b0c3d-2e4f-4a6b-8c0d-1e2f3a4b5c6d",
          "name": "joefortune",
          "kind": "http",
          "host": "proxy.example.com",
          "port": 8080,
          "socks_remote_dns": false,
          "expected_country": null,
          "expected_ip": null,
          "has_credentials": true
        }
        """
        let proxy = try decoder.decode(ProxyView.self, from: Data(json.utf8))
        var draft = ProxyDraft(proxy: proxy)
        #expect(draft.preserveStoredCredentials)

        // Same host & port keeps preserveStoredCredentials intact.
        let sameEndpointParsed = draft.applyQuickPaste("socks5://proxy.example.com:8080")
        #expect(sameEndpointParsed)
        #expect(draft.preserveStoredCredentials)

        // Switching to a different host without credentials must stop preserving old credentials.
        let otherEndpointParsed = draft.applyQuickPaste("http://other.example.net:9090")
        #expect(otherEndpointParsed)
        #expect(!draft.preserveStoredCredentials)
        #expect(draft.input?.preserveCredentials == false)
    }

    @Test("decodes profile tabs, vault chips, and encodes co-pilot task spec options")
    func coPilotModelsRoundTrip() throws {
        let tabsJSON = """
        [
          {"id": "TAB_1", "url": "https://app.example.com", "title": "Dashboard", "focused": true, "background": false}
        ]
        """
        let tabs = try decoder.decode([ProfileTabView].self, from: Data(tabsJSON.utf8))
        #expect(tabs.count == 1)
        #expect(tabs[0].focused)
        #expect(tabs[0].title == "Dashboard")

        let vaultJSON = """
        [
          {"id": "vs_1", "alias": "github", "primary_origin": "https://github.com", "handles": ["{{secret:github.username}}", "{{secret:github.password}}"]}
        ]
        """
        let chips = try decoder.decode([VaultSecretChipView].self, from: Data(vaultJSON.utf8))
        #expect(chips.count == 1)
        #expect(chips[0].alias == "github")
        #expect(chips[0].handles.count == 2)

        let spec = AgentTaskSpec(
            task: "Compare @Tab1 and sign in with @vault:github",
            url: nil,
            maxSteps: 12,
            credentials: [],
            requireActionApproval: true,
            targetTabId: "TAB_1"
        )
        let encoded = String(decoding: try encoder.encode(spec), as: UTF8.self)
        #expect(encoded.contains(#""require_action_approval":true"#))
        #expect(encoded.contains(#""target_tab_id":"TAB_1""#))
    }

    @Test("decodes 3-stop agent_presence dial, task workspace, and learned origin trust")
    func calmBrowserPresenceWorkspaceAndTrustRoundTrip() throws {
        var settings = BrowserSettings.default
        #expect(settings.agentPresence == .whisper)
        settings.agentPresence = .coPilot
        let encodedSettings = String(decoding: try encoder.encode(settings), as: UTF8.self)
        #expect(encodedSettings.contains(#""agent_presence":"co_pilot""#))
        let decodedSettings = try decoder.decode(BrowserSettings.self, from: Data(encodedSettings.utf8))
        #expect(decodedSettings.agentPresence == .coPilot)

        let trustJSON = """
        [
          {
            "profile_id": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
            "origin": "https://shop.example.com",
            "autonomy_tier": "auto_reversible",
            "clean_runs": 4,
            "undo_count": 0,
            "yield_count": 0,
            "muted_triggers": ["form_error"],
            "updated_at": "2026-11-29T00:00:00Z"
          }
        ]
        """
        let trust = try decoder.decode([OriginTrustModel].self, from: Data(trustJSON.utf8))
        #expect(trust.count == 1)
        #expect(trust[0].tierLabel == "AUTO + ⌘Z")
        #expect(trust[0].mutedTriggers == ["form_error"])

        let taskJSON = """
        {
          "id": "11111111-2222-3333-4444-555555555555",
          "profile_id": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
          "state": "running",
          "task": "Compare Tokyo flights",
          "steps": [],
          "workspace": {
            "task_id": "11111111-2222-3333-4444-555555555555",
            "profile_id": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
            "goal": "Compare Tokyo flights",
            "milestones": [{"label": "Check ANA", "done": true}, {"label": "Check JAL", "done": false}],
            "entities": [{"key": "ANA", "value": "$710", "source_url": "https://ana.example", "raw_quote": "Total $710", "verified": true}],
            "updated_at": "2026-11-29T00:00:00Z"
          },
          "created_at": "2026-11-29T00:00:00Z",
          "updated_at": "2026-11-29T00:00:00Z"
        }
        """
        let task = try decoder.decode(AgentTaskView.self, from: Data(taskJSON.utf8))
        #expect(task.workspace?.doneCount == 1)
        #expect(task.workspace?.entities.first?.verified == true)
    }

    @Test("decodes studio automation contracts: playbooks with heals, batches, schedules, budget, scoped tokens, and 19+ verb actions")
    @MainActor
    func decodesStudioAutomationContracts() throws {
        let playbookJSON = """
        {
          "id": "pb_1",
          "name": "Expedia Flight Search",
          "description": "Parameterized flight lookup",
          "version": 3,
          "parameters": [{"name": "city", "description": "Destination", "required": true, "default_value": "Tokyo"}],
          "steps": [
            {"step": "navigate", "url": "https://example.com"},
            {"step": "fill", "locator": "role=textbox[name='Destination']", "value": "{{param.city}}"}
          ],
          "on_locator_miss": "heal_and_quarantine",
          "pending_heals": [
            {
              "heal_id": "h_1",
              "step_index": 1,
              "original_locator": "#dest",
              "proposed_locator": "role=textbox[name='Destination']",
              "matched_role": "textbox",
              "matched_name": "Destination",
              "observed_url": "https://example.com",
              "created_at": "2026-11-29T00:00:00Z"
            }
          ]
        }
        """
        let pb = try decoder.decode(PlaybookSummaryView.self, from: Data(playbookJSON.utf8))
        #expect(pb.parameters?.first?.name == "city")
        #expect(pb.steps?.count == 2)
        #expect(pb.pendingHeals?.count == 1)
        #expect(pb.pendingHeals?.first?.matchedRole == "textbox")

        let batchJSON = """
        {
          "id": "batch_1",
          "name": "Morning Fleet Check",
          "state": "running",
          "concurrency": 2,
          "partitions": [
            {"profile_id": "p1", "state": "done", "task_id": "t1", "expected_egress_ip": "198.51.100.1", "error": null}
          ],
          "succeeded_count": 1,
          "failed_count": 0,
          "created_at": "2026-11-29T00:00:00Z",
          "updated_at": "2026-11-29T00:00:05Z"
        }
        """
        let batch = try decoder.decode(BatchViewModel.self, from: Data(batchJSON.utf8))
        #expect(batch.isLive)
        #expect(batch.succeededCount == 1)

        let schedJSON = """
        {
          "id": "sc_1",
          "name": "Hourly Check",
          "profile_id": "p1",
          "active": true,
          "spec": {"name": "Hourly Check", "profile_id": "p1", "task": "Verify inbox", "cronish": "hourly", "jitter_secs": 30},
          "created_at": "2026-11-29T00:00:00Z",
          "updated_at": "2026-11-29T00:00:00Z"
        }
        """
        let sched = try decoder.decode(ScheduleViewModel.self, from: Data(schedJSON.utf8))
        #expect(sched.cadenceLabel == "cron: hourly")
        #expect(sched.spec.jitterSecs == 30)

        let budgetJSON = """
        {"active_tasks": 1, "max_concurrent_tasks": 8, "open_sessions": 2, "max_concurrent_sessions": 16, "batch_concurrency": 4, "batch_concurrency_max": 8}
        """
        let budget = try decoder.decode(AgentBudgetModel.self, from: Data(budgetJSON.utf8))
        #expect(budget.maxConcurrentTasks == 8)
        #expect(budget.openSessions == 2)

        let tokenJSON = """
        {
          "id": "tok_1",
          "name": "ci-runner",
          "token_prefix": "hlw_tok_abcd",
          "allowed_profiles": [],
          "capabilities": {
            "observe": true, "session_act": true, "run_tasks": true, "run_playbooks": true,
            "run_batches": false, "manage_profiles": false, "delete_profiles": false,
            "manage_proxies": false, "manage_cookies": true, "manage_vault": false,
            "fingerprint": true, "appearance": false
          },
          "rate_limit_per_min": 120,
          "expires_at": null,
          "created_at": "2026-11-29T00:00:00Z",
          "last_used_at": null
        }
        """
        let tok = try decoder.decode(ScopedTokenViewModel.self, from: Data(tokenJSON.utf8))
        #expect(tok.tokenPrefix == "hlw_tok_abcd")
        #expect(tok.capabilities.runTasks)
        #expect(!tok.capabilities.manageVault)

        let stageStepJSON = """
        {"action": "stage_fills", "fields": [{"reference": "e4", "label": "Email", "value": "ops@example.com"}]}
        """
        let stageAction = try decoder.decode(AgentAction.self, from: Data(stageStepJSON.utf8))
        #expect(stageAction.fields?.first?.reference == "e4")
        #expect(stageAction.targetSummary == "1 field diff(s)")
        #expect(AgentsView.mcpTools.count == 70)

        let cloudStatusJSON = """
        {
          "configured": true,
          "enabled": true,
          "provider": "s3_compatible",
          "tenant_id": "zurich-ops-01",
          "device_id": "dev-1",
          "device_name": "MacBook-Pro",
          "endpoint_url": "https://acct.r2.cloudflarestorage.com",
          "s3_bucket": "hollow-vault",
          "s3_region": "auto",
          "s3_access_key_id": "AKIA123",
          "local_folder_path": null,
          "has_encryption_key": true,
          "has_account_token": false,
          "has_s3_secret_key": true,
          "scopes": {
            "playbooks": true,
            "workspaces_and_trust": true,
            "schedules": true,
            "profiles_and_routes": true,
            "vault_secrets": true,
            "clean_cookies": false
          },
          "enforce_lease_lock": true,
          "auto_sync_on_stop": true,
          "last_synced_at": "2026-11-29T05:00:00Z",
          "last_revision": 4,
          "last_snapshot_bytes": 18420,
          "last_error": null
        }
        """
        let cloudStatus = try decoder.decode(CloudSyncStatusModel.self, from: Data(cloudStatusJSON.utf8))
        #expect(cloudStatus.provider == .s3Compatible)
        #expect(cloudStatus.lastRevision == 4)
        #expect(cloudStatus.hasEncryptionKey)
    }

    @Test("decodes Phase 1 & 2 agent telemetry: token usage, failure_kind, step frames, SSE events, and endpoint v2 capabilities")
    func decodesAgentV2TelemetryAndEndpointContracts() throws {
        let richTaskJSON = """
        {
          "id": "22222222-3333-4444-5555-666666666666",
          "profile_id": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
          "state": "failed",
          "task": "Extract account statement",
          "failure_kind": "provider_error",
          "usage": {
            "prompt_tokens": 1840,
            "completion_tokens": 220,
            "total_tokens": 2060,
            "estimated_cost_usd": 0.00125
          },
          "steps": [
            {
              "index": 1,
              "action": {"action": "click", "reference": "e4", "thought": "Open statements tab"},
              "outcome": "clicked e4",
              "duration_ms": 845,
              "usage": {"prompt_tokens": 920, "completion_tokens": 110, "total_tokens": 1030},
              "screenshot_data_url": "data:image/png;base64,iVBORw0KGgo="
            }
          ],
          "created_at": "2026-11-29T06:00:00Z",
          "updated_at": "2026-11-29T06:00:04Z"
        }
        """
        let richTask = try decoder.decode(AgentTaskView.self, from: Data(richTaskJSON.utf8))
        #expect(richTask.failureKind == "provider_error")
        #expect(richTask.failureKindLabel == "PROVIDER ERROR")
        #expect(richTask.usage?.totalTokens == 2060)
        #expect(richTask.totalDurationMs == 845)
        #expect(richTask.steps.first?.usage?.promptTokens == 920)
        #expect(richTask.steps.first?.screenshotDataUrl?.hasPrefix("data:image/png;base64,") == true)

        let sseJSON = """
        {"seq": 4, "task_id": "22222222-3333-4444-5555-666666666666", "kind": "operator_nudge", "state": "running", "step_index": null, "detail": "Prefer annual tab", "timestamp": "2026-11-29T06:00:02Z"}
        """
        let sse = try decoder.decode(AgentSSEEventModel.self, from: Data(sseJSON.utf8))
        #expect(sse.kind == "operator_nudge")
        #expect(sse.detail == "Prefer annual tab")

        let cfgJSON = """
        {
          "base_url": "http://100.67.13.78:9999/v1",
          "model": "DGX",
          "has_api_key": false,
          "timeout_secs": 180,
          "structured_outputs": true,
          "vision_enabled": true,
          "context_window_tokens": 65536,
          "endpoints": [
            {
              "id": "dgx-1",
              "name": "DGX Spark",
              "base_url": "http://100.67.13.78:9999/v1",
              "model": "DGX",
              "has_api_key": false,
              "timeout_secs": 180,
              "structured_outputs": true,
              "vision_enabled": true,
              "context_window_tokens": 65536
            }
          ],
          "active_endpoint_id": "dgx-1"
        }
        """
        let cfg = try decoder.decode(AgentConfigView.self, from: Data(cfgJSON.utf8))
        #expect(cfg.visionEnabled == true)
        #expect(cfg.contextWindowTokens == 65_536)
        #expect(cfg.endpoints.first?.timeoutSecs == 180)
    }

    @Test("decodes Mirrored Focus Browser frame and Per-Account Memory Cloud contracts")
    func decodesMirrorFrameAndMemoryCloudContracts() throws {
        let mirrorJSON = """
        {
          "profile_id": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
          "browser_running": true,
          "url": "https://whoer.net/",
          "title": "Find and check my IP address",
          "viewport_width": 1440.0,
          "viewport_height": 900.0,
          "frame_data_url": "data:image/jpeg;base64,/9j/4AAQSkZJRg==",
          "active_task_id": "22222222-3333-4444-5555-666666666666",
          "task_state": "running",
          "step_index": 2,
          "max_steps": 24,
          "active_action_label": "click e7",
          "active_thought": "Expand disguise details card",
          "focus_reticle": {
            "x": 420.0,
            "y": 310.0,
            "width": 160.0,
            "height": 42.0,
            "cursor_x": 500.0,
            "cursor_y": 331.0,
            "action_verb": "click",
            "ref_id": "e7",
            "label": "More details",
            "updated_at_ms": 1764400000123
          },
          "recalled_memories": ["FAST PATH: Expand details tab directly"],
          "memory_account_id": "acct-alpha-01",
          "captured_at_ms": 1764400000200
        }
        """
        let mirror = try decoder.decode(AgentMirrorFrameModel.self, from: Data(mirrorJSON.utf8))
        #expect(mirror.browserRunning)
        #expect(mirror.focusReticle?.refId == "e7")
        #expect(mirror.focusReticle?.cursorX == 500.0)
        #expect(mirror.recalledMemoryLabels.count == 1)
        #expect(mirror.memoryAccountId == "acct-alpha-01")

        let bankJSON = """
        {
          "env": {
            "account_id": "acct-alpha-01",
            "provider": "encrypted_cloud_folder",
            "endpoint_url": "https://memory.hollowbrowser.com",
            "effective_folder_path": "/tmp/hollow-mem/acct-alpha-01",
            "env_override_active": false,
            "auto_recall": true,
            "auto_learn": true,
            "auto_cloud_sync": true,
            "encryption_armed": true,
            "has_api_token": false,
            "last_synced_at": "2026-11-29T01:00:00Z",
            "last_revision": 3,
            "last_encrypted_bytes": 1240,
            "last_error": null,
            "env_vars_template": "HOLLOW_MEMORY_ACCOUNT_ID=acct-alpha-01"
          },
          "stats": {
            "account_id": "acct-alpha-01",
            "total_memories": 4,
            "distinct_origins": 2,
            "fast_paths_count": 2,
            "pitfalls_count": 1,
            "total_recalls": 14,
            "total_successes": 12,
            "avg_confidence": 0.91,
            "avg_steps_learned": 3.5,
            "estimated_speedup_pct": 48.0
          },
          "memories": [
            {
              "id": "mem-1",
              "account_id": "acct-alpha-01",
              "profile_id": "cbf061a8-5f42-45db-8b28-f29cbf343a86",
              "origin": "https://whoer.net",
              "kind": "fast_path",
              "trigger_keywords": "whoer anonymity disguise",
              "title": "Inspect anonymity score",
              "content": "Navigate to https://whoer.net/ and read main score card directly (2 steps).",
              "confidence": 0.95,
              "recall_count": 9,
              "success_count": 8,
              "fail_count": 0,
              "avg_steps_to_complete": 2.0,
              "source_task_id": "22222222-3333-4444-5555-666666666666",
              "created_at": "2026-11-29T00:50:00Z",
              "updated_at": "2026-11-29T01:00:00Z",
              "last_recalled_at": "2026-11-29T01:00:00Z"
            }
          ]
        }
        """
        let bank = try decoder.decode(AgentMemoryBankModel.self, from: Data(bankJSON.utf8))
        #expect(bank.env.accountId == "acct-alpha-01")
        #expect(bank.stats.totalMemories == 4)
        #expect(bank.stats.estimatedSpeedupPct == 48.0)
        #expect(bank.memories.first?.kind == .fastPath)
        #expect(bank.memories.first?.recallCount == 9)
    }

    @Test("LocalEndpointInput and AgentConfigInput encode cost_per_1m_* snake_case keys")
    func localEndpointAndAgentConfigEncodeCostPer1mSnakeCase() throws {
        let endpoint = LocalEndpointInput(
            id: "ep-1",
            name: "OpenRouter",
            baseUrl: "https://openrouter.ai/api/v1",
            model: "qwen/qwen-2.5-vl-72b",
            apiKey: "sk-or-test",
            timeoutSecs: 180,
            structuredOutputs: true,
            visionEnabled: true,
            contextWindowTokens: 65_536,
            costPer1mInputUsd: 0.25,
            costPer1mOutputUsd: 1.25
        )
        let epData = try encoder.encode(endpoint)
        let epObj = try #require(JSONSerialization.jsonObject(with: epData) as? [String: Any])
        #expect(epObj["id"] as? String == "ep-1")
        #expect(epObj["name"] as? String == "OpenRouter")
        #expect(epObj["base_url"] as? String == "https://openrouter.ai/api/v1")
        #expect(epObj["model"] as? String == "qwen/qwen-2.5-vl-72b")
        #expect(epObj["api_key"] as? String == "sk-or-test")
        #expect(epObj["timeout_secs"] as? Int == 180)
        #expect(epObj["structured_outputs"] as? Bool == true)
        #expect(epObj["vision_enabled"] as? Bool == true)
        #expect(epObj["context_window_tokens"] as? Int == 65_536)
        #expect(epObj["cost_per_1m_input_usd"] as? Double == 0.25)
        #expect(epObj["cost_per_1m_output_usd"] as? Double == 1.25)
        #expect(epObj["cost_per1m_input_usd"] == nil)
        #expect(epObj["cost_per1m_output_usd"] == nil)

        let decodedEp = try decoder.decode(LocalEndpointInput.self, from: epData)
        #expect(decodedEp.baseUrl == "https://openrouter.ai/api/v1")
        #expect(decodedEp.costPer1mInputUsd == 0.25)
        #expect(decodedEp.costPer1mOutputUsd == 1.25)

        let cfgUpdate = AgentConfigInput(
            baseUrl: "https://openrouter.ai/api/v1",
            model: "qwen/qwen-2.5-vl-72b",
            apiKey: "sk-or-test",
            endpoints: [endpoint],
            activeEndpointId: "ep-1",
            timeoutSecs: 180,
            structuredOutputs: true,
            visionEnabled: true,
            contextWindowTokens: 65_536,
            costPer1mInputUsd: 0.25,
            costPer1mOutputUsd: 1.25
        )
        let cfgData = try encoder.encode(cfgUpdate)
        let cfgObj = try #require(JSONSerialization.jsonObject(with: cfgData) as? [String: Any])
        #expect(cfgObj["active_endpoint_id"] as? String == "ep-1")
        #expect(cfgObj["cost_per_1m_input_usd"] as? Double == 0.25)
        #expect(cfgObj["cost_per_1m_output_usd"] as? Double == 1.25)
        #expect(cfgObj["cost_per1m_input_usd"] == nil)
        #expect(cfgObj["cost_per1m_output_usd"] == nil)

        let decodedCfg = try decoder.decode(AgentConfigInput.self, from: cfgData)
        #expect(decodedCfg.activeEndpointId == "ep-1")
        #expect(decodedCfg.costPer1mInputUsd == 0.25)
        #expect(decodedCfg.costPer1mOutputUsd == 1.25)
        #expect(decodedCfg.endpoints?.first?.costPer1mInputUsd == 0.25)
    }

    @Test("HardwareFootprintPreset catalog uses Chrome/146 and syncs ProfileDraft geometry between Mobile and Desktop")
    func hardwareFootprintPresetChrome146AndDraftGeometrySync() throws {
        for preset in HardwareFootprintPreset.all + HardwareFootprintPreset.commonPool {
            #expect(preset.userAgent.contains("Chrome/146.0.0.0"), "preset \(preset.id) must target Chrome/146")
            #expect(!preset.userAgent.contains("Chrome/157"), "preset \(preset.id) drifted to Chrome/157")
            #expect(!preset.userAgent.contains("Chrome/158"), "preset \(preset.id) drifted to Chrome/158")
            if preset.userAgent.contains("Edg/") {
                #expect(preset.userAgent.contains("Edg/146.0.0.0"), "preset \(preset.id) must target Edg/146")
            }
        }

        var draft = ProfileDraft()
        draft.name = "Blueprint Geometry Sync"
        draft.geometry.minWidth = 1280
        draft.geometry.minHeight = 800

        let mobile = try #require(HardwareFootprintPreset.all.first { $0.id == "android-galaxy-s24" })
        mobile.apply(to: &draft)
        #expect(draft.settings.screenWidth == 384)
        #expect(draft.settings.screenHeight == 832)
        #expect(draft.geometry.maxWidth == 384)
        #expect(draft.geometry.maxHeight == 832)
        #expect(draft.geometry.minWidth == nil)
        #expect(draft.geometry.minHeight == nil)
        #expect(draft.isValid)
        #expect(draft.spec.geometry?.maxWidth == 384)
        #expect(draft.spec.geometry?.maxHeight == 832)

        let desktop = try #require(HardwareFootprintPreset.all.first { $0.id == "win11-rtx3060" })
        desktop.apply(to: &draft)
        #expect(draft.settings.screenWidth == 1920)
        #expect(draft.settings.screenHeight == 1080)
        #expect(draft.geometry.maxWidth == 1920)
        #expect(draft.geometry.maxHeight == 1080)
        #expect(draft.isValid)
        #expect(draft.spec.geometry?.maxWidth == 1920)
        #expect(draft.spec.geometry?.maxHeight == 1080)
    }

    @Test("Advanced hardware and WebGL edits mark ProfileDraft dirty and round-trip over JSON")
    func advancedHardwareAndWebglDraftEditsRoundTripAndMarkDirty() throws {
        let baseProfile = Profile(
            id: "prof-hw-1",
            name: "GPU Customizer",
            color: "#7496ff",
            geometry: WindowGeometry(maxWidth: 1512, maxHeight: 982, minWidth: nil, minHeight: nil),
            settings: .default,
            createdAt: "2026-11-30T00:00:00Z",
            updatedAt: "2026-11-30T00:00:00Z"
        )
        let baseline = ProfileDraft(profile: baseProfile)
        var draft = baseline
        draft.settings.webglVendor = "Google Inc. (AMD)"
        draft.settings.webglRenderer = "ANGLE (AMD, AMD Radeon RX 7900 XTX Direct3D11 vs_5_0 ps_5_0, D3D11)"
        draft.settings.userAgent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
        draft.settings.hardwareConcurrency = 16
        draft.settings.deviceMemory = 32
        draft.settings.screenWidth = 2560
        draft.settings.screenHeight = 1440
        draft.settings.canvasNoise = true
        draft.settings.noiseSeed = 0x1234_5678

        #expect(draft != baseline)
        #expect(draft.isValid)

        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase

        let encoded = try encoder.encode(draft.spec)
        let decoded = try decoder.decode(ProfileSpec.self, from: encoded)
        let s = try #require(decoded.settings)
        #expect(s.webglVendor == "Google Inc. (AMD)")
        #expect(s.webglRenderer == "ANGLE (AMD, AMD Radeon RX 7900 XTX Direct3D11 vs_5_0 ps_5_0, D3D11)")
        #expect(s.hardwareConcurrency == 16)
        #expect(s.deviceMemory == 32)
        #expect(s.screenWidth == 2560)
        #expect(s.screenHeight == 1440)
        #expect(s.canvasNoise == true)
        #expect(s.noiseSeed == 0x1234_5678)

        // Clearing fields back to host defaults encodes cleanly as absent/nil.
        draft.settings.clearHardwareFootprint()
        let cleared = try decoder.decode(ProfileSpec.self, from: try encoder.encode(draft.spec))
        #expect(cleared.settings?.webglVendor == nil)
        #expect(cleared.settings?.webglRenderer == nil)
        #expect(cleared.settings?.hardwareConcurrency == nil)
        #expect(cleared.settings?.deviceMemory == nil)
        #expect(cleared.settings?.screenWidth == nil)
        #expect(cleared.settings?.screenHeight == nil)
    }

    @Test("TaskRecipeCatalog enforces 8×5 hard caps, verb+noun search, and TaskSpec prelude mapping")
    @MainActor
    func taskRecipeCatalogEnforcesHardCapsSearchAndTaskSpecMapping() throws {
        // Hard caps: <= 9 families (8 verbs), <= 5 recipes per family (40 total), single-line blurb.
        #expect(TaskRecipeFamily.allCases.count == 8)
        #expect(TaskRecipeCatalog.all.count == 40)
        #expect(Set(TaskRecipeCatalog.all.map(\.id)).count == 40)

        for family in TaskRecipeFamily.allCases {
            let items = TaskRecipeCatalog.recipes(in: family)
            #expect(items.count == 5, "family \(family.verb) must hold exactly 5 recipes")
            for recipe in items {
                #expect(!recipe.name.isEmpty)
                #expect(!recipe.blurb.isEmpty && !recipe.blurb.contains("\n"))
                #expect(!recipe.prompt.isEmpty)
                #expect(["auto", "skim", "human_gate"].contains(recipe.suggests.closureTier))
                #expect(["profile_default", "natural_seeded", "instant"].contains(recipe.suggests.inputRealism))
                #expect(recipe.suggests.parsedProofs.count == recipe.suggests.proofs.count)
            }
        }

        // Verb + noun search
        #expect(TaskRecipeCatalog.search("watch price").contains { $0.id == "watch-price-stock" })
        #expect(TaskRecipeCatalog.search("fill form").contains { $0.id == "fill-web-form" })
        #expect(TaskRecipeCatalog.search("buy checkout").contains { $0.id == "buy-cart-checkout" })

        // Applying a recipe maps cleanly onto AgentMissionOptions (TaskSpec prelude)
        let checkout = try #require(TaskRecipeCatalog.all.first { $0.id == "buy-cart-checkout" })
        #expect(checkout.needsHumanConfirm)
        let options = AgentMissionOptions()
        checkout.applySettings(to: options)
        #expect(options.closureTierSelection == "human_gate")
        #expect(options.inputRealismSelection == "natural_seeded")
        #expect(options.proofEntries.count == 1)
        #expect(options.proofEntries.first?.type == "url_matches")
        #expect(options.proofEntries.first?.pattern == "*order-confirmed*")

        // Placeholder extraction finds single-brace tokens and ignores double-brace vault handles.
        let mixed = "On {site}, buy {items} using {{secret:payment.card}} and verify {site} receipt."
        #expect(TaskRecipeCatalog.extractPlaceholders(from: mixed) == ["site", "items"])
        let substituted = TaskRecipeCatalog.replacePlaceholder("site", in: mixed, with: "store.test")
        #expect(substituted == "On store.test, buy {items} using {{secret:payment.card}} and verify store.test receipt.")
        #expect(TaskRecipeCatalog.extractPlaceholders(from: substituted) == ["items"])
    }

    @Test("ServerController raises RLIMIT_NOFILE well above macOS Finder 256-FD default")
    func serverControllerRaisesOpenFileLimit() {
        let current = ServerController.raiseOpenFileLimit()
        #expect(current >= 4_096)
    }

    @Test("Autofill preset, approval, and execute fill result decode from server snake_case JSON")
    func decodesAutofillVaultWireContract() throws {
        let presetJSON = """
        {
          "id": "p-1",
          "kind": "card",
          "alias": "work_visa",
          "label": "Work Visa",
          "handle": "{{card:work_visa}}",
          "tier": 2,
          "country_code": "US",
          "metadata": {
            "card_brand": "Visa",
            "card_last4": "4242",
            "card_exp_month": 12,
            "card_exp_year": 2030,
            "max_amount_cents": 10000,
            "allowed_currencies": ["USD"],
            "allowed_merchants": ["127.0.0.1"],
            "require_known_psp_iframe": true,
            "masked_summary": "Visa •••• 4242 (12/30)",
            "available_fields": ["card_number", "card_exp", "card_cvv"],
            "allowed_origins": []
          },
          "created_at": "2026-12-02T00:00:00Z",
          "updated_at": "2026-12-02T00:00:00Z"
        }
        """
        let preset = try decoder.decode(AutofillPresetViewModel.self, from: Data(presetJSON.utf8))
        #expect(preset.handle == "{{card:work_visa}}")
        #expect(preset.metadata.cardLast4 == "4242")
        #expect(preset.metadata.maxAmountCents == 10_000)

        let approvalJSON = """
        {
          "id": "app-1",
          "nonce": "deadbeef",
          "preset_id": "p-1",
          "preset_alias": "work_visa",
          "preset_kind": "card",
          "preset_label": "Work Visa",
          "preset_summary": "Visa •••• 4242 (12/30)",
          "tier": 2,
          "origin": "http://127.0.0.1:8787",
          "visible_total": "$49.00",
          "currency": "USD",
          "dom_form_hash": "abcd1234",
          "fields": [
            {
              "field_key": "card_number",
              "label": "Card number",
              "selector": "input[name='cardNumber']",
              "required": true,
              "masked_preview": "•••• 4242",
              "selected_by_default": true
            }
          ],
          "guardrails": [
            {
              "code": "spend_cap_ok",
              "severity": "ok",
              "message": "Visible total is within cap."
            }
          ],
          "hard_blocked": false,
          "non_submit_enforced": true,
          "created_at": "2026-12-02T00:00:00Z",
          "expires_at": "2026-12-02T00:01:30Z"
        }
        """
        let approval = try decoder.decode(PendingFillApprovalViewModel.self, from: Data(approvalJSON.utf8))
        #expect(approval.nonSubmitEnforced)
        #expect(!approval.hardBlocked)
        #expect(approval.fields.first?.fieldKey == "card_number")
    }

    @Test("decodes agent workflow task controls, step presentation, recipes, and open-window contracts")
    func agentWorkflowContractsDecodeAndExport() throws {
        let decoder = HollowWireCoding.makeDecoder()
        let encoder = HollowWireCoding.makeEncoder()

        let spec = AgentTaskSpec(
            task: "Inspect pricing table",
            url: "https://example.com",
            maxSteps: 12,
            credentials: [],
            humanTimeoutSecs: 3600,
            outputFormat: "json"
        )
        let encodedSpec = try JSONSerialization.jsonObject(with: encoder.encode(spec)) as? [String: Any]
        #expect(encodedSpec?["human_timeout_secs"] as? Int == 3600)
        #expect(encodedSpec?["output_format"] as? String == "json")

        let taskJSON = """
        {
          "id": "task-wf-1",
          "profile_id": "prof-1",
          "state": "awaiting_human",
          "task": "Submit checkout order",
          "steps": [
            {
              "index": 1,
              "action": { "action": "click", "reference": "@e5", "thought": "Clicking continue" },
              "outcome": "Paused before purchase",
              "label": "Clicked Continue to payment",
              "screenshot": "step-01.png",
              "elapsed_ms": 480
            }
          ],
          "result": null,
          "error": null,
          "human_gate": null,
          "proof_results": null,
          "control": "takeover",
          "phase": "awaiting_confirmation",
          "live_screenshot": "live.png",
          "error_class": null,
          "error_message": null,
          "pending_approval": {
            "risk": "high_stakes",
            "label": "Place order ($49.00)",
            "url": "https://example.com/checkout"
          },
          "usage": {
            "prompt_tokens": 310,
            "completion_tokens": 90,
            "total_tokens": 400,
            "estimated_cost_usd": 0.0021
          },
          "created_at": "2026-12-02T00:00:00Z",
          "updated_at": "2026-12-02T00:01:00Z"
        }
        """
        let task = try decoder.decode(AgentTaskView.self, from: Data(taskJSON.utf8))
        #expect(task.isPaused)
        #expect(task.isTakeover)
        #expect(task.isAwaitingHuman)
        #expect(task.pendingApproval?.label == "Place order ($49.00)")
        #expect(task.usage?.totalTokens == 400)
        #expect(task.steps.first?.plainTitle == "Clicked Continue to payment")
        #expect(task.totalDurationMs == 480)

        let exportedJSON = AgentRunView.exportText(for: task, json: true)
        #expect(exportedJSON.contains("Clicked Continue to payment"))
        let exportedTSV = AgentRunView.exportText(for: task, json: false)
        #expect(exportedTSV.contains("480"))

        let recipe = try decoder.decode(
            AgentRecipe.self,
            from: Data(#"{"id":"rec-1","name":"Daily check","prompt":"Open dashboard"}"#.utf8)
        )
        #expect(recipe.id == "rec-1" && recipe.name == "Daily check")

        let win = try decoder.decode(
            OpenWindowView.self,
            from: Data(#"{"mode":"headed","headless":false,"pid":12345}"#.utf8)
        )
        #expect(!win.headless && win.pid == 12345)
    }

    @Test("decodes full Multi-Agent OrchestrationDetail, blackboard, worker messages, watchers, and schedule runs")
    func decodesProcessReviewContracts() throws {
        let orchJSON = """
        {
          "run": {
            "id": "orch-1",
            "profile_id": "prof-1",
            "goal": "Compare tiers",
            "done_criteria": "Verified JSON",
            "state": "done",
            "max_iterations": 3,
            "iterations_used": 1,
            "max_tokens": 24000,
            "tokens_used": 640,
            "plan_dag": [
              {
                "id": "subtask_research",
                "title": "Research pricing",
                "depends_on": [],
                "status": "done",
                "assigned_role": "researcher",
                "attempts": 1,
                "evidence": "Found 2 tiers"
              }
            ],
            "artifacts": [
              {
                "role": "operator",
                "subtask_id": "subtask_operate",
                "status": "dispatched_browser_task",
                "summary": "Dispatched live browser task task-99",
                "claims": [{"key": "browser_task_id", "value": "task-99"}],
                "proposed_actions": [],
                "evidence_urls": ["https://example.com/pricing"],
                "confidence": 0.88,
                "blockers": []
              }
            ],
            "arbiter_notes": [
              {
                "key": "tier_count",
                "contending_roles": ["researcher", "critic"],
                "chosen_value": {"count": 3},
                "rationale": "Verified on live pricing table",
                "resolved_at": "2026-12-04T04:00:00Z"
              }
            ],
            "final_result": "Converged=true",
            "error": null,
            "created_at": "2026-12-04T03:59:00Z",
            "updated_at": "2026-12-04T04:00:01Z"
          },
          "blackboard": [
            {
              "run_id": "orch-1",
              "key": "tier_count",
              "value": {"count": 3},
              "author_role": "arbiter",
              "confidence": 0.95,
              "fencing_token": 2,
              "updated_at": "2026-12-04T04:00:00Z"
            }
          ],
          "messages": [
            {
              "id": "msg-1",
              "run_id": "orch-1",
              "seq": 1,
              "from_role": "operator",
              "to_role": "coordinator",
              "subtask_id": "subtask_operate",
              "artifact": {
                "role": "operator",
                "subtask_id": "subtask_operate",
                "status": "dispatched_browser_task",
                "summary": "Dispatched live browser task task-99",
                "claims": [{"key": "browser_task_id", "value": "task-99"}],
                "confidence": 0.88
              },
              "created_at": "2026-12-04T03:59:30Z"
            }
          ]
        }
        """
        let detail = try decoder.decode(OrchestrationDetailModel.self, from: Data(orchJSON.utf8))
        #expect(detail.run.id == "orch-1")
        #expect(detail.run.planDag.count == 1)
        #expect(detail.blackboard.first?.fencingToken == 2)
        #expect(detail.messages.first?.artifact.dispatchedBrowserTaskId == "task-99")
        #expect(detail.run.arbiterNotes.first?.chosenValue?.compactText == "{ count: 3 }")

        let trigJSON = """
        {
          "id": "trg-1",
          "name": "Watch CSV",
          "profile_id": "prof-1",
          "kind": "file_changed",
          "condition": {"path": "/tmp/watch.csv"},
          "goal_template": "Inspect CSV",
          "enabled": true,
          "cooldown_secs": 300,
          "last_observed_hash": "abc123def456",
          "last_fired_at": "2026-12-04T04:00:00Z",
          "fire_count": 2
        }
        """
        let trig = try decoder.decode(ProactiveTriggerModel.self, from: Data(trigJSON.utf8))
        #expect(trig.conditionSummary == "path: /tmp/watch.csv")
        #expect(trig.lastObservedHash == "abc123def456")

        let actJSON = """
        [
          {
            "id": "act-1",
            "source": "orchestrator",
            "profile_id": "prof-1",
            "task_id": "task-99",
            "action": "orchestration_browser_dispatched",
            "page": "https://example.com",
            "detail": "[orch-1] Dispatched task",
            "created_at": "2026-12-04T03:59:30Z"
          }
        ]
        """
        let act = try decoder.decode([AgentActivityLogEntryModel].self, from: Data(actJSON.utf8))
        #expect(act.first?.source == "orchestrator")
        #expect(act.first?.taskId == "task-99")

        let schJSON = """
        [
          {
            "schedule_id": "sch-1",
            "task_id": "task-12",
            "state": "started",
            "detail": null,
            "fired_at": "2026-12-04T04:00:00Z"
          }
        ]
        """
        let sch = try decoder.decode([ScheduleRunEntryModel].self, from: Data(schJSON.utf8))
        #expect(sch.first?.taskId == "task-12" && sch.first?.state == "started")

        // Team run studio request encoding + topology inference + multi-profile browser task extraction
        let req = OrchestrateRequestModel(
            profileId: "p-1",
            profileIds: ["p-1", "p-2"],
            topology: OrchestrationTopologyChoice.parallelProfiles.rawValue,
            goal: "Compare pricing across US and EU profiles",
            url: "https://example.com",
            doneCriteria: "Disjoint partitions synthesized",
            maxIterations: 2,
            maxSteps: 24,
            maxTokens: 48000,
            executeBrowser: true,
            awaitBrowser: true,
            background: true
        )
        let enc = JSONEncoder()
        enc.keyEncodingStrategy = .convertToSnakeCase
        let reqData = try enc.encode(req)
        let reqObj = try #require(try JSONSerialization.jsonObject(with: reqData) as? [String: Any])
        #expect(reqObj["topology"] as? String == "parallel_profiles")
        #expect((reqObj["profile_ids"] as? [String])?.count == 2)
        #expect(reqObj["await_browser"] as? Bool == true)

        let steerReq = SteerOrchestrationRequestModel(note: "Focus on annual billing")
        let steerData = try enc.encode(steerReq)
        let steerObj = try #require(try JSONSerialization.jsonObject(with: steerData) as? [String: Any])
        #expect(steerObj["note"] as? String == "Focus on annual billing")

        let parallelRunJSON = """
        {
          "id": "orch-par",
          "profile_id": "p-1",
          "goal": "Compare regional pricing",
          "done_criteria": "Matrix ready",
          "state": "done",
          "max_iterations": 2,
          "iterations_used": 1,
          "max_tokens": 48000,
          "tokens_used": 1400,
          "plan_dag": [
            {"id": "subtask_research", "title": "Scope", "status": "done", "assigned_role": "researcher"},
            {"id": "subtask_operate_p1", "title": "P1", "status": "done", "assigned_role": "operator"},
            {"id": "subtask_arbiter_matrix", "title": "Matrix", "status": "done", "assigned_role": "arbiter"}
          ],
          "artifacts": [
            {
              "role": "operator",
              "subtask_id": "subtask_operate_p1",
              "status": "completed",
              "summary": "Captured p-1 price",
              "claims": [
                {"key": "profile_observation:p-1", "value": {"browser_task_id": "bt-1", "profile_id": "p-1"}}
              ],
              "proposed_actions": [],
              "evidence_urls": [],
              "confidence": 0.91,
              "blockers": []
            }
          ],
          "arbiter_notes": [],
          "final_result": "Matrix synthesized",
          "error": null,
          "created_at": "2026-12-04T06:00:00Z",
          "updated_at": "2026-12-04T06:01:00Z"
        }
        """
        let parallelRun = try decoder.decode(OrchestrationRunModel.self, from: Data(parallelRunJSON.utf8))
        #expect(parallelRun.inferredTopology == .parallelProfiles)
        #expect(parallelRun.allDispatchedBrowserTasks.first?.taskId == "bt-1")
        #expect(parallelRun.allDispatchedBrowserTasks.first?.profileId == "p-1")

        // Headless agent task encoding + AgentTaskView & AgentConfigView decoding
        let headlessSpec = AgentTaskSpec(
            task: "Verify status in background",
            url: "https://example.com",
            maxSteps: 12,
            credentials: [],
            headless: true
        )
        let headlessData = try enc.encode(headlessSpec)
        let headlessObj = try #require(try JSONSerialization.jsonObject(with: headlessData) as? [String: Any])
        #expect(headlessObj["headless"] as? Bool == true)

        let headlessTaskJSON = """
        {
          "id": "t-headless",
          "profile_id": "p-1",
          "state": "running",
          "task": "Verify status in background",
          "steps": [],
          "result": null,
          "error": null,
          "human_gate": null,
          "proof_results": [],
          "headless": true,
          "created_at": "2026-12-04T08:00:00Z",
          "updated_at": "2026-12-04T08:00:01Z"
        }
        """
        let headlessTask = try decoder.decode(AgentTaskView.self, from: Data(headlessTaskJSON.utf8))
        #expect(headlessTask.isHeadless)

        let cfgJSON = """
        {
          "base_url": "http://127.0.0.1:11434/v1",
          "model": "qwen2.5-vl:7b",
          "has_api_key": false,
          "endpoints": [],
          "default_headless": true
        }
        """
        let cfg = try decoder.decode(AgentConfigView.self, from: Data(cfgJSON.utf8))
        #expect(cfg.defaultHeadless == true)
    }

    @MainActor
    @Test("Lightweight Agent UX postures and natural cadence detection")
    func lightweightAgentUXHelpers() throws {
        let options = AgentMissionOptions()
        options.applyPosture(.background)
        #expect(options.posture == .background)
        #expect(options.headless == true)
        #expect(options.autoApprove == true)

        options.applyPosture(.coPilot)
        #expect(options.posture == .coPilot)
        #expect(options.headless == false)
        #expect(options.autoApprove == false)

        options.applyPosture(.deepTeam)
        #expect(options.posture == .deepTeam)

        options.reset()
        #expect(options.posture == .coPilot)
        #expect(options.extraProfileIds.isEmpty)

        // Cadence detection rules
        if case let .schedule(_, cronish, _)? = NaturalCadenceDetector.detect(in: "Check orders every hour")?.kind {
            #expect(cronish == "hourly")
        } else {
            Issue.record("Expected hourly schedule suggestion")
        }

        if case let .schedule(_, cronish, _)? = NaturalCadenceDetector.detect(in: "Check inbox every morning")?.kind {
            #expect(cronish == "0 9 * * *")
        } else {
            Issue.record("Expected daily schedule suggestion")
        }

        if case let .schedule(_, cronish, _)? = NaturalCadenceDetector.detect(in: "Summarize metrics on weekdays")?.kind {
            #expect(cronish == "0 9 * * 1-5")
        } else {
            Issue.record("Expected weekday schedule suggestion")
        }

        if case .watcher? = NaturalCadenceDetector.detect(in: "Watch this pricing page and alert me when discounted")?.kind {
            // ok
        } else {
            Issue.record("Expected standing watcher suggestion")
        }

        #expect(NaturalCadenceDetector.detect(in: "Fill out this form once") == nil)
    }

    @Test
    func verdictFormatterParsesMarkdownTablesBulletsAndJson() throws {
        let md = """
        ```markdown
        ### Verdict
        MacBook Air M3 starts at $999 USD across checked stores.

        ### Key Findings & Evidence
        - **Base Model**: 8GB RAM / 256GB SSD
        - Verified inventory in stock

        | Store | Price |
        | --- | --- |
        | Apple Store | $999 |
        | B&H Photo | $949 |
        ```
        """
        let preview = VerdictFormatter.previewLine(from: md)
        #expect(preview == "MacBook Air M3 starts at $999 USD across checked stores.")

        let blocks = VerdictFormatter.parseBlocks(from: md)
        #expect(blocks.contains(.heading("Verdict")))
        #expect(blocks.contains(.bullet(key: "Base Model", value: "8GB RAM / 256GB SSD")))
        #expect(blocks.contains(.bullet(key: nil, value: "Verified inventory in stock")))
        #expect(blocks.contains(.table(
            headers: ["Store", "Price"],
            rows: [["Apple Store", "$999"], ["B&H Photo", "$949"]]
        )))

        let jsonStr = #"{"status":"ok","total":149}"#
        let jsonPreview = VerdictFormatter.previewLine(from: jsonStr)
        #expect(jsonPreview.contains("status: ok"))
        #expect(jsonPreview.contains("total: 149"))

        let jsonBlocks = VerdictFormatter.parseBlocks(from: jsonStr)
        #expect(jsonBlocks.count == 1)
        if case let .json(pretty) = jsonBlocks[0] {
            #expect(pretty.contains("\"total\" : 149"))
        } else {
            Issue.record("Expected .json block for valid JSON input")
        }
    }

}
