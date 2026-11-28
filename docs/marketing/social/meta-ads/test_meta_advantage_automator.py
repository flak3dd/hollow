from __future__ import annotations

import copy
import json
import unittest
from pathlib import Path

from meta_advantage_automator import (
    DEFAULT_CONFIG_PATH,
    ValidationError,
    compile_bundle,
    validate_config,
)


class MetaAdvantageAutomatorTests(unittest.TestCase):
    def setUp(self) -> None:
        self.config = json.loads(DEFAULT_CONFIG_PATH.read_text(encoding="utf-8"))

    def test_validates_all_real_png_and_mp4_assets_and_rules(self) -> None:
        summary = validate_config(self.config)
        self.assertEqual(summary["campaigns_count"], 2)
        self.assertEqual(summary["ads_count"], 6)
        self.assertEqual(summary["rules_count"], 7)
        self.assertGreaterEqual(summary["unique_media_count"], 35)

    def test_blocks_forbidden_circumvention_copy_and_threads_overflow(self) -> None:
        bad = copy.deepcopy(self.config)
        bad["campaigns"][0]["adsets"][0]["ads"][0]["primary_texts"][0] = (
            "100% undetectable and ban-proof browser " + ("x" * 1050)
        )
        with self.assertRaises(ValidationError) as ctx:
            validate_config(bad)
        msg = str(ctx.exception)
        self.assertIn("100% undetectable", msg)
        self.assertIn("ban-proof", msg)
        self.assertIn("exceeds Threads stream limit", msg)

    def test_enforces_cbo_vs_adset_budget_rule_execution_type(self) -> None:
        bad = copy.deepcopy(self.config)
        bad["automated_rules"][3]["entity_type"] = "ADSET"
        with self.assertRaises(ValidationError) as ctx:
            validate_config(bad)
        self.assertIn("CHANGE_CAMPAIGN_BUDGET requires entity_type='CAMPAIGN'", str(ctx.exception))

    def test_compiles_asc_sales_mode_and_cold_start_lpv_rules(self) -> None:
        bundle = compile_bundle(
            self.config,
            sales_mode="asc",
            cold_start_lpv=True,
            activate=False,
        )
        sales_camp = bundle["campaigns"][1]["campaign_payload"]
        self.assertEqual(sales_camp["smart_promotion_type"], "AUTOMATED_SHOPPING_ADS")
        self.assertEqual(sales_camp["existing_customer_budget_percentage"], 10)
        self.assertEqual(sales_camp["status"], "PAUSED")

        leads_adset = bundle["campaigns"][0]["adsets"][0]["adset_payload"]
        self.assertEqual(leads_adset["optimization_goal"], "LANDING_PAGE_VIEWS")
        self.assertNotIn("promoted_object", leads_adset)
        self.assertEqual(
            leads_adset["targeting"]["targeting_automation"]["advantage_audience"], 1
        )

        # Verify image_uncrop is opted out so pixel-exact aspect-ratio borders stay untouched
        pod2_creative = bundle["campaigns"][0]["adsets"][0]["ads"][1]["creative_payload"]
        self.assertEqual(
            pod2_creative["degrees_of_freedom_spec"]["creative_features_spec"]["image_uncrop"][
                "enroll_status"
            ],
            "OPT_OUT",
        )
        # Verify Threads stream placement customization is wired to 4x5 feed assets
        cust_rules = pod2_creative["asset_feed_spec"]["asset_customization_rules"]
        threads_rules = [
            r
            for r in cust_rules
            if "threads" in r["customization_spec"].get("publisher_platforms", [])
        ]
        self.assertGreaterEqual(len(threads_rules), 2)
        self.assertEqual(
            threads_rules[0]["customization_spec"]["threads_positions"], ["threads_stream"]
        )

        # Verify Automated Rules switched from offsite_conversion.fb_pixel_lead -> landing_page_view
        rule1_filters = bundle["automated_rules"][0]["rule_payload"]["evaluation_spec"]["filters"]
        fields = [f["field"] for f in rule1_filters]
        self.assertIn("landing_page_view", fields)
        self.assertNotIn("offsite_conversion.fb_pixel_lead", fields)


if __name__ == "__main__":
    unittest.main()
