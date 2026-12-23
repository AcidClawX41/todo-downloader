#!/usr/bin/env bash
# Writes $2 in the Apple Silicon row of the download table of release $1.
# The rest of the notes, written by hand, is left as it is.
set -euo pipefail
old=$(mktemp) new=$(mktemp)
gh release view "$1" --json body --jq .body > "$old"
sed -E "s~^\|([^|]*Apple Silicon[^|]*)\|[^|]*\|~|\1| $2 |~" "$old" > "$new"
cmp -s "$old" "$new" || gh release edit "$1" --notes-file "$new"
