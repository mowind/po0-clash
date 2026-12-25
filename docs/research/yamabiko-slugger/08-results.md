# 08 — Yamabiko-slugger 借鉴与工程优化：最终结果

日期：2026-12-25｜撰写：audit（第三轮终审复验：audit2，board #134）｜配套台账：docs/research/yamabiko-slugger/07-implementation.md

本轮以 01–05 五份原报告的 131 条建议为输入，按 06-review 的事实纠正复核并实施可落地项；第二轮用户 review 的 10 条 P1（S1–S10）、12 条 P2（P11–P22）与 7 条 Standards/可维护性（ST1–ST7）由各 owner 修复并逐项复验。后续轮次依次处理第三轮 P16/S8/ST1 收口（board #60–#66）、第四轮 Android VpnService 跨实例竞态与 P23 发现（#68–#74）、第五轮 #77 修复 P23（#76–#78）、第六轮（第二轮复审，board #79–#106）R1–R22、S1–S8、M1–M6 修复（audit2 复验，§2.5）。**本轮终审复验（board #119–#134，07 称第三轮终审复验）**：各域在第二轮复审后修复 F1–F14 与第三轮 S1–S8；audit2 逐项核对落点、复核各域回报 #119/#120/#125/#128/#131/#132/#133，重跑本机可运行项（§7），并修订 07/08 与 docs/development/release.md。逐条编号、归类、优先级与验收口径见 07；本轮只改文档，未改代码、未 commit/push/tag。

## 1. 总览

| 项目 | 数量 |
|---|---:|
| 原始建议总数 | 131 |
| 已有实现，无需重复开发 | 1 |
| 本次完成 | 24 |
| 部分完成 | 11 |
| 未实施 | 53 |
| 暂缓及不适用 | 42 |
| **合计** | **131** |

- 有代码落地 35 条（26.7%）= 本次完成 24 + 部分完成 11；其中**已验证 7｜部分验证 15｜未验证 13**。本轮把 02#2、02#4、02#6 从「未验证」升为「部分验证」（临时 JDK 17+Kotlin 2.4.21 下 JVM 53 项通过），其余 32 条验证状态不变；未验证/部分验证均不等于验收通过（§2.2、§9）。
- 「暂缓及不适用」42 条 = 原「不适用」23 + 原「收益不足，暂缓」16（原 17 中 05#12 经 coordinator 指派改判本次完成）+ 原「与当前架构冲突」3。原复核归类计数保持不变：可直接落地 7｜需要适配后落地 57｜需要实验或实机验证 22｜与当前架构冲突 3｜收益不足，暂缓 17｜不适用 23｜已有实现，无需重复开发 2；原报告优先级：强 30｜中 77｜弱 24。
- 实施状态重校准历史：原「已有实现」2 条（02#4、02#5）；第二轮 S7 发现 02#4 的 onDestroy 绕过串行 worker 并修复，02#4 改计本次完成；原「未实施」的 02#6 因 S6 落地网络回调/防抖/generation 改计部分完成（仍缺 setUnderlyingNetworks）；第三轮 #69 修跨实例竞态、第五轮 #77 修 P23 后 02#4 维持本次完成，现「已有实现」仅 02#5；本轮不改变任何实施状态分类，仅 02#2/02#4/02#6 验证状态升级，M6 建议由第三轮 S7 关闭。

## 2. 各轮审查复验结论

**结论：第一至五轮源码缺陷已关闭；第二轮复审 R1–R22、S1–S8、M1–M6 均有源码/工作流/文档落点，M6 本轮由 S7 关闭；本轮 F1–F14、S1–S8 均有落点（S2 为未编译的 XCTest，非运行时通过；Android S7 部分仅静态/未纳入真实编译）。不能判定“全部通过”：macOS 无 Swift/Xcode（81 个 XCTest 未编译/未跑）、完整 Android Gradle/Android SDK/Compose/APK 未编译（仅临时 JDK 下 53 项 JVM 单测）、Windows 目标缺 x86_64-w64-mingw32-gcc 未编译、所有 workflow 未云端运行、无真机/模拟器/端到端/GUI 截图、性能未实测，部分原建议仍未完成；修复后的平台验证缺口与残余风险见 §2.2、§2.3、§9。**

### 2.1 本机可运行验证（可直接采信）

- **core**：`cargo test -p po0-core -p po0-ffi` exit 0 → po0-core lib **291 passed / 0 failed / 11 ignored**（共 302，15.97s）；`tests/tsubasa_share_links` **1 passed**；`tests/tsubasa_live_interop` 0 passed / 1 ignored；po0-ffi lib **1 passed**；doc-tests 0。`cargo fmt -p po0-core -p po0-ffi -- --check` 与 `cargo clippy --locked -p po0-core -p po0-ffi --all-targets -- -D warnings` 均 exit 0；`bash tool/check_comment_density.sh < /dev/null` exit 0。新增测试（均为 lib 内）：`engine::sysdns::tests::a_deleted_service_needs_no_restore_but_a_temporary_error_is_kept`（F8）、`engine::sysproxy::tests::mac_restore_retries_after_a_partial_networksetup_failure`（F6）、`engine::tests::a_corrupt_or_unreadable_record_is_not_treated_as_absent`（F7）、`share_link_preview::tests::hysteria2_hop_ports_follow_mihomo_syntax` / `splits_hysteria2_hop_ports_like_mihomo`（F5）、`tests::a_corrupt_session_record_blocks_startup_and_is_left_alone`、`tests::appending_links_keeps_existing_links_that_rust_cannot_parse`（F7/S7）。
- **tsubasa / Go**：干净副本 `/tmp/audit2-r3-go.2gPkim/mihomo/upstream`（`git -C mihomo/upstream archive HEAD` 导出，未用 dirty 子模块内容；`git archive HEAD mihomo/upstream` 因 submodule gitlink 只导出空目录）+ 复制 `mihomo/tsubasa` + `mihomo/patches/apply.sh` 应用 0001–0004；APPLY_RC=0；`go test ./common/convert -run '^TestTsubasaShareLinkFixture$' -count=1 -v` → **29/29 subtests PASS**（ok 0.013s），完整 `go test ./common/convert -count=1` 也通过（0.016s）。fixture 三方 sha256 均 `d34b6b6297ddf725d4d014a9c124b9549f18142bc63c44a44fcbe685f2a6bb3b`（crate `crates/core/tests/tsubasa_share_links.json`、patch 后 testdata、工作区 `mihomo/upstream/common/convert/testdata/tsubasa_share_links.json`）；Go 测试文件与工作区 `tsubasa_share_fixture_test.go` sha256 均 `6aee62e6c696a101f8aa1f461c503ad7400f23bfc4b791ee96baf2b60700f725`；patch 0004 共 **1429 行**（2 files/1387 insertions；F5 的 hy2 端口与 R21 的 15 条 name-encoding 均在其中）。**live interop 已重跑**：`MIHOMO_BIN=/tmp/mihomo-tsubasa-debug cargo test -p po0-core --test tsubasa_live_interop -- --ignored --nocapture` → **1 passed / 0 failed（0.98s）**（五节点 UDP/FEC/丢包/no_pq/TCP × 五组载荷逐字节回显；日志 /tmp/audit2-r3-live.log）。**FEC 已重跑**：`go test ./internal/fec -run '^TestFECLossWorkload$' -count=1 -v` → PASS：25000 包×1200B、lost=2500、reconstructed=2500、peakDecoder=18000、peakEncoder=2092800、**30.197605ms、7947.7 Mbps**（x86_64、32 线程、AMD Ryzen 9 9950X 16-Core；日志 /tmp/audit2-r3-fec.log）。`go build ./cmd/interopserver` rc0（生成 16,237,767 B，已被 .gitignore:95 忽略；审计后删除，当前交付树不存在该产物）。
- **Windows 前端与纯函数**：`cd apps/windows && npm run typecheck && npm test && npm run build` → typecheck exit 0，**62 tests / 62 pass / 0 fail**（107.97ms），`vite build` 575ms；5 个新测试文件 chart-scale/connection-status/clock/engine-error/legal-resources；S8 `Layout.tsx:156-163` gap 布局、M2 `clock.ts`/`use-now.ts`、M4 `engine-error.ts`。`cargo test -p po0-clash` → **14 passed**（controller_acl **5** `:87/:98/:103/:110/:120`、netwatch_route **7**、tray_text **2**）；`cargo fmt -p po0-clash -- --check` exit 0；Windows 目标未编译。
- **Android JVM（临时工具链）**：`/tmp/po0-kotlin-verify`（Amazon Corretto JDK 17.0.21.1.2 + Kotlin 2.4.21 + JUnit 4.13.2 + hamcrest 1.3）编译 6 个测试类 + 6 个生产源 + AndroidStub.kt 后运行 `JUnitCore`：**OK（53 tests，0.094s）**。`@Test` 实数：NetworkSwitchTest **17**、StartupAutoConnectTest **13**、VpnConsentTest **4**、VpnLifecycleStateTest **14**、VpnIntentTest **2**、VpnRoutesTest **3**。F1 最小复现（public fun + StartupTrigger）用 kotlinc 2.4.21 得到 `'public' function exposes its 'internal' parameter type 'StartupTrigger'.`；改 internal 后 rc0。完整 Gradle/Android SDK/Compose/APK 未运行；Engine/Po0VpnService/ShareLinkPreview/Override/Subscriptions 未纳入真实编译。
- **Engineering 本地脚本**：`check_comment_density.sh < /dev/null` exit 0；`bash tool/check_repo_hygiene.sh` exit 0；`check_repo_hygiene_test.sh` **6 cases passed**；`verify_macos_native_test.sh` **13 cases passed**；`native_release_version_test.sh` **19 cases passed**；`CARGO_NET_OFFLINE=true python3 -B tool/native_licenses.py --check` exit 0；`actionlint`（/tmp/tmp.HDglLDIKgU/actionlint）exit 0；`shellcheck` 6 脚本 exit 0；6 脚本 `bash -n` 均 0；`node --check scripts/verify-windows-installer-version.mjs` exit 0；`git diff --check` exit 0。
- **第六轮重跑（历史，2026-12-25 前段）**：lib 284 passed/11 ignored、Go 26/26、Windows 前端 62、cargo 14、hygiene 6/verify_macos 11/version 10 cases；本轮 291/29/62/14/6/13/19 为最新实测，差异来自新增 F 修复与测试。

