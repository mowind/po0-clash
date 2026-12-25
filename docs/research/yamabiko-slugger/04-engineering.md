# yamabiko-slugger 工程实践调研（04）

> 调研对象：`/home/mowind/repos/yamabiko-slugger`（HEAD `820f6f4`，2026-12-24，545 个文件）。以下 file:line 均相对该仓库。
> po0-clash 语境：native rewrite 的 Android/Windows 编译与测试在构建机上做，GitHub Actions 只负责 macOS（`docs/development/native-rewrite.md:78-85`）。优先级：强＝可直接落地到现有 native workflow 或构建机脚本；中＝有明确落点、需少量改造；弱＝参考。

## 可借鉴点

1. **CI：按平台拆 job，每个 job 独立 timeout，workflow 级只留最小权限和并发取消**
   - 做法：`ci.yml` 把 PR/push main 的检查拆成 Go server、Apple/Swift、Android/Kotlin、Windows/Rust 四个测试 job 加一个 hygiene job；每个 job 单独设 `timeout-minutes`（25/35/30/35/10）。顶层 `permissions: contents: read`，`concurrency` 按 workflow+ref 分组并 `cancel-in-progress: true`。
   - 证据：`.github/workflows/ci.yml:9-14`、`:17-34`、`:36-57`、`:59-89`、`:91-121`、`:123-154`（timeout 见 `:20`、`:39`、`:62`、`:94`、`:126`）。
   - 对 po0-clash 的适用性/落点：模板可套进 `native-core.yaml` / `native-macos.yaml`——一个职责一个 job、每个 job 必有 timeout、顶层只给读权限（要写的 job 再局部提权）。macOS-only 现状下 apple-test 一块是主参考。
   - 优先级：中

2. **CI：工具链版本从仓库版本文件推导，缓存复用同一条声明**
   - 做法：`go-version-file: third_party/tsubasa/go.mod` 跟着 go.mod 走，`cache: true` + `cache-dependency-path: .../go.sum`；Gradle 用 `gradle/actions/setup-gradle@v4` 的 `gradle-home-cache-cleanup: true`；Rust 用 `Swatinem/rust-cache@v2` + `workspaces: windows`；命令强制 `--locked`、`go test -count=1`、`--no-daemon --console=plain`（去缓存、去守护进程）。
   - 证据：`.github/workflows/ci.yml:25-30`（另见 `:44-49`、`:73-78`、`:107-112`）、`:80-83`、`:103-105`、`:34`、`:89`、`:119-121`。
   - 对 po0-clash 的适用性/落点：`native-core.yaml` 的 cargo 命令可补 `--locked` 与缓存配置；Go/Java 版本也应从仓库文件读，别在 workflow 重复。落点：`.github/workflows/native-core.yaml`。
   - 优先级：中

3. **CI：单独的 hygiene-and-license job，把脚本语法 + 法务文件 + 禁用数据集做成门禁**
   - 做法：`hygiene-and-license` job 跑 `bash -n scripts/install-node.sh`、`python3 -m py_compile scripts/update-rules.py`；`test -s LICENSE` 并 grep `PolyForm Noncommercial License 1.0.0`，`test -s NOTICE` 且含 Required Notice 原文，`test -s THIRD_PARTY_NOTICES.md`；再用 `git grep -F` 全局拒绝遗留 geoip 数据集引用。禁词拆成 `FORBIDDEN_GEOIP="Loyal""soldier/geoip"` 两个字面量，避免 workflow 自己命中。
   - 证据：`.github/workflows/ci.yml:123-154`（拆词 `:149-153`）。
   - 对 po0-clash 的适用性/落点：po0-clash 已有 `tool/native_licenses.py` 的 `--check`，但缺 NOTICE / THIRD_PARTY_NOTICES 硬门禁；把这三个 `test -s`、许可证 grep、禁用数据 grep 加进 `native-core.yaml` 的一个 job 即可（也补上许可证合规缺口）。
   - 优先级：强

