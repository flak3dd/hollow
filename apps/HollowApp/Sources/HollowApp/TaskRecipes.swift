//
//  TaskRecipes.swift
//  Hollow
//
//  "Task Recipes" — the verb-first AI Automation Preset Guide.
//
//  Two-level progressive disclosure:
//    8 verb families -> 5 recipes each (40 presets) -> 1 calm detail pane.
//  Every recipe is a parameterized prompt plus a standard TaskSpec prelude
//  (`closure_tier`, `input_realism`, `requires`, `expect_confirm`, `proofs`).
//  Applying a recipe populates the composer and degrades immediately to plain
//  editable text — no special "recipe mode" to learn or escape.
//

import AppKit
import SwiftUI

// MARK: - Data Model

enum TaskRecipeFamily: String, CaseIterable, Identifiable, Hashable, Codable, Sendable {
    case fill
    case watch
    case keep
    case verify
    case buy
    case publish
    case tend
    case gather

    var id: String { rawValue }

    var verb: String {
        switch self {
        case .fill: "Fill"
        case .watch: "Watch"
        case .keep: "Keep"
        case .verify: "Verify"
        case .buy: "Buy"
        case .publish: "Publish"
        case .tend: "Tend"
        case .gather: "Gather"
        }
    }

    var title: String {
        switch self {
        case .fill: "Data Entry & Form Handling"
        case .watch: "Data Extraction & Monitoring"
        case .keep: "Account & Session Management"
        case .verify: "Testing & Quality Assurance"
        case .buy: "E-commerce & Transactions"
        case .publish: "Content & Publishing"
        case .tend: "Administrative & Repetitive Workflows"
        case .gather: "Research & Aggregation"
        }
    }

    var shortHint: String {
        switch self {
        case .fill: "Forms & uploads"
        case .watch: "Prices & portals"
        case .keep: "Logins & cookies"
        case .verify: "QA & fingerprints"
        case .buy: "Cart & checkout"
        case .publish: "Posts & media"
        case .tend: "Invoices & triage"
        case .gather: "Research & tables"
        }
    }

    var icon: String {
        switch self {
        case .fill: "square.and.pencil"
        case .watch: "eye"
        case .keep: "key.horizontal"
        case .verify: "checkmark.shield"
        case .buy: "bag"
        case .publish: "arrow.up.doc"
        case .tend: "arrow.triangle.2.circlepath"
        case .gather: "tray.full"
        }
    }
}

struct TaskRecipePrelude: Hashable, Sendable {
    let closureTier: String
    let inputRealism: String
    let requires: [String]
    let expectConfirm: String?
    let proofs: [String]

    init(
        closureTier: String = "auto",
        inputRealism: String = "profile_default",
        requires: [String] = [],
        expectConfirm: String? = nil,
        proofs: [String] = []
    ) {
        self.closureTier = closureTier
        self.inputRealism = inputRealism
        self.requires = requires
        self.expectConfirm = expectConfirm
        self.proofs = proofs
    }

    var autonomyLabel: String {
        switch closureTier {
        case "human_gate": "Ask first"
        case "skim": "Quick skim"
        default: "Hands-free"
        }
    }

    var realismLabel: String? {
        switch inputRealism {
        case "natural_seeded": "Natural typing"
        case "instant": "Instant typing"
        default: nil
        }
    }

    /// Parses compact recipe proof strings into real `ProofSpecInputModel` values
    /// accepted by `POST /profiles/:id/task`.
    var parsedProofs: [ProofSpecInputModel] {
        proofs.compactMap(Self.parseProofShorthand)
    }

    static func parseProofShorthand(_ raw: String) -> ProofSpecInputModel? {
        guard let sep = raw.firstIndex(of: ":") else { return nil }
        let kind = String(raw[..<sep]).trimmingCharacters(in: .whitespacesAndNewlines)
        let arg = String(raw[raw.index(after: sep)...]).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !arg.isEmpty else { return nil }
        switch kind {
        case "url_matches":
            return ProofSpecInputModel(type: "url_matches", pattern: arg)
        case "url_contains":
            return ProofSpecInputModel(type: "url_matches", pattern: "*\(arg)*")
        case "title_contains":
            return ProofSpecInputModel(type: "title_contains", substring: arg)
        case "page_text_contains":
            return ProofSpecInputModel(type: "page_text_contains", substring: arg)
        case "page_text_excludes":
            return ProofSpecInputModel(type: "page_text_excludes", substring: arg)
        case "selector_present":
            return ProofSpecInputModel(type: "selector_present", selector: arg)
        case "selector_absent":
            return ProofSpecInputModel(type: "selector_absent", selector: arg)
        case "cookie_present":
            return ProofSpecInputModel(type: "cookie_present", name: arg)
        case "result_json":
            let keys = arg
                .split(separator: ",")
                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }
            return ProofSpecInputModel(type: "result_json", requiredKeys: keys.isEmpty ? nil : keys)
        default:
            return nil
        }
    }
}

