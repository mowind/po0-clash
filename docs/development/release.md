# 发版

本仓库有两条互不替代的发布线：Flutter 版使用 `v<X.Y.Z>` 标签和 `release.yaml`；原生版使用 `native-v<version>` 标签和 `native-release.yaml`。

## 版本号

- po0-clash 使用独立的语义化版本，与上游 FlClash 的版本号无关（决策见
  [ADR 0006](../adr/0006-standalone-app-identity.md)）。本仓库的第一个版本是 `5.0.0`，每次发版的版本号由维护者确定。
- 唯一的版本来源是 `pubspec.yaml` 的 `version`，格式 `X.Y.Z+<build>`，例如 `5.0.0+2026092901`：
  - `X.Y.Z`：修复递增 `Z`，新功能递增 `Y`，不兼容的改动（例如配置无法沿用）递增 `X`。
  - `+` 后的构建号即 Android `versionCode`，必须单调递增，沿用 `YYYYMMDDNN` 形式（当天第 `NN` 次构建）。
    同一台设备上的 APK 只能用更大的 `versionCode` 覆盖升级。
- 发版标签为 `v<X.Y.Z>`，即 `pubspec.yaml` 版本去掉 `+<build>`，例如 `v5.0.0`、`v5.0.1`。
  `scripts/check-release-tag.sh` 校验二者一致；`release.yaml` 在构建标签时先运行它，不一致直接失败。
- 旧的 `v0.8.98-po0.N` 标签属于已停用的 FlClash-po0 构建，不再使用，也不要再打 `-po0.N` 形式的标签。
- 应用内「检查更新」指向本仓库（`lib/common/constant.dart` 的 `repository`），按语义化版本比较本机版本与
  最新 Release 的标签，不会把用户引导回官方版。更新弹窗会逐行显示发布说明中以 `- ` 开头的条目，所以
  `docs/release-notes.md` 保持单行、无格式的列表。

## Flutter 版流程（release.yaml）

**只有在维护者明确要求发版时才执行下列步骤。** `release.yaml` 只在推送 `v[0-9]*` 标签或手动运行时触发，
普通推送和 PR 不会构建任何产物。

1. 在 `feat/*` 或 `release/*` 分支上：
   - 改 `pubspec.yaml` 的 `version`（版本号与构建号都要递增）；
   - 把 `docs/release-notes.md` 改写成本次版本的发布说明；
   - VPS 上 `bash scripts/vps/verify.sh` 通过。
2. 通过 PR 合入 `main`（需人工审阅）。
3. 在 `main` 的该提交上打标签并推送：
   ```bash
   bash scripts/check-release-tag.sh v5.0.1
   git tag v5.0.1
   git push origin v5.0.1
   ```
4. 标签推送触发 `.github/workflows/release.yaml`：
   - 并行构建 Android（`ubuntu-latest`，三个 ABI 的 APK）、Windows x64（`exe` 安装包与 `zip`）、
     macOS arm64 与 x64（`dmg`），全部使用 `dart setup.dart <platform> --env stable`；
   - 全部成功后创建标题为 `po0-clash v5.0.1` 的 Release（说明取自 `docs/release-notes.md`），上传所有产物与
     `scripts/install-macos.sh`。
   Release 已存在时只追加 / 覆盖产物，不改说明。任一平台失败时不会发布，修复后删除标签重新推送，或在 Actions
   页面手动运行并填写 `tag`。

手动运行（`workflow_dispatch`）时 `tag` 留空只构建、把产物留在本次运行上，便于试装；填写标签则发布到该 Release。

## 产物

Windows 使用固定自签名证书，首次发版前须配置两个签名 Secrets，见 [Windows 自签名](windows-signing.md)。
签名不等于 Windows 信任，发布说明需保留这一限制。安装包与 ZIP 内含公钥证书和安全诊断说明；发布页另附
`po0-clash-signing.cer` 与 `po0-clash-<ver>-windows-amd64-sha256.txt`，不包含私钥。

| 平台 | 文件 | 安装方式 |
|---|---|---|
| Windows x64 | `po0-clash-<ver>-windows-amd64-setup.exe` / `.zip` | 运行安装包，或解压 zip |
| macOS arm64 / x64 | `po0-clash-<ver>-macos-{arm64,amd64}.dmg` | 终端命令，见 [install.md](../install.md) |
| Android | `po0-clash-<ver>-android-{arm64-v8a,armeabi-v7a,x86_64}.apk` | 直接安装 APK |