### 2.2 已修复但未编译/未实机/未运行（不能算通过）

- **macOS Swift**：S1、P18、P15、P16 含 #62、第二轮 R5–R10、S6，以及本轮 **F9**（稳定 serviceID、restorePending 兼容解码、更名按当前服务名、服务消失移除记录、用户接管停写）、**F10**（用户删除备用 DNS 切网不重加、restorePending 不误判）、**F11**（root:wheel 单链接但丢 setuid 的过期权限副本经校验可重装，不安全仍拒，失败保留旧）、**F12**（保存循环 drain，await 后检查 pending）、**S2**（每次通知重读引擎选项、丢弃过期 generation、任务计数）、**S8**（删除仅测试用 reconcileAction，测试直接驱动生产入口）。审计 grep `func test` 共 **81**：SettingsSaveDrainerTests 2、SystemDNSRecordStoreTests 9、TunEngineTests 18、MacOSWiringTests 3、PrimarySystemDNSControllerTests 21、NetworkPathModelTests 16、SystemDNSPlannerTests 7、SystemDNSAutoSwitchTests 2、PrivatePermissionsTests 3。**无 Swift/Xcode 工具链，81 个 XCTest 全部未编译/未跑；#132 称 S2 新增生产对象运行时开→关→开测试，但本机无法执行，MacOSWiringTests 的 3 例仅为源码锚点断言；不能写成已通过。**
  - F9/F10 关键落点：`SystemDNSPlanner.swift:5` serviceID、`:9` restorePending、`:25-31` identityKey（id: 前缀）、`:44/:48` 兼容解码；`PrimarySystemDNSController.swift:20` userControlled、`:87/97/104/124-142` 接管标记、`:119` adoptLegacyTarget、`:177-185` 按 serviceID 解析当前名、`:197-207` 用户接管、`:215-221` restorePending；测试 `PrimarySystemDNSControllerTests.swift:276` `renamedServiceRestoresByCurrentDisplayName`、`:300` RenamedOldServiceRestoredBeforeApplyingNew、`:317` RemovedServiceDoesNotBlockOrWriteOldName、`:332` LegacyUnreadableServiceIsIsolatedFromNewTarget、`:360` UserDeletedFallbackThenSwitchingDoesNotReapply、`:378` RestorePendingIsNotMistakenForUserTakeover、`:396` UserTakeoverDuringRestoreBlocksReapply、`:413` LegacyRecordIsMigratedToStableServiceID；`Platform.swift:200-206` serviceName(forID:) 从 Setup 读 UserDefinedName。
  - **F9/F10 保守行为**：其他稳定 ID 服务有记录且 networksetup 读取失败时，控制器保守阻断新目标应用（不写错服务，需实机看文案）。
  - **F11 落点**：`apps/macos/Sources/Po0System/TunEngine.swift:59-64` InstallPathState、`:100-109` isInstalled、`:111-126` ensureInstalled（`:119` 仅拒绝 .unsafe）、`:146-149` isSafeInstalledFile、`:151` 过期 setuid 注释、`:152-157` isReplaceableInstalledFile、`:159-162` installedFileState、`:195-207` installPathState、`:342-397` installCommand（三步 SHA-256 `:382/:386/:390`、模式 04755 `:389`）、`:399-407` install；测试 `TunEngineTests.swift:100` `testInstalledFileStateAcceptsRootOwnedCopyThatLostSetuid`、`:265` `testInstallScriptReplacesExistingCopyWithoutSetuid`。`PrimarySystemDNSController.swift` 实际在 `Sources/Po0System`（不在 `Po0Clash`）。
  - **F12 落点**：`SettingsSaveDrainer.swift:5-18`（两层 while + await 后 hasPending 再循环）；`SettingsSaveDrainerTests.swift:6` `testChangeDuringPostSaveWaitIsNotDropped`、`:33` `testLatestChangeDuringSaveReplacesEarlierPendingValue`；`AppModel.swift:619-643` saveAppSettings、`:640/:656/:709` updatePrimarySystemDNS、`:719-728` 每次刷新读 `client.engineOptions().autoSetSystemDns`、`:732` engineOptionsDidChange、`:736/:915` 调用；`Platform.swift:174` NetworkServiceProbe、`:175` primary()、`:200-206` serviceName(forID:)。
  - **S2 落点**：`SystemDNSAutoSwitch.swift`（每次通知重读引擎选项、generation 丢弃过期、任务计数）；`SystemDNSAutoSwitchTests.swift:75` `testAutoDNSEngineOptionsOnOffOnDrivesSystemDNS`（真实 PrimarySystemDNSController 的源码存在但未编译/未运行）、`:119` stale；`MacOSWiringTests.swift` 3 例为源码断言，不是运行时端到端。
