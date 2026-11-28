#!/usr/bin/env python3
"""
Hollow Browser — Meta Advantage+ Campaigns & Automated Rules CLI
================================================================

Automates end-to-end Meta Ads deployment and 24/7 governance using Meta's built-in:
  1. Advantage+ Campaign Budget (CBO) & Advantage+ Sales (`AUTOMATED_SHOPPING_ADS`)
  2. Advantage+ Audience (`targeting_automation.advantage_audience = 1`)
  3. Advantage+ Placements across Facebook, Instagram, and Threads (`threads_stream`)
  4. Advantage+ Creative (`asset_feed_spec` + `asset_customization_rules` routing pixel-exact
     `4:5`, `9:16`, `1:1`, and `1.91:1` assets + `degrees_of_freedom_spec` enhancements)
  5. Meta Ad Rules Engine (`/act_<ID>/adrules_library`) for 24/7 server-side kill-switches,
     CPA caps, creative-fatigue rotation, CBO surf-scaling, soft trims, and late-attribution revival.

Zero external Python dependencies required (uses Python 3.9+ stdlib).

Subcommands:
  python3 meta_advantage_automator.py validate
  python3 meta_advantage_automator.py compile [--sales-mode cbo|asc] [--cold-start-lpv]
  python3 meta_advantage_automator.py deploy [--activate] [--sales-mode cbo|asc] [--cold-start-lpv]
  python3 meta_advantage_automator.py sync-rules [--disable-rules] [--cold-start-lpv]
  python3 meta_advantage_automator.py status
"""

from __future__ import annotations

import argparse
import copy
import csv
import hashlib
import json
import mimetypes
import os
import re
import struct
import sys
import urllib.error
import urllib.parse
import urllib.request
import uuid
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parents[3]
DEFAULT_CONFIG_PATH = SCRIPT_DIR / "advantage_plus_config.json"
DEFAULT_BUILD_DIR = SCRIPT_DIR / "build"

EXPECTED_SLOT_DIMENSIONS: dict[str, tuple[int, int]] = {
    "feed_4x5": (1080, 1350),
    "stories_reels_9x16": (1080, 1920),
    "square_1x1": (1080, 1080),
    "link_191x1": (1200, 628),
    "carousel_1x1": (1080, 1080),
}

VALID_SCHEDULE_TYPES = {"SEMI_HOURLY", "HOURLY", "DAILY", "CUSTOM"}
VALID_ENTITY_TYPES = {"CAMPAIGN", "ADSET", "AD"}
VALID_EXECUTION_TYPES = {
    "PAUSE",
    "UNPAUSE",
    "NOTIFICATION",
    "CHANGE_BUDGET",
    "CHANGE_CAMPAIGN_BUDGET",
    "CHANGE_BID",
}


class ValidationError(Exception):
    """Raised when configuration, media dimensions, or policy guardrails fail."""


def load_dotenv_file(dotenv_path: Path) -> dict[str, str]:
    """Parse a simple KEY=VALUE .env file without overwriting existing process env vars."""
    loaded: dict[str, str] = {}
    if not dotenv_path.is_file():
        return loaded
    for raw_line in dotenv_path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, val = line.split("=", 1)
        key = key.strip()
        val = val.strip().strip("'").strip('"')
        loaded[key] = val
        if key not in os.environ and val:
            os.environ[key] = val
    return loaded


def normalize_ad_account_id(raw_id: str) -> str:
    trimmed = raw_id.strip()
    if not trimmed:
        return ""
    return trimmed if trimmed.startswith("act_") else f"act_{trimmed}"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def read_png_dimensions(path: Path) -> tuple[int, int]:
    """Read exact (width, height) from a PNG file's IHDR header using pure stdlib."""
    with path.open("rb") as fh:
        header = fh.read(24)
    if len(header) < 24 or header[:8] != b"\x89PNG\r\n\x1a\n" or header[12:16] != b"IHDR":
        raise ValidationError(f"File is not a valid PNG: {path}")
    width, height = struct.unpack(">II", header[16:24])
    return int(width), int(height)


def count_hashtags(text: str) -> int:
    return len(re.findall(r"(?:^|\s)#[A-Za-z0-9_]+", text))


def validate_copy_guardrails(
    text: str,
    context_label: str,
    guardrails: dict[str, Any],
    enforce_threads_limit: bool = False,
) -> list[str]:
    errors: list[str] = []
    lower = text.lower()
    for phrase in guardrails.get("forbidden_phrases", []):
        if phrase.lower() in lower:
            errors.append(
                f"{context_label}: contains forbidden Meta circumvention-risk phrase '{phrase}'"
            )
    max_hashtags = int(guardrails.get("max_hashtags", 5))
    tags = count_hashtags(text)
    if tags > max_hashtags:
        errors.append(f"{context_label}: has {tags} hashtags (max {max_hashtags})")
    if enforce_threads_limit:
        max_chars = int(guardrails.get("threads_max_body_chars", 1000))
        if len(text) > max_chars:
            errors.append(
                f"{context_label}: length {len(text)} exceeds Threads stream limit ({max_chars})"
            )
    return errors