struct TaskRecipe: Identifiable, Hashable, Sendable {
    let id: String
    let family: TaskRecipeFamily
    let name: String
    let blurb: String
    let prompt: String
    let suggests: TaskRecipePrelude

    var needsHumanConfirm: Bool {
        suggests.expectConfirm != nil
    }

    /// Tokenized AND-search across verb, family name, recipe title, blurb, prompt, and requirements.
    func matches(query: String) -> Bool {
        let tokens = query
            .lowercased()
            .split(whereSeparator: { $0.isWhitespace })
            .map(String.init)
        guard !tokens.isEmpty else { return true }
        let haystack = [
            family.verb,
            family.title,
            family.shortHint,
            name,
            blurb,
            prompt,
            suggests.requires.joined(separator: " "),
            suggests.expectConfirm ?? "",
        ]
        .joined(separator: " ")
        .lowercased()
        return tokens.allSatisfy { haystack.contains($0) }
    }

    /// Applies the recipe's suggested TaskSpec prelude directly onto `AgentMissionOptions`.
    @MainActor
    func applySettings(to options: AgentMissionOptions) {
        options.closureTierSelection = suggests.closureTier
        options.inputRealismSelection = suggests.inputRealism
        options.proofEntries = suggests.parsedProofs
    }
}

// MARK: - Canonical 40-Recipe Catalog (8 Families × 5 Recipes)

enum TaskRecipeCatalog {
    /// Extracts unique single-brace `{placeholder}` names from any prompt while
    /// ignoring double-brace vault handles such as `{{secret:alias.field}}`.
    static func extractPlaceholders(from text: String) -> [String] {
        var found: [String] = []
        var seen = Set<String>()
        let chars = Array(text)
        var i = 0
        while i < chars.count {
            if chars[i] == "{" {
                // Skip double-braced vault handles `{{...}}`
                if i + 1 < chars.count && chars[i + 1] == "{" {
                    i += 2
                    continue
                }
                if i > 0 && chars[i - 1] == "{" {
                    i += 1
                    continue
                }
                var j = i + 1
                var name = ""
                var valid = true
                while j < chars.count && chars[j] != "}" {
                    let ch = chars[j]
                    if ch.isLetter || ch.isNumber || ch == "_" || ch == "-" {
                        name.append(ch)
                    } else {
                        valid = false
                        break
                    }
                    if name.count > 32 {
                        valid = false
                        break
                    }
                    j += 1
                }
                if valid && !name.isEmpty && j < chars.count && chars[j] == "}" {
                    let followedByBrace = (j + 1 < chars.count && chars[j + 1] == "}")
                    if !followedByBrace && seen.insert(name).inserted {
                        found.append(name)
                    }
                    i = j + 1
                    continue
                }
            }
            i += 1
        }
        return found
    }

