#!/usr/bin/env bash
# Writes $3 in the macOS row of $2 (Intel, Apple Silicon) of the download table
# of release $1. The rest of the notes, written by hand, is left as it is.
set -euo pipefail
old=$(mktemp) new=$(mktemp)
gh release view "$1" --json body --jq .body > "$old"
sed -E "s~^\|([^|]*macOS[^|]*$2[^|]*)\|[^|]*\|~|\1| $3 |~" "$old" > "$new"
cmp -s "$old" "$new" || gh release edit "$1" --notes-file "$new"