def validate_config(config: dict[str, Any], repo_root: Path = REPO_ROOT) -> dict[str, Any]:
    """Validate all media assets, dimensions, copy guardrails, and automated rules."""
    errors: list[str] = []
    media_files: dict[str, dict[str, Any]] = {}
    guardrails = config.get("brand", {}).get("policy_guardrails", {})
    campaign_prefix = config.get("brand", {}).get("campaign_prefix", "[Hollow]")

    def check_image(rel_path: str, slot: str, label: str) -> None:
        full_path = repo_root / rel_path
        if not full_path.is_file():
            errors.append(f"{label}: missing image file {rel_path}")
            return
        try:
            w, h = read_png_dimensions(full_path)
        except ValidationError as exc:
            errors.append(str(exc))
            return
        expected = EXPECTED_SLOT_DIMENSIONS.get(slot)
        if expected and (w, h) != expected:
            errors.append(
                f"{label}: {rel_path} has dimensions {w}x{h}, expected {expected[0]}x{expected[1]} for {slot}"
            )
        media_files[rel_path] = {
            "type": "image",
            "slot": slot,
            "width": w,
            "height": h,
            "bytes": full_path.stat().st_size,
            "sha256": sha256_file(full_path),
        }

    def check_video(rel_path: str, slot: str, label: str) -> None:
        full_path = repo_root / rel_path
        if not full_path.is_file():
            errors.append(f"{label}: missing video file {rel_path}")
            return
        size = full_path.stat().st_size
        if size < 1024:
            errors.append(f"{label}: video file {rel_path} appears truncated ({size} bytes)")
            return
        media_files[rel_path] = {
            "type": "video",
            "slot": slot,
            "bytes": size,
            "sha256": sha256_file(full_path),
        }

    campaigns = config.get("campaigns", [])
    if not campaigns:
        errors.append("No campaigns defined in configuration.")

    ad_count = 0
    for camp in campaigns:
        cname = camp.get("name", "<unnamed>")
        if not cname.startswith(campaign_prefix):
            errors.append(
                f"Campaign '{cname}' must start with brand prefix '{campaign_prefix}' so Automated Rules stay scoped."
            )
        if int(camp.get("daily_budget_cents", 0)) < 500:
            errors.append(f"Campaign '{cname}' daily_budget_cents must be >= 500 ($5.00).")

        for adset in camp.get("adsets", []):
            as_name = adset.get("name", "<unnamed-adset>")
            for ad in adset.get("ads", []):
                ad_count += 1
                ad_label = f"{cname} -> {as_name} -> {ad.get('name', ad.get('key'))}"
                fmt = ad.get("format")

                for idx, body in enumerate(ad.get("primary_texts", [])):
                    errors.extend(
                        validate_copy_guardrails(
                            body,
                            f"{ad_label} primary_texts[{idx}]",
                            guardrails,
                            enforce_threads_limit=True,
                        )
                    )
                if "primary_text" in ad:
                    errors.extend(
                        validate_copy_guardrails(
                            ad["primary_text"],
                            f"{ad_label} primary_text",
                            guardrails,
                            enforce_threads_limit=True,
                        )
                    )
                for idx, hl in enumerate(ad.get("headlines", [])):
                    errors.extend(
                        validate_copy_guardrails(hl, f"{ad_label} headlines[{idx}]", guardrails)
                    )
                for idx, desc in enumerate(ad.get("descriptions", [])):
                    errors.extend(
                        validate_copy_guardrails(
                            desc, f"{ad_label} descriptions[{idx}]", guardrails
                        )
                    )

                if fmt == "ADVANTAGE_PLUS_MULTI_ASPECT_IMAGE":
                    groups = ad.get("placement_images", [])
                    if not groups:
                        errors.append(f"{ad_label}: placement_images cannot be empty")
                    for g in groups:
                        concept = g.get("concept", "unnamed")
                        for slot in ("feed_4x5", "stories_reels_9x16", "square_1x1", "link_191x1"):
                            if slot not in g:
                                errors.append(f"{ad_label} ({concept}): missing slot '{slot}'")
                            else:
                                check_image(g[slot], slot, f"{ad_label} ({concept})")
                elif fmt == "ADVANTAGE_PLUS_VIDEO":
                    videos = ad.get("videos", {})
                    for slot in ("feed_4x5", "stories_reels_9x16"):
                        if slot not in videos:
                            errors.append(f"{ad_label}: missing video slot '{slot}'")
                            continue
                        check_video(videos[slot]["video_path"], slot, ad_label)
                        check_image(videos[slot]["thumbnail_path"], slot, f"{ad_label} cover")
                elif fmt == "CAROUSEL_1X1":
                    cards = ad.get("cards", [])
                    if len(cards) < 2 or len(cards) > 10:
                        errors.append(
                            f"{ad_label}: CAROUSEL_1X1 requires 2..10 cards (found {len(cards)})"
                        )
                    for c_idx, card in enumerate(cards):
                        errors.extend(
                            validate_copy_guardrails(
                                card.get("headline", ""),
                                f"{ad_label} card[{c_idx}] headline",
                                guardrails,
                            )
                        )
                        check_image(card["image_path"], "carousel_1x1", f"{ad_label} card[{c_idx}]")
                else:
                    errors.append(f"{ad_label}: unsupported ad format '{fmt}'")

    rules = config.get("automated_rules", [])
    if not rules:
        errors.append("No automated_rules defined in configuration.")
    seen_rule_names: set[str] = set()
    for rule in rules:
        rname = rule.get("name", "")
        if not rname:
            errors.append("Automated rule missing 'name'")
            continue
        if rname in seen_rule_names:
            errors.append(f"Duplicate automated rule name: '{rname}'")
        seen_rule_names.add(rname)

        stype = rule.get("schedule_type")
        if stype not in VALID_SCHEDULE_TYPES:
            errors.append(f"Rule '{rname}': invalid schedule_type '{stype}'")

        etype = rule.get("entity_type")
        if etype not in VALID_ENTITY_TYPES:
            errors.append(f"Rule '{rname}': invalid entity_type '{etype}'")

        xtype = rule.get("execution_type")
        if xtype not in VALID_EXECUTION_TYPES:
            errors.append(f"Rule '{rname}': invalid execution_type '{xtype}'")

        if xtype == "CHANGE_CAMPAIGN_BUDGET" and etype != "CAMPAIGN":
            errors.append(
                f"Rule '{rname}': CHANGE_CAMPAIGN_BUDGET requires entity_type='CAMPAIGN' (found '{etype}')"
            )
        if xtype == "CHANGE_BUDGET" and etype != "ADSET":
            errors.append(
                f"Rule '{rname}': CHANGE_BUDGET requires entity_type='ADSET' (found '{etype}')"
            )

        filters = rule.get("filters", [])
        has_scope_guard = any(
            f.get("field") == "campaign.name"
            and f.get("operator") == "CONTAIN"
            and campaign_prefix in str(f.get("value", ""))
            for f in filters
        )
        if not has_scope_guard:
            errors.append(
                f"Rule '{rname}': must include campaign.name CONTAIN '{campaign_prefix}' safety filter"
            )

    if errors:
        raise ValidationError("Configuration validation failed:\n  - " + "\n  - ".join(errors))

    return {
        "campaigns_count": len(campaigns),
        "ads_count": ad_count,
        "rules_count": len(rules),
        "unique_media_count": len(media_files),
        "media_manifest": media_files,
    }


