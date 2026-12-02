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

private let decoder: JSONDecoder = {
    let d = JSONDecoder()
    d.keyDecodingStrategy = .convertFromSnakeCase
    return d
}()

private let encoder: JSONEncoder = {
    let e = JSONEncoder()
    e.keyEncodingStrategy = .convertToSnakeCase
    return e
}()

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

    @Test("MCP tool catalogue lists all 71 server tools")
    @MainActor
    func mcpToolsCatalogueParity() {
        let names = Set(AgentsView.mcpTools.map(\.0))
        #expect(AgentsView.mcpTools.count == 71)
        #expect(names.count == 71)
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
            "list_wallet", "session_fill_card", "session_fill_details",
            "open_session", "list_sessions", "get_session", "close_session",
            "session_observe", "session_act", "session_tabs",
            "session_watch_network", "session_read_network",
            "session_start_recording", "session_stop_recording",
            "list_playbooks", "get_playbook", "create_playbook", "update_playbook", "delete_playbook",
            "run_playbook", "promote_playbook_heals", "discard_playbook_heals",
            "start_batch", "list_batches", "get_batch", "cancel_batch",
            "test_proxy", "coherence_profile", "fix_coherence", "fix_coherence_finding", "purge_waf_tokens",
        ] {
            #expect(names.contains(expected), "missing \(expected)")
        }
    }

    @Test("wallet inputs encode write-only fields only when set, and presets flatten their values")
    func encodesWalletInputs() throws {
        let keep = WalletCardInput(
            label: "Visa", number: nil, expMonth: 4, expYear: 2031, cvc: nil, clearCvc: false,
            holderName: nil, billing: nil, billingDetailsId: "p1", allowedDomains: ["shop.example"], profileId: nil
        )
        let keepJSON = String(decoding: try encoder.encode(keep), as: UTF8.self)
        #expect(!keepJSON.contains("number"))
        #expect(!keepJSON.contains(#""cvc""#))
        #expect(keepJSON.contains(#""billing_details_id":"p1""#))
        #expect(keepJSON.contains(#""exp_month":4"#))

        let preset = WalletPresetInput(
            label: "Work",
            values: WalletPresetValues(
                givenName: "Ada", email: "ada@example.test",
                address: WalletAddress(line1: "1 Example St", postcode: "3000"),
                birthDate: "1990-07-14",
                custom: [WalletCustomField(key: "loyalty_id", value: "LOY-1")]
            ),
            allowedDomains: [], profileId: nil, requireApproval: true
        )
        let presetJSON = String(decoding: try encoder.encode(preset), as: UTF8.self)
        #expect(presetJSON.contains(#""given_name":"Ada""#))
        #expect(presetJSON.contains(#""birth_date":"1990-07-14""#))
        #expect(presetJSON.contains(#""require_approval":true"#))
        #expect(presetJSON.contains(#""line1":"1 Example St""#))
        #expect(!presetJSON.contains(#""values""#))
    }

    @Test("a masked wallet listing decodes")
    func decodesWalletListing() throws {
        let json = #"{"cards":[{"id":"c1","label":"Personal Visa","allowed_domains":[],"created_at":"t","updated_at":"t","brand":"visa","last4":"4242","exp_month":4,"exp_year":2031,"has_cvc":true,"has_holder_name":false,"has_billing_address":false}],"presets":[{"id":"p1","label":"Work","allowed_domains":["shop.example"],"created_at":"t","updated_at":"t","fields":["email"],"require_approval":true}]}"#
        let listing = try decoder.decode(WalletListing.self, from: Data(json.utf8))
        #expect(listing.cards.first?.masked == "Visa •••• 4242")
        #expect(listing.cards.first?.expiry == "04/31")
        #expect(listing.presets.first?.requireApproval == true)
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
        #expect(HardwareFootprintPreset.all.count == 16)
        #expect(HardwareFootprintPreset.commonPool.count == 30)
        let allIds = HardwareFootprintPreset.catalog.map(\.id)
        #expect(allIds.count == HardwareFootprintPreset.all.count + HardwareFootprintPreset.commonPool.count)
        for item in HardwareFootprintPreset.catalog {
            #expect(item.userAgent.contains("Chrome/"))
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
            #expect(uaPreset.userAgent.contains("Chrome/"))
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

    @Test("AgentConfigView decodes configured_key_urls and AgentConfigInput encodes upsert and active_base_url")
    func agentConfigUrlKeyReuseWireContract() throws {
        let viewJson = Data(#"""
        {
          "base_url": "https://openrouter.ai/api/v1",
          "model": "anthropic/claude-sonnet-4",
          "has_api_key": true,
          "active_endpoint_id": "ep-or",
          "configured_key_urls": ["https://api.openai.com/v1", "https://openrouter.ai/api/v1"],
          "endpoints": [
            {
              "id": "ep-or",
              "name": "OpenRouter Sonnet",
              "base_url": "https://openrouter.ai/api/v1",
              "model": "anthropic/claude-sonnet-4",
              "has_api_key": true
            }
          ]
        }
        """#.utf8)
        let view = try decoder.decode(AgentConfigView.self, from: viewJson)
        #expect(view.configuredKeyUrls == ["https://api.openai.com/v1", "https://openrouter.ai/api/v1"])
        #expect(view.hasStoredKey(forBaseUrl: "https://API.OPENAI.COM/v1/"))
        #expect(!view.hasStoredKey(forBaseUrl: "http://127.0.0.1:11434/v1"))

        let swapInput = AgentConfigInput(
            activeBaseUrl: "https://api.openai.com/v1",
            upsertEndpoint: LocalEndpointInput(
                id: nil,
                name: "OpenAI 4o",
                baseUrl: "https://api.openai.com/v1",
                model: "gpt-4o",
                apiKey: nil
            ),
            activate: false
        )
        let encoded = String(decoding: try encoder.encode(swapInput), as: UTF8.self)
        #expect(encoded.contains("\"active_base_url\":\"https:\\/\\/api.openai.com\\/v1\""))
        #expect(encoded.contains("\"upsert_endpoint\""))
        #expect(encoded.contains("\"activate\":false"))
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
          "disclaimer": "Heuristic pre-flight."
        }
        """#.utf8)
        let report = try decoder.decode(CoherenceReport.self, from: json)
        #expect(report.band == .ready)
        #expect(report.gates.count == 10)
        #expect(report.gates.last?.id == "G10")
        #expect(report.cardTerm == 1.0)
        #expect(report.liveCdpIncluded == true)
        #expect(report.auditFindings.isEmpty)
        #expect(report.autoFixableCount == 0)
        #expect(report.externalScores.isEmpty)

        // With external_scores populated (amiunique.org)
        let extJson = Data(#"""
        {
          "score": 88.5,
          "band": "ready",
          "pillars": {
            "ip_network": 92.0,
            "transport_wire": 88.0,
            "browser_hardware": 96.0,
            "storage_maturity": 78.0,
            "additive_baseline": 88.5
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
            "is_day_zero_cold": true,
            "lifecycle_stage": "day_zero_cold"
          },
          "workspace_collision": {
            "shared_endpoint": null,
            "colliding_profiles": [],
            "is_cgnat": false
          },
          "live_cdp_included": true,
          "disclaimer": "Diagnostic score only.",
          "external_scores": [
            {
              "source": "amiunique.org",
              "label": "AmIUnique.org",
              "url": "https://amiunique.org/fingerprint",
              "status": "ok",
              "score": 84.3,
              "verdict": "Unique",
              "summary": "Unique among 5,728,898 fingerprints · OS 11.0%, Browser 48.3%",
              "fingerprint_hash": "e81cc2abae7fbf40",
              "similar_count": 0,
              "dataset_size": 5728898,
              "similarity_pct": 0.0,
              "highlights": [
                {"name": "OS", "value": "mac os", "similarity_pct": 10.98, "category": "summary"},
                {"name": "Browser", "value": "chrome", "similarity_pct": 48.30, "category": "summary"}
              ],
              "bot_flags": [],
              "duration_ms": 24100,
              "checked_at_epoch_ms": 1700000000000
            }
          ]
        }
        """#.utf8)
        let extReport = try decoder.decode(CoherenceReport.self, from: extJson)
        #expect(extReport.storage.lifecycleStage == .dayZeroCold)
        #expect(extReport.externalScores.count == 1)
        let ami = extReport.externalScores[0]
        #expect(ami.source == "amiunique.org")
        #expect(ami.status == .ok)
        #expect(ami.score == 84.3)
        #expect(ami.verdict == "Unique")
        #expect(ami.datasetSize == 5_728_898)
        #expect(ami.highlights.count == 2)
        #expect(ami.botFlags.isEmpty)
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

    @Test("Coherence fix paths: fix-all, one finding, and unsafe ids refused")
    func coherenceFixPaths() {
        let pid = "a96ec6ce-0d44-46cb-ba44-5bf05aac9747"
        #expect(APIClient.coherenceFixPath(profileId: pid, finding: nil) == "/profiles/\(pid)/coherence/fix")
        #expect(
            APIClient.coherenceFixPath(profileId: pid, finding: "hide_automation_disabled")
                == "/profiles/\(pid)/coherence/fix/hide_automation_disabled"
        )
        for bad in ["", "../stop", "a/b", "Hide", "x?y=1", String(repeating: "a", count: 65)] {
            #expect(APIClient.coherenceFixPath(profileId: pid, finding: bad) == nil, "\(bad)")
        }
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
            "ip": "203.0.113.7",
            "country": "AU",
            "city": "Sydney",
            "asn": "AS4804 Optus"
          },
          "expectations_matched": true,
          "message": "Verified via HTTP CONNECT + auth in 412 ms (TCP 84 ms) · Exit 203.0.113.7 (Sydney, AU · AS4804 Optus)."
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
        #expect(report.egress?.ip == "203.0.113.7")
        #expect(report.egress?.country == "AU")
        #expect(report.egress?.city == "Sydney")
        #expect(report.egress?.asn == "AS4804 Optus")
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

    @Test("Pre-made hardware & UA stacks enforce full Coherence settings, host-first ordering, and geo alignment")
    func premadeStacksAlwaysProduceCoherentHighScoringSettings() throws {
        // Host-matched presets come first in UserAgentPreset.all and every entry links to HardwareFootprintPreset.catalog.
        #expect(UserAgentPreset.all.first?.isHostAligned == true)
        for uaPreset in UserAgentPreset.all {
            #expect(HardwareFootprintPreset.byId(uaPreset.footprint.id) != nil, "UA preset \(uaPreset.id) should reference catalog id \(uaPreset.footprint.id)")
        }

        // Applying ANY catalog preset onto a degraded profile repairs automation, headless, RAM/cores, WebGL, noise, seed, and clamps geometry.
        for preset in HardwareFootprintPreset.catalog {
            var settings = BrowserSettings.default
            settings.headless = true
            settings.hideAutomation = false
            settings.deviceMemory = 32
            settings.hardwareConcurrency = 1
            settings.noiseSeed = nil
            var geometry = WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: 1920, minHeight: 1080)

            preset.apply(to: &settings, geometry: &geometry)

            #expect(!settings.headless)
            #expect(settings.hideAutomation)
            #expect((2...64).contains(settings.hardwareConcurrency ?? 0))
            #expect([1, 2, 4, 8].contains(settings.deviceMemory ?? 0))
            #expect(!(settings.webglVendor ?? "").isEmpty)
            #expect(!(settings.webglRenderer ?? "").isEmpty)
            #expect(settings.canvasNoise && settings.audioNoise && settings.clientRectsNoise && settings.mediaDevicesSpoof)
            #expect(settings.noiseSeed != nil)
            #expect(geometry.maxWidth == preset.windowWidth)
            #expect(geometry.maxHeight == preset.windowHeight)
            #expect((geometry.minWidth ?? 0) <= preset.windowWidth)
            #expect((geometry.minHeight ?? 0) <= preset.windowHeight)
            #expect(HardwareFootprintPreset.matching(settings: settings) != nil)
        }

        // Even with enableNoise == false, noiseSeed is populated so entropy_defenses_incomplete never fires from nil seed.
        let macPreset = try #require(HardwareFootprintPreset.byId("macos-m2-air"))
        var lowNoise = BrowserSettings.default
        var geom = WindowGeometry(maxWidth: nil, maxHeight: nil, minWidth: nil, minHeight: nil)
        macPreset.apply(to: &lowNoise, geometry: &geom, enableNoise: false)
        #expect(lowNoise.noiseSeed != nil)
        #expect(lowNoise.mediaDevicesSpoof)

        // Non-US timezone derives a matching Accept-Language rather than stamping en-US, and repairs stale default en-US.
        var tokyoSettings = BrowserSettings.default
        tokyoSettings.timezone = "Asia/Tokyo"
        tokyoSettings.acceptLanguages = nil
        macPreset.apply(to: &tokyoSettings, geometry: &geom)
        #expect(tokyoSettings.acceptLanguages == "ja-JP,ja;q=0.9")

        var berlinStale = BrowserSettings.default
        berlinStale.timezone = "Europe/Berlin"
        berlinStale.acceptLanguages = "en-US,en;q=0.9"
        macPreset.apply(to: &berlinStale, geometry: &geom)
        #expect(berlinStale.acceptLanguages == "de-DE,de;q=0.9")

        // Proxy geo auto-sync leaves acceptLanguages unset when timezone is nil.
        var proxyGeo = BrowserSettings.default
        proxyGeo.autoAdjustFromProxyGeo = true
        macPreset.apply(to: &proxyGeo, geometry: &geom)
        #expect(proxyGeo.acceptLanguages == nil)

        // Attached GeoIdentity syncs both timezone and Accept-Language.
        let berlinIdentity = GeoIdentity(
            id: "id-berlin",
            timezone: "Europe/Berlin",
            timezoneOffsetMinutes: 60,
            language: "de-DE",
            languages: ["de-DE", "de"],
            latitude: 52.52,
            longitude: 13.40,
            accuracyMetres: 50,
            claimedOs: .macos
        )
        var identitySettings = BrowserSettings.default
        macPreset.apply(to: &identitySettings, geometry: &geom, identity: berlinIdentity)
        #expect(identitySettings.timezone == "Europe/Berlin")
        #expect(identitySettings.acceptLanguages == "de-DE,de;q=0.9")
    }

    @Test("ServerController raises RLIMIT_NOFILE well above macOS Finder 256-FD default")
    func serverControllerRaisesOpenFileLimit() {
        let current = ServerController.raiseOpenFileLimit()
        #expect(current >= 4_096)
    }

}
