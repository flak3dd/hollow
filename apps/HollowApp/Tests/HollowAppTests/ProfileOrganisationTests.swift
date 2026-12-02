import Foundation
import Testing
@testable import HollowApp

@Suite("Profile tags and folders")
struct ProfileOrganisationTests {
    private func profile(_ id: String, folder: String? = nil, tags: [String] = []) -> Profile {
        let settings = BrowserSettings(
            headless: false, userAgent: nil, acceptLanguages: nil, timezone: nil, homepage: nil,
            autoAdjustFromProxyGeo: false, hideAutomation: false, hardwareConcurrency: 8, deviceMemory: 8,
            webglVendor: nil, webglRenderer: nil, canvasNoise: true, audioNoise: true, clientRectsNoise: true,
            mediaDevicesSpoof: true, noiseSeed: 1, screenWidth: 1440, screenHeight: 900, extraArgs: [], extensions: []
        )
        return Profile(id: id, name: id, color: "#7496FF",
                       geometry: WindowGeometry(maxWidth: 1440, maxHeight: 900, minWidth: 1024, minHeight: 700),
                       settings: settings, createdAt: "x", updatedAt: "y", tags: tags, folder: folder)
    }

    private func row(_ id: String, folder: String = "", tags: [String] = []) -> FleetRow {
        FleetRow(id: id, name: id, status: "Stopped", statusRank: 1, proxy: "Direct", exit: "—", score: -1,
                 scoreText: "Not run", updated: "", folder: folder, tags: tags)
    }

    @Test("Typed tags are tidied like the server does")
    func parsesTags() {
        #expect(ProfileOrganisation.parseTags(" client-a ,Client-A,, warm   up ") == ["client-a", "warm up"])
        #expect(ProfileOrganisation.parseTags("").isEmpty)
        let many = (1...30).map { "t\($0)" }.joined(separator: ",")
        #expect(ProfileOrganisation.parseTags(many).count == ProfileOrganisation.maxTags)
        #expect(ProfileOrganisation.parseTags(String(repeating: "x", count: 50)).first?.count == ProfileOrganisation.maxTagChars)
    }

    @Test("Blank folders are unfiled and slashes can't make nesting")
    func cleansFolders() {
        #expect(ProfileOrganisation.cleanFolder("   ") == nil)
        #expect(ProfileOrganisation.cleanFolder("  Client  A ") == "Client A")
        #expect(ProfileOrganisation.cleanFolder("a/b") == "a-b")
    }

    @Test("Groups put unfiled first, then folders A–Z, keeping order inside")
    func groups() {
        let ps = [profile("1", folder: "beta"), profile("2"), profile("3", folder: "Alpha"), profile("4", folder: "beta"), profile("5")]
        let g = ProfileOrganisation.grouped(ps)
        #expect(g.map(\.title) == ["Unfiled", "Alpha", "beta"])
        #expect(g.map { $0.profiles.map(\.id) } == [["2", "5"], ["3"], ["1", "4"]])
        #expect(ProfileOrganisation.grouped([profile("a"), profile("b")]).count == 1)
        #expect(ProfileOrganisation.folders(in: ps) == ["Alpha", "beta"])
    }

    @Test("Tag counts merge spellings and sort by use")
    func tagCounts() {
        let ps = [profile("1", tags: ["warm", "ads"]), profile("2", tags: ["Ads"]), profile("3", tags: ["ads"])]
        let t = ProfileOrganisation.tags(in: ps)
        #expect(t.map(\.tag) == ["ads", "warm"])
        #expect(t.map(\.count) == [3, 1])
    }

    @Test("All profiles filters by folder and tag and can group by folder")
    func fleetFilters() {
        let rows = [row("a", folder: "Zed", tags: ["ads"]), row("b"), row("c", folder: "Amber", tags: ["Ads", "warm"])]
        #expect(FleetRow.apply(folder: nil, tag: nil, to: rows).count == 3)
        #expect(FleetRow.apply(folder: "", tag: nil, to: rows).map(\.id) == ["b"])
        #expect(FleetRow.apply(folder: "Zed", tag: nil, to: rows).map(\.id) == ["a"])
        #expect(FleetRow.apply(folder: nil, tag: "ADS", to: rows).map(\.id) == ["a", "c"])
        #expect(FleetRow.groupedByFolder(rows).map(\.id) == ["b", "c", "a"])
    }

    @Test("Profiles from servers without tags decode as untagged and unfiled")
    func decodesOldProfiles() throws {
        // Encode a current profile, strip the new keys, and decode it back.
        let full = try JSONEncoder().encode(profile("p1", folder: "F", tags: ["a"]))
        var obj = try #require(JSONSerialization.jsonObject(with: full) as? [String: Any])
        #expect(obj["tags"] as? [String] == ["a"] && obj["folder"] as? String == "F")
        let q = try JSONDecoder().decode(Profile.self, from: full)
        #expect(q.tags == ["a"] && q.folder == "F")
        obj.removeValue(forKey: "tags")
        obj.removeValue(forKey: "folder")
        let p = try JSONDecoder().decode(Profile.self, from: JSONSerialization.data(withJSONObject: obj))
        #expect(p.tags.isEmpty)
        #expect(p.folder == nil)
    }

    @Test("Saves only send tags and folder when they changed")
    func specSendsOnlyChanges() throws {
        func keys(_ spec: ProfileSpec) throws -> [String: Any] {
            try JSONSerialization.jsonObject(with: JSONEncoder().encode(spec)) as? [String: Any] ?? [:]
        }
        let p = profile("p", folder: "Clients", tags: ["a"])
        var draft = ProfileDraft(profile: p)
        draft.name = "Renamed"
        var k = try keys(draft.spec)
        #expect(k["tags"] == nil && k["folder"] == nil)

        draft.tagsText = "a, b"
        k = try keys(draft.spec)
        #expect(k["tags"] as? [String] == ["a", "b"])
        #expect(k["folder"] == nil)

        draft.folderText = "  "
        k = try keys(draft.spec)
        #expect(k.keys.contains("folder"))
        #expect(k["folder"] is NSNull)
    }
}