def rewrite_rule_filters_for_mode(
    filters: list[dict[str, Any]],
    cold_start_lpv: bool,
    conversion_metric: str | None,
) -> list[dict[str, Any]]:
    """Adapt Automated Rule metric filters for cold-start LPV or custom conversion events."""
    target_metric = "landing_page_view" if cold_start_lpv else (conversion_metric or None)
    if not target_metric:
        return copy.deepcopy(filters)

    cost_metric = f"cost_per_{target_metric}"
    rewritten: list[dict[str, Any]] = []
    for item in filters:
        f = copy.deepcopy(item)
        if f.get("field") == "offsite_conversion.fb_pixel_lead":
            f["field"] = target_metric
        elif f.get("field") == "cost_per_offsite_conversion.fb_pixel_lead":
            f["field"] = cost_metric
        rewritten.append(f)
    return rewritten


def build_adrule_payload(
    rule: dict[str, Any],
    *,
    enabled: bool = True,
    cold_start_lpv: bool = False,
    conversion_metric: str | None = None,
    notify_user_id: str | None = None,
) -> dict[str, Any]:
    """Compile a single Meta Ad Rules Engine (`/adrules_library`) payload."""
    eval_filters: list[dict[str, Any]] = [
        {"field": "entity_type", "operator": "EQUAL", "value": rule["entity_type"]},
        {"field": "time_preset", "operator": "EQUAL", "value": rule["time_preset"]},
    ]
    eval_filters.extend(
        rewrite_rule_filters_for_mode(
            rule.get("filters", []),
            cold_start_lpv=cold_start_lpv,
            conversion_metric=conversion_metric,
        )
    )

    execution_options: list[dict[str, Any]] = []
    if "change_spec" in rule:
        execution_options.append(
            {
                "field": "change_spec",
                "operator": "EQUAL",
                "value": rule["change_spec"],
            }
        )
    if "action_frequency_minutes" in rule:
        execution_options.append(
            {
                "field": "action_frequency",
                "operator": "EQUAL",
                "value": int(rule["action_frequency_minutes"]),
            }
        )
    if rule.get("send_notification") and notify_user_id:
        execution_options.append(
            {
                "field": "user_ids",
                "operator": "EQUAL",
                "value": [notify_user_id],
            }
        )

    execution_spec: dict[str, Any] = {
        "execution_type": rule["execution_type"],
    }
    if execution_options:
        execution_spec["execution_options"] = execution_options

    return {
        "name": rule["name"],
        "status": "ENABLED" if enabled else "DISABLED",
        "schedule_spec": {
            "schedule_type": rule["schedule_type"],
        },
        "evaluation_spec": {
            "evaluation_type": "SCHEDULE",
            "filters": eval_filters,
        },
        "execution_spec": execution_spec,
    }