- **Windows 目标与 PowerShell**：S10、P14、M5 的 cfg(windows) 代码未在 Windows 目标编译；本机无 x86_64-w64-mingw32-gcc（前轮 `cargo check --target x86_64-pc-windows-gnu` exit 101，不覆盖完整 Tauri crate）。Linux 仅跑纯函数单测（ACL 5、netwatch_route 7、tray_text 2）；R17/F14 的 PowerShell 外层无 pwsh 未运行（仅 `node scripts/verify-windows-installer-version.mjs` 自测与静态核对）。
- **Android（完整构建/真机）**：无 Android SDK/Gradle/Compose，`./gradlew :app:testDebugUnitTest --offline` 曾因无 Java exit 1（`ERROR: JAVA_HOME is not set and no 'java' command could be found in your PATH.`）；本轮临时 JDK + Kotlin 编译器只跑 6 个测试类 53 项，Engine/Po0VpnService/ShareLinkPreview/Override/Subscriptions 未纳入真实编译；S7 helper 仅静态核对，无真机/模拟器验证。
- **core 平台分支**：F6 sysproxy 的 macOS networksetup 逐字段写/readback、F8 sysdns 的 macOS 真实服务名/删除服务文案与 IO 未在 macOS 实机验证；macOS/Windows cfg 分支未在目标平台编译。F8 语义：已删除服务经 read 映射 `Ok(None)` 后 restore 返回 Ok；临时读取/写入错误保留 Err（测试 `:203-204`）。
- **workflow / 交付验证**：F13 `scripts/verify-macos-native.sh:92-111` check_entitlements（codesign -d --entitlements - --xml --arch；app/Contents/MacOS/po0-clash/Contents/MacOS/mihomo × arm64/x86_64）与 F14/S3/S5 的 workflow 均未云端运行；macOS 真实 codesign 未跑（fake codesign 覆盖）。`interopserver` 经 reflect/unsafe 访问未导出 `relay.Config.noPQ`。

### 2.3 未关闭问题与源码级结论

1. **第一至五轮源码缺陷已关闭**；第二轮复审 R1–R22、S1–S8、M1–M6 与第三轮终审 F1–F14、S1–S8 均有落点。**M6 已由第三轮 S7 关闭**：`crates/core/src/profiles.rs:475-510` `ExtractedLinks{links,from_base64}` 与 `extract_links_with_source`；`share_link_preview.rs:61-62` 改用 `extract_links_with_source`；`lib.rs:1525-1546` 追加导入仅新增链接走 `valid_share_links`、已有档案按 `profiles::extract_links` 原样读入合并；Android `ShareLinkPreview.kt:121-128` `showShareLinkImport` 作为唯一确认/导入入口，`OverrideScreen.kt:278`、`SubscriptionsScreen.kt:118` 已改调。Android helper 未纳入真实编译，仅静态核对。**R21 已落实**：`share_link_preview.rs:20` `ShareLinkItem{obfs,look}`、`:54` `ParsedDetails{details,obfs,look}`、`:545` `parse_tsubasa` 归一化（obfs 空串=off、plain/tls/quic/dtls=on；look 空串=off、quic/tls；tls 仅外层 Go streamDialer TLS：transport=tcp 或 auto 的 TCP 回退且 sni 非空、look 空；sni 保留原 query）；语义写入 `docs/features/tsubasa.md:134-139`，`docs/features/share-link-nodes.md:21-33` 记录 Hysteria2 端口拆分；跨语言 fixture 29/29 PASS。低风险残余：fail/revoke 锁外复核与副作用之间的新 start 交错（随后 serial worker 收敛）、进程立即被杀可能来不及异步清理。
2. **P16 与 F9/F10 已修但 Swift 未编译/未实机**：`NetworkPathModel.swift:106-116` 只从 `Setup:/Network/Service/<id>` 读 `UserDefinedName` 并 trim；`Platform.swift:165-180` 同时读 State IPv4 与 Setup；`SystemDNSPlanner.swift` 稳定 serviceID/兼容解码；`PrimarySystemDNSController.swift` 更名/消失/用户接管/restorePending；core `sysdns` F8 与 `engine/recover` F7 通过 lib 测试。无 Swift，XCTest 未跑、macOS DNS 应用/恢复未实机。
3. **未完成原建议**：01#11 缺 6 条 bypass（`::1`、`fe80::/10`、`169.254.0.0/16`、`100.64.0.0/10`、`198.18.0.0/15`、`captive.apple.com`）与 SCDynamicStore 选主服务；02#6 缺 `setUnderlyingNetworks`；02#1 缺 `tsubasa://` 深链；05#7 缺内核版本/规则库版本/服务在线字段；05#10 缺单路径字段；04#2 Java 版本仍硬编码、Gradle 缺 cache cleanup；04#6 除 tag 外的 dispatch 输入仍未校验；01#21–25 Fake-TCP 只做可行性研究；02#12 本轮 manifest 未改；02#16 入口 schema 校验未做。
4. **验证缺口**：macOS Swift/Xcode、Android Gradle/Android SDK/Compose/真机、Windows 目标编译与 PowerShell、Actions 云端、真机/模拟器/端到端/GUI 截图、性能产品级实测；Go 全量测试/互通构建需要 sibling `../tsubasa`（`common/convert` fixture 不需要）；`native_licenses.py` 在干净 runner 上跑 `cargo metadata --locked` 需网络索引；TunEngine 预检→cp TOCTOU 与 root shell 不重跑 codesign/父目录链等残余见 §9。
5. **ST1 与 S8 收口**：实例内 serial worker+latestStart/startId（#63）、跨实例进程级 owner/processWorker（#69）、P23 状态锁收窄（#77）均已落源码；第三轮 F2 修 `claimResources` 同 owner fd 误置 resourcesInvalid；`VpnLifecycleStateTest` 现 14 例、JVM 53 项通过；`ShareLinkPreview.canImport = validCount > 0u`（`:24-25`、`:107`）；临时 JDK 下 JVM 可采信但完整 Android 构建未验证。

### 2.4 本轮终审复验（board #119–#134）摘要

