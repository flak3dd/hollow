//
//  VaultCsvPreflight.swift
//  Hollow
//
//  Client-side pre-flight for Bulk CSV Import (cards, personal details and
//  business entities in one file).
//
//  The server is authoritative: it enforces the same bounds and re-derives
//  every kind and alias while sealing. This pass exists purely so a user
//  dropping a 3000-row export, or a sheet saved without the `kind` column,
//  learns that before the upload round-trip instead of after it.
//
//  Parity notes — these mirror `crates/api/src/vault_csv.rs`:
//  - 2 MiB and 500 data-row caps (`MAX_CSV_BYTES`, `MAX_CSV_ROWS`).
//  - RFC 4180 quoting with `""` escapes, embedded newlines, `\r\n`/`\n`, a
//    leading UTF-8 BOM, and `#` comment lines.
//  - Header keys normalised to lowercase snake_case.
//  - Rows with no cell containing non-whitespace are dropped.
//  - Kind inference by content, with the caller's tab default last.
//

import Foundation

/// Outcome of validating a CSV before it is handed to the server.
struct VaultCsvPreflight: Sendable, Equatable {
    /// Data rows detected after comments and blank lines are removed.
    var rowCount: Int = 0
    /// Per-kind row counts for a mixed file, in stable presentation order.
    var countsByKind: [VaultCsvDetectedKind: Int] = [:]
    /// Rows the server would reject. Each message is user-actionable and never
    /// repeats a cell value verbatim.
    var problems: [VaultCsvRowIssueModel] = []
    /// Repeated explicit aliases. Only advisory: with the duplicate mode set to
    /// update these are intentional, and the server decides the final outcome.
    var duplicateAliases: [VaultCsvRowIssueModel] = []

    var isBlocking: Bool { !problems.isEmpty }

    /// True when the file carries more than one preset kind.
    var isMixed: Bool { countsByKind.filter { $0.value > 0 }.count > 1 }

    var totalIssueCount: Int { problems.count + duplicateAliases.count }
}

/// The three preset kinds a CSV row can seal into. `document` presets carry
/// binary payloads and are deliberately not importable.
enum VaultCsvDetectedKind: String, CaseIterable, Identifiable, Sendable {
    case card
    case personal
    case entity

    var id: String { rawValue }

    var singularLabel: String {
        switch self {
        case .card: "card"
        case .personal: "personal details"
        case .entity: "business entity"
        }
    }

    var icon: String {
        switch self {
        case .card: "creditcard"
        case .personal: "person.text.rectangle"
        case .entity: "building.2"
        }
    }

    /// Strictly parses the `kind` column, matching `AutofillPresetKind::from_str_strict`.
    init?(kindColumn raw: String) {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "card": self = .card
        case "personal": self = .personal
        case "entity": self = .entity
        default: return nil
        }
    }
}

private struct VaultCsvParsedRow {
    let line: Int
    let cells: [String]
}

private struct VaultCsvParsedTable {
    let headers: [String]
    let rows: [VaultCsvParsedRow]
}

private struct VaultCsvParseError: Error {
    let line: Int
    let message: String
}

enum VaultCsvPreflightChecker {
    static let maxBytes = 2 * 1024 * 1024
    static let maxRows = 500

    /// Column aliases the server accepts for each signal, so the client's kind
    /// inference agrees with the server's.
    private static let cardNumberKeys = ["card_number", "number", "pan", "card_pan"]
    private static let legalNameKeys = ["legal_name", "company", "entity_name"]
    private static let personalKeys = ["full_name", "first_name", "email", "address_line1", "address"]
    private static let kindKeys = ["kind", "type", "preset_kind"]
    private static let aliasKeys = ["alias", "handle"]

