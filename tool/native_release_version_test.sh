#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
workflow="$root/.github/workflows/native-release.yaml"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

extract_step_run() {
  local step=$1
  python3 - "$workflow" "$step" <<'PY'
import sys
lines = open(sys.argv[1]).read().splitlines()
target = sys.argv[2]
start = next((i for i, line in enumerate(lines) if line.strip() == target), None)
if start is None:
    sys.exit(f"{target} step not found")
run_index = None
for i in range(start + 1, len(lines)):
    if lines[i].strip() == "run: |":
        run_index = i
        break
    if lines[i].strip().startswith("- "):
        break
if run_index is None:
    sys.exit(f"{target} run block not found")
run_indent = len(lines[run_index]) - len(lines[run_index].lstrip())
body = []
body_indent = None
for line in lines[run_index + 1:]:
    if not line.strip():
        body.append("")
        continue
    indent = len(line) - len(line.lstrip())
    if indent <= run_indent:
        break
    if body_indent is None:
        body_indent = indent
    body.append(line[body_indent:])
print(*body, sep=chr(10))
PY
}

extract_step_run "- id: version" > "$tmp/version.sh"

repo="$tmp/repo"
mkdir -p "$repo/apps/android/app"
git -C "$repo" init -q
git -C "$repo" config user.email test@example.com
git -C "$repo" config user.name Test
cat > "$repo/apps/android/app/build.gradle.kts" <<'EOF'
android {
    defaultConfig {
        versionName = "8.9.10-tsu"
    }
}
val baseVersionCode = 2026122401
EOF
git -C "$repo" add apps/android/app/build.gradle.kts
git -C "$repo" commit -qm first
commit1=$(git -C "$repo" rev-parse HEAD)
git -C "$repo" tag native-v8.9.10-tsu

fail() {
  echo "native_release_version_test: $*" >&2
  exit 1
}

run() {
  local label=$1 expected_rc=$2 expected_error=${3:-}
  local log="$tmp/$label.log"
  set +e
  (cd "$repo" && GITHUB_EVENT_NAME="$EVENT" GITHUB_REF="$REF" INPUT_TAG="$INPUT" GITHUB_OUTPUT="$tmp/$label.output" bash "$tmp/version.sh") >"$log" 2>&1
  local rc=$?
  set -e
  [[ "$rc" -eq "$expected_rc" ]] || { cat "$log" >&2; fail "$label exited $rc, expected $expected_rc"; }
  if [[ -n "$expected_error" ]]; then
    grep -Fq -e "$expected_error" "$log" || { cat "$log" >&2; fail "$label did not report: $expected_error"; }
  fi
}

expect_output() {
  local label=$1 line=$2
  grep -Fxq -e "$line" "$tmp/$label.output" || fail "$label missing output line: $line"
}

EVENT=push REF=refs/heads/native INPUT=
run push_branch 0
expect_output push_branch "version=8.9.10-tsu"
expect_output push_branch "build=2026122401"
expect_output push_branch "tag="
expect_output push_branch "commit=$commit1"

EVENT=push REF=refs/tags/native-v8.9.10-tsu INPUT=
run push_tag 0
expect_output push_tag "tag=native-v8.9.10-tsu"
expect_output push_tag "commit=$commit1"

EVENT=workflow_dispatch REF=refs/heads/native INPUT=native-v8.9.10-tsu
run dispatch_tag 0
expect_output dispatch_tag "tag=native-v8.9.10-tsu"

EVENT=workflow_dispatch REF=refs/heads/native INPUT=
run dispatch_empty 1 "requires a non-empty tag input"

EVENT=workflow_dispatch REF=refs/heads/native INPUT=native-v8.9
run dispatch_bad_format 1 "is not a native-v<version> tag"

EVENT=workflow_dispatch REF=refs/heads/native INPUT=native-v8.9.9
run dispatch_version_mismatch 1 "does not match versionName"

EVENT=push REF=refs/tags/v8.9.10-tsu INPUT=
run push_other_tag 1 "is not native-v<version>"

EVENT=pull_request REF=refs/pull/1/merge INPUT=
run unsupported_event 1 "unsupported event"

printf 'second\n' > "$repo/README.md"
git -C "$repo" add README.md
git -C "$repo" commit -qm second
EVENT=push REF=refs/tags/native-v8.9.10-tsu INPUT=
run tag_commit_mismatch 1 "points to $commit1"

git -C "$repo" tag -d native-v8.9.10-tsu >/dev/null
EVENT=workflow_dispatch REF=refs/heads/native INPUT=native-v8.9.10-tsu
run missing_tag 1 "is not in this checkout"