- **engineering #119**：F13 `scripts/verify-macos-native.sh:92-111` 增加逐架构 entitlement 校验（codesign -d --entitlements - --xml --arch），`tool/verify_macos_native_test.sh` **13 cases**；F14 `.github/workflows/native-release.yaml:239-247` sed 提取 Android versionName 后 `[[ "$version_name" != "$VERSION" ]]` 全等比较；S3 `:320-323` PowerShell 读 ProductVersion.Trim() 调 `node scripts/verify-windows-installer-version.mjs`（12 行，exit 0/1/2；`tool/native_release_version_test.sh` **19 cases**）；S5 `:62` 已有 native-v 标签正则（纠正旧 04#6 表述）、`repo-hygiene.yaml` 增 setup-node@v4；S6 `.gitignore:94-95` 忽略 `/mihomo/tsubasa/interopserver`（子模块 HEAD 3f27ef39f8c96bbfbc8b0b9bb10f5c9ef60149d8 未变）。
- **android #120**：F1 `Engine.kt:204` `internal fun restoreConnection(trigger: StartupTrigger) = autoStart.background(trigger)`（最小复现证明 public 报错，改后 ok）；F2 `VpnLifecycleState.kt:67-74` claimResources 仅换 owner 且残留 fd 才置 resourcesInvalid、`VpnLifecycleStateTest.kt:427-442` 回归；F3 `NetworkSwitchTest.kt:76` key ethernet、`:159-187` 三例新增/更新；F4 `NetworkPath.kt:47` NetworkChangeGate、`:51` pendingGeneration、`:60-83` settle、`:85-94` takePending（`:88` 旧代次返回 false）；S7 `ShareLinkPreview.kt:121-128` `showShareLinkImport`，`OverrideScreen.kt:278`、`SubscriptionsScreen.kt:118` 调用，无本地前缀分类/FFI 变更；临时 JDK 下 JVM 53 项通过。
- **core #125/#133**：S7 `profiles.rs:475-510`、`share_link_preview.rs:61-62`；F5 `lib.rs:1525-1546` 追加仅新增链接走 valid_share_links、`:1630-1634` share_links 用 extract_links，`share_link_preview.rs:292` parse_hysteria2、`:320` split_hysteria2_ports、`:353` hysteria2_ports_valid，`links.rs:74` 四 scheme、`:127-130` `:133` hysteria2_hop_link、`:166` go_url_fragment（R21 15 条 name-encoding 样例）；F6 `sysproxy.rs:334-445` 字段级 plan/写/readback、`:676` restore_service、`:1116` 计划测试、`:1200` 部分失败重试；F7 `engine/mod.rs:506-525` recover（仅 NotFound 当无记录；读错误 `cannot read the previous session record: {error}`、解析错误 `cannot parse the previous session record: {error}`，保留文件阻断启动；测试 `:654`）；F8 `sysdns.rs:35-40` service_missing、`:43-55` restore_with、`:80-93` 读取映射、`:105-117` restore；测试 `:157`。
- **tsubasa #128/#131/#133**：F5 hysteria2 端口语义 8 有效/10 无效、host:ports 带 `]` 不拆、空 ports+port=0 判 invalid；`tsubasa_share_fixture_test.go:91,168` 比对 ConvertsV2Ray+adapter.ParseProxy；testdata 同步；S1 `mihomo/tsubasa/cmd/interopserver/main.go:230` startHTTP、`:236` /echo、`:248` / 204，`crates/core/tests/tsubasa_live_interop.rs:89,108,181` set_mode(Global)+select_node("PROXY",node)+current_node 断言（此前 select_node("GLOBAL") 报 `Selector update error: proxy not exist`），五节点×五载荷逐字节；**live 1 passed（0.98s）**；`#133` 在 name-encoding 追加 15 条 hy2 样例、patch 0004 最终 **1429 行**、29/29 PASS；文档 #131 `docs/features/share-link-nodes.md:21-33`、`docs/features/tsubasa.md:132-160,200-203` 已补。
- **macos #132**：F9/F10 `PrimarySystemDNSController.swift` 稳定 serviceID/更名/消失/用户接管/restorePending，`PrimarySystemDNSControllerTests.swift` 新增 8 例；F11 `TunEngine.swift:100/:152-162` 过期权限副本重装与测试 `:100/:265`；F12 `SettingsSaveDrainer.swift` 保存 drain；S2 `SystemDNSAutoSwitch.swift` 每次通知重读、generation 丢弃过期、任务计数，`SystemDNSAutoSwitchTests.swift:75/:119`；S8 删除仅测试用 `reconcileAction`；`docs/development/native-macos.md`、`docs/development/native-windows.md:46-48` 更新。**无 Swift，未编译/未跑；#132 报告中的“运行时”测试不能按已运行受理，MacOSWiringTests 仅为源码断言。**
- **windows #87（第二轮历史，本轮只复核相关项）**：S2 文档与单参 ACL 一致、M2/M4/S8、5 个前端测试、ACL 5/netwatch 7/tray 2；本轮前端 62 tests、cargo 14 rerun 通过。
- **audit2 本机复验**：§2.1 与 §7；未验证项 §2.2、§9；报告/文档不一致修正 §5.1 与 07 §13.3。

### 2.5 历史轮次摘要（第一至第六轮与第二轮复审）

- 第二轮复审（board #79–#106，第六轮）：R1–R22、S1–S8、M1–M6 修复并复验；当时 M6 仅部分落点、已在本轮 S7 关闭。该轮实测 lib 284、Go 26/26、macOS 63 func test、Android 无 JDK 未跑、live/FEC 未重跑、interopserver 残留。第三轮复验更新为 lib 291、Go 29、macOS 81、Android JVM 53、live 1 passed、FEC 30.197605ms、产物删除（§7）。
- 第三至第五轮（board #60–#78）：P16/#62、S8/#63、ST1 实例内 worker、#69 跨实例 owner/processWorker、#77 P23 锁收窄与 10 个 JVM 单测；audit 在第四轮发现 P23、第五轮确认修复；02#4 经本次终审 F2/JVM 部分验证。
- 第一/第二轮：P1 S1–S10、P2 P11–P22、ST1–ST7 与第二轮复审的修复落点见 07 §10；本轮未新增对这些历史项的否定结论，只更新测试数字与未验证口径。

## 3. 实施状态明细

### 3.1 本次完成（24 条）

- macOS（无 Swift 工具链，未验证）：01#1、01#2、01#10、01#17、01#20、01#46；01#19（core 单测通过，Swift 未验证）。**01#17 验收含 R9/S5 的 netstat 默认路由回退（`Platform.swift:174-230`、`NetworkPathModel.swift:144-189`；解析失败时回退 Router 非空候选启发式），并含 F9 稳定 serviceID/Platform.serviceName(forID:) 当前名解析；01#20 验收含 S6 双管道大输出测试（`TunEngineTests.swift:316` `testRunToolDrainsLargeStdoutAndStderrConcurrently`；旧 246-259 为另一测试尾部已纠正）**；01#1/01#2 含 F11（`:100/:265`）；01#19 含 F8 core、F9/F10 Swift、F7 损坏记录。
- Windows：02#14、02#19（Linux 纯函数测试 5 例 ACL 通过，Windows 目标未编译）；05#5（npm 验收通过）。
- Android：02#2、02#4（F1/F2 修复；临时 JDK 17+Kotlin 2.4.21 JVM 53 项通过；完整 Android 未验证）。
- core：02#23（Linux 单测 291 passed，macOS/Windows 分支未编译；F6 字段级恢复+readback，F7 损坏记录阻断）。
- 跨语言协议：01#53、03#4、03#8（Go 29/29、live 1 passed 0.98s、FEC 30.197605ms；仅合成基准）。
- Engineering：04#1、04#3、04#7、04#9、04#10、04#11、04#17（04#3/04#17 部分验证；04#7 F13、04#10 F14/R16、04#11 S3/R17/R18）；workflow 未云端运行。
- UX：05#12（npm 62 tests、build 成功）。

### 3.2 部分完成（11 条）

- 01#11：S3 逐服务逐协议+bypass 快照/仅恢复匹配值；默认 bypass 仍 7 条且未用 SCDynamicStore 选主服务。
- 01#47、05#3：只读 TelemetrySnapshot 小 DTO 已加（model.rs / ffi Record）；无 RTT/loss/path/pq/harq/uptime，无 1 Hz 定时器。
- 02#1：S8 core 只读脱敏 preview API + Android 消费已做；#63 修 `canImport`；**本轮 S7 关闭 M6**（`profiles::extract_links_with_source` 与 `showShareLinkImport` 单入口）；无 `tsubasa://` 深链；Android 部分 JVM 通过，完整未验证。
- 02#6：物理网络回调/1s 防抖/Doze 延迟/乱序 generation 已做；**本轮 F3（NetworkSwitchTest key ethernet）与 F4（pendingGeneration）修复并随 JVM 53 项部分验证**；缺 `setUnderlyingNetworks`。
- 04#2：S4 Go 版本推导已修；Java 仍硬编码 17/21，Gradle 缺 cache cleanup。
- 04#5：native-core 覆盖 Go+tsubasa live，无 Swift/Kotlin；本地 live 1 passed，CI 未运行。
- **04#6：version 从 build.gradle.kts、dispatch tag 必填/正则/存在且与 HEAD+versionName 一致；`native-release.yaml:62` 已有 native-v 标签正则（旧“无独立正则”已纠正），其余 dispatch 输入仍未校验；workflow 未云端。**
- 04#16：SECURITY+CONTRIBUTING，无 CODE_OF_CONDUCT。
- 05#7：RuntimeCard 实时派生；ST7 删除无数据项，内核版本/规则库版本/服务在线仍缺字段。
- 05#10：未连接/直连/无策略组空态与可行动错误 banner（P21 修直连误提示）；单路径仍缺字段。

