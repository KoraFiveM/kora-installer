#!/usr/bin/env bash
# The installer reads recipe.yaml, server.cfg, permissions.cfg and kora.sql from KoraFiveM/txAdminRecipe at the
# commit named by RECIPE_REF in crates/kora-core/src/recipe/mod.rs. A copy of those four files is built in as an
# offline fallback (crates/kora-core/assets/recipe/). This script keeps the two in step.
#
#   scripts/update-recipe-snapshot.sh <ref>   resolve <ref> (branch, tag or commit) to a commit, write it into
#                                             RECIPE_REF and refresh the snapshot
#   scripts/update-recipe-snapshot.sh         refresh the snapshot from the current RECIPE_REF
#   scripts/update-recipe-snapshot.sh --check fail if the snapshot differs from the files at RECIPE_REF (CI)
#
# RECIPE_REPO_URL (default https://github.com/KoraFiveM/txAdminRecipe) and RECIPE_RAW_URL (default
# https://raw.githubusercontent.com/KoraFiveM/txAdminRecipe) can point at a fork for testing.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mod="$root/crates/kora-core/src/recipe/mod.rs"
snap="$root/crates/kora-core/assets/recipe"
repo="${RECIPE_REPO_URL:-https://github.com/KoraFiveM/txAdminRecipe}"
raw="${RECIPE_RAW_URL:-https://raw.githubusercontent.com/KoraFiveM/txAdminRecipe}"
files=(recipe.yaml server.cfg permissions.cfg kora.sql)

current_ref() { sed -n 's/^pub const RECIPE_REF: &str = "\([0-9a-f]\{40\}\)";$/\1/p' "$mod"; }

mode=update
ref=""
case "${1:-}" in
  --check) mode=check ;;
  "") ;;
  -*) echo "usage: $0 [--check | <ref>]" >&2; exit 2 ;;
  *) ref="$1" ;;
esac

if [ -n "$ref" ]; then
  if [[ "$ref" =~ ^[0-9a-f]{40}$ ]]; then
    sha="$ref"
  else
    sha="$(git ls-remote "$repo" "$ref" "refs/heads/$ref" "refs/tags/$ref^{}" "refs/tags/$ref" | awk 'NF { print $1 }' | tail -n1)"
    [[ "$sha" =~ ^[0-9a-f]{40}$ ]] || { echo "cannot resolve '$ref' in $repo" >&2; exit 1; }
  fi
else
  sha="$(current_ref)"
  [[ "$sha" =~ ^[0-9a-f]{40}$ ]] || { echo "RECIPE_REF in $mod is not a 40-character commit" >&2; exit 1; }
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
for f in "${files[@]}"; do
  curl -fsSL "$raw/$sha/$f" -o "$work/$f"
done

if [ "$mode" = check ]; then
  status=0
  for f in "${files[@]}"; do
    cmp -s "$work/$f" "$snap/$f" || { echo "snapshot differs from $sha: $f" >&2; status=1; }
  done
  [ "$(tr -d '[:space:]' <"$snap/REF")" = "$sha" ] || { echo "assets/recipe/REF is not $sha" >&2; status=1; }
  [ "$status" = 0 ] && echo "snapshot matches $sha"
  [ "$status" = 0 ] || echo "run scripts/update-recipe-snapshot.sh and commit the result" >&2
  exit "$status"
fi

mkdir -p "$snap"
for f in "${files[@]}"; do
  cp "$work/$f" "$snap/$f"
done
printf '%s\n' "$sha" >"$snap/REF"
sed -i "s|^pub const RECIPE_REF: &str = \"[0-9a-f]\{40\}\";\$|pub const RECIPE_REF: \&str = \"$sha\";|" "$mod"
echo "RECIPE_REF and the snapshot are now $sha"