    /// Replaces every single-brace `{name}` token with `value` (leaving `{{...}}` untouched).
    static func replacePlaceholder(_ name: String, in text: String, with value: String) -> String {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return text }
        let token = "{\(name)}"
        return text.replacingOccurrences(of: token, with: trimmed)
    }

    static func recipes(in family: TaskRecipeFamily) -> [TaskRecipe] {
        all.filter { $0.family == family }
    }

    static func search(_ query: String) -> [TaskRecipe] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return [] }
        return all.filter { $0.matches(query: trimmed) }
    }

    static let all: [TaskRecipe] = [
        // 1. FILL — Data Entry & Form Handling
        TaskRecipe(
            id: "fill-web-form",
            family: .fill,
            name: "Multi-step web form",
            blurb: "Fill a multi-page form using natural typing and stop before submit.",
            prompt: "Open {url} and fill out the form using these details: {fields}. Use @vault secrets for any personal or contact fields. Pause for my review right before clicking Submit.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:profile"],
                expectConfirm: "the final Submit button",
                proofs: ["page_text_excludes:required field"]
            )
        ),
        TaskRecipe(
            id: "fill-job-application",
            family: .fill,
            name: "Job application & resume",
            blurb: "Complete an ATS application and attach your staged resume PDF.",
            prompt: "On {job_url}, complete the application for {role} using @vault:candidate contact details and attach the staged resume file from task-uploads/. Answer screening questions truthfully from {notes} and pause before final submission.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:candidate", "uploads"],
                expectConfirm: "submitting the application",
                proofs: ["page_text_contains:application"]
            )
        ),
        TaskRecipe(
            id: "fill-crm-records",
            family: .fill,
            name: "CRM lead entry",
            blurb: "Enter new contacts into a CRM without creating duplicate records.",
            prompt: "In {crm_url}, search first to verify each contact does not already exist, then add these leads: {leads}. Return a JSON summary of created vs skipped records.",
            suggests: TaskRecipePrelude(
                closureTier: "skim",
                inputRealism: "natural_seeded",
                requires: ["vault:crm"],
                proofs: ["result_json:created,skipped"]
            )
        ),
        TaskRecipe(
            id: "fill-expense-claim",
            family: .fill,
            name: "Expense & receipt upload",
            blurb: "Log an expense line item and attach the receipt from uploads.",
            prompt: "Open {expense_portal}, create a new expense for {merchant} ({amount} on {date}, category {category}), attach the receipt from task-uploads/, and pause before submitting for approval.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:expenses", "uploads"],
                expectConfirm: "submitting the expense report",
                proofs: ["selector_absent:.error"]
            )
        ),
        TaskRecipe(
            id: "fill-support-ticket",
            family: .fill,
            name: "Support or refund request",
            blurb: "Open a structured support ticket with order details and evidence.",
            prompt: "Go to {support_url}, open a new ticket under {category} for reference {order_or_id}, explain {issue}, attach any staged screenshots from task-uploads/, and return the ticket number.",
            suggests: TaskRecipePrelude(
                closureTier: "skim",
                inputRealism: "natural_seeded",
                requires: ["vault:account"],
                proofs: ["result_json:ticket_id,status"]
            )
        ),

        // 2. WATCH — Data Extraction & Monitoring
        TaskRecipe(
            id: "watch-price-stock",
            family: .watch,
            name: "Price & stock tracker",
            blurb: "Check a product page for live price, availability, and seller.",
            prompt: "Open {product_url} and extract the exact product title, current price, currency, in-stock status, and seller name. Return structured JSON without adding anything to cart.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:title,price,in_stock"]
            )
        ),
        TaskRecipe(
            id: "watch-competitor-changes",
            family: .watch,
            name: "Pricing page diff",
            blurb: "Capture every plan tier, monthly price, and feature highlight.",
            prompt: "Visit {pricing_url}, toggle between monthly and annual billing if present, and extract every plan name, price, and bullet list as structured JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:plans,captured_at"]
            )
        ),
        TaskRecipe(
            id: "watch-appointment-slots",
            family: .watch,
            name: "Appointment slot monitor",
            blurb: "Check a booking calendar for the earliest open time slots.",
            prompt: "Open {booking_url}, select service {service} at {location}, inspect the next {days} days of availability, and return every open date and time as JSON. Do not book yet.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "natural_seeded",
                proofs: ["result_json:slots,checked_range"]
            )
        ),
        TaskRecipe(
            id: "watch-dashboard-kpi",
            family: .watch,
            name: "Portal KPI snapshot",
            blurb: "Sign in to a dashboard and read today's headline metrics.",
            prompt: "Open {dashboard_url}, sign in if needed using @vault:{alias}, wait for charts to finish loading, and extract {metrics} for {date_range} as structured JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                requires: ["vault:login"],
                proofs: ["result_json:metrics,as_of"]
            )
        ),
        TaskRecipe(
            id: "watch-listing-alerts",
            family: .watch,
            name: "New listing feed scan",
            blurb: "Scan a filtered search results page for newly posted items.",
            prompt: "Open {search_url}, sort by newest first, filter by {criteria}, and extract the top {count} listings with title, price, location, posted time, and direct URL as JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:listings"]
            )
        ),

        // 3. KEEP — Account & Session Management
        TaskRecipe(
            id: "keep-session-warm",
            family: .keep,
            name: "Sign in & keep session alive",
            blurb: "Authenticate with vault TOTP and confirm the session cookie is live.",
            prompt: "Open {login_url}. If signed out, log in using @vault:{alias} (including live TOTP if prompted) and pause if an SMS or email code is required. Confirm the dashboard loads cleanly.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:login", "vault:totp"],
                expectConfirm: "SMS/email 2FA or CAPTCHA if prompted",
                proofs: ["page_text_excludes:Sign in"]
            )
        ),
        TaskRecipe(
            id: "keep-cookie-health",
            family: .keep,
            name: "Cookie & login health check",
            blurb: "Verify an account is still authenticated without mutating state.",
            prompt: "Navigate to {account_url} and verify whether the profile is currently signed in as {expected_user}. Report active session status and any security prompts as JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:authenticated,account"]
            )
        ),
        TaskRecipe(
            id: "keep-password-rotate",
            family: .keep,
            name: "Rotate account password",
            blurb: "Update an account password under human confirmation at save.",
            prompt: "Open {security_url}, navigate to password settings, fill the current password from @vault:{alias} and the new password from @vault:{new_alias}, then pause for my confirmation before saving.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:login"],
                expectConfirm: "saving the new password",
                proofs: ["page_text_excludes:incorrect"]
            )
        ),
        TaskRecipe(
            id: "keep-notification-prefs",
            family: .keep,
            name: "Sync notification settings",
            blurb: "Standardize email and alert toggles on an account preferences page.",
            prompt: "Open {prefs_url}, enable {enable_alerts}, disable {disable_alerts}, save preferences, and confirm the saved toggles match.",
            suggests: TaskRecipePrelude(
                closureTier: "skim",
                inputRealism: "natural_seeded",
                requires: ["vault:login"],
                proofs: ["page_text_excludes:error"]
            )
        ),
        TaskRecipe(
            id: "keep-profile-warmup",
            family: .keep,
            name: "Organic browsing warmup",
            blurb: "Browse a shortlist of everyday sites naturally to season profile cookies.",
            prompt: "Visit {sites} one by one, scroll naturally through a couple of articles or listings on each site, accept standard cookie banners, and leave the profile on {final_url}.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "natural_seeded",
                proofs: ["page_text_excludes:Access Denied"]
            )
        ),

        // 4. VERIFY — Testing & Quality Assurance
        TaskRecipe(
            id: "verify-fingerprint-egress",
            family: .verify,
            name: "Fingerprint & egress check",
            blurb: "Confirm proxy IP, timezone, UA, and WebGL renderer agree.",
            prompt: "Open https://ipinfo.io/json to record the egress IP, country, and timezone, then open https://amiunique.org/fingerprint and report platform, user agent, languages, and WebGL renderer as JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:ip,timezone,webgl_renderer"]
            )
        ),
        TaskRecipe(
            id: "verify-signup-funnel",
            family: .verify,
            name: "End-to-end signup QA",
            blurb: "Walk a staging signup flow and catch console or UI failures.",
            prompt: "Open {staging_url}, complete the signup flow with test identity {test_email}, verify the onboarding screen renders without error banners, and return pass/fail per step as JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "natural_seeded",
                proofs: ["selector_absent:.error", "result_json:passed,steps"]
            )
        ),
        TaskRecipe(
            id: "verify-checkout-dryrun",
            family: .verify,
            name: "Checkout flow dry run",
            blurb: "Test cart, shipping, and promo codes up to payment without paying.",
            prompt: "On {staging_store_url}, add {sku} to cart, apply promo code {code}, verify tax and shipping totals match {expected_total}, and stop right before the payment submit button.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "profile_default",
                expectConfirm: "stopping before any real payment",
                proofs: ["result_json:subtotal,discount,total"]
            )
        ),
        TaskRecipe(
            id: "verify-broken-links",
            family: .verify,
            name: "Broken links & page audit",
            blurb: "Check every primary navigation link and CTA for 404s or blank pages.",
            prompt: "Open {site_url}, collect the main header and footer links, visit up to {limit} pages, and report any HTTP errors, empty states, or broken images as JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "instant",
                proofs: ["result_json:checked,broken"]
            )
        ),
        TaskRecipe(
            id: "verify-geo-localization",
            family: .verify,
            name: "Geo currency & locale QA",
            blurb: "Verify a storefront renders the expected language and local currency.",
            prompt: "Open {site_url} and verify the detected country, displayed currency symbol, language, and shipping notice match {expected_region}. Return observed values and any mismatches as JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:region,currency,matches"]
            )
        ),

        // 5. BUY — E-commerce & Transactions
        TaskRecipe(
            id: "buy-cart-checkout",
            family: .buy,
            name: "Cart & checkout",
            blurb: "Add items and check out — you confirm the payment step.",
            prompt: "On {site}, add {items} to the cart and proceed to checkout. Fill delivery and payment from @vault:payment secrets. Pause for my confirmation before submitting the payment.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:payment"],
                expectConfirm: "the final Pay button",
                proofs: ["url_matches:*order-confirmed*"]
            )
        ),
        TaskRecipe(
            id: "buy-restock-checkout",
            family: .buy,
            name: "Restock grab & checkout",
            blurb: "Check item stock, select size/variant, and pause right at Place Order.",
            prompt: "Open {product_url}, select variant {variant} if in stock, proceed straight to checkout with @vault:shipping and @vault:payment, verify total is under {max_price}, and pause before placing the order.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:shipping", "vault:payment"],
                expectConfirm: "the Place Order button",
                proofs: ["page_text_excludes:Out of stock"]
            )
        ),
        TaskRecipe(
            id: "buy-travel-booking",
            family: .buy,
            name: "Flight or hotel booking",
            blurb: "Select itinerary, fill passenger details, and hold at payment.",
            prompt: "On {travel_site}, search {route_or_hotel} for {dates}, pick the best option under {budget} with {preferences}, fill traveler details from @vault:traveler, and pause before paying.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:traveler", "vault:payment"],
                expectConfirm: "final booking & card charge",
                proofs: ["result_json:itinerary,total_price"]
            )
        ),
        TaskRecipe(
            id: "buy-coupon-compare",
            family: .buy,
            name: "Cart total & coupon test",
            blurb: "Test promo codes in the cart and keep whichever gives the lowest total.",
            prompt: "On {site}, add {items} to the cart, open the cart summary, try promo codes {codes}, keep the code with the lowest total, and report the final breakdown without checking out.",
            suggests: TaskRecipePrelude(
                closureTier: "skim",
                inputRealism: "natural_seeded",
                proofs: ["result_json:best_code,final_total"]
            )
        ),
        TaskRecipe(
            id: "buy-subscription-change",
            family: .buy,
            name: "Upgrade or cancel plan",
            blurb: "Navigate billing settings to switch or cancel a plan — you confirm.",
            prompt: "Open {billing_url}, sign in via @vault:{alias} if needed, navigate to plan management, select {target_action}, review any proration or end date, and pause for my confirmation before applying.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:login"],
                expectConfirm: "confirming the billing change",
                proofs: ["page_text_excludes:payment failed"]
            )
        ),

        // 6. PUBLISH — Content & Publishing
        TaskRecipe(
            id: "publish-social-post",
            family: .publish,
            name: "Draft & publish social post",
            blurb: "Compose a post with staged media and confirm right before publishing.",
            prompt: "Open {platform_url}, create a new post with copy: \"{copy}\", attach staged media from task-uploads/, add alt text \"{alt_text}\", and pause for my review before clicking Post.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:social", "uploads"],
                expectConfirm: "clicking Post / Publish",
                proofs: ["page_text_excludes:failed to upload"]
            )
        ),
        TaskRecipe(
            id: "publish-cms-article",
            family: .publish,
            name: "CMS draft & SEO metadata",
            blurb: "Paste a Markdown article into a CMS with cover image and meta tags.",
            prompt: "Open {cms_url}, create a new draft titled \"{title}\", populate body content from {body_or_summary}, upload the cover image from task-uploads/, set slug \"{slug}\" and meta description \"{meta}\", and save as draft.",
            suggests: TaskRecipePrelude(
                closureTier: "skim",
                inputRealism: "natural_seeded",
                requires: ["vault:cms", "uploads"],
                proofs: ["page_text_contains:Draft"]
            )
        ),
        TaskRecipe(
            id: "publish-marketplace-listing",
            family: .publish,
            name: "Marketplace product listing",
            blurb: "Upload product photos, specs, and price — you approve going live.",
            prompt: "On {marketplace_url}, start a new listing for \"{item_title}\" priced at {price} in category {category}, upload photos from task-uploads/, fill description \"{description}\", and pause before publishing live.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:seller", "uploads"],
                expectConfirm: "publishing the listing live",
                proofs: ["selector_absent:.upload-error"]
            )
        ),
        TaskRecipe(
            id: "publish-video-upload",
            family: .publish,
            name: "Video upload & chapters",
            blurb: "Upload a staged video with title, thumbnail, and visibility set to Unlisted.",
            prompt: "Open {studio_url}, upload the video and thumbnail from task-uploads/, set title \"{title}\", description \"{description}\", visibility Unlisted, wait for processing to start, and return the draft video URL.",
            suggests: TaskRecipePrelude(
                closureTier: "skim",
                inputRealism: "profile_default",
                requires: ["vault:creator", "uploads"],
                proofs: ["result_json:video_url,visibility"]
            )
        ),
        TaskRecipe(
            id: "publish-release-changelog",
            family: .publish,
            name: "Release notes & asset upload",
            blurb: "Draft a release entry with changelog notes and staged binaries.",
            prompt: "Open {releases_url}, create a draft release for tag {version} with notes \"{changelog}\", attach staged release files from task-uploads/, and pause before clicking Publish release.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "profile_default",
                requires: ["vault:git", "uploads"],
                expectConfirm: "clicking Publish release",
                proofs: ["page_text_contains:draft"]
            )
        ),

        // 7. TEND — Administrative & Repetitive Workflows
        TaskRecipe(
            id: "tend-download-invoices",
            family: .tend,
            name: "Monthly invoice collector",
            blurb: "Open a billing portal and gather every invoice for a date range.",
            prompt: "Open {billing_url}, sign in via @vault:{alias} if required, open billing history for {month_or_range}, download each PDF invoice, and return a JSON table of invoice IDs, dates, and totals.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                requires: ["vault:login"],
                proofs: ["result_json:invoices"]
            )
        ),
        TaskRecipe(
            id: "tend-inbox-triage",
            family: .tend,
            name: "Inbox or queue triage",
            blurb: "Label, categorize, and summarize unread items without deleting anything.",
            prompt: "Open {queue_url}, inspect the top {count} unread threads, apply labels based on {rules}, and return a prioritized summary JSON. Do not delete or send replies.",
            suggests: TaskRecipePrelude(
                closureTier: "skim",
                inputRealism: "natural_seeded",
                requires: ["vault:login"],
                proofs: ["result_json:triaged,urgent"]
            )
        ),
        TaskRecipe(
            id: "tend-recurring-checkin",
            family: .tend,
            name: "Daily status or timesheet check-in",
            blurb: "Log a recurring check-in or timesheet entry and verify confirmation.",
            prompt: "Open {portal_url}, navigate to {section}, record today's entry ({entry_details}), pause for confirmation if already submitted or editable, and confirm the saved status.",
            suggests: TaskRecipePrelude(
                closureTier: "skim",
                inputRealism: "natural_seeded",
                requires: ["vault:login"],
                proofs: ["page_text_excludes:failed"]
            )
        ),
        TaskRecipe(
            id: "tend-export-backup",
            family: .tend,
            name: "Scheduled portal CSV export",
            blurb: "Trigger a filtered report export from a SaaS admin panel.",
            prompt: "Open {admin_url}, filter {report_name} for {date_range}, trigger the CSV/JSON export, wait for download readiness, and report the exported row count and filename.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                requires: ["vault:admin"],
                proofs: ["result_json:report,rows"]
            )
        ),
        TaskRecipe(
            id: "tend-renew-records",
            family: .tend,
            name: "Approve & renew pending items",
            blurb: "Review pending requests or expiring items and confirm before actioning.",
            prompt: "Open {portal_url}, list all pending or expiring items matching {filter}, prepare renewal or approval actions for each, and pause for my confirmation before executing writes.",
            suggests: TaskRecipePrelude(
                closureTier: "human_gate",
                inputRealism: "natural_seeded",
                requires: ["vault:admin"],
                expectConfirm: "approving or renewing items",
                proofs: ["result_json:pending_count,items"]
            )
        ),

        // 8. GATHER — Research & Aggregation
        TaskRecipe(
            id: "gather-comparison-table",
            family: .gather,
            name: "Multi-site comparison matrix",
            blurb: "Compare specs, pricing, and ratings across several URLs into JSON.",
            prompt: "Visit each of these URLs: {urls}. For every item, extract {attributes} cleanly and return a single normalized JSON comparison table plus a 3-bullet verdict.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:items,verdict"]
            )
        ),
        TaskRecipe(
            id: "gather-company-dossier",
            family: .gather,
            name: "Company & lead brief",
            blurb: "Collect website positioning, team, pricing, and public contact channels.",
            prompt: "Research {company_url} (home, about, pricing, blog/careers). Extract company summary, target audience, pricing model, recent announcements, and public contact links as JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:company,summary,links"]
            )
        ),
        TaskRecipe(
            id: "gather-review-sentiment",
            family: .gather,
            name: "Customer review digest",
            blurb: "Aggregate recent reviews into top pros, cons, and recurring complaints.",
            prompt: "Open {reviews_url}, read the most recent {count} customer reviews, and return structured JSON with average rating, top 5 praised themes, top 5 pain points, and representative quotes.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:rating,pros,cons"]
            )
        ),
        TaskRecipe(
            id: "gather-directory-leads",
            family: .gather,
            name: "Directory & catalog scrape",
            blurb: "Paginate a public directory and collect structured entries cleanly.",
            prompt: "Open {directory_url}, paginate up to {max_pages} pages for query {query}, and extract each entry's name, category, location, website, and rating into a deduplicated JSON array.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "natural_seeded",
                proofs: ["result_json:entries,pages_scanned"]
            )
        ),
        TaskRecipe(
            id: "gather-page-links-brief",
            family: .gather,
            name: "Page summary & link index",
            blurb: "Summarize the active page and index every outbound reference link.",
            prompt: "On {url_or_active_page}, summarize the core argument in 5 crisp bullets and extract all primary links with anchor text and absolute URLs as JSON.",
            suggests: TaskRecipePrelude(
                closureTier: "auto",
                inputRealism: "profile_default",
                proofs: ["result_json:summary,links"]
            )
        ),
    ]
}

