//
//  ProfileOrganisation.swift
//  Hollow
//
//  Tags and folders: the client-side mirror of the server's normalisation,
//  plus the lists and groupings the sidebar and All profiles overview show.
//

import Foundation

enum ProfileOrganisation {
    static let maxTags = 20
    static let maxTagChars = 32
    static let maxFolderChars = 64

    private static func tidy(_ s: String) -> String {
        s.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    /// Same rules as the server: trimmed, inner spaces collapsed, empties and
    /// case-insensitive duplicates dropped (first spelling wins), order kept,
    /// over-long tags cut to the limit, at most 20.
    static func normalizeTags(_ raw: [String]) -> [String] {
        var out: [String] = []
        for t in raw {
            let tag = String(tidy(t).filter { !$0.isNewline && $0 != "," }.prefix(maxTagChars))
            guard !tag.isEmpty, !out.contains(where: { $0.lowercased() == tag.lowercased() }) else { continue }
            out.append(tag)
        }
        return Array(out.prefix(maxTags))
    }

    /// Parses what someone types in a tag field: comma-separated.
    static func parseTags(_ text: String) -> [String] {
        normalizeTags(text.split(separator: ",").map(String.init))
    }

    /// A folder name as the server will store it, or nil for "unfiled".
    static func cleanFolder(_ raw: String) -> String? {
        let f = String(tidy(raw).replacingOccurrences(of: "/", with: "-").prefix(maxFolderChars))
        return f.isEmpty ? nil : f
    }

    /// Every folder in use, sorted.
    static func folders(in profiles: [Profile]) -> [String] {
        Array(Set(profiles.compactMap(\.folder))).sorted { $0.localizedCaseInsensitiveCompare($1) == .orderedAscending }
    }

    /// Every tag in use with how many profiles carry it, most used first.
    static func tags(in profiles: [Profile]) -> [(tag: String, count: Int)] {
        var counts: [String: (String, Int)] = [:]
        for p in profiles {
            for t in p.tags {
                let key = t.lowercased()
                counts[key] = (counts[key]?.0 ?? t, (counts[key]?.1 ?? 0) + 1)
            }
        }
        return counts.values
            .map { (tag: $0.0, count: $0.1) }
            .sorted { $0.count != $1.count ? $0.count > $1.count : $0.tag.localizedCaseInsensitiveCompare($1.tag) == .orderedAscending }
    }

    /// Folder filter: nil = every folder, "" = unfiled, else that folder.
    /// Tag filter: nil = any, else profiles carrying that tag (case-insensitive).
    static func apply(folder: String?, tag: String?, to profiles: [Profile]) -> [Profile] {
        profiles.filter { profile in
            let currentFolder = profile.folder ?? ""
            let folderMatches = folder == nil || currentFolder == folder
            let tagMatches = tag == nil || profile.tags.contains { $0.lowercased() == tag!.lowercased() }
            return folderMatches && tagMatches
        }
    }

    struct Group: Identifiable, Equatable {
        /// nil is the unfiled group.
        let folder: String?
        let profiles: [Profile]
        var id: String { folder ?? "\u{0}unfiled" }
        var title: String { folder ?? "Unfiled" }
    }

    /// Profiles grouped by folder: unfiled first, then folders A–Z, each
    /// keeping the incoming order. With no folders at all there is one group.
    static func grouped(_ profiles: [Profile]) -> [Group] {
        var unfiled: [Profile] = []
        var byFolder: [String: [Profile]] = [:]
        for p in profiles {
            if let f = p.folder { byFolder[f, default: []].append(p) } else { unfiled.append(p) }
        }
        var out: [Group] = []
        if !unfiled.isEmpty { out.append(Group(folder: nil, profiles: unfiled)) }
        for f in byFolder.keys.sorted(by: { $0.localizedCaseInsensitiveCompare($1) == .orderedAscending }) {
            out.append(Group(folder: f, profiles: byFolder[f] ?? []))
        }
        return out
    }
}