4. **可选 self-hosted runner 的写法：`vars.*_RUNNER || hosted` 回退、条件缓存、runner 本地 CARGO_TARGET_DIR**
   - 做法：`runs-on: ${{ vars.MACOS_RUNNER || 'macos-15' }}` 等变量回退；`setup-go` 的 `cache: ${{ runner.environment != 'self-hosted' }}` 与 rust-cache 的 `if: runner.environment != 'self-hosted'` 在自建机上关闭；self-hosted 时把 `CARGO_TARGET_DIR` 指到 `$RUNNER_TOOL_CACHE/yamabiko-cargo-target` 跨 run 复用。
   - 证据：`.github/workflows/build-macos.yml:20,30`；`.github/workflows/build-android.yml:20,36`；`.github/workflows/build-windows.yml:15-16,25-28,34,42-44,53-55`；`.github/workflows/build-ios.yml:39,49`；`.github/workflows/update-rules.yml:19,26`。
   - 对 po0-clash 的适用性/落点：构建机不跑 Actions，但同一「变量回退」写法可给 `native-macos.yaml` 留一个 Mac 构建机入口（`vars.MACOS_RUNNER || 'macos-15'`），平台差异不写死。
   - 优先级：中

5. **CI 里跑跨语言 live interop 测试，不只跑 mock**
   - 做法：Swift/Kotlin/Rust 的测试 job 都先装 Go（版本同样从 go.mod 读），再跑 live Swift↔Go / Kotlin↔Go / Rust↔Go interop 测试；Windows step 名即 “including live Go interop”。
   - 证据：`.github/workflows/ci.yml:36-57`（Apple job 的 setup-go 在 44-53，`swift run -c release TsubasaVerify` 在 43）、`:59-89`、`:91-121`（`:37`）。
   - 对 po0-clash 的适用性/落点：po0-clash 有真实 mihomo 集成测试（`MIHOMO_BIN`），可在 native-core 增一条跨语言对拍 job；至少把「互操作是 PR 必跑」的定位抄走。
   - 优先级：中

6. **手工构建 workflow 的输入先校验，版本号从项目源文件解析**
   - 做法：`workflow_dispatch` 输入先过正则/枚举（`^[1-9][0-9]*$`、distribution 枚举、bundle id/team id 正则，非法直接 exit 1）；版本号从 `ios/project.yml` 的 MARKETING_VERSION、`android/app/build.gradle.kts` 的 versionName、`windows/Cargo.toml` 的 `[workspace.package].version` 解析，不手填；build number 缺省 `max(10, github.run_number)`。
   - 证据：`.github/workflows/build-ios.yml:72-160`（95-99、90-93）、`.github/workflows/build-android.yml:61-75`、`.github/workflows/build-windows.yml:103-109`、`.github/workflows/build-macos.yml:52-68`。
   - 对 po0-clash 的适用性/落点：直接用到 `tool/bump_version.sh` 的产物（别再造第二个版本真源）；所有 dispatch 参数先校验。
   - 优先级：中

7. **构建后强断言：产物存在、版本、签名、entitlement、法务文件都是必过 step**
   - 做法：build 后独立验证 step 才允许 upload：`ls -lh` + 可执行文件 `--version` + `codesign --verify --deep --strict -vv`；iOS 解包 IPA 后 `test -f` 两个二进制、PlistBuddy 读 CFBundleShortVersionString/CFBundleVersion、signed 验签、unsigned 时 `test -s` 三份法律文件并 grep `packet-tunnel-provider` entitlement。
   - 证据：`.github/workflows/build-macos.yml:70-75`；`.github/workflows/build-ios.yml:382-412`；`.github/workflows/release.yml:198-236`。
   - 对 po0-clash 的适用性/落点：在 `native-macos.yaml` 的打包步骤后原位加同型 assertion——「产物校验」最便宜有效的部分。
   - 优先级：强