### 3.3 未实施（53 条）、不采纳（42 条）与已有实现（1 条）

未实施 53 条 = 原「需要适配后落地」37 + 原「需要实验或实机验证」16（原 17 中 02#6 改部分完成）。不采纳 42 条 = 原「不适用」23 + 原「收益不足，暂缓」16 + 原「与当前架构冲突」3；另有原「已有实现，无需重复开发」1 条（02#5）只留回归。逐条原因见 07 总表。

未实施中的特别备注：01#21–25 只有 `docs/research/yamabiko-slugger/07-macos-faketcp.md` 可行性评估（结论本轮不做），无实现；02#12 的 Android 14 foregroundServiceType 在 HEAD 已存在 specialUse、本轮 manifest 未改；02#18 已核实 sing-tun wintun 为 go:embed 内存加载，无需同目录 hash。

### 3.4 验证状态（35 条有代码落地）

- **已验证 7 条**：01#53、03#4、03#8、05#5、05#7、05#10、05#12。
- **部分验证 15 条**：01#11、01#19、01#47、02#1、02#2、02#4、02#6、02#14、02#19、02#23、04#3、04#5、04#16、04#17、05#3。
- **未验证 13 条**：01#1、01#2、01#10、01#17、01#20、01#46、04#1、04#2、04#6、04#7、04#9、04#10、04#11。
- 本轮升级：02#2、02#4、02#6 由未验证→部分验证（Android 临时 JDK JVM 53 项，F1–F4 修复；完整 Android 与真机未验证）；其余不变。未验证/部分验证均不等于验收通过。

## 4. 实际修复的问题

- **本轮 F1–F14、S1–S8（board #119–#134）**：F1 Engine.restoreConnection internal；F2 VpnLifecycleState claimResources 资源失效条件；F3/F4 Android 测试 key 与 pendingGeneration；F5 Hysteria2 端口/fragment 对齐、links.rs hy2 名称与 Go fixture（29 subtests）；F6 sysproxy 字段级 plan/恢复/readback；F7 损坏/不可读 session 记录保留阻断；F8 已删除服务不误报、临时错误保留；F9/F10 macOS DNS 稳定 serviceID/更名/消失/接管/restorePending；F11 TunEngine 过期权限副本重装；F12 SettingsSaveDrainer；F13 verify-macos-native 逐架构 entitlements；F14 Android versionName 全等校验；S1 interopserver /echo 与五节点五载荷 live 断言；S2 AutoSwitch 每次通知重读/generation/任务计数；S3 Windows ProductVersion node helper 精确比较；S4 FEC 重跑；S5 tag 正则/required/checks/hygiene 核实并纠正旧文档；S6 interopserver 删除并 gitignore；S7 profiles::extract_links_with_source + Android showShareLinkImport 单入口，**M6 关闭**；S8 删除仅测试用 reconcileAction、测试驱动生产入口及 AppModel/Platform 接线。
- **第二轮复审修复（R1–R22、S1–S8、M1–M6，board #79–#106）历史**：R11–R14 持久化/恢复顺序与恢复计划、R20 有效项命名、R21 obfs/look/tls 语义拆分与跨语言 preview fixture（后续 F5/R21 名称/端口扩展至 29 subtests）、R22 Geo 按用途校验；macOS R5 父链/提权 shell、R6/R10 开关与唤醒、R7/R8 持久化/接管、R9 netstat 回退、S6 双管道；Android R1 触发来源化、R2 helper、R3 epoch/generation、R4 reported/pending、R21 OBFS/LOOK；Windows S2/M5 ACL 文档与单参、M2 时钟、M4 错误映射、S8 gap；Engineering R15 licenses、R16 tag 校验、R17 版本严格比较、R18 hygiene/checks、R19 验包、M3 去重；tsubasa interop no_pq 与 fixture。M6 在本轮 S7 关闭。
- **macOS**：`TunEngineTests.swift` 现 18 例，含 R5 系统管理父目录（root:admin 0775 放行）与 F11 过期权限副本；S1/P18 安装 setuid 校验（`stat -f '%p' & 07777 == 04755`）与源父链；S6 双管道测试改在 `:316`；R6/S1 开关同步；F12 drain；F9/F10 稳定 serviceID/接管/restorePending；R19/F13 验包脚本；全部未编译/未跑。
- **Android**：`StartupAutoConnect.kt` 触发来源化；`VpnLifecycleState.kt` 跨实例 owner token/resourceOwner/tunFd + F2 资源失效条件；`NetworkPath.kt` pendingGeneration；`NetworkSwitchTest` 17 例；`ShareLinkPreview.kt:121-128` `showShareLinkImport` 单入口（S7）；`ShareLinkPreviewTest` 6、`StartupAutoConnectTest` 13、`RestoreReceiverTest` 3、`VpnConsentTest` 4、`VpnLifecycleStateTest` 14；临时 JDK 下 JVM 53 项通过，完整 Android 未编译/未实机。
- **共享 core**：F6 `sysproxy.rs:334-445` 字段级 plan/写/readback/错误、`:676` 调用、`:1200` 重试测试；F7 `engine/mod.rs:506-525` recover（保留损坏记录）、`:654` 测试；F8 `sysdns.rs:35-117`；F5 `links.rs:74,127-133,166`、`share_link_preview.rs:292,320,353`、`profiles.rs:475-510`、`lib.rs:1525-1546,1630-1634`；S7 预览/导入单入口；R21 `ShareLinkItem{obfs,look}`/`ParsedDetails{obfs,look}`/`parse_tsubasa`；R22 Geo 严格校验保留旧文件。core lib 291 passed/11 ignored。
- **tsubasa / 跨语言**：`cmd/interopserver/main.go:230,236,248` /echo 与 / 204；`tsubasa_live_interop.rs:89,108,181` set_mode(Global)、select_node("PROXY",node)、五节点×五载荷；`tsubasa_share_fixture_test.go` 29 subtests；`loss_workload_test.go` FEC 基准 30.197605ms/7947.7 Mbps；`0004-tsubasa-share-link-fixture.patch` 1429 行；文档 `docs/features/tsubasa.md:132-160,200-203` 与 `docs/features/share-link-nodes.md:21-33`；`docs/development/native-windows.md:46-48` ACL 事实已改。
- **Engineering**：F13 `scripts/verify-macos-native.sh` entitlements（13 cases）；F14 `native-release.yaml:239-247`；S3 `scripts/verify-windows-installer-version.mjs` 与 PowerShell `:320-323`（19 cases）；S5 `native-release.yaml:56-62,96-108,173`、`repo-hygiene.yaml` no paths；R18 checks job 纳入 publish needs；S6 `.gitignore:94-95`；M3 去重；R15 licenses；`native_licenses.py --check` 通过；release.md 更新（本轮 audit2）。
- **UX/Windows**：S8 `Layout.tsx:156-163` gap、M2 共享 `clock.ts`/`use-now.ts`、M4 `engine-error.ts` 单一映射；5 个新前端测试文件；62 tests / build 通过；ACL 5/netwatch 7/tray 2。