// MARK: - Two-Level Progressive-Disclosure Popover

struct TaskRecipePopover: View {
    let onApply: (TaskRecipe) -> Void
    let onDismiss: () -> Void

    @State private var query: String = ""
    @State private var selectedFamily: TaskRecipeFamily?
    @State private var selectedRecipe: TaskRecipe?
    @State private var copiedId: String? = nil

    @Environment(\.colorScheme) private var colorScheme

    init(
        initialFamily: TaskRecipeFamily? = nil,
        initialRecipe: TaskRecipe? = nil,
        onApply: @escaping (TaskRecipe) -> Void,
        onDismiss: @escaping () -> Void
    ) {
        self.onApply = onApply
        self.onDismiss = onDismiss
        _selectedFamily = State(initialValue: initialFamily)
        _selectedRecipe = State(initialValue: initialRecipe)
    }

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var accentInk: Color {
        Palette.readableInk(for: Palette.accent, scheme: colorScheme)
    }

    private var warnInk: Color {
        Palette.readableInk(for: Palette.starting, scheme: colorScheme)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Compact search header (verb or noun search)
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Text("Task Recipes")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Spacer()
                    Text("\(TaskRecipeCatalog.all.count) presets · \(TaskRecipeFamily.allCases.count) verbs")
                        .font(Typo.monoMicro)
                        .foregroundStyle(Palette.textFaint)
                }