def build_creative_payload(
    ad: dict[str, Any],
    defaults: dict[str, Any],
    brand: dict[str, Any],
    *,
    page_id: str,
    instagram_actor_id: str | None,
    media_tokens: dict[str, str],
) -> dict[str, Any]:
    """Build Meta Advantage+ Creative payload (`asset_feed_spec` or `CAROUSEL_1X1`)."""
    origin = os.environ.get("HOLLOW_LANDING_ORIGIN", brand["landing_origin"]).rstrip("/")
    dest_url = f"{origin}{ad['destination_path']}"
    url_tags = brand["url_tags"]
    fmt = ad["format"]
    profiles = defaults["placement_customization_profiles"]
    dof_spec = copy.deepcopy(defaults["degrees_of_freedom_spec"])

    story_actor: dict[str, Any] = {"page_id": page_id}
    if instagram_actor_id:
        story_actor["instagram_actor_id"] = instagram_actor_id

    if fmt == "ADVANTAGE_PLUS_MULTI_ASPECT_IMAGE":
        images: list[dict[str, Any]] = []
        rules: list[dict[str, Any]] = []
        for idx, group in enumerate(ad["placement_images"]):
            concept = re.sub(r"[^a-zA-Z0-9_]", "_", group["concept"])
            for slot in ("feed_4x5", "stories_reels_9x16", "square_1x1", "link_191x1"):
                label_name = f"img_{idx}_{concept}_{slot}"
                rel_path = group[slot]
                img_hash = media_tokens.get(rel_path, f"<IMAGE_HASH:{Path(rel_path).name}>")
                images.append(
                    {
                        "hash": img_hash,
                        "adlabels": [{"name": label_name}],
                    }
                )
                rules.append(
                    {
                        "customization_spec": copy.deepcopy(profiles[slot]),
                        "image_label": {"name": label_name},
                    }
                )

        return {
            "name": f"{ad['name']} — Creative",
            "url_tags": url_tags,
            "object_story_spec": story_actor,
            "asset_feed_spec": {
                "ad_formats": ["SINGLE_IMAGE"],
                "images": images,
                "bodies": [{"text": t} for t in ad["primary_texts"]],
                "titles": [{"text": h} for h in ad["headlines"]],
                "descriptions": [{"text": d} for d in ad["descriptions"]],
                "call_to_action_types": [ad["call_to_action"]],
                "link_urls": [{"website_url": dest_url}],
                "asset_customization_rules": rules,
                "optimization_type": "PLACEMENT",
            },
            "degrees_of_freedom_spec": dof_spec,
        }

    if fmt == "ADVANTAGE_PLUS_VIDEO":
        videos: list[dict[str, Any]] = []
        rules = []
        for slot, spec in ad["videos"].items():
            label_name = f"vid_{ad['key']}_{slot}"
            vid_rel = spec["video_path"]
            thumb_rel = spec["thumbnail_path"]
            vid_id = media_tokens.get(vid_rel, f"<VIDEO_ID:{Path(vid_rel).name}>")
            thumb_hash = media_tokens.get(thumb_rel, f"<IMAGE_HASH:{Path(thumb_rel).name}>")
            videos.append(
                {
                    "video_id": vid_id,
                    "thumbnail_hash": thumb_hash,
                    "adlabels": [{"name": label_name}],
                }
            )
            rules.append(
                {
                    "customization_spec": copy.deepcopy(profiles[slot]),
                    "video_label": {"name": label_name},
                }
            )

        return {
            "name": f"{ad['name']} — Video Creative",
            "url_tags": url_tags,
            "object_story_spec": story_actor,
            "asset_feed_spec": {
                "ad_formats": ["SINGLE_VIDEO"],
                "videos": videos,
                "bodies": [{"text": t} for t in ad["primary_texts"]],
                "titles": [{"text": h} for h in ad["headlines"]],
                "descriptions": [{"text": d} for d in ad["descriptions"]],
                "call_to_action_types": [ad["call_to_action"]],
                "link_urls": [{"website_url": dest_url}],
                "asset_customization_rules": rules,
                "optimization_type": "PLACEMENT",
            },
            "degrees_of_freedom_spec": dof_spec,
        }

    if fmt == "CAROUSEL_1X1":
        attachments: list[dict[str, Any]] = []
        for card in ad["cards"]:
            rel_path = card["image_path"]
            img_hash = media_tokens.get(rel_path, f"<IMAGE_HASH:{Path(rel_path).name}>")
            card_url = f"{origin}{card.get('destination_path', ad['destination_path'])}"
            attachments.append(
                {
                    "name": card["headline"],
                    "description": card["description"],
                    "link": card_url,
                    "image_hash": img_hash,
                    "call_to_action": {
                        "type": ad["call_to_action"],
                        "value": {"link": card_url},
                    },
                }
            )

        carousel_story = copy.deepcopy(story_actor)
        carousel_story["link_data"] = {
            "message": ad["primary_text"],
            "link": dest_url,
            "multi_share_optimized": True,
            "multi_share_end_card": False,
            "child_attachments": attachments,
            "call_to_action": {
                "type": ad["call_to_action"],
                "value": {"link": dest_url},
            },
        }
        return {
            "name": f"{ad['name']} — Carousel Creative",
            "url_tags": url_tags,
            "object_story_spec": carousel_story,
            "degrees_of_freedom_spec": dof_spec,
        }

    raise ValidationError(f"Unsupported format: {fmt}")


