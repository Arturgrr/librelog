#!/usr/bin/env bash
# Deletes the Actions caches of main that a newer one replaced. GitHub keeps
# 10 GB per repository and evicts whatever was used longest ago, which is
# usually the macOS cache that takes longest to rebuild. Keys end in a hash or
# a commit; caches that differ only in that ending replace each other.
#
# Needs GH_TOKEN with actions: write, and GITHUB_REPOSITORY.

. "$(dirname "$0")/bash-guard.sh"

set -euo pipefail

caches="$(gh api --paginate \
  "repos/$GITHUB_REPOSITORY/actions/caches?ref=refs/heads/main&per_page=100" \
  --jq '.actions_caches[] | [.id, .created_at, .size_in_bytes, .key] | @tsv')"

declare -A kept
total=0
while IFS=$'\t' read -r id _ size key; do
  [[ -n "$id" ]] || continue
  group="${key%-*}"
  if [[ -z "${kept[$group]:-}" ]]; then
    kept[$group]=1
    total=$((total + size))
    echo "keep   $((size / 1000000)) MB $key"
  else
    echo "delete $((size / 1000000)) MB $key"
    # Another run may have deleted it first.
    gh api -X DELETE "repos/$GITHUB_REPOSITORY/actions/caches/$id" >/dev/null || true
  fi
done < <(sort -t $'\t' -k2,2r <<<"$caches")
echo "$((total / 1000000)) MB of 10000 MB in use on main."