                SearchField(placeholder: "Search by verb or noun (e.g. watch prices)", text: $query)
            }
            .padding(14)

            HairlineDivider()

            // Exactly one progressive-disclosure level at a time
            Group {
                if let recipe = selectedRecipe {
                    recipeDetailPane(recipe)
                } else if !trimmedQuery.isEmpty {
                    searchResultsPane(TaskRecipeCatalog.search(trimmedQuery))
                } else if let family = selectedFamily {
                    familyRecipesPane(family)
                } else {
                    familyChipsPane
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .frame(width: 396, height: 424)
        .background(Palette.surface)
        .onChange(of: query) { _, _ in
            selectedRecipe = nil
        }
    }

    // MARK: Level 1 — 8 Verb-First Family Chips

    private var familyChipsPane: some View {
        let cols = [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)]
        return ScrollView(.vertical, showsIndicators: false) {
            LazyVGrid(columns: cols, spacing: 8) {
                ForEach(TaskRecipeFamily.allCases) { family in
                    Button {
                        withAnimation(.easeOut(duration: 0.14)) {
                            selectedFamily = family
                        }
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: family.icon)
                                .font(.system(size: 13.5, weight: .medium))
                                .foregroundStyle(accentInk)
                                .frame(width: 28, height: 28)
                                .background(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .fill(Palette.accent.opacity(colorScheme == .light ? 0.10 : 0.14))
                                )

                            VStack(alignment: .leading, spacing: 2) {
                                Text(family.verb)
                                    .font(.system(size: 13.5, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                Text(family.shortHint)
                                    .font(.system(size: 11))
                                    .foregroundStyle(Palette.textFaint)
                                    .lineLimit(1)
                            }
                            Spacer(minLength: 0)
                        }
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(
                            RoundedRectangle(cornerRadius: 9, style: .continuous)
                                .fill(Palette.inset)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 9, style: .continuous)
                                .strokeBorder(Palette.stroke, lineWidth: 1)
                        )
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(family.verb) — \(family.title)")
                }
            }
            .padding(14)
        }
    }

    // MARK: Level 2 — 5 Recipes for Selected Verb Family

    private func familyRecipesPane(_ family: TaskRecipeFamily) -> some View {
        let recipes = TaskRecipeCatalog.recipes(in: family)
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Button {
                    withAnimation(.easeOut(duration: 0.14)) {
                        selectedFamily = nil
                    }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 10.5, weight: .semibold))
                        Text("All verbs")
                            .font(.system(size: 12, weight: .medium))
                    }
                    .foregroundStyle(accentInk)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                Spacer()

                HStack(spacing: 5) {
                    Image(systemName: family.icon)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(Palette.textDim)
                    Text("\(family.verb) · \(family.title)")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background(Palette.inset.opacity(0.45))

            HairlineDivider()

            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 6) {
                    ForEach(recipes) { recipe in
                        recipeListRow(recipe, showVerbPill: false)
                    }
                }
                .padding(12)
            }
        }
    }

    // MARK: Search Results (Verb + Noun Lookup)

    private func searchResultsPane(_ matches: [TaskRecipe]) -> some View {
        ScrollView(.vertical, showsIndicators: false) {
            if matches.isEmpty {
                VStack(spacing: 8) {
                    Text("No matching recipes")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(Palette.textDim)
                    Text("Try a verb like “watch”, “fill”, or “buy”, or a noun like “prices” or “invoices”.")
                        .font(.system(size: 12))
                        .foregroundStyle(Palette.textFaint)
                        .multilineTextAlignment(.center)
                }
                .frame(maxWidth: .infinity)
                .padding(28)
            } else {
                VStack(spacing: 6) {
                    ForEach(matches) { recipe in
                        recipeListRow(recipe, showVerbPill: true)
                    }
                }
                .padding(12)
            }
        }
    }

    private func recipeListRow(_ recipe: TaskRecipe, showVerbPill: Bool) -> some View {
        Button {
            withAnimation(.easeOut(duration: 0.14)) {
                selectedRecipe = recipe
            }
        } label: {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    if showVerbPill {
                        Text(recipe.family.verb)
                            .font(Typo.monoMicro.weight(.semibold))
                            .foregroundStyle(accentInk)
                            .padding(.horizontal, 5.5)
                            .padding(.vertical, 1.5)
                            .background(
                                RoundedRectangle(cornerRadius: 4, style: .continuous)
                                    .fill(Palette.accent.opacity(colorScheme == .light ? 0.10 : 0.14))
                            )
                    }

                    Text(recipe.name)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)

                    Spacer(minLength: 4)

                    if let confirm = recipe.suggests.expectConfirm {
                        HStack(spacing: 3) {
                            Image(systemName: "person.fill")
                                .font(.system(size: 9.5, weight: .semibold))
                            Text("Confirms")
                                .font(.system(size: 10.5, weight: .medium))
                        }
                        .foregroundStyle(warnInk)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(
                            Capsule()
                                .fill(Palette.starting.opacity(colorScheme == .light ? 0.12 : 0.14))
                        )
                        .help("Pauses for your confirmation at: \(confirm)")
                    }

                    Image(systemName: "chevron.right")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Palette.textFaint)
                }

                Text(recipe.blurb)
                    .font(.system(size: 12))
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .padding(.horizontal, 11)
            .padding(.vertical, 9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(Palette.inset)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(Palette.stroke, lineWidth: 1)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    // MARK: Level 3 — Single Detail Pane (Prompt + Prelude + 1-Click Apply)

    private func recipeDetailPane(_ recipe: TaskRecipe) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Button {
                    withAnimation(.easeOut(duration: 0.14)) {
                        selectedRecipe = nil
                    }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 10.5, weight: .semibold))
                        Text(trimmedQuery.isEmpty ? recipe.family.verb : "Results")
                            .font(.system(size: 12, weight: .medium))
                    }
                    .foregroundStyle(accentInk)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                Spacer()

                PillBadge(text: recipe.family.verb, tint: Palette.accent)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background(Palette.inset.opacity(0.45))

            HairlineDivider()

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(recipe.name)
                            .font(.system(size: 14.5, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text(recipe.blurb)
                            .font(.system(size: 12.5))
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    if let confirm = recipe.suggests.expectConfirm {
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: "person.fill.checkmark")
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(warnInk)
                                .padding(.top, 1)
                            Text("Pauses for your confirmation before \(confirm).")
                                .font(.system(size: 12))
                                .foregroundStyle(warnInk)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(Palette.starting.opacity(colorScheme == .light ? 0.10 : 0.12))
                        )
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        Text("Starting prompt")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(Palette.textFaint)
                        Text(recipe.prompt)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.text)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .fill(Palette.inset)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(Palette.stroke, lineWidth: 1)
                            )
                    }

                    // Prelude settings chips (maps directly onto TaskSpec)
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Applied TaskSpec settings")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(Palette.textFaint)

                        HStack(spacing: 6) {
                            PillBadge(
                                text: recipe.suggests.autonomyLabel,
                                tint: recipe.suggests.closureTier == "human_gate" ? Palette.starting : Palette.accent
                            )
                            if let realism = recipe.suggests.realismLabel {
                                PillBadge(text: realism, tint: Palette.textDim)
                            }
                            if !recipe.suggests.proofs.isEmpty {
                                PillBadge(
                                    text: "\(recipe.suggests.proofs.count) proof\(recipe.suggests.proofs.count == 1 ? "" : "s")",
                                    tint: Palette.live
                                )
                            }
                        }

                        if !recipe.suggests.requires.isEmpty {
                            Text("Needs: \(recipe.suggests.requires.joined(separator: " · "))")
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.textDim)
                        }
                    }
                }
                .padding(14)
            }

            HairlineDivider()

            HStack(spacing: 10) {
                Button(copiedId == recipe.id ? "Copied" : "Copy prompt") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(recipe.prompt, forType: .string)
                    copiedId = recipe.id
                    Task {
                        try? await Task.sleep(for: .seconds(1.5))
                        if copiedId == recipe.id { copiedId = nil }
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                Spacer()

                Button {
                    onApply(recipe)
                    onDismiss()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "wand.and.stars")
                            .font(.system(size: 11, weight: .semibold))
                        Text("Use Recipe")
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(Palette.inset.opacity(0.6))
        }
    }
}