    /// Validates `csv` as if it were uploaded from `defaultKind`'s tab.
    static func check(
        _ csv: String,
        defaultKind: VaultCsvDetectedKind? = nil
    ) -> VaultCsvPreflight {
        var report = VaultCsvPreflight()

        guard !csv.utf8.isEmpty else {
            report.problems = [
                VaultCsvRowIssueModel(
                    line: 0,
                    message: "The file is empty. Download a template to see the expected columns."
                )
            ]
            return report
        }
        let byteCount = csv.utf8.count
        if byteCount > maxBytes {
            report.problems = [
                VaultCsvRowIssueModel(
                    line: 0,
                    message: "The file is \(byteLabel(byteCount)); the limit is \(maxBytes / (1024 * 1024)) MB. Split it into smaller files."
                )
            ]
            return report
        }

        let table: VaultCsvParsedTable
        do {
            table = try parseTable(csv)
        } catch let error as VaultCsvParseError {
            report.problems = [VaultCsvRowIssueModel(line: error.line, message: error.message)]
            return report
        } catch {
            report.problems = [
                VaultCsvRowIssueModel(line: 0, message: "The file could not be read as CSV.")
            ]
            return report
        }

        if table.rows.count > maxRows {
            report.problems = [
                VaultCsvRowIssueModel(
                    line: table.rows[maxRows].line,
                    message: "The file has \(table.rows.count) data rows; the limit is \(maxRows) per upload. Split it into smaller files."
                )
            ]
            // A bounds failure stops the count: partial numbers would mislead.
            return report
        }

        report.rowCount = table.rows.count
        var headers: [String: Int] = [:]
        for (index, name) in table.headers.enumerated() where !name.isEmpty {
            if headers[name] == nil { headers[name] = index }
        }
        classify(table.rows, headers: headers, defaultKind: defaultKind, into: &report)
        return report
    }

    /// Assigns each row a kind (kind column, then content, then tab default)
    /// and accumulates counts, blocking problems and duplicate aliases.
    private static func classify(
        _ rows: [VaultCsvParsedRow],
        headers: [String: Int],
        defaultKind: VaultCsvDetectedKind?,
        into report: inout VaultCsvPreflight
    ) {
        var seenAliases: [String: Int] = [:]

        for row in rows {
            let explicitAlias = cell(headers, row, aliasKeys)
            let rawKind = cell(headers, row, kindKeys)

            let kind: VaultCsvDetectedKind
            if let rawKind {
                guard let parsed = VaultCsvDetectedKind(kindColumn: rawKind) else {
                    report.problems.append(
                        VaultCsvRowIssueModel(
                            line: row.line,
                            alias: explicitAlias,
                            message: rawKind.lowercased() == "document"
                                ? "Document presets hold binary files and must be added individually."
                                : "Unrecognised value in the kind column. Use card, personal or entity."
                        )
                    )
                    continue
                }
                kind = parsed
            } else if cell(headers, row, cardNumberKeys) != nil {
                kind = .card
            } else if cell(headers, row, legalNameKeys) != nil {
                kind = .entity
            } else if cell(headers, row, personalKeys) != nil {
                kind = .personal
            } else if let defaultKind {
                kind = defaultKind
            } else {
                report.problems.append(
                    VaultCsvRowIssueModel(
                        line: row.line,
                        alias: explicitAlias,
                        message: "Cannot tell what this row holds. Fill one of card_number, legal_name, full_name, email or address_line1, or add a kind column."
                    )
                )
                continue
            }

            report.countsByKind[kind, default: 0] += 1

            // Only explicit aliases can be compared ahead of time; the server
            // derives the rest from labels and last-4 digits as it seals.
            guard let explicitAlias else { continue }
            let key = slugify(explicitAlias)
            if let firstLine = seenAliases[key] {
                report.duplicateAliases.append(
                    VaultCsvRowIssueModel(
                        line: row.line,
                        alias: explicitAlias,
                        message: "Same alias as line \(firstLine). Its row is kept unless duplicates are set to update."
                    )
                )
            } else {
                seenAliases[key] = row.line
            }
        }
    }

    /// One-sentence restatement of what the file contains, for the UI.
    static func summaryLine(for report: VaultCsvPreflight) -> String {
        guard report.rowCount > 0 else { return "No data rows found." }
        let rows = "\(report.rowCount) row\(report.rowCount == 1 ? "" : "s")"
        let kinds = VaultCsvDetectedKind.allCases.compactMap { kind -> String? in
            guard let count = report.countsByKind[kind], count > 0 else { return nil }
            return "\(count) \(kind.singularLabel)"
        }
        guard !kinds.isEmpty else { return rows }
        return "\(rows): \(kinds.joined(separator: ", "))"
    }

    /// Lowercase snake_case, matching `normalize_header_key`.
    private static func normalizeHeaderKey(_ raw: String) -> String {
        let mapped = raw
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
            .map { ch -> Character in
                if ch.isLetter || ch.isNumber { return ch }
                return "_"
            }
        return String(mapped
            .split(separator: "_", omittingEmptySubsequences: true)
            .joined(separator: "_"))
    }

    /// First non-empty cell for any accepted column name, matching `cell_for`.
    private static func cell(
        _ headers: [String: Int],
        _ row: VaultCsvParsedRow,
        _ keys: [String]
    ) -> String? {
        for key in keys {
            guard let index = headers[key], index < row.cells.count else { continue }
            let trimmed = row.cells[index].trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty { return trimmed }
        }
        return nil
    }

