#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

cp -a "$root/tool" "$root/scripts" "$tmp/"
mkdir -p "$tmp/crates/core" "$tmp/mihomo/tsubasa"
cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.md" "$tmp/"
cp "$root/crates/core/licenses.tsv" "$tmp/crates/core/"
cp "$root/mihomo/tsubasa/LICENSE" "$root/mihomo/tsubasa/NOTICE" "$tmp/mihomo/tsubasa/"

bash "$root/tool/check_repo_hygiene.sh" "$tmp"

rm "$tmp/NOTICE"
if bash "$root/tool/check_repo_hygiene.sh" "$tmp" >/dev/null 2>&1; then
  echo "missing NOTICE was accepted" >&2
  exit 1
fi
cp "$root/NOTICE" "$tmp/NOTICE"

printf '%s\n' "Loyal""soldier/geoip" > "$tmp/leak.txt"
if bash "$root/tool/check_repo_hygiene.sh" "$tmp" >/dev/null 2>&1; then
  echo "forbidden geoip reference was accepted" >&2
  exit 1
fi
rm "$tmp/leak.txt"

printf 'if then\n' > "$tmp/scripts/bad-syntax.sh"
if bash "$root/tool/check_repo_hygiene.sh" "$tmp" >/dev/null 2>&1; then
  echo "invalid shell syntax was accepted" >&2
  exit 1
fi
rm "$tmp/scripts/bad-syntax.sh"

mkdir -p "$tmp/apps/macos/scripts"
printf 'if then\n' > "$tmp/apps/macos/scripts/bad-syntax.sh"
if bash "$root/tool/check_repo_hygiene.sh" "$tmp" >/dev/null 2>&1; then
  echo "invalid nested shell syntax was accepted" >&2
  exit 1
fi
rm "$tmp/apps/macos/scripts/bad-syntax.sh"

mkdir -p "$tmp/docs/design/native-ui/demo/tools"
printf 'def broken(:\n' > "$tmp/docs/design/native-ui/demo/tools/bad.py"
if bash "$root/tool/check_repo_hygiene.sh" "$tmp" >/dev/null 2>&1; then
  echo "invalid nested Python was accepted" >&2
  exit 1
fi

echo "check_repo_hygiene_test: 6 cases passed"