8. **签名材料只在 job 临时目录存在：umask 077、chmod 600、always 清理并还原 keychain、缺 secret fail-closed**
   - 做法：`umask 077` 写 `$RUNNER_TEMP` 的 keychain/jks 并 `chmod 600`；`security create-keychain` 用随机密码，`set-keychain-settings -lut 21600`；保存并还原原 `security list-keychains` / `default-keychain`，结束 `if: always()` 删除；签名身份 `::add-mask::$SIGN_ID`，不打印；release 的 Android 缺 `ANDROID_KEYSTORE_BASE64` 直接 exit 1，手工 workflow 无 secret 才退 Debug APK。
   - 证据：`.github/workflows/build-ios.yml:162-275,457-502`；`.github/workflows/build-android.yml:78-97`；`.github/workflows/release.yml:284-295`。
   - 对 po0-clash 的适用性/落点：Android 签名在构建机脚本里，照搬「临时文件 + umask + always 清理 + 缺 secret 失败」四条。
   - 优先级：中

9. **外部下载固定 SHA-256 校验（fail-closed）**
   - 做法：Wintun 0.14.1 zip 固定 `expectedHash 07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51`，`Get-FileHash` 不等就 throw；Apple WWDR 证书固定 SHA-256 `dcf21878c77f4198e4b4614f03d696d89c66c66008d4244e1b99161aac91601f` 校验。
   - 证据：`.github/workflows/build-windows.yml:67-79`；`.github/workflows/build-ios.yml:191-212`。
   - 对 po0-clash 的适用性/落点：构建机下载 NSIS/NDK 等工具时补 `sha256sum -c`。
   - 优先级：中

10. **tag 驱动的 release：meta job 解析 tag/version/build_num，所有 build job needs 它并 checkout 同一 ref**
   - 做法：只认 `v*` tag（或 dispatch 填 tag）：meta job 用正则 `^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$` 校验，把 `tag/version/build_num`（`14 + run_number`）写 outputs；build job 全部 `needs: meta` 并 `checkout: ref: ${{ needs.meta.outputs.tag }}`。
   - 证据：`.github/workflows/release.yml:3-12,18-42,74-76,123-126,238-241,312-315`。
   - 对 po0-clash 的适用性/落点：`native-release.yaml` 可改为同一结构：先 tag 校验，再 needs 扇出，全部同 ref。
   - 优先级：强

11. **publish-release：全绿才发、唯一的 contents: write、SHA256SUMS、CHANGELOG 抽 release notes、可重跑**
   - 做法：`publish-release` `needs` 六个 job，顶层 `contents: read` 只有该 job 提为 `contents: write`；`download-artifact` `merge-multiple` 后生成 `SHA256SUMS.txt`（sha256sum/shasum 两分支），并 `cp scripts/install-node.sh yamabiko-node-install.sh`；release notes 用 python 从 CHANGELOG.md 按 version 抽 section（找不到有 fallback）；已有 release 就 `gh release upload --clobber` + edit，否则 `gh release create --verify-tag`。
   - 证据：`.github/workflows/release.yml:14-15,416-444,459-540`（`:417` needs、`:433-444` SHA、`:482-487` changelog、`:532-540` gh release）。
   - 对 po0-clash 的适用性/落点：发布串联、校验和、CHANGELOG 单源照此写，先在 native-release.yaml 加 verify job。
   - 优先级：强

12. **每周规则基线同步：定时 + 手动，固定分支 force-push，只开 PR 不直推，幂等复用已有 PR**
   - 做法：`update-rules.yml` 有 `schedule: cron "0 4 * * 5"`（周五 04:00 UTC）和 `workflow_dispatch`；`permissions: contents: write, pull-requests: write`，固定 concurrency；跑 `python3 scripts/update-rules.py` 后 `git diff --quiet` 则退出，否则 checkout 分支 `chore/sync-cn-rules`、bot 身份 commit、`git push --force` 到该分支、`gh pr list --head` 有则复用否则 `gh pr create`，PR body 写 source/generator。
   - 证据：`.github/workflows/update-rules.yml:1-74`（cron 4-6、权限 9-11、branch/commit/push 60-74）；`scripts/update-rules.py:300-306`。
   - 对 po0-clash 的适用性/落点：规则/geo/数据生成文件做同款周更 PR bot；也适用于任何 generated snapshot。
   - 优先级：强

