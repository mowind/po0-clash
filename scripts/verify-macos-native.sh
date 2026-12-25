#!/usr/bin/env bash
set -euo pipefail

fail() {
  echo "::error::$*" >&2
  exit 1
}

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <po0-clash-macos.zip|po0-clash.app> <version> <build>" >&2
  exit 2
fi
source_path=$1
version=$2
build_number=$3
if [[ -z "$version" || -z "$build_number" ]]; then
  echo "usage: $0 <po0-clash-macos.zip|po0-clash.app> <version> <build>" >&2
  exit 2
fi
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work=""
entitlements=""

cleanup() {
  if [[ -n "$entitlements" ]]; then rm -f "$entitlements"; fi
  if [[ -n "$work" ]]; then rm -rf "$work"; fi
}
trap cleanup EXIT

if [[ -d "$source_path" ]]; then
  app=$source_path
else
  [[ -f "$source_path" ]] || fail "package not found: $source_path"
  work=$(mktemp -d "${TMPDIR:-/tmp}/po0-macos-verify.XXXXXX")
  ditto -x -k "$source_path" "$work" || fail "cannot extract package: $source_path"
  app=""
  found=0
  while IFS= read -r candidate; do
    app=$candidate
    found=$((found + 1))
  done < <(find "$work" -maxdepth 1 -type d -name '*.app' -print)
  [[ "$found" -eq 1 ]] || fail "expected exactly one .app in $source_path, found $found"
fi

[[ "$(basename "$app")" == "po0-clash.app" ]] || fail "unexpected app bundle: $app"
for directory in "$app" "$app/Contents" "$app/Contents/MacOS" "$app/Contents/Resources" \
  "$app/Contents/Resources/web" "$app/Contents/Resources/licenses" \
  "$app/Contents/Resources/licenses/mihomo/tsubasa"; do
  [[ -d "$directory" && ! -L "$directory" ]] || fail "missing or linked directory: $directory"
done

plist="$app/Contents/Info.plist"
[[ -f "$plist" && ! -L "$plist" ]] || fail "missing Info.plist: $plist"
plist_value() {
  local value
  value=$(plutil -extract "$1" raw "$plist" 2>/dev/null) || {
    echo "::error::cannot read $1 from $plist" >&2
    return 1
  }
  printf '%s\n' "$value"
}
bundle_id=$(plist_value CFBundleIdentifier)
executable=$(plist_value CFBundleExecutable)
plist_version=$(plist_value CFBundleShortVersionString)
plist_build=$(plist_value CFBundleVersion)
[[ "$bundle_id" == "io.github.yuuukicreation.po0clash" ]] || fail "unexpected CFBundleIdentifier: $bundle_id"
[[ "$executable" == "po0-clash" ]] || fail "unexpected CFBundleExecutable: $executable"
[[ "$plist_version" == "$version" ]] || fail "CFBundleShortVersionString is $plist_version, expected $version"
[[ "$plist_build" == "$build_number" ]] || fail "CFBundleVersion is $plist_build, expected $build_number"

index="$app/Contents/Resources/web/index.html"
[[ -f "$index" && ! -L "$index" && -s "$index" ]] || fail "missing web entry: $index"

for legal in LICENSE NOTICE THIRD_PARTY_NOTICES.md mihomo/tsubasa/LICENSE mihomo/tsubasa/NOTICE; do
  source_file="$root/$legal"
  packaged="$app/Contents/Resources/licenses/$legal"
  [[ -f "$source_file" && -s "$source_file" ]] || fail "missing repository legal file: $legal"
  [[ -f "$packaged" && ! -L "$packaged" && -s "$packaged" ]] || fail "missing package legal file: $legal"
  cmp -s "$packaged" "$source_file" || fail "package legal file differs from repository: $legal"
done

for binary in "$app/Contents/MacOS/po0-clash" "$app/Contents/MacOS/mihomo"; do
  [[ -f "$binary" && ! -L "$binary" && -x "$binary" && ! -u "$binary" && ! -g "$binary" ]] || fail "missing or unsafe binary permissions: $binary"
  architectures=$(lipo -archs "$binary" 2>/dev/null) || fail "cannot read architectures: $binary"
  normalized=$(printf '%s\n' "$architectures" | tr -s '[:space:]' '\n' | sed '/^$/d' | LC_ALL=C sort | tr '\n' ' ')
  normalized=${normalized% }
  [[ "$normalized" == "arm64 x86_64" ]] || fail "expected arm64 and x86_64 in $binary, got: $architectures"
  codesign --verify --strict -vv "$binary" || fail "codesign verification failed: $binary"
done
codesign --verify --deep --strict -vv "$app" || fail "codesign verification failed: $app"

check_entitlements() {
  local target=$1 arch=$2
  local json compact
  entitlements=$(mktemp "${TMPDIR:-/tmp}/po0-entitlements.XXXXXX")
  codesign -d --entitlements - --xml --arch "$arch" "$target" > "$entitlements" 2>/dev/null || fail "cannot read entitlements for $arch: $target"
  if [[ -s "$entitlements" ]]; then
    json=$(plutil -convert json -o - "$entitlements" 2>/dev/null) || fail "cannot parse entitlements for $arch: $target"
    compact=$(printf '%s' "$json" | tr -d '[:space:]')
    [[ "$compact" == "{}" ]] || fail "unexpected entitlements in $target ($arch): $json"
  fi
  rm -f "$entitlements"
  entitlements=""
}
# Native app is intentionally not sandboxed and bundle.sh signs without an entitlements file.
# Displaying entitlements defaults to the host architecture, so check every signed slice.
for target in "$app" "$app/Contents/MacOS/po0-clash" "$app/Contents/MacOS/mihomo"; do
  for arch in arm64 x86_64; do
    check_entitlements "$target" "$arch"
  done
done