## 5. 新发现借鉴点

以下 3 条是审计自扫 yamabiko-slugger 源码得到的、原 01–05 未单列，不进入 131 条统计；本轮均未立项实施：

- **NF-01 RingLogger 有界日志**：yamabiko `windows/crates/tsubasa-core/src/transport/config.rs:329-417`（`DEFAULT_CAPACITY=120`、`MAX_LINE_LEN=320`、`meta`/`snapshot`）对比 po0 `crates/core/src/engine/monitor.rs:20,296-298,461-466,484-503` 的 KEPT=500 全量 clone、无 seq 无单行上限。建议：LogEntry 加 `log_seq`、有界快照并限单行，需适配后落地，中。
- **NF-02 StreamStats 只读统计 DTO**：yamabiko `windows/crates/tsubasa-core/src/stream/conn.rs:44-96`、`transport/engine.rs:577-584` 的 srtt/bandwidth/cwnd/loss/repair 等 35+ 字段；po0 无 StreamStats（全仓 grep 无命中）。建议挂 05#3 TelemetrySnapshot 的只读 DTO，不建测量子系统，需适配后落地，中。
- **NF-03 StreamConn.set_event_observer**：yamabiko `windows/crates/tsubasa-core/src/stream/conn.rs:492-511` 锁外事件回调；po0 无 ObserverFn/set_event_observer 命中。仅当暴露流级读路径时用，需实验或实机验证，弱。

### 5.1 复验缺陷与报告/文档不一致（第三轮，如实记录）

- **S6 行号**：第二轮 S6 把双管道测试写成 `TunEngineTests.swift:246-259`，实际那是 `testInstallScriptExecutesAndInstallsSetuidCopy` 尾部；真实测试为 `:316` `testRunToolDrainsLargeStdoutAndStderrConcurrently`（两子 shell 各写 300 KiB、5s、断言 600 KiB+20B 总长与 STDOUT_END/STDERR_END 标记）。本轮 07 §13 与 08 已改为 :316。
- **M6 状态**：第二轮结论“未完成/仅部分落点”已过时；第三轮 S7 后 `profiles.rs:475-510` 与 `ShareLinkPreview.kt:121-128` 关闭 M6（Android 仅静态，未真实编译）。02#1 仍无深链，实施状态仍部分完成。
- **macOS 计数与“运行时”措辞**：#102 第二轮报 12/8，实测当时 13/7；本轮实测 81（Primary 21、Planner 7、AutoSwitch 2、Wiring 3、TunEngine 18、NetworkPath 16、RecordStore 9、Drainer 2、PrivatePermissions 3）。#132 称 S2 有“真实 PrimarySystemDNSController 运行时开→关→开测试”，但本机无 Swift，XCTest 未编译/未跑；MacOSWiringTests 3 例只是源码断言，文档不得写成已通过。
- **Android 计数**：第二轮报 NetworkSwitchTest 15、VpnLifecycleStateTest 13 已过时；本轮实测 17/14，JVM 总 53（17+14+13+4+2+3）。
- **patch 与 fixture 数**：#128 报 patch 0004 1399 行；#133 追加 15 条 hy2 样例后最终 **1429 行**（2 files/1387 insertions），Go fixture 29 subtests PASS。
- **F8 措辞**：#125 摘要“deleted 返回 Ok(None)”不精确；实际 `read` 把 service_missing 映射为 `Ok(None)`、`restore_with` 读 Ok(None) 返回 Ok；其他 IO 错误/写失败仍 Err 并保留（测试 :203-204）。
- **04#6 旧表述**：旧文“native-release 无独立版本号正则”错误，`native-release.yaml:62` 已有 native-v 正则；R16 只新增 dispatch tag 必填与格式/存在/HEAD/versionName 一致性校验；旧表述已在 07/08 与 §2 纠正。
- **工作树清洁**：第二轮末存在 16,218,697 B 未跟踪 `mihomo/tsubasa/interopserver`；第三轮 S6 已删除并写入 `.gitignore:94-95`，当前不存在。工作树快照 68 tracked（67 文件 + 子模块指针）、75 untracked（-uall；short 119 项）、无 staged、未 commit；`mihomo/upstream` 子模块仍 dirty（HEAD 3f27ef39f8c96bbfbc8b0b9bb10f5c9ef60149d8 未变）。
- **01#17/01#20 旧文**：旧 08 曾漏写 01#17 的 netstat 回退与 01#20 的双管道测试，本轮已分别恢复；旧 §2/§7 ACL 4 例已改为 **5** 例（controller_acl 5、netwatch 7、tray 2，合计 14）。
- **Go 干净副本命令**：`git archive HEAD mihomo/upstream` 因 submodule gitlink 仅导出空目录；本轮用 `git -C mihomo/upstream archive HEAD` 导出后复制 `mihomo/tsubasa` 并 apply 0001–0004；文档命令按可行方式记录。
- **旧历史缺陷均已修**：P16/#62 与 F9/F10、ST1/#69/#77/F2、S8/#63/S7 的源码级缺陷已关闭；仍有平台验证缺口（§2.2）与 §9 残余风险，不能宣布平台验收通过。

## 6. 平台修改范围与工作树快照

