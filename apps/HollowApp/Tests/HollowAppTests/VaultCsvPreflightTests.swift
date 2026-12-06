//
//  VaultCsvPreflightTests.swift
//  HollowAppTests
//
//  The pre-flight pass exists to mirror `crates/api/src/vault_csv.rs` closely
//  enough that a file it rejects is one the server would reject too. These
//  tests pin the rules that are easy to let drift: RFC 4180 quoting, the
//  2 MiB/500-row bounds, kind inference order, and alias slugging.
//

import Foundation
import Testing
@testable import HollowApp

@Suite("Vault CSV pre-flight")
struct VaultCsvPreflightTests {
    private let mixedCSV = """
    alias,label,cardholder_name,card_number,card_exp,card_cvv,full_name,email,legal_name,tax_id
    my_visa,My Visa,Alex Morgan,4242424242424242,08/2029,123,,,,
    home_shipping,Home Shipping,,,,,Alex Morgan,alex@example.com,,
    acme_labs,Acme,,,,,,,Acme Labs Pty Ltd,ABN-12345678901
    """

    @Test("A kind-less mixed file is split into all three kinds")
    func infersMixedKindsFromContent() {
        let report = VaultCsvPreflightChecker.check(mixedCSV)
        #expect(!report.isBlocking)
        #expect(report.rowCount == 3)
        #expect(report.isMixed)
        #expect(report.countsByKind[.card] == 1)
        #expect(report.countsByKind[.personal] == 1)
        #expect(report.countsByKind[.entity] == 1)
    }

    @Test("Content wins over the tab default, so a mixed file uploads intact")
    func contentOutranksTabDefault() {
        // Every tab default must leave the three rows as three kinds. This is
        // the client half of the server-side ordering fix: sending the selected
        // tab must never collapse a mixed file into one kind.
        for defaultKind in VaultCsvDetectedKind.allCases {
            let report = VaultCsvPreflightChecker.check(mixedCSV, defaultKind: defaultKind)
            #expect(!report.isBlocking)
            #expect(report.countsByKind[.card] == 1)
            #expect(report.countsByKind[.personal] == 1)
            #expect(report.countsByKind[.entity] == 1)
        }
    }

    @Test("The tab default still classifies a row with no kind signal")
    func tabDefaultAppliesWithoutSignal() {
        let csv = "alias,label,phone\nbare_row,Just A Label,+1 555 010 0000\n"
        #expect(VaultCsvPreflightChecker.check(csv, defaultKind: .personal).countsByKind[.personal] == 1)
        // Without a default the row cannot be classified, and that is an error.
        #expect(VaultCsvPreflightChecker.check(csv).isBlocking)
    }

    @Test("An explicit kind column overrides the columns present")
    func kindColumnWins() {
        // legal_name is present but the row is declared personal on purpose.
        let csv = "kind,alias,legal_name,full_name\npersonal,personal_row,Acme Labs,Alex Morgan\n"
        let report = VaultCsvPreflightChecker.check(csv)
        #expect(!report.isBlocking)
        #expect(report.countsByKind[.personal] == 1)
        #expect(report.countsByKind[.entity] == nil)
    }

    @Test("Unsupported and document kinds are reported per row")
    func rejectsUnsupportedKinds() {
        let report = VaultCsvPreflightChecker.check(
            "kind,alias,card_number\ndocument,a_doc,\nmystery,b_row,4242424242424242\n"
        )
        #expect(report.isBlocking)
        #expect(report.problems.count == 2)
        #expect(report.problems.first?.line == 2)
        #expect(report.problems.first?.alias == "a_doc")
        #expect(report.problems.first?.message.contains("individually") == true)
        #expect(report.problems.last?.line == 3)
        #expect(report.problems.last?.message.contains("kind column") == true)
    }

    @Test("Repeated aliases are flagged once, on the later row")
    func flagsDuplicateAliases() {
        // All three slug to `home_shipping`: spaces and `_` collapse identically,
        // exactly as the server's `slugify_alias` treats them.
        let csv = """
        alias,full_name,email
        Home Shipping,Alex Morgan,alex@example.com
        home_shipping,Jamie Lee,jamie@example.com
        other_ship,Jamie Lee,jamie@example.com
        """
        let report = VaultCsvPreflightChecker.check(csv)
        #expect(!report.isBlocking)
        #expect(report.duplicateAliases.count == 1)
        #expect(report.duplicateAliases.first?.line == 3)
        #expect(report.duplicateAliases.first?.message.contains("line 2") == true)
    }

