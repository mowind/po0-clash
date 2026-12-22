#!/usr/bin/env bash
# Apply local mihomo patches. A tree that already contains a prefix of the patch stack only applies the rest.
set -euo pipefail

src=${1:?mihomo source}
here=$(cd "$(dirname "$0")" && pwd)
shopt -s nullglob
patches=("$here"/*.patch)

start=0
for ((i = ${#patches[@]} - 1; i >= 0; i--)); do
  if git -C "$src" apply --check --reverse "${patches[$i]}" >/dev/null 2>&1; then
    start=$((i + 1))
    break
  fi
done

for ((i = start; i < ${#patches[@]}; i++)); do
  patch=${patches[$i]}
  if git -C "$src" apply --check "$patch" >/dev/null 2>&1; then
    git -C "$src" apply "$patch"
  else
    echo "cannot apply $(basename "$patch") onto $src" >&2
    exit 1
  fi
done