apk_work="$tmp/apk-work"
fakebin="$tmp/fakebin"
android_home="$tmp/android"
mkdir -p "$apk_work/dist" "$fakebin" "$android_home/build-tools/36.0.0"
for legal in LICENSE NOTICE THIRD_PARTY_NOTICES.md mihomo/tsubasa/LICENSE mihomo/tsubasa/NOTICE; do
  mkdir -p "$apk_work/$(dirname "$legal")"
  cp "$root/$legal" "$apk_work/$legal"
done
for apk in one two three; do
  : > "$apk_work/dist/$apk.apk"
done
extract_step_run "- name: Verify APKs" > "$tmp/verify-apks.sh"

cat > "$android_home/build-tools/36.0.0/aapt2" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf "package: name='io.github.yuuukicreation.po0clash' versionCode='2026122401' versionName='%s' compileSdkVersion='36'\n" "${FAKE_AAPT2_VERSION:?}"
if [[ -n "${FAKE_AAPT2_LOG:-}" ]]; then
  printf '%s\n' "${!#}" >> "$FAKE_AAPT2_LOG"
fi
EOF
cat > "$android_home/build-tools/36.0.0/apksigner" <<'EOF'
#!/usr/bin/env bash
exit 0
EOF
cat > "$fakebin/unzip" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
[[ "${1:-}" == "-p" ]] || { echo "fake unzip: unsupported arguments: $*" >&2; exit 2; }
entry=${3#assets/licenses/}
cat "$PWD/$entry"
EOF
chmod +x "$android_home/build-tools/36.0.0/aapt2" "$android_home/build-tools/36.0.0/apksigner" "$fakebin/unzip"

run_apks() {
  local label=$1 expected_rc=$2 version=$3 aapt2_version=$4 expected_error=${5:-}
  local log="$tmp/$label.log" aapt2_log="$tmp/$label.aapt2"
  rm -f "$aapt2_log"
  set +e
  (
    cd "$apk_work" &&
      PATH="$fakebin:$PATH" ANDROID_HOME="$android_home" VERSION="$version" FAKE_AAPT2_VERSION="$aapt2_version" FAKE_AAPT2_LOG="$aapt2_log" bash "$tmp/verify-apks.sh"
  ) >"$log" 2>&1
  local rc=$?
  set -e
  [[ "$rc" -eq "$expected_rc" ]] || { cat "$log" >&2; fail "$label exited $rc, expected $expected_rc"; }
  if [[ -n "$expected_error" ]]; then
    grep -Fq -- "$expected_error" "$log" || { cat "$log" >&2; fail "$label did not report: $expected_error"; }
  fi
  if [[ "$expected_rc" -eq 0 && "$(wc -l < "$aapt2_log" | tr -d '[:space:]')" -ne 3 ]]; then
    cat "$log" >&2
    fail "$label did not inspect all three APKs"
  fi
}

run_apks apk-exact 0 8.9.10-beta.1 8.9.10-beta.1
run_apks apk-dot-wildcard 1 8.9.10-beta.1 8.9.10-beta-1 "versionName '8.9.10-beta-1' does not match '8.9.10-beta.1'"
run_apks apk-version-exact 0 8.9.10-tsu 8.9.10-tsu
run_apks apk-suffix 1 8.9.10-tsu 8.9.10-tsu-extra "versionName '8.9.10-tsu-extra' does not match '8.9.10-tsu'"

installer_helper="$root/scripts/verify-windows-installer-version.mjs"
if ! node "$installer_helper" 8.9.10-tsu 8.9.10-tsu; then
  fail "installer exact version was rejected"
fi

run_installer_reject() {
  local label=$1 actual=$2 expected=$3
  local log="$tmp/$label.log"
  if node "$installer_helper" "$actual" "$expected" >"$log" 2>&1; then
    cat "$log" >&2
    fail "$label was accepted"
  fi
  grep -Fq -- "installer ProductVersion '$actual' does not match '$expected'" "$log" || { cat "$log" >&2; fail "$label did not report a ProductVersion mismatch"; }
}

run_installer_reject installer-100 8.9.100 8.9.10-tsu
run_installer_reject installer-8.9.10 8.9.10 8.9.10-tsu
run_installer_reject installer-case 8.9.10-TSU 8.9.10-tsu

extract_step_run "- name: Verify installer" > "$tmp/verify-installer.ps1"
grep -Fq 'node scripts/verify-windows-installer-version.mjs' "$tmp/verify-installer.ps1" || fail "Verify installer does not call verify-windows-installer-version.mjs"

echo "native_release_version_test: 19 cases passed"
