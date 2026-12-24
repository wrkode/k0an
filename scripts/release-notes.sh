#!/usr/bin/env bash
# Print the CHANGELOG.md section of a release, for the GitHub release notes:
#   scripts/release-notes.sh v0.1.0
# Fails when CHANGELOG.md has no "## v0.1.0" section, so a release cannot be
# tagged without notes.
set -euo pipefail
cd "$(dirname "$0")/.."
tag=${1:?usage: release-notes.sh <tag>}
notes=$(awk -v t="$tag" '
  /^## / { if (on) exit; on = ($2 == t) ; next }
  on { print }' CHANGELOG.md)
if [ -z "$(tr -d '[:space:]' <<<"$notes")" ]; then
  echo "CHANGELOG.md has no section \"## $tag\"" >&2
  exit 1
fi
printf '%s\n' "$notes" | sed -e '/./,$!d'
