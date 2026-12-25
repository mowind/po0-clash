#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
verifier="$root/scripts/verify-macos-native.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
bin="$tmp/bin"
mkdir -p "$bin"

cat > "$bin/plutil" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
python3 - "$@" <<'PY'
import json, plistlib, sys
args = sys.argv[1:]
if len(args) == 4 and args[0] == "-extract" and args[2] == "raw":
    with open(args[3], "rb") as f:
        value = plistlib.load(f)[args[1]]
    print(value)
elif len(args) == 5 and args[:2] == ["-convert", "json"] and args[2] == "-o" and args[3] == "-":
    with open(args[4], "rb") as f:
        print(json.dumps(plistlib.load(f), separators=(",", ":")))
else:
    sys.exit(f"fake plutil: unsupported arguments: {args!r}")
PY
EOF

cat > "$bin/lipo" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "${FAKE_ARCHS:-arm64 x86_64}"
EOF

cat > "$bin/codesign" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "--verify" ]]; then
  exit "${FAKE_CODESIGN_VERIFY_RC:-0}"
fi
if [[ "${1:-}" == "-d" && "${2:-}" == "--entitlements" ]]; then
  arch=""
  target=""
  shift 2
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --arch|--architecture|-a)
        [[ $# -ge 2 ]] || { echo "fake codesign: missing architecture" >&2; exit 2; }
        arch=$2
        shift 2
        ;;
      *)
        target=$1
        shift
        ;;
    esac
  done
  [[ -n "$arch" ]] || { echo "fake codesign: entitlements query requires an architecture" >&2; exit 2; }
  [[ -n "$target" ]] || { echo "fake codesign: missing target" >&2; exit 2; }
  if [[ -n "${FAKE_CODESIGN_QUERIES:-}" ]]; then
    printf '%s %s\n' "$target" "$arch" >> "$FAKE_CODESIGN_QUERIES"
  fi
  case "$arch" in
    arm64) file=${FAKE_ENTITLEMENTS_ARM64_FILE:-} ;;
    x86_64) file=${FAKE_ENTITLEMENTS_X86_64_FILE:-} ;;
    *) echo "fake codesign: unknown architecture: $arch" >&2; exit 2 ;;
  esac
  if [[ -n "$file" ]]; then
    cat "$file"
  fi
  exit 0
fi
echo "fake codesign: unexpected arguments: $*" >&2
exit 2
EOF

cat > "$bin/ditto" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
[[ "${1:-}" == "-x" && "${2:-}" == "-k" ]] || { echo "fake ditto: unsupported arguments: $*" >&2; exit 2; }
python3 - "${3:?archive}" "${4:?destination}" <<'PY'
import os, sys, zipfile
archive, destination = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(archive) as zf:
    for info in zf.infolist():
        path = zf.extract(info, destination)
        mode = (info.external_attr >> 16) & 0o777
        if mode and not info.is_dir():
            os.chmod(path, mode)
PY
EOF

chmod +x "$bin/plutil" "$bin/lipo" "$bin/codesign" "$bin/ditto"

version=8.9.10-tsu
build=2026122401
fixture="$tmp/fixture"
app="$fixture/po0-clash.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/web"
python3 - "$app/Contents/Info.plist" "$version" "$build" <<'PY'
import plistlib, sys
with open(sys.argv[1], "wb") as f:
    plistlib.dump(
        {
            "CFBundleIdentifier": "io.github.yuuukicreation.po0clash",
            "CFBundleExecutable": "po0-clash",
            "CFBundleShortVersionString": sys.argv[2],
            "CFBundleVersion": sys.argv[3],
        },
        f,
    )
PY
printf 'main\n' > "$app/Contents/MacOS/po0-clash"
printf 'engine\n' > "$app/Contents/MacOS/mihomo"
chmod 755 "$app/Contents/MacOS/po0-clash" "$app/Contents/MacOS/mihomo"
printf '<html></html>\n' > "$app/Contents/Resources/web/index.html"
for legal in LICENSE NOTICE THIRD_PARTY_NOTICES.md mihomo/tsubasa/LICENSE mihomo/tsubasa/NOTICE; do
  mkdir -p "$(dirname "$app/Contents/Resources/licenses/$legal")"
  cp "$root/$legal" "$app/Contents/Resources/licenses/$legal"
done
(cd "$fixture" && python3 -m zipfile -c "$tmp/po0-clash-macos.zip" po0-clash.app)

run_ok() {
  PATH="$bin:$PATH" "$@"
}