13. **规则生成脚本的闸门：双源 fallback、前缀/数量阈值、保留段过滤、生成头写来源**
   - 做法：两个上游 URL（raw.githubusercontent + jsdelivr）互备；`MIN_PREFIX_LEN=8`、`MIN_CIDR_COUNT=2000`、`MAX_CIDR_COUNT=25000`；< /8 拒收、跳过 RFC1918 等保留段、`collapse_addresses` 后复检数量；三份产出文件头写 SPDX、`Auto-generated by scripts/update-rules.py on {date}`、来源与 MIT 版权、条数、`Do not edit manually.`。
   - 证据：`scripts/update-rules.py:24-49,129-185,203-208,237-242,270-275,300-306`（常数 29-31）。
   - 对 po0-clash 的适用性/落点：给「输入不可信 → 阈值闸门 → 可追溯文件头」的生成型脚本模板，落点 `scripts/`。
   - 优先级：中

14. **README 的组织：双语同构、版本置顶、platform matrix、带注释的 Monorepo Layout、量化 trade-off、逐平台 Build from Source**
   - 做法：顶部 `# Yamabiko (v3.2.0)` + 语言切换；`Protocol & Platform Matrix` 表；`Monorepo Layout` 注释树（112-154）；`Scope, Trade-offs & Known Limitations` 带数字条目（158-193）；`Build from Source` 每平台可复制命令与前置版本（196-270）；`Security & Contributing` 收尾。`README.zh-CN.md` 与英文版严格同结构（均 278 行）。
   - 证据：`README.md:1-5,32-52,112-154,158-193,196-270,274-278`；`README.zh-CN.md`。
   - 对 po0-clash 的适用性/落点：README 照「定位→矩阵→布局→限制→build」骨架，双语镜像。
   - 优先级：中

15. **CHANGELOG：Keep a Changelog + Semver 声明、[Unreleased]、按版本/主题分节；release notes 从它抽取（单源）**
   - 做法：开头声明 Keep a Changelog + Semver，留 `[Unreleased]`，版本条目 `## [3.2.0] - 2026-12-24` 按主题分节；release workflow 的 notes 就是这个文件抽的。
   - 证据：`CHANGELOG.md:1-13`；`.github/workflows/release.yml:459-487`。
   - 对 po0-clash 的适用性/落点：po0-clash CHANGELOG 是 `## v0.8.98 (2026-09-14)` 老写法——可补 Keep a Changelog/Semver 声明和 `[Unreleased]`，把 release notes 接 CHANGELOG。
   - 优先级：中

16. **CONTRIBUTING / SECURITY / CODE_OF_CONDUCT 三份治理文档（po0-clash 现在没有）**
   - 做法：CONTRIBUTING 最先讲贡献许可与 upstream 归属，逐区给本地验证命令，末尾 PR checklist；SECURITY 有 Supported Versions 表、只收 GitHub private advisory、72h/7d 时限，并写明 in-scope 与 documented design trade-off out-of-scope。
   - 证据：`CONTRIBUTING.md:7-28,32-77,81-96`；`SECURITY.md:3-11,15-52`；`CODE_OF_CONDUCT.md:1-134`。
   - 对 po0-clash 的适用性/落点：直接补三份（现有 .github/ISSUE_TEMPLATE 仍是从上游 FlClash 拿来的）。SECURITY 的 out-of-scope 写法尤其适合。
   - 优先级：中

17. **THIRD_PARTY_NOTICES.md 的章节结构 + NOTICE 第一行 Required Notice + 法务三件套随每个分发包**
   - 做法：THIRD_PARTY_NOTICES 按「组件→章节→原文」分八节（AFK 上游/icon、Wintun 与未捆绑的 WinDivert、china-operator-ip、Rust/Go/Android/Apple 依赖、全文许可证附录）；NOTICE 第一行是 Required Notice 原文；打包时 LICENSE、NOTICE、THIRD_PARTY_NOTICES.md 一起进 macOS .app、iOS .app、Windows portable、Android。
   - 证据：`THIRD_PARTY_NOTICES.md:1-14,56-72,163,195-261`；`NOTICE:1-29`；`.github/workflows/build-ios.yml:405-407`；`.github/workflows/build-windows.yml:89-95`；`macos/build.sh:44-57`；`README.md:19-28`。
   - 对 po0-clash 的适用性/落点：po0-clash 有 GPL-3.0 与 tsubasa 的 PolyForm NOTICE 要求，但无 THIRD_PARTY_NOTICES；按此结构补，并把法务文件存在性列进发布断言（#3/#7）。
   - 优先级：强