- **共享核心**：`crates/core/src/engine/{controller,mod,monitor,process,sysdns,sysproxy}.rs`、`crates/core/src/{lib,links,logfile,model,profiles,settings,tests,util,share_link_preview}.rs`、`whitelist/{client,mod,route}.rs`、`crates/core/Cargo.toml`、`crates/ffi/src/lib.rs`、`crates/core/tests/{tsubasa_live_interop.rs,tsubasa_share_links.rs,tsubasa_share_links.json}`。
- **macOS**：`apps/macos/Sources/Po0Clash/{AppModel.swift,Platform.swift,Bridge.swift}`、`apps/macos/Sources/Po0System/{TunEngine.swift,NetworkPathModel.swift,PrivatePermissions.swift,SystemDNSPlanner.swift,SystemDNSRecordStore.swift,PrimarySystemDNSController.swift,SettingsSaveDrainer.swift,SystemDNSAutoSwitch.swift}`、`apps/macos/Tests/Po0SystemTests/{TunEngineTests,NetworkPathModelTests,PrivatePermissionsTests,SystemDNSPlannerTests,SystemDNSRecordStoreTests,PrimarySystemDNSControllerTests,SystemDNSAutoSwitchTests,SettingsSaveDrainerTests,MacOSWiringTests}.swift`（共 **81** 个 `func test`）、`apps/macos/Package.swift`、`apps/macos/scripts/bundle.sh`、`docs/development/native-macos.md`。
- **Windows**：`apps/windows/src-tauri/src/{main.rs,controller_acl.rs,netwatch_route.rs,tray_text.rs,shell/{commands.rs,mod.rs,netwatch.rs,tray.rs}}`、`tauri.conf.json`、`apps/windows/src/{pages/Home.tsx,pages/Settings.tsx,pages/settings/Cards.tsx,layout/Layout.tsx,lib/chart-scale.ts,lib/connection-status.ts,lib/engine-error.ts,lib/clock.ts,lib/use-now.ts,lib/locales/parts/home.js,lib/locales/parts/settings.js}`、`apps/windows/tests/{chart-scale,connection-status,clock,engine-error,legal-resources}.test.mjs`（5 新文件）、`docs/development/native-windows.md`。
- **Android**：`apps/android/app/src/main/AndroidManifest.xml`、`Engine.kt`、`MainActivity.kt`、`StartupAutoConnect.kt`、`vpn/{Po0VpnService.kt,VpnLifecycleState.kt,RestoreReceiver.kt}`、`ui/{OverrideScreen.kt,SubscriptionsScreen.kt,ShareLinkPreview.kt,AppViewModel.kt}`、`NetworkPath.kt`、`VpnConsent.kt`、`res/values*/strings.xml`、`res/xml/{backup_rules.xml,data_extraction_rules.xml}`、`app/src/test/...`（NetworkSwitchTest 17/VpnLifecycleStateTest 14/VpnConsentTest 4/ShareLinkPreviewTest 6/RestoreReceiverTest 3/StartupAutoConnectTest 13 等）、`app/src/main/assets/licenses/*`（5 文件）。
- **Engineering/docs**：`.github/workflows/`（8 原有 yaml 改动 + 新增 `repo-hygiene.yaml`）、`tool/check_repo_hygiene.sh`、`tool/check_repo_hygiene_test.sh`、`scripts/verify-macos-native.sh`、`scripts/verify-windows-installer-version.mjs`、`tool/verify_macos_native_test.sh`、`tool/native_release_version_test.sh`、`tool/check_comment_density.sh`、`.gitignore`（`.gitignore:94-95` + `/mihomo/tsubasa/interopserver`）、`docs/development/release.md`、根 `SECURITY.md`/`CONTRIBUTING.md`/`NOTICE`/`THIRD_PARTY_NOTICES.md`、`docs/features/tsubasa.md`、`docs/features/share-link-nodes.md`、`mihomo/patches/0004-tsubasa-share-link-fixture.patch`、`mihomo/tsubasa/cmd/interopserver/main.go`、`mihomo/tsubasa/internal/fec/loss_workload_test.go`、`crates/core/licenses.tsv`。
- **研究文档**：`docs/research/yamabiko-slugger/07-implementation.md`、`08-results.md`（本文）。第五轮 audit、第六轮 audit2 与本轮终审 audit2 只改文档（本轮另改 `docs/development/release.md`），未改代码、未 commit/push/tag。
- 不属于本轮修改：`docs/README.md`、`docs/research/yamabiko-slugger/01–06` 等未提交文件，`mihomo/upstream` 子模块 dirty（21 个 tracked 修改 + 多个未跟踪；HEAD 3f27ef39f8c96bbfbc8b0b9bb10f5c9ef60149d8 未改）、`core/Clash.Meta` 未初始化；`mihomo/tsubasa/interopserver` **不存在**（已删除并加入 .gitignore:95）；`mihomo/tsubasa/cmd/interopserver/main.go` 7437B。
- **git status 快照（2026-12-25 本轮）**：`git status --porcelain=v1` 68 tracked 改动（67 个 tracked 文件修改 + 1 个子模块指针）、75 个未跟踪文件（`git status --porcelain -uall`；`--short` 折叠为 119 项）；`git diff --cached` 0 文件；HEAD 567bc17a；未 commit/push/tag。未跟踪最大为研究文档 `docs/research` 与 Android assets 等；`mihomo/tsubasa/interopserver` 旧 16,218,697 B 已删除（`.gitignore:95` 忽略）。

## 7. 测试与验证结果

2026-12-25 第三轮终审复验（audit2）实际执行记录；未执行者明确标注「未验证」。本轮只改文档，未改代码、未 commit。

| 范围 | 实际执行 | 结果 |
|---|---|---|
| core | `cargo fmt -p po0-core -p po0-ffi -- --check`；`cargo clippy --locked -p po0-core -p po0-ffi --all-targets -- -D warnings` | 均 exit 0 |
| core | `cargo test -p po0-core -p po0-ffi` | exit 0：po0-core lib **291 passed / 0 failed / 11 ignored**（共 302，15.97s）；tests/tsubasa_share_links **1 passed**；tests/tsubasa_live_interop 0 passed / 1 ignored；po0-ffi lib **1 passed**；doc-tests 0 |
| core | `bash tool/check_comment_density.sh < /dev/null` | exit 0（全仓） |
| Go / fixture | 干净副本 `/tmp/audit2-r3-go.2gPkim/mihomo/upstream`：`git -C mihomo/upstream archive HEAD` 解包 + 复制 `mihomo/tsubasa` + `bash mihomo/patches/apply.sh` 0001–0004 + `go test ./common/convert -run '^TestTsubasaShareLinkFixture$' -count=1 -v` | APPLY_RC=0；**29/29 subtests PASS**（ok 0.013s）；完整 convert 包 rc0（0.016s）；三方 fixture sha256 均 `d34b6b6297ddf725d4d014a9c124b9549f18142bc63c44a44fcbe685f2a6bb3b`；Go 测试 sha256 `6aee62e6c696a101f8aa1f461c503ad7400f23bfc4b791ee96baf2b60700f725`；patch 0004 **1429 行**；`common/convert` 不需 sibling `../tsubasa` |
| Go / live | `MIHOMO_BIN=/tmp/mihomo-tsubasa-debug cargo test -p po0-core --test tsubasa_live_interop -- --ignored --nocapture` | **1 passed / 0 failed（0.98s）**；五节点 UDP/FEC/丢包/no_pq/TCP × 五组载荷逐字节；日志 /tmp/audit2-r3-live.log |
| Go / FEC | `go test ./internal/fec -run '^TestFECLossWorkload$' -count=1 -v` | **PASS**：packets=25000 payload=1200 lost=2500 delivered=25000 reconstructed=2500 peakDecoder=18000 peakEncoder=2092800 elapsed=30.197605ms throughput=7947.7 Mbps；x86_64 32 线程 AMD Ryzen 9 9950X 16-Core；日志 /tmp/audit2-r3-fec.log |
| Windows | `cargo test -p po0-clash`（Linux 宿主）；`cargo fmt -p po0-clash -- --check` | **14 passed / 0 failed**（controller_acl **5**、netwatch_route 7、tray_text 2）；fmt exit 0；Windows 目标缺 x86_64-w64-mingw32-gcc 未编译 |
| Windows 前端 | `cd apps/windows && npm run typecheck && npm test && npm run build` | typecheck exit 0；**62 tests / 62 pass / 0 fail**（107.97ms）；vite build 575ms |
| macOS | 本机无 `swift`/`swiftc`/`xcodebuild`；grep `func test`：81（SettingsSaveDrainer 2、SystemDNSRecordStore 9、TunEngine 18、MacOSWiring 3、PrimarySystemDNSController 21、NetworkPathModel 16、SystemDNSPlanner 7、SystemDNSAutoSwitch 2、PrivatePermissions 3）；`bash -n apps/macos/scripts/bundle.sh` 与 `scripts/verify-macos-native.sh` 通过；#132 报告的 31 Swift delimiter 0 与 MacOSWiring 源码模拟 14/14 为静态检查，未用 Swift 编译复跑 | Swift 未编译、XCTest 未跑、真实安装脚本/DNS/路径未实机 |
| Android | 临时工具链 `/tmp/po0-kotlin-verify`（Corretto JDK 17.0.21.1.2、Kotlin 2.4.21、JUnit 4.13.2、hamcrest）：编译 6 测试类+6 生产源+AndroidStub，`JUnitCore` 运行 | **OK（53 tests，0.094s）**；NetworkSwitchTest 17、StartupAutoConnectTest 13、VpnConsentTest 4、VpnLifecycleStateTest 14、VpnIntentTest 2、VpnRoutesTest 3；F1 最小复现改 internal 后 rc0；完整 Gradle/Android SDK/Compose/APK 未运行；`git diff --check -- apps/android` exit 0 |
| Engineering | `check_repo_hygiene.sh` exit 0；`check_repo_hygiene_test.sh` **6 cases**；`verify_macos_native_test.sh` **13 cases**；`native_release_version_test.sh` **19 cases**；`CARGO_NET_OFFLINE=true python3 -B tool/native_licenses.py --check` exit 0；`actionlint`（/tmp/tmp.HDglLDIKgU/actionlint）exit 0；`shellcheck` 6 脚本及 `bash -n` 6 脚本 exit 0；`node --check scripts/verify-windows-installer-version.mjs` exit 0；`git diff --check` exit 0 | 本地全部通过；Actions 未云端运行；PowerShell 外层、真机 codesign 验包与 Windows 安装未验证 |
| 交付卫生 | `git status --short`、`git status --porcelain -uall`、`git diff --check`、`git diff --cached` | 68 tracked 改动（67 文件 + 1 子模块指针）；75 untracked（-uall；short 119）；`mihomo/tsubasa/interopserver` 不存在（`.gitignore:94-95`）；`mihomo/upstream` 子模块 dirty；staged 0 文件；未 commit/push/tag |