expect_fail() {
  local label=$1 expected=$2
  shift 2
  if PATH="$bin:$PATH" "$@" >"$tmp/output" 2>&1; then
    echo "verify_macos_native_test: $label was accepted" >&2
    cat "$tmp/output" >&2
    exit 1
  fi
  if ! grep -F -q -e "$expected" "$tmp/output"; then
    echo "verify_macos_native_test: $label failed for the wrong reason" >&2
    cat "$tmp/output" >&2
    exit 1
  fi
}

run_ok bash "$verifier" "$app" "$version" "$build"
run_ok bash "$verifier" "$tmp/po0-clash-macos.zip" "$version" "$build"

empty_entitlements="$tmp/empty-entitlements.plist"
python3 - "$empty_entitlements" <<'PY'
import plistlib, sys
with open(sys.argv[1], "wb") as f:
    plistlib.dump({}, f)
PY
queries="$tmp/entitlement-queries.log"
run_ok env FAKE_CODESIGN_QUERIES="$queries" \
  FAKE_ENTITLEMENTS_ARM64_FILE="$empty_entitlements" \
  FAKE_ENTITLEMENTS_X86_64_FILE="$empty_entitlements" \
  bash "$verifier" "$app" "$version" "$build"
for target in "$app" "$app/Contents/MacOS/po0-clash" "$app/Contents/MacOS/mihomo"; do
  for arch in arm64 x86_64; do
    if ! grep -Fxq -- "$target $arch" "$queries"; then
      echo "verify_macos_native_test: entitlements were not checked for $target $arch" >&2
      exit 1
    fi
  done
done
if [[ "$(wc -l < "$queries" | tr -d '[:space:]')" -ne 6 ]]; then
  echo "verify_macos_native_test: expected 6 per-architecture entitlement checks" >&2
  cat "$queries" >&2
  exit 1
fi

expect_fail version-mismatch "CFBundleShortVersionString is $version, expected 8.9.10" bash "$verifier" "$app" "8.9.10" "$build"

copy_case() {
  local name=$1
  mkdir -p "$tmp/$name"
  cp -a "$app" "$tmp/$name/"
  printf '%s\n' "$tmp/$name/po0-clash.app"
}

bad=$(copy_case missing-legal)
rm "$bad/Contents/Resources/licenses/NOTICE"
expect_fail missing-legal-file "missing package legal file: NOTICE" bash "$verifier" "$bad" "$version" "$build"

bad=$(copy_case missing-web)
rm "$bad/Contents/Resources/web/index.html"
expect_fail missing-web-entry "missing web entry: " bash "$verifier" "$bad" "$version" "$build"

bad=$(copy_case non-executable)
chmod 644 "$bad/Contents/MacOS/po0-clash"
expect_fail non-executable-main "missing or unsafe binary permissions: " bash "$verifier" "$bad" "$version" "$build"

bad=$(copy_case setuid)
chmod u+s "$bad/Contents/MacOS/mihomo"
expect_fail setuid-binary "missing or unsafe binary permissions: " bash "$verifier" "$bad" "$version" "$build"

expect_fail single-architecture "expected arm64 and x86_64 in " env FAKE_ARCHS=arm64 bash "$verifier" "$app" "$version" "$build"
expect_fail codesign-failure "codesign verification failed: " env FAKE_CODESIGN_VERIFY_RC=1 bash "$verifier" "$app" "$version" "$build"

nonempty_entitlements="$tmp/nonempty-entitlements.plist"
python3 - "$nonempty_entitlements" <<'PY'
import plistlib, sys
with open(sys.argv[1], "wb") as f:
    plistlib.dump({"com.apple.security.app-sandbox": True}, f)
PY
expect_fail unexpected-entitlements "unexpected entitlements in " env \
  FAKE_ENTITLEMENTS_ARM64_FILE="$nonempty_entitlements" \
  FAKE_ENTITLEMENTS_X86_64_FILE="$nonempty_entitlements" \
  bash "$verifier" "$app" "$version" "$build"
expect_fail arm64-only-entitlements "unexpected entitlements in $app (arm64)" env \
  FAKE_ENTITLEMENTS_ARM64_FILE="$nonempty_entitlements" \
  bash "$verifier" "$app" "$version" "$build"
expect_fail x86_64-only-entitlements "unexpected entitlements in $app (x86_64)" env \
  FAKE_ENTITLEMENTS_X86_64_FILE="$nonempty_entitlements" \
  bash "$verifier" "$app" "$version" "$build"

echo "verify_macos_native_test: 13 cases passed"