def compile_bundle(
    config: dict[str, Any],
    *,
    sales_mode: str = "cbo",
    cold_start_lpv: bool = False,
    activate: bool = False,
    conversion_metric: str | None = None,
    disable_rules: bool = False,
    media_tokens: dict[str, str] | None = None,
    repo_root: Path = REPO_ROOT,
) -> dict[str, Any]:
    """Validate config and compile exact Meta Graph API payloads + bulk CSV rows."""
    validation = validate_config(config, repo_root=repo_root)
    brand = config["brand"]
    defaults = config["defaults"]
    entity_status = "ACTIVE" if activate else defaults.get("initial_entity_status", "PAUSED")
    page_id = os.environ.get("META_PAGE_ID", "<META_PAGE_ID>")
    ig_actor_id = os.environ.get("META_INSTAGRAM_ACTOR_ID") or None
    pixel_id = os.environ.get("META_PIXEL_ID", "<META_PIXEL_ID>")
    notify_user_id = os.environ.get("META_RULE_NOTIFY_USER_ID") or None
    tokens = media_tokens or {}

    compiled_campaigns: list[dict[str, Any]] = []
    csv_rows: list[dict[str, str]] = []

    for camp in config["campaigns"]:
        campaign_payload: dict[str, Any] = {
            "name": camp["name"],
            "objective": camp["objective"],
            "buying_type": camp.get("buying_type", "AUCTION"),
            "bid_strategy": camp.get("bid_strategy", "LOWEST_COST_WITHOUT_CAP"),
            "daily_budget": int(camp["daily_budget_cents"]),
            "special_ad_categories": camp.get("special_ad_categories", []),
            "status": entity_status,
        }
        if sales_mode == "asc" and camp.get("smart_promotion_type_optional"):
            campaign_payload["smart_promotion_type"] = camp["smart_promotion_type_optional"]
            if "existing_customer_budget_percentage" in camp:
                campaign_payload["existing_customer_budget_percentage"] = int(
                    camp["existing_customer_budget_percentage"]
                )

        compiled_adsets: list[dict[str, Any]] = []
        for adset in camp["adsets"]:
            adv_aud = defaults["advantage_audience"]
            targeting: dict[str, Any] = {
                "geo_locations": {"countries": list(adv_aud["countries"])},
                "age_min": int(adv_aud["age_min"]),
                "age_max": int(adv_aud["age_max"]),
                "targeting_automation": copy.deepcopy(adv_aud["targeting_automation"]),
            }
            if not adset.get("advantage_placements", True):
                targeting["publisher_platforms"] = ["facebook", "instagram", "threads"]
                targeting["facebook_positions"] = ["feed", "story", "facebook_reels"]
                targeting["instagram_positions"] = ["stream", "story", "reels", "explore"]
                targeting["threads_positions"] = ["threads_stream"]

            opt_goal = (
                adset["cold_start_optimization_goal"]
                if cold_start_lpv
                else adset["optimization_goal"]
            )
            adset_payload: dict[str, Any] = {
                "name": adset["name"],
                "optimization_goal": opt_goal,
                "billing_event": adset.get("billing_event", "IMPRESSIONS"),
                "targeting": targeting,
                "status": entity_status,
            }
            if opt_goal == "OFFSITE_CONVERSIONS":
                adset_payload["promoted_object"] = {
                    "pixel_id": pixel_id,
                    "custom_event_type": adset["conversion_event"],
                }
                adset_payload["attribution_spec"] = copy.deepcopy(defaults["attribution_spec"])

            compiled_ads: list[dict[str, Any]] = []
            for ad in adset["ads"]:
                creative_payload = build_creative_payload(
                    ad,
                    defaults,
                    brand,
                    page_id=page_id,
                    instagram_actor_id=ig_actor_id,
                    media_tokens=tokens,
                )
                compiled_ads.append(
                    {
                        "key": ad["key"],
                        "ad_payload": {
                            "name": ad["name"],
                            "status": entity_status,
                        },
                        "creative_payload": creative_payload,
                    }
                )

                origin = os.environ.get("HOLLOW_LANDING_ORIGIN", brand["landing_origin"]).rstrip("/")
                primary_body = (
                    ad["primary_texts"][0]
                    if "primary_texts" in ad
                    else ad.get("primary_text", "")
                )
                primary_headline = (
                    ad["headlines"][0]
                    if "headlines" in ad
                    else ad["cards"][0]["headline"]
                )
                primary_desc = (
                    ad["descriptions"][0]
                    if "descriptions" in ad
                    else ad["cards"][0]["description"]
                )
                sample_img = ""
                sample_vid = ""
                if ad["format"] == "ADVANTAGE_PLUS_MULTI_ASPECT_IMAGE":
                    sample_img = Path(ad["placement_images"][0]["feed_4x5"]).name
                elif ad["format"] == "ADVANTAGE_PLUS_VIDEO":
                    sample_vid = Path(ad["videos"]["stories_reels_9x16"]["video_path"]).name
                    sample_img = Path(ad["videos"]["stories_reels_9x16"]["thumbnail_path"]).name
                elif ad["format"] == "CAROUSEL_1X1":
                    sample_img = Path(ad["cards"][0]["image_path"]).name

                csv_rows.append(
                    {
                        "Campaign Name": camp["name"],
                        "Campaign Objective": camp["objective"],
                        "Campaign Daily Budget": f"{camp['daily_budget_cents'] / 100:.2f}",
                        "Campaign Bid Strategy": camp.get(
                            "bid_strategy", "LOWEST_COST_WITHOUT_CAP"
                        ),
                        "Campaign Status": entity_status,
                        "Ad Set Name": adset["name"],
                        "Optimization Goal": opt_goal,
                        "Billing Event": adset.get("billing_event", "IMPRESSIONS"),
                        "Countries": ", ".join(adv_aud["countries"]),
                        "Age Min": str(adv_aud["age_min"]),
                        "Age Max": str(adv_aud["age_max"]),
                        "Advantage Audience": "1",
                        "Ad Name": ad["name"],
                        "Ad Status": entity_status,
                        "Body": primary_body,
                        "Title": primary_headline,
                        "Link Description": primary_desc,
                        "Website URL": f"{origin}{ad['destination_path']}",
                        "URL Tags": brand["url_tags"],
                        "Call to Action": ad["call_to_action"],
                        "Image File Name": sample_img,
                        "Video File Name": sample_vid,
                    }
                )

            compiled_adsets.append(
                {
                    "key": adset["key"],
                    "adset_payload": adset_payload,
                    "ads": compiled_ads,
                }
            )

        compiled_campaigns.append(
            {
                "key": camp["key"],
                "campaign_payload": campaign_payload,
                "adsets": compiled_adsets,
            }
        )

    compiled_rules = [
        {
            "key": r["key"],
            "description": r.get("description", ""),
            "rule_payload": build_adrule_payload(
                r,
                enabled=not disable_rules,
                cold_start_lpv=cold_start_lpv,
                conversion_metric=conversion_metric,
                notify_user_id=notify_user_id,
            ),
        }
        for r in config["automated_rules"]
    ]

    return {
        "meta_graph_version": os.environ.get(
            "META_GRAPH_VERSION", defaults.get("graph_api_version", "v22.0")
        ),
        "mode": {
            "sales_mode": sales_mode,
            "cold_start_lpv": cold_start_lpv,
            "initial_status": entity_status,
            "rules_enabled": not disable_rules,
        },
        "validation_summary": validation,
        "campaigns": compiled_campaigns,
        "automated_rules": compiled_rules,
        "bulk_import_rows": csv_rows,
    }


