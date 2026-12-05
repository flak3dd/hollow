import Foundation
import Testing
@testable import HollowApp

@Suite("Profile tags and folders")
struct ProfileOrganisationTests {
    private func profile(_ id: String, engine: ProfileEngine = .vendored, folder: String? = nil, tags: [String] = []) -> Profile {
        Profile(
            id: id,
            name: id,
            engine: engine,
            color: "#7496FF",
            geometry: WindowGeometry(maxWidth: 1440, maxHeight: 900, minWidth: 1024, minHeight: 700),
            settings: .default,
            lifecycleState: .ready,
            createdAt: "x",
            updatedAt: "y",
            tags: tags,
            folder: folder
        )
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

    @Test("Overview filters by folder and tag case-insensitively")
    func overviewFilters() {
        let profiles = [
            profile("a", folder: "Zed", tags: ["ads"]),
            profile("b"),
            profile("c", folder: "Amber", tags: ["Ads", "warm"]),
        ]
        #expect(ProfileOrganisation.apply(folder: nil, tag: nil, to: profiles).count == 3)
        #expect(ProfileOrganisation.apply(folder: "", tag: nil, to: profiles).map(\.id) == ["b"])
        #expect(ProfileOrganisation.apply(folder: "Zed", tag: nil, to: profiles).map(\.id) == ["a"])
        #expect(ProfileOrganisation.apply(folder: nil, tag: "ADS", to: profiles).map(\.id) == ["a", "c"])
    }

    @Test("Profiles from servers without tags decode as untagged and unfiled while preserving engine and lifecycle")
    func decodesOldProfiles() throws {
        let full = try JSONEncoder().encode(profile("p1", engine: .hollow, folder: "F", tags: ["a"]))
        var obj = try #require(JSONSerialization.jsonObject(with: full) as? [String: Any])
        #expect(obj["tags"] as? [String] == ["a"] && obj["folder"] as? String == "F")
        let q = try JSONDecoder().decode(Profile.self, from: full)
        #expect(q.tags == ["a"] && q.folder == "F" && q.engine == .hollow && q.lifecycleState == .ready)
        obj.removeValue(forKey: "tags")
        obj.removeValue(forKey: "folder")
        let p = try JSONDecoder().decode(Profile.self, from: JSONSerialization.data(withJSONObject: obj))
        #expect(p.tags.isEmpty)
        let stock = try JSONEncoder().encode(profile("p2", engine: .stock))
        let stockDecoded = try JSONDecoder().decode(Profile.self, from: stock)
        #expect(stockDecoded.engine == .stock)
        #expect(p.folder == nil)
        #expect(p.engine == .hollow)
        #expect(p.lifecycleState == .ready)
    }

    @Test("Saves only send tags and folder when they changed while preserving engine")
    func specSendsOnlyChanges() throws {
        func keys(_ spec: ProfileSpec) throws -> [String: Any] {
            try JSONSerialization.jsonObject(with: JSONEncoder().encode(spec)) as? [String: Any] ?? [:]
        }
        let p = profile("p", engine: .hollow, folder: "Clients", tags: ["a"])
        var draft = ProfileDraft(profile: p)
        draft.name = "Renamed"
        var k = try keys(draft.spec)
        #expect(k["tags"] == nil && k["folder"] == nil)
        #expect(k["engine"] as? String == "hollow")

        draft.tagsText = "a, b"
        k = try keys(draft.spec)
        #expect(k["tags"] as? [String] == ["a", "b"])
        #expect(k["folder"] == nil)

        draft.folderText = "  "
        k = try keys(draft.spec)
        #expect(k.keys.contains("folder"))
        #expect(k["folder"] is NSNull)
    }

    @MainActor
    @Test("requestDeleteProfile sets pendingDeleteProfileId only for existing profiles")
    func requestDeleteProfileState() {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("hollow-delete-test-\(UUID().uuidString)")
        let model = AppModel(server: ServerController(dataRoot: root), useSystemKeychain: false)
        model.seedPreviewState(profiles: [profile("p1")])

        model.requestDeleteProfile(id: "missing-id")
        #expect(model.pendingDeleteProfileId == nil)

        model.requestDeleteProfile(id: "p1")
        #expect(model.pendingDeleteProfileId == "p1")
    }
}
