import Foundation
import Testing
@testable import HollowApp

@Suite("Add to Claude Desktop / Cursor")
struct MCPClientInstallerTests {
    private func tempHome() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appending(path: "hollow-mcp-home-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    private func installer(_ home: URL) -> MCPClientInstaller {
        MCPClientInstaller(home: home, mcpBinary: "/Applications/Hollow.app/Contents/MacOS/hollow-mcp", dataRoot: "/tmp/hollow-data")
    }

    @Test("Planning writes nothing")
    func planIsReadOnly() throws {
        let home = try tempHome()
        let plan = try installer(home).plan(for: .cursor)
        #expect(!plan.existed)
        #expect(!FileManager.default.fileExists(atPath: plan.url.path))
        #expect(plan.url.path.hasPrefix(home.path))
        #expect(plan.newContents.contains("\"hollow\""))
    }

    @Test("Existing servers are kept and the old file is backed up")
    func mergesAndBacksUp() throws {
        let home = try tempHome()
        let i = installer(home)
        let url = MCPClientInstaller.Client.claudeDesktop.configURL(home: home)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        let original = #"{"mcpServers":{"other":{"command":"x"}},"theme":"dark"}"#
        try Data(original.utf8).write(to: url)

        let plan = try i.plan(for: .claudeDesktop)
        #expect(plan.existed && !plan.alreadyInstalled)
        let backup = try #require(try i.apply(plan, now: Date(timeIntervalSince1970: 42)))
        #expect(try String(contentsOf: backup, encoding: .utf8) == original)
        #expect(backup.lastPathComponent == "claude_desktop_config.json.hollow-backup-42")

        let written = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as! [String: Any]
        let servers = written["mcpServers"] as! [String: Any]
        #expect(servers["other"] != nil)
        #expect(servers["hollow"] != nil)
        #expect(written["theme"] as? String == "dark")
        #expect(i.isInstalled(.claudeDesktop))
        #expect(try i.plan(for: .claudeDesktop).alreadyInstalled)
    }

    @Test("A config that isn't JSON is left alone")
    func refusesBrokenJSON() throws {
        let home = try tempHome()
        let url = MCPClientInstaller.Client.cursor.configURL(home: home)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("{ not json".utf8).write(to: url)
        #expect(throws: MCPClientInstaller.InstallError.self) { try installer(home).plan(for: .cursor) }
        #expect(try String(contentsOf: url, encoding: .utf8) == "{ not json")
    }
}

@Suite("MCP tool catalogue wire")
struct MCPToolCatalogWireTests {
    @Test("GET /mcp/tools decodes")
    func decodes() throws {
        let json = #"{"count":2,"tools":[{"name":"list_profiles","description":"List profiles"},{"name":"get_profile","description":"Get one"}]}"#
        let catalog = try JSONDecoder().decode(APIClient.MCPToolCatalog.self, from: Data(json.utf8))
        #expect(catalog.count == 2)
        #expect(catalog.tools.first?.name == "list_profiles")
    }
}