    @Test("Empty, headerless and rowless files are blocked with clear reasons")
    func blocksDegenerateFiles() {
        #expect(VaultCsvPreflightChecker.check("").problems.count == 1)
        #expect(VaultCsvPreflightChecker.check("\n\n   \n").isBlocking)
        let headerOnly = VaultCsvPreflightChecker.check("alias,card_number\n")
        #expect(headerOnly.isBlocking)
        #expect(headerOnly.problems.first?.message.contains("no data rows") == true)
    }

    @Test("The 500-row cap is enforced before upload")
    func enforcesRowCap() {
        var csv = "alias,card_number\n"
        for index in 1...VaultCsvPreflightChecker.maxRows {
            csv += "card_\(index),4242424242424242\n"
        }
        // Exactly at the cap is fine.
        #expect(!VaultCsvPreflightChecker.check(csv).isBlocking)

        csv += "card_extra,4242424242424242\n"
        let over = VaultCsvPreflightChecker.check(csv)
        #expect(over.isBlocking)
        #expect(over.problems.first?.message.contains("\(VaultCsvPreflightChecker.maxRows)") == true)
    }

    @Test("The 2 MiB cap is enforced before upload")
    func enforcesByteCap() {
        let padding = String(repeating: "x", count: VaultCsvPreflightChecker.maxBytes)
        let report = VaultCsvPreflightChecker.check("alias,full_name\nbig,\(padding)\n")
        #expect(report.isBlocking)
        #expect(report.problems.first?.message.contains("limit") == true)
    }

    @Test("Quoted commas, quotes and newlines survive parsing")
    func parsesRFC4180Quoting() {
        let csv = "alias,label,full_name,address_line1\n"
            + "quoted_row,\"Label, with comma\",\"Alex \"\"Ace\"\" Morgan\",\"12 Market St\nSuite 4B\"\n"
        let report = VaultCsvPreflightChecker.check(csv)
        #expect(!report.isBlocking)
        #expect(report.rowCount == 1)
        #expect(report.countsByKind[.personal] == 1)
    }

    @Test("A UTF-8 BOM and comment lines do not shift the header")
    func handlesBOMAndComments() {
        let csv = "\u{FEFF}# export from a spreadsheet\n\nalias,card_number,cardholder_name,card_exp\nbom_card,4242424242424242,Alex Morgan,08/2029\n"
        let report = VaultCsvPreflightChecker.check(csv)
        #expect(!report.isBlocking)
        #expect(report.rowCount == 1)
        #expect(report.countsByKind[.card] == 1)
    }

    @Test("An unclosed quote is a blocking parse error, not a silent truncation")
    func rejectsUnclosedQuote() {
        let report = VaultCsvPreflightChecker.check("alias,full_name\nbroken,\"never closed\n")
        #expect(report.isBlocking)
        #expect(report.problems[0].message.contains("never closed"))
    }

    @Test("Column headers are matched case- and separator-insensitively")
    func normalizesHeaderNames() {
        let report = VaultCsvPreflightChecker.check(" Card Number ,Full Name\n4242424242424242,Alex Morgan\n")
        #expect(!report.isBlocking)
        #expect(report.countsByKind[.card] == 1)
    }

    @Test("Aliases slug the way the server slugs them")
    func slugsLikeTheServer() {
        #expect(VaultCsvPreflightChecker.slugify("Home Shipping") == "home_shipping")
        #expect(VaultCsvPreflightChecker.slugify("___") == "")
        #expect(VaultCsvPreflightChecker.slugify(String(repeating: "a", count: 80)).count == 64)
    }

    @Test("A single-kind file is not reported as mixed")
    func singleKindIsNotMixed() {
        let report = VaultCsvPreflightChecker.check("alias,card_number,cardholder_name\nc1,4242424242424242,Alex Morgan\n")
        #expect(!report.isBlocking)
        #expect(!report.isMixed)
        #expect(report.countsByKind == [.card: 1])
    }

    @Test("The summary line names the kinds it found")
    func summaryNamesKinds() {
        let line = VaultCsvPreflightChecker.summaryLine(for: VaultCsvPreflightChecker.check(mixedCSV))
        #expect(line.hasPrefix("3 rows"))
        #expect(line.contains("1 card"))
        #expect(line.contains("1 personal details"))
        #expect(line.contains("1 business entity"))
    }
}
