import AppKit
import SwiftUI

/// Parses and formats agent/team-run final verdicts into clean human-readable previews and structured UI blocks
/// without corrupting valid JSON payloads.
enum VerdictFormatter {
    enum Block: Equatable {
        case heading(String)
        case paragraph(String)
        case bullet(key: String?, value: String)
        case table(headers: [String], rows: [[String]])
        case json(pretty: String)
    }

    /// Strips outer markdown/json code fences when a model wraps its response in triple backticks.
    static func unwrapOuterFence(_ raw: String) -> String {
        let normalized = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\r\n", with: "\n")
        for fence in ["```markdown\n", "```md\n", "```json\n", "```text\n", "```\n"] {
            if normalized.hasPrefix(fence), normalized.hasSuffix("\n```") {
                let startIdx = normalized.index(normalized.startIndex, offsetBy: fence.count)
                let endIdx = normalized.index(normalized.endIndex, offsetBy: -4)
                let inner = String(normalized[startIdx..<endIdx]).trimmingCharacters(in: .whitespacesAndNewlines)
                if !inner.isEmpty {
                    return inner
                }
            }
        }
        return normalized
    }

    /// Returns pretty-printed JSON if the trimmed (or fence-unwrapped) string is a valid JSON object or array.
    static func prettyJSONIfValid(_ raw: String) -> String? {
        let cleaned = unwrapOuterFence(raw)
        guard let first = cleaned.first, first == "{" || first == "[" else { return nil }
        guard let data = cleaned.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data),
              JSONSerialization.isValidJSONObject(obj),
              let prettyData = try? JSONSerialization.data(
                  withJSONObject: obj,
                  options: [.prettyPrinted, .sortedKeys]
              ),
              let prettyStr = String(data: prettyData, encoding: .utf8)
        else {
            return nil
        }
        return prettyStr
    }

    /// Produces a clean single-line human preview from raw verdict text for collapsed rows and list subtitles.
    static func previewLine(from raw: String?) -> String {
        guard let raw else { return "" }
        let trimmed = unwrapOuterFence(raw)
        if trimmed.isEmpty { return "" }

        if let data = trimmed.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data)
        {
            if let dict = obj as? [String: Any] {
                let pairs = dict.keys.sorted().prefix(3).compactMap { k -> String? in
                    guard let val = dict[k] else { return nil }
                    let rendered = compactScalar(val)
                    return rendered.isEmpty ? nil : "\(k): \(rendered)"
                }
                if !pairs.isEmpty {
                    return pairs.joined(separator: " · ")
                }
            } else if let arr = obj as? [Any] {
                return "\(arr.count) structured item\(arr.count == 1 ? "" : "s")"
            }
        }

        let lines = trimmed.components(separatedBy: .newlines)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }

        // Prefer the first substantive non-heading line (skipping generic section headers like "### Verdict").
        let candidateLines = lines.filter { line in
            if line.hasPrefix("#") {
                let title = line.drop(while: { $0 == "#" || $0 == " " }).lowercased()
                return title != "verdict" && title != "summary" && title != "key findings & evidence" && title != "result"
            }
            return true
        }
        let chosen = candidateLines.first ?? lines.first ?? trimmed
        return stripMarkdownSyntax(chosen)
    }

    /// Splits a raw verdict into structured headings, paragraphs, key-value bullets, markdown tables, or pretty JSON.
    static func parseBlocks(from raw: String) -> [Block] {
        let cleaned = unwrapOuterFence(raw)
        if cleaned.isEmpty { return [] }

        if let pretty = prettyJSONIfValid(cleaned) {
            return [.json(pretty: pretty)]
        }

        let lines = cleaned.components(separatedBy: "\n")
        var blocks: [Block] = []
        var paragraphBuffer: [String] = []
        var idx = 0

        func flushParagraph() {
            let joined = paragraphBuffer
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .filter { !$0.isEmpty }
                .joined(separator: " ")
            if !joined.isEmpty {
                blocks.append(.paragraph(joined))
            }
            paragraphBuffer.removeAll()
        }

        while idx < lines.count {
            let line = lines[idx]
            let trimmed = line.trimmingCharacters(in: .whitespaces)

            if trimmed.isEmpty {
                flushParagraph()
                idx += 1
                continue
            }

            // Markdown table detection: | col1 | col2 | followed by | --- | --- |
            if trimmed.hasPrefix("|"),
               idx + 1 < lines.count,
               isMarkdownTableSeparator(lines[idx + 1])
            {
                flushParagraph()
                let headers = parseTableRow(trimmed)
                idx += 2
                var rows: [[String]] = []
                while idx < lines.count {
                    let rowLine = lines[idx].trimmingCharacters(in: .whitespaces)
                    if rowLine.isEmpty || !rowLine.hasPrefix("|") { break }
                    let parsedRow = parseTableRow(rowLine)
                    if !parsedRow.isEmpty {
                        rows.append(parsedRow)
                    }
                    idx += 1
                }
                if !headers.isEmpty {
                    blocks.append(.table(headers: headers, rows: rows))
                }
                continue
            }

            // Heading detection (# / ## / ### / ####)
            if trimmed.hasPrefix("#") {
                flushParagraph()
                let title = trimmed.drop(while: { $0 == "#" || $0 == " " })
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                if !title.isEmpty {
                    blocks.append(.heading(stripBoldMarkers(title)))
                }
                idx += 1
                continue
            }

            // Bullet or numbered item detection
            if let bulletBody = stripBulletPrefix(trimmed) {
                flushParagraph()
                if let (k, v) = splitKeyValue(bulletBody) {
                    blocks.append(.bullet(key: k, value: v))
                } else {
                    blocks.append(.bullet(key: nil, value: bulletBody))
                }
                idx += 1
                continue
            }

            paragraphBuffer.append(trimmed)
            idx += 1
        }

        flushParagraph()
        return blocks
    }

    // MARK: - Helpers

    private static func compactScalar(_ value: Any) -> String {
        switch value {
        case let s as String: return s
        case let n as NSNumber: return n.stringValue
        case let b as Bool: return b ? "true" : "false"
        case let arr as [Any]: return "[\(arr.count) items]"
        case let dict as [String: Any]: return "{\(dict.count) fields}"
        default: return ""
        }
    }

    private static func stripMarkdownSyntax(_ line: String) -> String {
        var s = line.trimmingCharacters(in: .whitespacesAndNewlines)
        while s.hasPrefix("#") || s.hasPrefix(" ") {
            s.removeFirst()
        }
        if let bullet = stripBulletPrefix(s) {
            s = bullet
        }
        s = stripBoldMarkers(s)
        s = s.replacingOccurrences(of: "`", with: "")
        return s.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func stripBoldMarkers(_ text: String) -> String {
        text.replacingOccurrences(of: "**", with: "")
            .replacingOccurrences(of: "__", with: "")
    }

    private static func stripBulletPrefix(_ trimmed: String) -> String? {
        for prefix in ["- ", "* ", "• "] {
            if trimmed.hasPrefix(prefix) {
                return String(trimmed.dropFirst(prefix.count)).trimmingCharacters(in: .whitespaces)
            }
        }
        // Numbered list prefix e.g. "1. Item"
        if let dotRange = trimmed.range(of: ". ") {
            let prefix = trimmed[..<dotRange.lowerBound]
            if !prefix.isEmpty, prefix.allSatisfy(\.isNumber) {
                return String(trimmed[dotRange.upperBound...]).trimmingCharacters(in: .whitespaces)
            }
        }
        return nil
    }

    private static func splitKeyValue(_ text: String) -> (String, String)? {
        // Explicit "**Key**: Value" pattern
        if text.hasPrefix("**"),
           let close = text.range(of: "**:", options: [], range: text.index(text.startIndex, offsetBy: 2)..<text.endIndex)
        {
            let keyStart = text.index(text.startIndex, offsetBy: 2)
            let key = String(text[keyStart..<close.lowerBound]).trimmingCharacters(in: .whitespaces)
            let val = String(text[close.upperBound...]).trimmingCharacters(in: .whitespaces)
            if !key.isEmpty && !val.isEmpty {
                return (key, val)
            }
        }
        // Plain "Key: Value" when Key is short and not a URL scheme
        if let colonIdx = text.firstIndex(of: ":") {
            let key = String(text[..<colonIdx]).trimmingCharacters(in: .whitespaces)
            let afterColon = text.index(after: colonIdx)
            let val = String(text[afterColon...]).trimmingCharacters(in: .whitespaces)
            let isUrl = key.lowercased() == "http" || key.lowercased() == "https"
            if !isUrl && !key.isEmpty && key.count <= 40 && !val.isEmpty {
                return (stripBoldMarkers(key), val)
            }
        }
        return nil
    }

    private static func isMarkdownTableSeparator(_ line: String) -> Bool {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        guard trimmed.hasPrefix("|") else { return false }
        let cols = parseTableRow(trimmed)
        return !cols.isEmpty && cols.allSatisfy { col in
            let c = col.replacingOccurrences(of: "-", with: "")
                .replacingOccurrences(of: ":", with: "")
                .trimmingCharacters(in: .whitespaces)
            return c.isEmpty
        }
    }

    private static func parseTableRow(_ line: String) -> [String] {
        var trimmed = line.trimmingCharacters(in: .whitespaces)
        if trimmed.hasPrefix("|") { trimmed.removeFirst() }
        if trimmed.hasSuffix("|") { trimmed.removeLast() }
        return trimmed
            .components(separatedBy: "|")
            .map { $0.trimmingCharacters(in: .whitespaces) }
    }
}