未做 GUI 视觉截图验证；未跑完整端到端/真机。上表只有实际执行过的结果，未执行者已标注。历史轮次的 273/60/23、284/62/26 与 63 macOS/无 JDK 数字为当时记录，本轮实跑为 291/62/29、Android JVM 53、macOS grep 81、live 1 passed、FEC 30.197605ms。

## 8. 性能对比数据（未实测产品性能）

**未做产品级性能对比**：第一至本轮没有优化前后的基线对比，也没有端到端吞吐、内存或延迟的产品级测量。2026-12-25 复跑的 Tsubasa FEC 合成负载单元测试/benchmark（`go test ./internal/fec -run '^TestFECLossWorkload$' -count=1 -v`）给出 packets=25000 payload=1200 lost=2500 delivered=25000 reconstructed=2500 peakDecoder=18000 peakEncoder=2092800 **elapsed=30.197605ms throughput=7947.7 Mbps**（x86_64、32 线程、AMD Ryzen 9 9950X 16-Core）；它是合成负载测试，不是产品性能对比，不能外推。此前记录的 37.45ms/6409.1 Mbps 未记录主机 CPU，不能直接比较。

## 9. 剩余风险与待实机验证事项

- **总体未验证限制**：无完整端到端实机验证；macOS 无 Swift/Xcode（81 个 XCTest 未编译/未跑）；Android 仅临时 JDK 17+Kotlin 2.4.21 下 JVM 53 项，完整 Gradle/Android SDK/Compose/APK 未验证，无真机/模拟器；Windows 目标缺 x86_64-w64-mingw32-gcc 未编译，无 pwsh；Actions 未云端运行；无真机/模拟器/GUI 截图；产品性能未实测；Go 全量测试/互通构建需要 sibling `../tsubasa`（`common/convert` fixture 不需要）。S2 的“运行时”测试未编译/未运行，#132 报告不能按已跑受理。
- **TunEngine 安装残余（F11/R5）**：源预检到提权 shell `cp` 之间仍有 TOCTOU 窗口（安装脚本只依赖预检结果与自身重验）；root shell **只重验属主/大小/模式/链接数与 SHA-256（三次，:382/:386/:390）**，**不重跑 codesign 与父目录链预检**。过期权限副本（丢 setuid，如 0755）经校验可重装；不可信目录/不安全副本仍拒，失败保留旧。
- **macOS DNS 残余（F7–F10）**：F9/F10 在“其他稳定 ID 服务有记录且 networksetup 读取失败”时保守阻断新目标应用；F8 临时读取/写入错误保留 Err；依赖真实 networksetup 输出与错误文案，未实机验证。F11/F12/S2/S8 全部无 Swift 未编译/未跑。
- **sysproxy 残余（F6/R7–R9/R11–R14）**：macOS networksetup 逐字段写/readback 与 Windows 注册表逐项恢复为 Linux 纯函数/静态核对，macOS/Windows cfg 分支未在目标平台编译；真实 networksetup 服务名/错误文案未验证；R9 netstat 解析失败回退为“第一个 Router 非空的候选接口”启发式（非真实默认路由）。
- **Android 残余（F1–F4/S7/S1）**：Engine/Po0VpnService/ShareLinkPreview/Override/Subscriptions 未纳入真实编译，S7 helper 仅静态；临时 JVM 53 项通过不等同 APK/真机；fail/revoke 锁外复核与副作用之间新 start 交错可能有短暂状态覆盖或一次多余 disconnect（随后 serial worker 收敛）；进程立即被杀可能来不及异步清理；未调用 setUnderlyingNetworks；真机 Wi-Fi↔蜂窝/无网、Always-on/撤销、快速 stop→start、系统销毁重建未验证；界面未直接展示 core warnings 文本。
- **interopserver / live 残余（S1）**：`mihomo/tsubasa/cmd/interopserver/main.go` 用 `reflect/unsafe` 在配置副本设置未导出 `relay.Config.noPQ`（字段/包变化即 `log.Fatal`）；live interop 本轮已跑 1 passed（0.98s），依赖预构建 `/tmp/mihomo-tsubasa-debug` 与 sibling `../tsubasa`；`go build ./cmd/interopserver` 会生成被 .gitignore 忽略的二进制（当前已删除）。
- **Engineering 残余（F13/F14/S3/S5/R15–R19）**：`native-release` 的 `checks` 在干净 runner 上跑 `cargo metadata --locked`（`native_licenses.py`）**需要网络索引**；所有 workflow 未云端运行；PowerShell 外层无 pwsh 未运行；真实 codesign 未运行（fake codesign 覆盖）；`repo-hygiene` 仅本地 `check_repo_hygiene.sh` 通过（6/13/19 cases）；`THIRD_PARTY_NOTICES.md` 仍有 TODO，GPL-3.0 与 PolyForm 组合需单独法务核实。
- **Windows/其他**：`shell/netwatch.rs` 依赖 TUN 别名 `po0-clash`；`default_routes()` 失败返回空使 `uplink()` 为 None，会触发一次 `core.network_changed()`；`controller_acl` 的 SID 读取/ACL 设置与 netwatch 路由 API 为 `cfg(windows)`，Linux 只跑 5/7/2 纯函数；02#14 的文档 ACL 已改（`docs/development/native-windows.md:46-48`：强制覆盖 LISTEN_NAMEDPIPE_SDDL、读回、失败退出）。
- **core/文档残余**：F6/F8 的平台分支未编译；TelemetrySnapshot 无 RTT/loss/path 等字段、无 1 Hz 定时器；`mihomo/upstream` 子模块仍 dirty（非本轮修改，需确认归属）；`git status` 显示 68 tracked + 75 untracked（本轮只改 3 个文档，未提交）。
- **已关闭清单（供对照）**：P23/#77、P16/#62+F9/F10、S8/#63+S7、ST1/#69+#77+F2、M6/S7、旧文档 ACL 4→5、01#17 netstat 回退、01#20 双管道测试（:316）均已处理；未验证/残余项不改变 131 条归类与实施状态计数。**本轮不宣布平台验收通过。**

---

第三轮终审定稿记录：2026-12-25 audit2（board #134 复验；核对第二批修复 F1–F14/S1–S8 与第二轮 R1–R22/S1–S8/M1–M6；重跑 core/Go/live/FEC/前端/Android JVM/工程脚本并记录实测；只改 07/08 与 docs/development/release.md，未改代码、未 commit/push/tag）。
