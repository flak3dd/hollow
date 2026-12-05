#!/usr/bin/env bash
#
# Builds, Developer-ID signs, notarizes, staples, and packages Hollow.app into
# a distributable Hollow-macOS.dmg and Hollow-macOS.zip.
#
# Required environment variables:
#   HOLLOW_CODESIGN_IDENTITY   e.g. "Developer ID Application: Your Name (TEAMID)"
#   One notary credential set:
#     APPLE_API_KEY_PATH + APPLE_API_KEY_ID + APPLE_API_ISSUER
#       (App Store Connect API key; the .p8 path is not printed), OR
#     APPLE_NOTARY_PROFILE (Keychain notarytool profile), OR
#     APPLE_ID + APPLE_TEAM_ID + APPLE_APP_SPECIFIC_PASSWORD
#
# Usage:
#   ./apps/HollowApp/Scripts/notarize.sh

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
APP_DIR="$ROOT/apps/HollowApp"
APP_BUNDLE="$APP_DIR/build/Hollow.app"
DIST_DIR="$APP_DIR/build/dist"
ZIP_PATH="$DIST_DIR/Hollow-macOS.zip"
DMG_PATH="$DIST_DIR/Hollow-macOS.dmg"

if [[ -z "${HOLLOW_CODESIGN_IDENTITY:-}" || "${HOLLOW_CODESIGN_IDENTITY}" == "-" ]]; then
	echo "error: HOLLOW_CODESIGN_IDENTITY must be set to a 'Developer ID Application: ...' certificate." >&2
	echo "  Example:" >&2
	echo "    HOLLOW_CODESIGN_IDENTITY='Developer ID Application: Acme Corp (ABCDE12345)' \\" >&2
	echo "    APPLE_NOTARY_PROFILE='hollow-notary' ./apps/HollowApp/Scripts/notarize.sh" >&2
	exit 1
fi

if [[ -n "${APPLE_API_KEY_PATH:-}" || -n "${APPLE_API_KEY_ID:-}" || -n "${APPLE_API_ISSUER:-}" ]]; then
	if [[ -z "${APPLE_API_KEY_PATH:-}" || -z "${APPLE_API_KEY_ID:-}" || -z "${APPLE_API_ISSUER:-}" ]]; then
		echo "error: APPLE_API_KEY_PATH, APPLE_API_KEY_ID, and APPLE_API_ISSUER must be set together." >&2
		exit 1
	fi
	if [[ ! -f "$APPLE_API_KEY_PATH" ]]; then
		echo "error: APPLE_API_KEY_PATH is not a file." >&2
		exit 1
	fi
elif [[ -z "${APPLE_NOTARY_PROFILE:-}" ]]; then
	if [[ -z "${APPLE_ID:-}" || -z "${APPLE_TEAM_ID:-}" || -z "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]]; then
		echo "error: provide APPLE_API_KEY_PATH + APPLE_API_KEY_ID + APPLE_API_ISSUER, or APPLE_NOTARY_PROFILE, or APPLE_ID + APPLE_TEAM_ID + APPLE_APP_SPECIFIC_PASSWORD." >&2
		exit 1
	fi
fi

notary_submit() {
	local artifact="$1"
	if [[ -n "${APPLE_API_KEY_PATH:-}" ]]; then
		xcrun notarytool submit "$artifact" \
			--key "$APPLE_API_KEY_PATH" \
			--key-id "$APPLE_API_KEY_ID" \
			--issuer "$APPLE_API_ISSUER" \
			--wait
	elif [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
		xcrun notarytool submit "$artifact" --keychain-profile "$APPLE_NOTARY_PROFILE" --wait
	else
		xcrun notarytool submit "$artifact" \
			--apple-id "$APPLE_ID" \
			--team-id "$APPLE_TEAM_ID" \
			--password "$APPLE_APP_SPECIFIC_PASSWORD" \
			--wait
	fi
}

echo "==> Building hardened-runtime signed Hollow.app"
HOLLOW_CODESIGN_IDENTITY="$HOLLOW_CODESIGN_IDENTITY" "$APP_DIR/Scripts/bundle.sh" release

mkdir -p "$DIST_DIR"
rm -f "$ZIP_PATH" "$DMG_PATH"

echo "==> Creating notarization archive $ZIP_PATH"
ditto -c -k --keepParent "$APP_BUNDLE" "$ZIP_PATH"

echo "==> Submitting to Apple Notary Service"
notary_submit "$ZIP_PATH"

echo "==> Stapling notarization ticket to $APP_BUNDLE"
xcrun stapler staple "$APP_BUNDLE"
xcrun stapler validate "$APP_BUNDLE"

echo "==> Re-packing stapled $ZIP_PATH and $DMG_PATH"
rm -f "$ZIP_PATH"
ditto -c -k --keepParent "$APP_BUNDLE" "$ZIP_PATH"

STAGE_DMG="$(mktemp -d -t hollow-dmg)"
trap 'rm -rf "$STAGE_DMG"' EXIT
cp -R "$APP_BUNDLE" "$STAGE_DMG/Hollow.app"
ln -s /Applications "$STAGE_DMG/Applications"
hdiutil create -volname "Hollow" -srcfolder "$STAGE_DMG" -ov -format UDZO "$DMG_PATH"
codesign --force --sign "$HOLLOW_CODESIGN_IDENTITY" --timestamp "$DMG_PATH"
echo "==> Submitting $DMG_PATH to Apple Notary Service"
notary_submit "$DMG_PATH"
echo "==> Stapling notarization ticket to $DMG_PATH"
xcrun stapler staple "$DMG_PATH"
xcrun stapler validate "$DMG_PATH"

echo "==> Gatekeeper assessment"
spctl --assess --type execute --verbose=4 "$APP_BUNDLE"
spctl --assess --type open --verbose=4 "$DMG_PATH" || true

echo
echo "Notarized artefacts ready:"
echo "  ZIP: $ZIP_PATH"
echo "  DMG: $DMG_PATH"