/// Renders structured final verdicts, markdown tables/bullets, pretty JSON payloads,
/// unmentioned workspace findings, and proof badges in a clean card layout.
struct StructuredAgentVerdictView: View {
    let title: String
    var promptGoal: String? = nil
    let rawText: String
    var isError: Bool = false
    var workspace: TaskWorkspaceModel? = nil
    var proofResults: [ProofResultModel]? = nil
    var steps: [AgentStep] = []
    var activeHarnessTier: String? = nil
    var compact: Bool = false

    @Environment(\.colorScheme) private var colorScheme
    @State private var copied: Bool = false
    @State private var showRawJson: Bool = true
    @State private var showActionJournal: Bool = false

    private var parsedBlocks: [VerdictFormatter.Block] {
        VerdictFormatter.parseBlocks(from: rawText)
    }

    private var extraEntities: [WorkspaceEntityModel] {
        guard let ws = workspace else { return [] }
        let lowerRaw = rawText.lowercased()
        return ws.entities.filter { ent in
            let v = ent.value.trimmingCharacters(in: .whitespacesAndNewlines)
            return !v.isEmpty && !lowerRaw.contains(v.lowercased())
        }
    }

    var body: some View {
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let headerTint = isError ? failedInk : liveInk

        VStack(alignment: .leading, spacing: compact ? 8 : 10) {
            HStack(spacing: 8) {
                Text(title.uppercased())
                    .font(Typo.monoMicro.weight(.semibold))
                    .foregroundStyle(headerTint)

                if let tierLabel = Self.tierDisplayName(activeHarnessTier) {
                    PillBadge(text: tierLabel, tint: Palette.accent)
                }

                if let goal = promptGoal?.trimmingCharacters(in: .whitespacesAndNewlines),
                   !goal.isEmpty
                {
                    Text("·")
                        .foregroundStyle(Palette.textFaint)
                    Text(goal)
                        .font(.system(size: 11.5))
                        .foregroundStyle(Palette.textFaint)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }

                Spacer()

                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(rawText, forType: .string)
                    copied = true
                    Task {
                        try? await Task.sleep(for: .seconds(1.5))
                        copied = false
                    }
                } label: {
                    Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(copied ? liveInk : accentInk)
                }
                .buttonStyle(.plain)
            }

            VStack(alignment: .leading, spacing: compact ? 6 : 8) {
                ForEach(Array(parsedBlocks.enumerated()), id: \.offset) { _, block in
                    renderBlock(block, isError: isError, failedInk: failedInk, accentInk: accentInk)
                }
            }

            if !extraEntities.isEmpty {
                VStack(alignment: .leading, spacing: 5) {
                    Text("EXTRACTED WORKSPACE FINDINGS")
                        .font(Typo.monoMicro.weight(.semibold))
                        .foregroundStyle(Palette.textDim)
                    ForEach(extraEntities, id: \.key) { ent in
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Text(ent.key)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(Palette.textDim)
                                .frame(minWidth: 72, alignment: .leading)
                            Text(ent.value)
                                .font(.system(size: 12.5))
                                .foregroundStyle(Palette.text)
                                .textSelection(.enabled)
                            if ent.verified {
                                PillBadge(text: "Verified", tint: Palette.live)
                            }
                        }
                    }
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.panel.opacity(0.45)))
            }

            if let proofs = proofResults, !proofs.isEmpty {
                HStack(spacing: 6) {
                    ForEach(Array(proofs.enumerated()), id: \.offset) { _, proof in
                        HStack(spacing: 4) {
                            Image(systemName: proof.passed ? "checkmark.seal.fill" : "xmark.seal.fill")
                                .font(.system(size: 10.5))
                                .foregroundStyle(proof.passed ? liveInk : failedInk)
                            Text(proof.detail)
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.textDim)
                                .lineLimit(1)
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(
                            Capsule()
                                .fill((proof.passed ? Palette.live : Palette.failed).opacity(0.10))
                        )
                    }
                }
            }

            if !steps.isEmpty {
                DisclosureGroup(isExpanded: $showActionJournal) {
                    VStack(alignment: .leading, spacing: 5) {
                        ForEach(steps, id: \.index) { step in
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text("#\(step.index)")
                                    .font(Typo.monoMicro)
                                    .foregroundStyle(Palette.textFaint)
                                    .frame(width: 26, alignment: .leading)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(step.plainTitle)
                                        .font(.system(size: 12, weight: .medium))
                                        .foregroundStyle(Palette.text)
                                    if !step.outcome.isEmpty {
                                        Text(step.outcome)
                                            .font(Typo.monoMicro)
                                            .foregroundStyle(Palette.textDim)
                                            .lineLimit(2)
                                    }
                                }
                                Spacer(minLength: 4)
                                if let ms = step.elapsedMs ?? step.durationMs {
                                    Text("\(ms) ms")
                                        .font(Typo.monoMicro)
                                        .foregroundStyle(Palette.textFaint)
                                }
                            }
                            .padding(.vertical, 2)
                        }
                    }
                    .padding(.top, 6)
                } label: {
                    Text("ActionJournal & Proof Trail (\(steps.count) step\(steps.count == 1 ? "" : "s"))")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(accentInk)
                }
            }
        }
        .padding(compact ? 10 : 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(isError ? Palette.failed.opacity(0.08) : Palette.inset)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(isError ? Palette.failed.opacity(0.28) : Palette.stroke, lineWidth: 1)
        )
    }

    @ViewBuilder
    private func renderBlock(
        _ block: VerdictFormatter.Block,
        isError: Bool,
        failedInk: Color,
        accentInk: Color
    ) -> some View {
        switch block {
        case .heading(let title):
            Text(title)
                .font(.system(size: compact ? 12.5 : 13, weight: .semibold))
                .foregroundStyle(isError ? failedInk : Palette.text)
                .padding(.top, 2)

        case .paragraph(let text):
            markdownText(text)
                .font(.system(size: compact ? 12.5 : 13))
                .foregroundStyle(isError ? failedInk : Palette.text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)

        case .bullet(let key, let value):
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Circle()
                    .fill(isError ? failedInk : accentInk)
                    .frame(width: 4.5, height: 4.5)
                    .offset(y: -2)
                if let key {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(key)
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(Palette.textDim)
                        markdownText(value)
                            .font(.system(size: compact ? 12.5 : 13))
                            .foregroundStyle(Palette.text)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } else {
                    markdownText(value)
                        .font(.system(size: compact ? 12.5 : 13))
                        .foregroundStyle(isError ? failedInk : Palette.text)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }

        case .table(let headers, let rows):
            ScrollView(.horizontal, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    HStack(spacing: 12) {
                        ForEach(Array(headers.enumerated()), id: \.offset) { _, h in
                            Text(h)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(Palette.textDim)
                                .frame(minWidth: 88, alignment: .leading)
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .background(Palette.panel.opacity(0.65))

                    ForEach(Array(rows.enumerated()), id: \.offset) { rIdx, row in
                        HStack(spacing: 12) {
                            ForEach(Array(headers.indices), id: \.self) { cIdx in
                                let cell = cIdx < row.count ? row[cIdx] : ""
                                Text(cell)
                                    .font(.system(size: 12))
                                    .foregroundStyle(Palette.text)
                                    .textSelection(.enabled)
                                    .frame(minWidth: 88, alignment: .leading)
                            }
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(rIdx.isMultiple(of: 2) ? Color.clear : Palette.panel.opacity(0.28))
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(Palette.stroke, lineWidth: 1)
                )
            }

        case .json(let pretty):
            DisclosureGroup(isExpanded: $showRawJson) {
                ScrollView(.horizontal, showsIndicators: false) {
                    Text(pretty)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.text)
                        .textSelection(.enabled)
                        .padding(8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.panel.opacity(0.55)))
            } label: {
                Text("Structured JSON Payload")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(accentInk)
            }
        }
    }

    private func markdownText(_ source: String) -> Text {
        if let attr = try? AttributedString(
            markdown: source,
            options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        ) {
            return Text(attr)
        }
        return Text(source)
    }

    private static func tierDisplayName(_ raw: String?) -> String? {
        switch raw {
        case "tier0_compiled_trace": "Tier 0 · Trace"
        case "tier1_grok_build": "Grok Build"
        case "tier2_external_acp": "External ACP"
        case "tier3_minimal_builtin": "Built-in Fallback"
        default: nil
        }
    }
}
