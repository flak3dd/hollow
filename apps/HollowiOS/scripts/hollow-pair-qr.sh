#!/usr/bin/env bash
# Shows a pairing QR code for Hollow for iPhone in the Mac's Terminal.
#
# The iPhone scans it to connect to this Hollow server and to use the same
# proxies as the Mac browser. Hollow never sends proxy passwords to the phone,
# so each proxy the phone should use is passed here, with its sign-in.
#
# Usage:
#   ./hollow-pair-qr.sh --server https://your-tunnel.trycloudflare.com \
#       --token-file "<Hollow data folder>/api.token" \
#       --proxy 'http://user:pass@gate.provider.com:8000' \
#       --proxy 'socks5://user:pass@de.provider.com:1080'
#
# A proxy matches a server proxy by host and port; profiles using it then open
# on the iPhone through the same proxy. --proxy also takes host:port:user:pass.
#
# Needs qrencode (brew install qrencode). The QR holds your API token and proxy
# passwords: show it only to your own phone, and clear the Terminal afterwards.
set -euo pipefail

server=""
token=""
proxies=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    --server) server="$2"; shift 2 ;;
    --token) token="$2"; shift 2 ;;
    --token-file) token="$(tr -d '[:space:]' < "$2")"; shift 2 ;;
    --proxy) proxies+=("$2"); shift 2 ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 1 ;;
  esac
done

if [[ -z "$server" && ${#proxies[@]} -eq 0 ]]; then
  echo "Give --server (and --token or --token-file), --proxy, or both. See --help." >&2
  exit 1
fi
if ! command -v qrencode >/dev/null 2>&1; then
  echo "qrencode is missing. Install it with: brew install qrencode" >&2
  exit 1
fi

enc() { python3 -c 'import sys, urllib.parse; print(urllib.parse.quote(sys.argv[1], safe=""))' "$1"; }

link="hollow://pair?v=1"
[[ -n "$server" ]] && link+="&server=$(enc "$server")"
[[ -n "$token" ]] && link+="&token=$(enc "$token")"
for p in "${proxies[@]}"; do link+="&proxy=$(enc "$p")"; done

qrencode -t ANSIUTF8 -m 2 "$link"
echo
echo "Scan this in Hollow for iPhone: Scan pairing code from your Mac."