`<ver>` 为不含 `v` 的版本号，例如 `po0-clash-5.0.1-android-arm64-v8a.apk`。

发布说明需包含：本次新增与修复、升级注意事项、已知限制（例如 ggy 加白链接每次请求都会写入）。

## 原生版发版（native-release）

原生版走独立的 `native-v<version>` 标签和 `.github/workflows/native-release.yaml`，不读 `pubspec.yaml`。版本来自
`apps/android/app/build.gradle.kts` 的 `versionName` 与 `baseVersionCode`（前者例如 `8.9.10-tsu`）；发布说明写在
`docs/native-release-notes.md`。

1. 在分支上改 `versionName`、递增 `baseVersionCode`，重写 `docs/native-release-notes.md`，跑过对应平台的测试。
2. 通过 PR 合入 `main`，在这个提交上打 `native-v<version>` 标签并推送。`version` job 会拒绝不匹配 `versionName` 的标签，
   以及不存在或不指向本次提交的标签；不通过时在构建前失败。`workflow_dispatch` 的 `tag` 输入必填：只接受
   `native-v<数字>.<数字>.<数字>(-<预发布>)?` 格式、存在且与本次检出提交及 `versionName` 一致的标签；留空或不合规在构建前失败
   （非标签 push 只构建不发布，例如推 `native` 分支改 workflow）。
3. `checks`、`ui`、`macos`、`android`、`windows`、`windows-smoke` 与 `publish` 都用 `version` job 输出的 `commit` 检出，
   保证同一提交（`android-motion` 复用 `android` 的产物、不再检出）。只有带发布标签的运行才允许 `publish`。
4. 构建后先验包：macOS 用 `scripts/verify-macos-native.sh` 解包校验版本、双架构、逐架构 entitlements、codesign 与包内法务文件；Android
   校验 `versionName`（sed 提取后全等比较）和 apksigner；Windows 通过 `scripts/verify-windows-installer-version.mjs` 严格比较安装包的
   ProductVersion 全串，再安装并跑 smoke test。`publish` 需要这些 job 与 `checks` job（`check_repo_hygiene.sh`、`native_licenses.py --check`）全绿。
5. `publish` 汇总各平台产物，附带 `install.sh`、`install.ps1` 与 `SHA256SUMS.txt`，新建草稿 Release 或用
   `gh release upload --clobber` 更新已有 Release。新建的草稿要在 GitHub 上人工确认后再发布。

## 发布前检查

- 在仓库根运行 `bash tool/check_repo_hygiene.sh`（自测 `bash tool/check_repo_hygiene_test.sh`，6 cases）；`.github/workflows/repo-hygiene.yaml`
  对 PR、`main`/`native*` push 与手动 dispatch 触发（无 paths 过滤），同一 job 还运行 `verify_macos_native_test.sh`（13 cases）与
  `native_release_version_test.sh`（19 cases）。检查所有 shell/Python 脚本语法，`LICENSE`、`NOTICE`、`THIRD_PARTY_NOTICES.md` 与
  `mihomo/tsubasa/{LICENSE,NOTICE}` 非空且必需声明可查；不要提交 GeoIP 数据集。`native-release` 的 `checks` job 在 publish 前
  运行 `check_repo_hygiene.sh` 与 `python3 tool/native_licenses.py --check`（干净 runner 上 `cargo metadata --locked` 需要网络索引）。
- 每个分发包必须随带 `LICENSE`、`NOTICE`、`THIRD_PARTY_NOTICES.md`、`mihomo/tsubasa/LICENSE`、`mihomo/tsubasa/NOTICE`。
  `native-release` 的 Verify 步骤（`scripts/verify-macos-native.sh`）检查包内副本；`tool/check_repo_hygiene.sh` 只检查仓库内的源文件。
- `THIRD_PARTY_NOTICES.md` 是依赖清单，不是法律意见。`LICENSE` 的 GPL-3.0 与 `mihomo/tsubasa/LICENSE` 的
  PolyForm Noncommercial 1.0.0 能否同时满足，须单独法务核实；不要在文档或发布说明里宣称该组合合规。
- 发布必须来自同一个提交和匹配的标签；`SHA256SUMS.txt` 覆盖所有上传的二进制与安装脚本，并在上传前用 `sha256sum -c` 验证。
