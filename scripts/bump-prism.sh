#!/usr/bin/env bash
# Move k0an to another Prism release.
#
#   scripts/bump-prism.sh <tag>             pin <tag> (e.g. v2026.12.23093020)
#   scripts/bump-prism.sh <tag> --dry-run   report only, change nothing
#   scripts/bump-prism.sh --latest [...]    the newest release tag
#
# It checks that the release's image exists and that its extension interface
# (extensions/wit/extension.wit) has the same major version as the one k0an's
# extensions are built against, then rewrites every pin: versions.env, the
# Dockerfile default, and the prism-extension git revision of the extensions
# and the scripted test model (with their Cargo.lock). It lists what changed
# upstream in the places k0an depends on, to read before running the checks.
#
# Needs gh (or curl for the public API), jq and crane.
set -euo pipefail
cd "$(dirname "$0")/.."

REPO=mirantis/prism
dry=0 tag=""
for a in "$@"; do
  case "$a" in
    --dry-run) dry=1 ;;
    --latest) tag=latest ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    *) tag=$a ;;
  esac
done
[ -n "$tag" ] || { sed -n '2,15p' "$0"; exit 2; }

gh_api() {
  if command -v gh >/dev/null 2>&1; then gh api "$1"
  else curl -fsSL -H 'Accept: application/vnd.github+json' "https://api.github.com/$1"; fi
}
wit_version() { # $1 commit
  gh_api "repos/$REPO/contents/extensions/wit/extension.wit?ref=$1" | jq -r .content | base64 -d |
    sed -n 's/^package prism:extension@\([0-9.]*\);.*/\1/p'
}

# shellcheck disable=SC1091
. ./versions.env
old_tag=$PRISM_VERSION
old_sha=$(sed -n 's/.*prism-extension = { git = "[^"]*", rev = "\([0-9a-f]*\)".*/\1/p' extensions/Cargo.toml)
[ -n "$old_sha" ] || { echo "no prism-extension rev in extensions/Cargo.toml" >&2; exit 1; }

if [ "$tag" = latest ]; then
  tag=$(gh_api "repos/$REPO/tags?per_page=100" | jq -r '[.[].name | select(test("^v[0-9]{4}\\.[0-9]{2}\\.[0-9]+$"))] | sort | last')
fi
ref=$(gh_api "repos/$REPO/git/ref/tags/$tag") || { echo "no tag $tag in $REPO" >&2; exit 1; }
sha=$(jq -r .object.sha <<<"$ref")
if [ "$(jq -r .object.type <<<"$ref")" = tag ]; then
  sha=$(gh_api "repos/$REPO/git/tags/$sha" | jq -r .object.sha)
fi

echo "Prism $old_tag (${old_sha:0:7}) -> $tag (${sha:0:7})"
if [ "$sha" = "$old_sha" ]; then
  echo "already pinned"
  exit 0
fi

digest=$(crane digest "$PRISM_IMAGE:$tag" 2>/dev/null) || { echo "image $PRISM_IMAGE:$tag not found" >&2; exit 1; }
echo "image  $PRISM_IMAGE:$tag@$digest"
service=$(crane config "$PRISM_IMAGE:$tag" | jq -r '.config.Env[] | select(startswith("SERVICE_VERSION=")) | sub("SERVICE_VERSION="; "")')
[ "$service" = "$tag" ] || echo "warning: the image says SERVICE_VERSION=$service"

old_wit=$(wit_version "$old_sha")
new_wit=$(wit_version "$sha")
echo "extension interface $old_wit -> $new_wit"
if [ "${old_wit%%.*}" != "${new_wit%%.*}" ]; then
  echo "the extension interface changed major version: k0an-guard, k0an-fleet and the scripted model need porting first" >&2
  exit 1
fi

echo
echo "Changed upstream in what k0an depends on (read before the checks):"
gh_api "repos/$REPO/compare/$old_sha...$sha" | jq -r '
  .files[]?.filename
  | select(test("^(extensions/wit/|extensions/prism-extension/|docs/(extensions|plugins|webhooks|heartbeat|scheduled-tasks|agent-platform|configuration|risk-gate)|charts/prism/|start\\.sh|Dockerfile)"))
  | "  " + .' | sort -u
echo

if [ "$dry" = 1 ]; then
  echo "dry run: nothing changed"
  exit 0
fi

sed -i.bak -e "s/^PRISM_VERSION=.*/PRISM_VERSION=$tag/" -e "s/^PRISM_COMMIT=.*/PRISM_COMMIT=${sha:0:7}/" versions.env
sed -i.bak "s/^ARG PRISM_VERSION=v.*/ARG PRISM_VERSION=$tag/" image/Dockerfile
for f in extensions/Cargo.toml lab/scripted-llm/Cargo.toml; do
  sed -i.bak "s/rev = \"$old_sha\"/rev = \"$sha\"/" "$f"
done
rm -f versions.env.bak image/Dockerfile.bak extensions/Cargo.toml.bak lab/scripted-llm/Cargo.toml.bak
(cd extensions && cargo update -q -p prism-extension)
(cd lab/scripted-llm && cargo update -q -p prism-extension)

echo "pinned $tag. Next:"
echo "  (cd extensions && cargo test && cargo build --release --target wasm32-wasip2)"
echo "  make image TAG=bump && make test TAG=bump && make e2e TAG=bump && make soak TAG=bump"
echo "  and the live evals with a model credential (node evals/run.ts --min 0.9)"
