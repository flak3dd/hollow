// Generated from a real scratch run, not written by hand: hollow-mcp
// (release-1.0-prep 8a02bb19) on a /tmp data dir with its own key file, a
// "Berlin Research" profile with a SOCKS5h proxy (expected DE) and a
// Europe/Berlin identity; `coherence_profile`, then `fix_coherence`, then
// `coherence_profile` again. Used so the Health panel renders a score the
// product actually produced.

enum RealCoherenceFixtures {
    static let before = #"""
{
 "audit_findings": [
  {
   "auto_fixable": true,
   "category": "browser",
   "detail": "navigator.webdriver and Chromium AutomationControlled flags remain exposed.",
   "fix_action": "Enable hide_automation.",
   "id": "hide_automation_disabled",
   "severity": "warning",
   "title": "Automation concealment is disabled"
  },
  {
   "auto_fixable": true,
   "category": "browser",
   "detail": "hardware_concurrency=None, device_memory=None (Chromium reports 2..64 cores and 1/2/4/8 GB buckets).",
   "fix_action": "Normalize hardware_concurrency to 8 cores and device_memory to 8 GB.",
   "id": "invalid_hardware_specs",
   "severity": "warning",
   "title": "Unset or non-standard CPU / RAM spec"
  },
  {
   "auto_fixable": true,
   "category": "browser",
   "detail": "screen=None\u00d7None while window geometry requires at least 1512\u00d7982.",
   "fix_action": "Align screen_width and screen_height to coherent OS desktop dimensions.",
   "id": "screen_bounds_incoherent",
   "severity": "warning",
   "title": "Screen dimensions missing or smaller than window"
  },
  {
   "auto_fixable": true,
   "category": "entropy",
   "detail": "Enabling Canvas, Audio, ClientRects, and MediaDevices noise with a persistent 64-bit seed isolates this profile from sibling profiles on the same host.",
   "fix_action": "Assign a persistent 64-bit noise_seed and enable Canvas/Audio/ClientRects/MediaDevices noise.",
   "id": "entropy_defenses_incomplete",
   "severity": "info",
   "title": "Per-profile entropy noise seed not configured"
  }
 ],
 "auto_fixable_count": 4,
 "band": "veto",
 "card_term": 1.0,
 "disclaimer": "Diagnostic coherence and hygiene score only\u2014not a guarantee of anonymity or evasion.",
 "gate_product": 0.63,
 "gates": [
  {
   "id": "G1",
   "multiplier": 1.0,
   "name": "Transport \u2194 OS/TLS",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "User-Agent OS matches the host OS. The proxy's TCP/TLS stack is not probed."
  },
  {
   "id": "G2",
   "multiplier": 1.0,
   "name": "Anonymizer & CGNAT",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No high-confidence datacenter, Tor, or burned proxy flags."
  },
  {
   "id": "G3",
   "multiplier": 1.0,
   "name": "Geo / Locale / WebRTC",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No contradiction found between timezone, Accept-Language, Geo Identity and proxy geo settings."
  },
  {
   "id": "G4",
   "multiplier": 0.7,
   "name": "Tamper & Hardware Parity",
   "remediation_code": "browser_warning_drift",
   "remedy": "Review the warnings below and apply a coherent Hardware & WebGL Blueprint.",
   "status": "caution",
   "summary": "3 browser/hardware warning(s) reported by consistency checks."
  },
  {
   "id": "G5",
   "multiplier": 0.9,
   "name": "Storage & WAF Token Parity",
   "remediation_code": "day_zero_cold",
   "status": "pass",
   "summary": "Day-0 cold profile (no cookies or DOM storage yet)."
  },
  {
   "id": "G6",
   "multiplier": 1.0,
   "name": "Workspace IP Collision",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No dedicated exit IP collisions across workspace profiles."
  },
  {
   "id": "G7",
   "multiplier": 1.0,
   "name": "DBSC Hardware Portability",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No cross-host DBSC hardware-key portability conflicts detected."
  },
  {
   "id": "G8",
   "multiplier": 1.0,
   "name": "Billing\u2013Egress Geo Alignment",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No card context; billing geo not evaluated."
  },
  {
   "id": "G9",
   "multiplier": 1.0,
   "name": "Attempt Velocity / Cooldown",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No card context; attempt velocity not evaluated."
  },
  {
   "id": "G10",
   "multiplier": 1.0,
   "name": "3DS / Human Cadence",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No card context; 3DS/cadence not evaluated."
  }
 ],
 "live_cdp_included": false,
 "pillars": {
  "additive_baseline": 77.9,
  "browser_hardware": 60.0,
  "ip_network": 86.0,
  "storage_maturity": 78.0,
  "transport_wire": 88.0
 },
 "score": 49.08,
 "short_report": "49.1/100 (VETO \u00b7 Offline Pre-Launch) \u2014 score under 50 from combined penalties; no single gate vetoed. 0 fatal, 3 warning finding(s); 0 veto and 1 caution gate(s). Top issues: Automation concealment is disabled; Unset or non-standard CPU / RAM spec; Screen dimensions missing or smaller than window. 4 issue(s) can be repaired automatically with Quick Fix.",
 "storage": {
  "cookie_age_span_hours": 0.0,
  "cookie_robot_burst_detected": false,
  "cookies_db_found": false,
  "distinct_hosts": 0,
  "indexed_db_present": false,
  "is_day_zero_cold": true,
  "local_storage_present": false,
  "partitioned_cookie_count": 0,
  "storage_decoupled": false,
  "total_cookies": 0,
  "updated_cookie_count": 0,
  "v20_abe_cookie_count": 0,
  "waf_tokens": []
 },
 "workspace_collision": {
  "colliding_profiles": [],
  "is_cgnat": false
 }
}
"""#

    static let after = #"""
{
 "audit_findings": [],
 "auto_fixable_count": 0,
 "band": "ready",
 "card_term": 1.0,
 "disclaimer": "Diagnostic coherence and hygiene score only\u2014not a guarantee of anonymity or evasion.",
 "gate_product": 0.9,
 "gates": [
  {
   "id": "G1",
   "multiplier": 1.0,
   "name": "Transport \u2194 OS/TLS",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "User-Agent OS matches the host OS. The proxy's TCP/TLS stack is not probed."
  },
  {
   "id": "G2",
   "multiplier": 1.0,
   "name": "Anonymizer & CGNAT",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No high-confidence datacenter, Tor, or burned proxy flags."
  },
  {
   "id": "G3",
   "multiplier": 1.0,
   "name": "Geo / Locale / WebRTC",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No contradiction found between timezone, Accept-Language, Geo Identity and proxy geo settings."
  },
  {
   "id": "G4",
   "multiplier": 1.0,
   "name": "Tamper & Hardware Parity",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "Browser UA, Client Hints, platform, and WebGL renderer agree."
  },
  {
   "id": "G5",
   "multiplier": 0.9,
   "name": "Storage & WAF Token Parity",
   "remediation_code": "day_zero_cold",
   "status": "pass",
   "summary": "Day-0 cold profile (no cookies or DOM storage yet)."
  },
  {
   "id": "G6",
   "multiplier": 1.0,
   "name": "Workspace IP Collision",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No dedicated exit IP collisions across workspace profiles."
  },
  {
   "id": "G7",
   "multiplier": 1.0,
   "name": "DBSC Hardware Portability",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No cross-host DBSC hardware-key portability conflicts detected."
  },
  {
   "id": "G8",
   "multiplier": 1.0,
   "name": "Billing\u2013Egress Geo Alignment",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No card context; billing geo not evaluated."
  },
  {
   "id": "G9",
   "multiplier": 1.0,
   "name": "Attempt Velocity / Cooldown",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No card context; attempt velocity not evaluated."
  },
  {
   "id": "G10",
   "multiplier": 1.0,
   "name": "3DS / Human Cadence",
   "remediation_code": "ok",
   "status": "pass",
   "summary": "No card context; 3DS/cadence not evaluated."
  }
 ],
 "live_cdp_included": false,
 "pillars": {
  "additive_baseline": 86.9,
  "browser_hardware": 96.0,
  "ip_network": 86.0,
  "storage_maturity": 78.0,
  "transport_wire": 88.0
 },
 "score": 78.21,
 "short_report": "78.2/100 (READY \u00b7 Offline Pre-Launch) \u2014 All 10 coherence gates passed with no configuration or hygiene contradictions detected.",
 "storage": {
  "cookie_age_span_hours": 0.0,
  "cookie_robot_burst_detected": false,
  "cookies_db_found": false,
  "distinct_hosts": 0,
  "indexed_db_present": false,
  "is_day_zero_cold": true,
  "local_storage_present": false,
  "partitioned_cookie_count": 0,
  "storage_decoupled": false,
  "total_cookies": 0,
  "updated_cookie_count": 0,
  "v20_abe_cookie_count": 0,
  "waf_tokens": []
 },
 "workspace_collision": {
  "colliding_profiles": [],
  "is_cgnat": false
 }
}
"""#
}
