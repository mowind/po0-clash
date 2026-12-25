#!/usr/bin/env bash
set -euo pipefail

root="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
cd "$root"

fail() { echo "::error::$*" >&2; exit 1; }

mapfile -d '' -t shell_files < <(find . \( -name .git -o -name node_modules -o -name target -o -name .build -o -name .venv -o -name .dart_tool -o -path ./mihomo/upstream \) -prune -o -type f \( -name '*.sh' -o -name '*.bash' \) -print0)
(( ${#shell_files[@]} > 0 )) || fail "no shell scripts found"
for file in "${shell_files[@]}"; do
  bash -n "$file" || fail "shell syntax: $file"
done

pycache=$(mktemp -d)
trap 'rm -rf "$pycache"' EXIT
mapfile -d '' -t py_files < <(find . \( -name .git -o -name node_modules -o -name target -o -name .build -o -name .venv -o -name .dart_tool -o -path ./mihomo/upstream \) -prune -o -type f -name '*.py' -print0)
(( ${#py_files[@]} > 0 )) || fail "no Python scripts found"
PYTHONPYCACHEPREFIX="$pycache" python3 -m py_compile "${py_files[@]}" || fail "Python compile failed"

for file in LICENSE NOTICE THIRD_PARTY_NOTICES.md mihomo/tsubasa/LICENSE mihomo/tsubasa/NOTICE crates/core/licenses.tsv; do
  [[ -s "$file" ]] || fail "required legal file is missing or empty: $file"
done
grep -q 'GNU GENERAL PUBLIC LICENSE' LICENSE || fail "LICENSE is not the GPL text"
grep -q 'PolyForm Noncommercial License 1.0.0' mihomo/tsubasa/LICENSE || fail "tsubasa license text missing"
notice=$(head -n 1 mihomo/tsubasa/NOTICE)
[[ "$notice" == 'Required Notice: Copyright 2026 AFK-in-RL (https://github.com/AFK-in-RL)' ]] || fail "tsubasa NOTICE does not start with the Required Notice"
[[ "$(head -n 1 NOTICE)" == "$notice" ]] || fail "root NOTICE does not start with the tsubasa Required Notice"
grep -qF "$notice" THIRD_PARTY_NOTICES.md || fail "THIRD_PARTY_NOTICES.md does not carry the Required Notice"

forbidden='Loyal''soldier/geoip'
if grep -RIlF --exclude-dir=.git --exclude-dir=node_modules --exclude=check_repo_hygiene.sh -- "$forbidden" .; then
  fail "forbidden geoip dataset reference found"
fi