    /// Matches `slugify_alias` so aliases compare the way the server compares them.
    static func slugify(_ raw: String) -> String {
        var slug = ""
        var previousWasSeparator = false
        for ch in raw.trimmingCharacters(in: .whitespacesAndNewlines) {
            if ch.isLetter || ch.isNumber || ch == "-" || ch == "_" {
                slug.append(contentsOf: ch.lowercased())
                previousWasSeparator = false
            } else if !previousWasSeparator && !slug.isEmpty {
                slug.append("_")
                previousWasSeparator = true
            }
        }
        let trimmed = slug.trimmingCharacters(in: CharacterSet(charactersIn: "_"))
        return String(trimmed.prefix(64))
    }

    private static func byteLabel(_ count: Int) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(count), countStyle: .file)
    }

    // MARK: - RFC 4180 parsing

    /// Character-by-character port of `parse_csv_table`, so a file the client
    /// accepts is not rejected by the server for a different reason.
    private static func parseTable(_ raw: String) throws -> VaultCsvParsedTable {
        let input = raw.hasPrefix("\u{FEFF}") ? String(raw.dropFirst()) : raw

        var records: [(line: Int, cells: [String])] = []
        var cells: [String] = []
        var currentCell = ""
        var inQuotes = false
        var rowStartLine = 1
        var currentLine = 1
        var atRowStart = true
        var inComment = false

        let chars = Array(input)
        var index = 0

        func flushRow() {
            cells.append(currentCell)
            currentCell = ""
            if cells.contains(where: { !$0.trimmingCharacters(in: .whitespaces).isEmpty }) {
                records.append((rowStartLine, cells))
            }
            cells = []
        }

        while index < chars.count {
            let ch = chars[index]

            if inComment {
                if ch == "\n" {
                    inComment = false
                    currentLine += 1
                    atRowStart = true
                } else if ch == "\r" {
                    if index + 1 < chars.count, chars[index + 1] == "\n" { index += 1 }
                    inComment = false
                    currentLine += 1
                    atRowStart = true
                }
                index += 1
                continue
            }

            if atRowStart && !inQuotes {
                rowStartLine = currentLine
                if ch == "#" && cells.isEmpty && currentCell.isEmpty {
                    inComment = true
                    index += 1
                    continue
                }
            }
            atRowStart = false

            if inQuotes {
                if ch == "\"" {
                    if index + 1 < chars.count, chars[index + 1] == "\"" {
                        currentCell.append("\"")
                        index += 1
                    } else {
                        inQuotes = false
                    }
                } else if ch == "\r" {
                    currentCell.append("\n")
                    if index + 1 < chars.count, chars[index + 1] == "\n" { index += 1 }
                    currentLine += 1
                } else if ch == "\n" {
                    currentCell.append("\n")
                    currentLine += 1
                } else {
                    currentCell.append(ch)
                }
                index += 1
                continue
            }

            switch ch {
            case "\"" where currentCell.isEmpty:
                inQuotes = true
            case ",":
                cells.append(currentCell)
                currentCell = ""
            case "\r":
                if index + 1 < chars.count, chars[index + 1] == "\n" { index += 1 }
                flushRow()
                currentLine += 1
                atRowStart = true
            case "\n":
                flushRow()
                currentLine += 1
                atRowStart = true
            default:
                currentCell.append(ch)
            }
            index += 1
        }

        if inQuotes {
            throw VaultCsvParseError(
                line: rowStartLine,
                message: "A quoted value starting on line \(rowStartLine) is never closed. Look for a missing closing quote."
            )
        }

        if !currentCell.isEmpty || !cells.isEmpty {
            flushRow()
        }

        guard let headerRecord = records.first else {
            throw VaultCsvParseError(
                line: 0,
                message: "No header row found. Download a template to see the expected columns."
            )
        }
        let headers = headerRecord.cells.map(normalizeHeaderKey)
        if headers.allSatisfy({ $0.isEmpty }) {
            throw VaultCsvParseError(
                line: headerRecord.line,
                message: "The header row has no column names. Download a template to see the expected columns."
            )
        }

        let rows = records.dropFirst().map { VaultCsvParsedRow(line: $0.line, cells: $0.cells) }
        if rows.isEmpty {
            throw VaultCsvParseError(
                line: headerRecord.line,
                message: "The file has a header row but no data rows."
            )
        }

        return VaultCsvParsedTable(headers: headers, rows: rows)
    }
}
