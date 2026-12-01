//
//  DropImport.swift
//  Hollow
//
//  Drag and drop: archives onto the window, cookie files onto the Cookies
//  tab, and a proxy list onto Proxies. The parsing lives here, apart from the
//  views, so it can be tested without a window.
//

import Foundation

enum DropImport {
    /// File extensions accepted as a profile archive when dropped on the window.
    static let archiveExtensions: Set<String> = ["hollow", "zip", "tar", "gz", "tgz"]

    static func isArchive(_ url: URL) -> Bool {
        url.isFileURL && archiveExtensions.contains(url.pathExtension.lowercased())
    }
}

/// Parses a pasted or dropped proxy list, one proxy per line.
///
/// Accepted forms:
/// - `scheme://[user:pass@]host:port` where scheme is http, https, socks5 or socks5h
/// - `host:port`
/// - `host:port:user:pass`
///
/// Blank lines and lines starting with `#` are ignored; anything else that
/// does not parse is counted as skipped rather than guessed at.
enum ProxyListParser {
    struct Result: Equatable {
        var proxies: [Entry] = []
        var skipped = 0
    }

    struct Entry: Equatable {
        var kind: ProxyKind
        var host: String
        var port: Int
        var username: String?
        var password: String?

        var name: String { "\(host):\(port)" }

        var input: ProxyInput {
            ProxyInput(
                name: name,
                kind: kind,
                host: host,
                port: port,
                username: username,
                password: password,
                socksRemoteDns: true,
                expectedCountry: nil,
                expectedIp: nil
            )
        }
    }

    static func parse(_ text: String) -> Result {
        var result = Result()
        for raw in text.split(whereSeparator: \.isNewline) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.isEmpty || line.hasPrefix("#") { continue }
            if let entry = parseLine(line) {
                result.proxies.append(entry)
            } else {
                result.skipped += 1
            }
        }
        return result
    }

    static func parseLine(_ line: String) -> Entry? {
        if line.contains("://") {
            guard let comps = URLComponents(string: line),
                  let scheme = comps.scheme?.lowercased(),
                  let host = comps.host, !host.isEmpty,
                  let port = comps.port, (1...65535).contains(port) else { return nil }
            let kind: ProxyKind
            switch scheme {
            case "http", "https": kind = .http
            case "socks5", "socks5h", "socks": kind = .socks5
            default: return nil
            }
            return Entry(kind: kind, host: host, port: port,
                         username: comps.user?.removingPercentEncoding.flatMap { $0.isEmpty ? nil : $0 },
                         password: comps.password?.removingPercentEncoding.flatMap { $0.isEmpty ? nil : $0 })
        }
        let parts = line.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
        guard parts.count == 2 || parts.count == 4,
              !parts[0].isEmpty, !parts[0].contains(" "),
              let port = Int(parts[1]), (1...65535).contains(port) else { return nil }
        if parts.count == 4 {
            guard !parts[2].isEmpty else { return nil }
            return Entry(kind: .http, host: parts[0], port: port, username: parts[2],
                         password: parts[3].isEmpty ? nil : parts[3])
        }
        return Entry(kind: .http, host: parts[0], port: port, username: nil, password: nil)
    }
}