18. **Issue Forms 结构化必填字段 + 安全警示 + 关闭 blank issue；PR 模板四段式**
   - 做法：issue forms 顶部 warning 写「不要公开报安全 / 上游 issue / 勿贴 PSK」，必填字段覆盖 platform 下拉、app_version、server_version、routing_mode、transport、description、repro；config.yml `blank_issues_enabled: false` 配 contact_links（上游、SECURITY）。PULL_REQUEST_TEMPLATE 分 Summary / Affected Areas checkbox / Verification 命令 / License & Hygiene。
   - 证据：`.github/ISSUE_TEMPLATE/bug_report.yml:1-105`、`feature_request.yml`、`config.yml`、`.github/PULL_REQUEST_TEMPLATE.md:1-28`。
   - 对 po0-clash 的适用性/落点：po0-clash 现有模板是上游 FlClash 的泛化中文版且无 PR 模板，可按 native 平台重做。
   - 优先级：中

19. **用 README 的 Monorepo Layout 注释树交代仓库结构**
   - 做法：`packages/` 放共享包，`macos/ ios/ android/ windows/ third_party/ scripts/ docs/` 各自成树；生成器与手写代码分开，`docs/` 只有两篇。
   - 证据：`README.md:112-154`。
   - 对 po0-clash 的适用性/落点：native 文档也应有带注释的目录树。
   - 优先级：弱

20. **平台打包逻辑放仓库脚本，workflow 只做环境与调用**
   - 做法：`macos/build.sh`（128 行）自检三份法律文件缺失即 `ERROR: Missing mandatory legal file`，生成 Info.plist、icon、dmg；workflow 仅 `YAMABIKO_BUILD="$BUILD_NUM" ./macos/build.sh`。
   - 证据：`macos/build.sh:1-10,44-57`；`.github/workflows/build-macos.yml:66-68`。
   - 对 po0-clash 的适用性/落点：构建机脚本放 repo 内可本地复现，Actions 只做入口。
   - 优先级：中

21. **artifact 命名与 retention 分级：build 30 天、Windows 14 天、release 7 天**
   - 做法：upload-artifact 的 name 带平台/分布，retention 按用途分级。
   - 证据：`.github/workflows/build-macos.yml:77-82`、`.github/workflows/build-ios.yml:414-419`、`.github/workflows/build-android.yml:99-104`、`.github/workflows/build-windows.yml:118-125`、`.github/workflows/release.yml:121`。
   - 对 po0-clash 的适用性/落点：照抄命名与 retention 约定，成本低。
   - 优先级：弱

## 不要照搬的

- yamabiko 把完整矩阵放在 GitHub Actions（ci.yml 5 个 job + 4 个 build workflow）；po0-clash 的 Android/Windows 在构建机，`docs/development/native-rewrite.md:78-85`，只取 macOS 部分和通用机制。
- 它的 workflow 里 action 只按 tag 固定（`actions/checkout@v4` 等），`release.yml` 也没有 concurrency；这些是欠账，不要照抄。
- 许可证不同：yamabiko 是 PolyForm Noncommercial 1.0.0，po0-clash 是 GPL-3.0。只借 NOTICE / THIRD_PARTY_NOTICES 的组织方式，不借条款。

## Top 5

1. **#3 hygiene-and-license job** — 成本最低，一次补上 po0-clash 缺的 license/notice 门禁，还能防数据集回归。
2. **#7 构建后强断言** — 每个 macOS 产物都验 version/codesign/entitlement，防「build 成功但不可用」。
3. **#10 + #11 tag→meta→build→publish + SHA256SUMS + CHANGELOG 抽取** — 把 native release 变成可重跑、可审计的一条流水线。
4. **#12 每周规则同步 PR bot** — 定时 + 分支 + PR 的幂等模式，可直接复用于规则/数据快照。
5. **#17 THIRD_PARTY_NOTICES 结构 + 三份法务文件随包** — GPL-3.0 + PolyForm 的合规缺口。