def write_compiled_artifacts(bundle: dict[str, Any], build_dir: Path = DEFAULT_BUILD_DIR) -> tuple[Path, Path]:
    build_dir.mkdir(parents=True, exist_ok=True)
    bundle_path = build_dir / "meta_api_bundle.json"
    csv_path = build_dir / "ads_manager_bulk_import.csv"

    serializable = {k: v for k, v in bundle.items() if k != "bulk_import_rows"}
    bundle_path.write_text(json.dumps(serializable, indent=2) + "\n", encoding="utf-8")

    rows = bundle["bulk_import_rows"]
    if rows:
        fieldnames = list(rows[0].keys())
        with csv_path.open("w", encoding="utf-8", newline="") as fh:
            writer = csv.DictWriter(fh, fieldnames=fieldnames)
            writer.writeheader()
            writer.writerows(rows)

    return bundle_path, csv_path


class MetaGraphClient:
    """Minimal zero-dependency Meta Marketing API v22.0 HTTP client."""

    def __init__(self, access_token: str, ad_account_id: str, graph_version: str = "v22.0") -> None:
        self.access_token = access_token
        self.ad_account_id = normalize_ad_account_id(ad_account_id)
        self.graph_version = graph_version
        self.base_url = f"https://graph.facebook.com/{graph_version}"

    def _encode_form_fields(self, params: dict[str, Any]) -> bytes:
        flat: dict[str, str] = {"access_token": self.access_token}
        for k, v in params.items():
            if v is None:
                continue
            if isinstance(v, (dict, list, bool)):
                flat[k] = json.dumps(v)
            else:
                flat[k] = str(v)
        return urllib.parse.urlencode(flat).encode("utf-8")

    def get(self, edge: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
        query: dict[str, str] = {"access_token": self.access_token}
        for k, v in (params or {}).items():
            query[k] = json.dumps(v) if isinstance(v, (dict, list)) else str(v)
        url = f"{self.base_url}/{edge.lstrip('/')}?{urllib.parse.urlencode(query)}"
        req = urllib.request.Request(url, method="GET")
        return self._execute(req)

    def post(self, edge: str, payload: dict[str, Any]) -> dict[str, Any]:
        url = f"{self.base_url}/{edge.lstrip('/')}"
        data = self._encode_form_fields(payload)
        req = urllib.request.Request(
            url,
            data=data,
            method="POST",
            headers={"Content-Type": "application/x-www-form-urlencoded"},
        )
        return self._execute(req)

    def post_multipart_file(self, edge: str, field_name: str, file_path: Path, extra: dict[str, str] | None = None) -> dict[str, Any]:
        boundary = f"----HollowMetaBoundary{uuid.uuid4().hex}"
        body = bytearray()

        fields = {"access_token": self.access_token}
        if extra:
            fields.update(extra)

        for key, value in fields.items():
            body.extend(f"--{boundary}\r\n".encode("utf-8"))
            body.extend(f'Content-Disposition: form-data; name="{key}"\r\n\r\n'.encode("utf-8"))
            body.extend(f"{value}\r\n".encode("utf-8"))

        mime_type = mimetypes.guess_type(file_path.name)[0] or "application/octet-stream"
        body.extend(f"--{boundary}\r\n".encode("utf-8"))
        body.extend(
            f'Content-Disposition: form-data; name="{field_name}"; filename="{file_path.name}"\r\n'.encode(
                "utf-8"
            )
        )
        body.extend(f"Content-Type: {mime_type}\r\n\r\n".encode("utf-8"))
        body.extend(file_path.read_bytes())
        body.extend(f"\r\n--{boundary}--\r\n".encode("utf-8"))

        url = f"{self.base_url}/{edge.lstrip('/')}"
        req = urllib.request.Request(
            url,
            data=bytes(body),
            method="POST",
            headers={"Content-Type": f"multipart/form-data; boundary={boundary}"},
        )
        return self._execute(req)

    @staticmethod
    def _execute(req: urllib.request.Request) -> dict[str, Any]:
        try:
            with urllib.request.urlopen(req, timeout=120) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as exc:
            err_body = exc.read().decode("utf-8", errors="replace")
            raise RuntimeError(f"Meta Graph API HTTP {exc.code}: {err_body}") from exc


def require_live_credentials(require_page: bool = False, require_pixel: bool = False) -> tuple[str, str]:
    token = os.environ.get("META_ACCESS_TOKEN", "").strip()
    account = normalize_ad_account_id(os.environ.get("META_AD_ACCOUNT_ID", ""))
    missing: list[str] = []
    if not token:
        missing.append("META_ACCESS_TOKEN")
    if not account:
        missing.append("META_AD_ACCOUNT_ID")
    if require_page and not os.environ.get("META_PAGE_ID", "").strip():
        missing.append("META_PAGE_ID")
    if require_pixel and not os.environ.get("META_PIXEL_ID", "").strip():
        missing.append("META_PIXEL_ID (or pass --cold-start-lpv)")
    if missing:
        raise RuntimeError(
            "Missing required Meta environment variables: "
            + ", ".join(missing)
            + f"\nCopy {SCRIPT_DIR / '.env.example'} to {SCRIPT_DIR / '.env'} and populate credentials."
        )
    return token, account


def sync_automated_rules(
    client: MetaGraphClient,
    compiled_rules: list[dict[str, Any]],
) -> list[dict[str, Any]]:
    """Idempotently create or update `[Hollow AutoRule]` entries in `/adrules_library`."""
    existing_resp = client.get(
        f"{client.ad_account_id}/adrules_library",
        {"fields": "id,name,status", "limit": 200},
    )
    existing_by_name = {
        item["name"]: item["id"]
        for item in existing_resp.get("data", [])
        if "name" in item and "id" in item
    }

    results: list[dict[str, Any]] = []
    for entry in compiled_rules:
        payload = entry["rule_payload"]
        rname = payload["name"]
        if rname in existing_by_name:
            rule_id = existing_by_name[rname]
            client.post(rule_id, payload)
            results.append({"name": rname, "id": rule_id, "action": "updated", "status": payload["status"]})
        else:
            created = client.post(f"{client.ad_account_id}/adrules_library", payload)
            results.append(
                {
                    "name": rname,
                    "id": created.get("id", ""),
                    "action": "created",
                    "status": payload["status"],
                }
            )
    return results


def upload_all_media(
    client: MetaGraphClient,
    media_manifest: dict[str, dict[str, Any]],
    build_dir: Path = DEFAULT_BUILD_DIR,
    repo_root: Path = REPO_ROOT,
) -> dict[str, str]:
    """Upload PNGs (`/adimages`) and MP4s (`/advideos`) with SHA-256 local cache reuse."""
    build_dir.mkdir(parents=True, exist_ok=True)
    cache_path = build_dir / "uploaded_media_cache.json"
    cache: dict[str, str] = {}
    if cache_path.is_file():
        cache = json.loads(cache_path.read_text(encoding="utf-8"))

    resolved_tokens: dict[str, str] = {}
    for rel_path, meta in media_manifest.items():
        cache_key = f"{client.ad_account_id}:{meta['sha256']}"
        if cache_key in cache:
            resolved_tokens[rel_path] = cache[cache_key]
            continue

        full_path = repo_root / rel_path
        if meta["type"] == "image":
            resp = client.post_multipart_file(
                f"{client.ad_account_id}/adimages",
                field_name="filename",
                file_path=full_path,
            )
            images_obj = resp.get("images", {})
            first_entry = next(iter(images_obj.values()), {})
            img_hash = first_entry.get("hash")
            if not img_hash:
                raise RuntimeError(f"Failed to retrieve image_hash for {rel_path}: {resp}")
            cache[cache_key] = img_hash
            resolved_tokens[rel_path] = img_hash
        elif meta["type"] == "video":
            resp = client.post_multipart_file(
                f"{client.ad_account_id}/advideos",
                field_name="source",
                file_path=full_path,
                extra={"title": full_path.stem},
            )
            vid_id = resp.get("id")
            if not vid_id:
                raise RuntimeError(f"Failed to retrieve video id for {rel_path}: {resp}")
            cache[cache_key] = str(vid_id)
            resolved_tokens[rel_path] = str(vid_id)

        cache_path.write_text(json.dumps(cache, indent=2) + "\n", encoding="utf-8")

    return resolved_tokens


def deploy_live(
    config: dict[str, Any],
    *,
    sales_mode: str,
    cold_start_lpv: bool,
    activate: bool,
    conversion_metric: str | None,
    build_dir: Path = DEFAULT_BUILD_DIR,
) -> dict[str, Any]:
    token, account_id = require_live_credentials(
        require_page=True,
        require_pixel=not cold_start_lpv,
    )
    validation = validate_config(config)
    graph_version = os.environ.get(
        "META_GRAPH_VERSION", config["defaults"].get("graph_api_version", "v22.0")
    )
    client = MetaGraphClient(token, account_id, graph_version=graph_version)

    media_tokens = upload_all_media(client, validation["media_manifest"], build_dir=build_dir)
    bundle = compile_bundle(
        config,
        sales_mode=sales_mode,
        cold_start_lpv=cold_start_lpv,
        activate=activate,
        conversion_metric=conversion_metric,
        media_tokens=media_tokens,
    )
    write_compiled_artifacts(bundle, build_dir=build_dir)

    deployed_campaigns: list[dict[str, Any]] = []
    for camp in bundle["campaigns"]:
        c_resp = client.post(f"{account_id}/campaigns", camp["campaign_payload"])
        campaign_id = c_resp["id"]
        adset_records: list[dict[str, Any]] = []

        for adset in camp["adsets"]:
            adset_payload = dict(adset["adset_payload"], campaign_id=campaign_id)
            as_resp = client.post(f"{account_id}/adsets", adset_payload)
            adset_id = as_resp["id"]
            ad_records: list[dict[str, Any]] = []

            for ad in adset["ads"]:
                cr_resp = client.post(f"{account_id}/adcreatives", ad["creative_payload"])
                creative_id = cr_resp["id"]
                ad_payload = dict(
                    ad["ad_payload"],
                    adset_id=adset_id,
                    creative={"creative_id": creative_id},
                )
                ad_resp = client.post(f"{account_id}/ads", ad_payload)
                ad_records.append(
                    {
                        "key": ad["key"],
                        "creative_id": creative_id,
                        "ad_id": ad_resp["id"],
                    }
                )
            adset_records.append({"key": adset["key"], "adset_id": adset_id, "ads": ad_records})

        deployed_campaigns.append(
            {"key": camp["key"], "campaign_id": campaign_id, "adsets": adset_records}
        )

    rule_results = sync_automated_rules(client, bundle["automated_rules"])
    state = {
        "ad_account_id": account_id,
        "graph_version": graph_version,
        "campaigns": deployed_campaigns,
        "automated_rules": rule_results,
    }
    state_path = build_dir / "deployed_state.json"
    state_path.write_text(json.dumps(state, indent=2) + "\n", encoding="utf-8")
    return state


def fetch_status(config: dict[str, Any]) -> dict[str, Any]:
    token, account_id = require_live_credentials()
    graph_version = os.environ.get(
        "META_GRAPH_VERSION", config["defaults"].get("graph_api_version", "v22.0")
    )
    client = MetaGraphClient(token, account_id, graph_version=graph_version)
    prefix = config["brand"]["campaign_prefix"]
    rule_prefix = config["brand"]["rule_prefix"]

    campaigns_resp = client.get(
        f"{account_id}/campaigns",
        {
            "fields": "id,name,effective_status,daily_budget,objective,smart_promotion_type,insights.date_preset(last_7d){spend,impressions,clicks,ctr,actions,cost_per_action_type}",
            "limit": 100,
        },
    )
    hollow_campaigns = [
        c for c in campaigns_resp.get("data", []) if str(c.get("name", "")).startswith(prefix)
    ]

    rules_resp = client.get(
        f"{account_id}/adrules_library",
        {"fields": "id,name,status,schedule_spec,execution_spec", "limit": 200},
    )
    hollow_rules = [
        r for r in rules_resp.get("data", []) if str(r.get("name", "")).startswith(rule_prefix[:16])
    ]
    return {"campaigns": hollow_campaigns, "automated_rules": hollow_rules}


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Hollow Browser — Meta Advantage+ Campaigns & Automated Rules Automation CLI"
    )
    parser.add_argument(
        "--config",
        type=Path,
        default=DEFAULT_CONFIG_PATH,
        help="Path to advantage_plus_config.json",
    )
    parser.add_argument(
        "--env-file",
        type=Path,
        default=SCRIPT_DIR / ".env",
        help="Optional .env file with Meta Graph API credentials",
    )

    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("validate", help="Validate all 70+ media dimensions, copy limits, and rule specs")

    p_compile = sub.add_parser(
        "compile",
        help="Compile exact Meta Graph API v22.0 JSON bundle + Ads Manager bulk import CSV",
    )
    p_compile.add_argument("--sales-mode", choices=["cbo", "asc"], default="cbo")
    p_compile.add_argument("--cold-start-lpv", action="store_true")
    p_compile.add_argument("--activate", action="store_true")
    p_compile.add_argument("--conversion-metric", type=str, default=None)
    p_compile.add_argument("--disable-rules", action="store_true")

    p_deploy = sub.add_parser(
        "deploy",
        help="Upload creatives, create Advantage+ campaigns/adsets/ads, and sync Automated Rules",
    )
    p_deploy.add_argument("--sales-mode", choices=["cbo", "asc"], default="cbo")
    p_deploy.add_argument("--cold-start-lpv", action="store_true")
    p_deploy.add_argument("--activate", action="store_true")
    p_deploy.add_argument("--conversion-metric", type=str, default=None)
    p_deploy.add_argument("--dry-run", action="store_true", help="Compile bundle without API calls")

    p_rules = sub.add_parser(
        "sync-rules",
        help="Idempotently create or update the 7 built-in Meta Automated Rules in adrules_library",
    )
    p_rules.add_argument("--cold-start-lpv", action="store_true")
    p_rules.add_argument("--conversion-metric", type=str, default=None)
    p_rules.add_argument("--disable-rules", action="store_true")

    sub.add_parser("status", help="Inspect live Hollow Advantage+ insights and Automated Rules")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_arg_parser()
    args = parser.parse_args(argv)
    load_dotenv_file(args.env_file)
    config = json.loads(args.config.read_text(encoding="utf-8"))

    if args.command == "validate":
        summary = validate_config(config)
        print(
            json.dumps(
                {
                    "status": "ok",
                    "campaigns": summary["campaigns_count"],
                    "ads": summary["ads_count"],
                    "automated_rules": summary["rules_count"],
                    "verified_media_files": summary["unique_media_count"],
                },
                indent=2,
            )
        )
        return 0

    if args.command == "compile" or (args.command == "deploy" and args.dry_run):
        bundle = compile_bundle(
            config,
            sales_mode=args.sales_mode,
            cold_start_lpv=args.cold_start_lpv,
            activate=args.activate,
            conversion_metric=args.conversion_metric,
            disable_rules=getattr(args, "disable_rules", False),
        )
        bundle_path, csv_path = write_compiled_artifacts(bundle)
        print(
            json.dumps(
                {
                    "status": "compiled",
                    "mode": bundle["mode"],
                    "api_bundle": str(bundle_path),
                    "ads_manager_csv": str(csv_path),
                    "campaigns": len(bundle["campaigns"]),
                    "automated_rules": len(bundle["automated_rules"]),
                },
                indent=2,
            )
        )
        return 0

    if args.command == "deploy":
        state = deploy_live(
            config,
            sales_mode=args.sales_mode,
            cold_start_lpv=args.cold_start_lpv,
            activate=args.activate,
            conversion_metric=args.conversion_metric,
        )
        print(json.dumps({"status": "deployed", **state}, indent=2))
        return 0

    if args.command == "sync-rules":
        token, account_id = require_live_credentials()
        bundle = compile_bundle(
            config,
            cold_start_lpv=args.cold_start_lpv,
            conversion_metric=args.conversion_metric,
            disable_rules=args.disable_rules,
        )
        client = MetaGraphClient(token, account_id, graph_version=bundle["meta_graph_version"])
        synced = sync_automated_rules(client, bundle["automated_rules"])
        print(json.dumps({"status": "rules_synced", "rules": synced}, indent=2))
        return 0

    if args.command == "status":
        report = fetch_status(config)
        print(json.dumps(report, indent=2))
        return 0

    return 1


if __name__ == "__main__":
    sys.exit(main())
