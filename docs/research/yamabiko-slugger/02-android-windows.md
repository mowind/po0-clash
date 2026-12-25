# yamabiko-slugger Android 与 Windows 调研（02）

> 调研对象：`/home/mowind/repos/yamabiko-slugger`（HEAD `820f6f4`，2026-12-24）。以下 file:line 均相对该仓库。
> 落点判断基于 `docs/development/native-rewrite.md`：Android 是 Kotlin + Compose + VpnService；Windows 是 Tauri 2，应用以管理员直启 mihomo，external-controller 走命名管道，无独立服务。优先级：强＝可直接落地的高收益做法；中＝有明确落点、需少量适配；弱＝只作参考。
> 术语更正：**Yamabiko 没有命名管道 IPC**。控制面是 127.0.0.1 loopback HTTP + 每次启动生成的 Bearer token（`windows/crates/yamabiko-daemon/src/control.rs:573-601`；`windows/crates/yamabiko-app/src/backend.rs:15-18`）。可借鉴的是它的鉴权与输入边界；po0-clash 的命名管道 client 在 `crates/core/src/engine/controller/pipe.rs:151-183`，那里没有可对照的 pipe 鉴权代码。

## Android

1. **深链导入先确认：逐字段展示，对未验 SNI 显式告警**
   - 做法：MainActivity 收到 `tsubasa://` 后只 `NodeConfig.parseImport(data.toString())` 得到 `pendingImportNode`，不自动导入也不自动连接；`intent.data = null` 消费掉 Intent，避免 Activity 重建再次触发。Compose 根在 `pendingImportNode != null` 时显示 `DeepLinkImportConfirmDialog`，列出节点名称、服务器主机、端口、伪装域名或 TLS SNI、传输·伪装、后量子加密；`sniUnverified = !node.isMimicMode && (node.sni.isEmpty() || node.tcpInsecure)` 时用 errorContainer 警示「外层 TLS 证书主机名将无法校验」，Fake-TCP 会回落的提示用 secondaryContainer；「保存后设为当前活动节点」默认只在节点列表为空时勾选，确认才导入。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/MainActivity.kt:162-173`；`android/app/src/main/kotlin/com/theslugger/yamabiko/ui/YamabikoRoot.kt:190-306`（字段/警示 `:248-276`，勾选 `:278-292`，按钮 `:295-303`）。
   - 对 po0-clash 的适用性/落点：po0 Android 目前只在 `ACTION_CONNECT` 上处理 intent（`apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/MainActivity.kt:78-97`），没有 deep link。新建 `activity` intent-filter 时照此走「确认框而非静默导入」；导入成功前的 SNI 未验/跳过校验必须单独警示。落点 `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/MainActivity.kt` 与 `ui/` 根组件。
   - 优先级：强

2. **VpnService 授权流程：prepare→root 静默重试→pending→onActivityResult 续接**
   - 做法：每次连接统一走 `connectWithConsentCheck()`：`VpnService.prepare(this)` 返回 null 直接启动；否则若检测到 root，先 `RootHelper.grantVpnConsentSilently(packageName)` 再 `VpnService.prepare` 复检，成功也直接启动；再不行就置 `pendingConnectAfterConsent = true` 后 `vpnConsentLauncher.launch(consent)`，结果 OK 才 `launchActiveTunnel()`，被拒 `setError("未授予 Android VPN 权限")`。`RootHelper` 先按 `^[a-zA-Z0-9._]+$` 且长度 ≤256 校验包名，再 `su -c "cmd appops set $packageName ACTIVATE_VPN allow && echo OK"`，`waitFor(3, TimeUnit.SECONDS)` 超时 `destroyForcibly()`。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/MainActivity.kt:36`、`:40-50`、`:248-269`；`android/app/src/main/kotlin/com/theslugger/yamabiko/data/RootHelper.kt:12-25`、`:31-53`。
   - 对 po0-clash 的适用性/落点：po0 的 `MainActivity.kt:78-97` 在收到 `ACTION_CONNECT` 时只做一次 `VpnService.prepare`。补一个 pending 标志并在 permission result 里续接，能避免拒绝授权后连接状态丢失、用户按一次只能重来；若 po0 不做 root，只借普通流程，root 分支视为弱参考，但其包名字符串校验是必须照搬的防 shell 注入。
   - 优先级：中

3. **先启动引擎再建 TUN 并抢路由**
   - 做法：`startTunnelBlocking()` 第 1 步先 `stopTunnelInternal()`，随后 `TsubasaEngine(...)` 创建、注册 `PacketDNSInterceptor` 并 `eng.start()`，之后才 `buildTunInterface()` 和 `establish()`；源码注释明确「Start engine first so initial handshake succeeds before hijacking system routes」。失败走 catch→`stopTunnelInternal(msg)`→`stopSelf()`。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/vpn/YamabikoVpnService.kt:174-212`（注释 `:183`，engine start `:203`，build `:210-212`）、`:287-305`。
   - 对 po0-clash 的适用性/落点：在 `Po0VpnService` 的启动前序确认同一顺序：mihomo 可接管之前不要 `establish()` 抢占默认路由，否则出现短暂黑洞/首包丢失；失败时完整回收。落点 `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/vpn/Po0VpnService.kt`。
   - 优先级：中

4. **VpnService 生命周期串行化：单一 service executor + 每次 start 先完整 teardown**
   - 做法：所有 `onStartCommand` 的 CONNECT/DISCONNECT、`onDestroy` 都提交到 `serviceExec` 单线程；`startTunnelBlocking()` 开头无条件 `stopTunnelInternal()`（unregister callback→停 telemetry/DNS→engine.stop→close fd→interrupt reader/writer→清队列→置状态）再重新开局，避免并发的 start/stop 竞态；`stopTunnelInternal` 统一负责回调、线程、fd 的回收。写队列用有界 `ArrayBlockingQueue<ByteArray>(1024)`，满时丢最旧包。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/vpn/YamabikoVpnService.kt:87-102`、`:110-158`、`:174-176`、`:214-267`、`:497-533`。
   - 对 po0-clash 的适用性/落点：po0 已有 `Dispatchers.IO.limitedParallelism(1)` + `latestStart` generation（`Po0VpnService.kt`），思路一致，可对照其 teardown 是否覆盖所有资源；新代码沿用同一序列化纪律，不要再起第二个开始入口。
   - 优先级：弱

5. **Android 路由拆分：API 33+ 用 addRoute(0/0)+excludeRoute；旧 API 用补集**
   - 做法：rule 模式在 API 33+ 调 `addRoute("0.0.0.0", 0)`，再用 `excludeRoute` 排掉 `baseExcludes` 与 `SplitRules.bypassCIDRs(maxPrefixLen=19)`（源码注释：约 1,355 条，覆盖 98.9%，Binder 约 110KB），最后加回 tun 子网；API<33 的 rule 用 `bypassCIDRs(maxPrefixLen=17)` 的 `complementCIDRs`，global 用 `baseExcludes` 的补集。`baseExcludes` 含 127/8、10/8、169.254/16、172.16/12、192.168/16、100.64/10、224/4、server /32。另：永远 `addDisallowedApplication(packageName)` 防回环，DNS 用 `virtualDNSIP`。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/vpn/YamabikoVpnService.kt:368-422`（rule-API33 `:381-397`，旧 API `:398-410`，global `:411-422`）。
   - 对 po0-clash 的适用性/落点：`apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/vpn/VpnRoutes.kt:3-47` 有常量与 `ipv4Excluding()`（仅 API<33 的补集路线）。给 `Po0VpnService.kt:221` 的 builder 加 API≥33 的 `excludeRoute` 分支：用 `addRoute 0/0 + excludeRoute(PO0_APIS 等)` 代替一大堆 `addRoute`，并给 prefix 设上限防 Binder 超限；旧 API 继续现有补集。
   - 优先级：强

6. **setUnderlyingNetworks + 物理网络切换回调**
   - 做法：`registerNetworkObserver` 监听 default-network 与 `NET_CAPABILITY_NOT_VPN`：从候选中优先 WIFI/ETHERNET，否则取第一个；每次变化 `setUnderlyingNetworks(arrayOf(chosen))`（无则 null），并比较网络 handle，变了就 `engine.handleNetworkPathChange()`。回调覆盖 onAvailable/onLost/onCapabilitiesChanged。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/vpn/YamabikoVpnService.kt:432-495`（选网 `:439-463`，setUnderlyingNetworks `:456`，path change `:459-462`，回调 `:465-486`）。
   - 对 po0-clash 的适用性/落点：po0 `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/Engine.kt:392-459` 已有 `NET_CAPABILITY_NOT_VPN` 的 NetworkCallback，但全仓 grep 不到 `setUnderlyingNetworks`。在 `Po0VpnService` establish 后把选中的物理 Network 交给 `setUnderlyingNetworks`，并在切换时调 core 的 network_changed，能修 Wi-Fi↔蜂窝后的回环/黑洞。
   - 优先级：强

7. **分应用直连的数据模型：preset − excluded + custom，仅 RULE 生效**
   - 做法：`AppConfig.effectiveBypassPackages(preset)` 非 RULE 返回空；RULE 下 `bypassCommonApps` 为 true 时先取 `preset − excludedCommonApps`，再并 `customBypassApps`。`setAppBypassed` 同时维护 preset 的 excluded 与 custom 集合。`bypassCommonApps` 默认 true，`CommonBypassApps.packages` 是约 200 个国内高频 app 的 `linkedSetOf`；UI 只在 RULE 模式显示开关和「管理应用分流」按钮。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/model/NodeConfig.kt:354-380`（`effectiveBypassPackages` `:367-376`）、`android/app/src/main/kotlin/com/theslugger/yamabiko/data/NodeStore.kt:175-200`、`android/app/src/main/kotlin/com/theslugger/yamabiko/data/CommonBypassApps.kt:7-97`、`android/app/src/main/kotlin/com/theslugger/yamabiko/ui/SettingsScreen.kt:139-167`。
   - 对 po0-clash 的适用性/落点：只借「preset/自定义/excluded」三层数据模型与「仅规则模式显示」的约束，不要直接拿 `addDisallowedApplication` 当 po0 白名单——po0 的白名单必须走 po0-direct 物理出口（ADR 0012），旁路出 VpnService 会丢语义。落点 `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/ui/WhitelistScreen.kt` 的筛选模型。
   - 优先级：中

8. **应用选择器：IO 线程加载 + 系统应用过滤 + 搜索/置顶/尺寸约束**
   - 做法：`LaunchedEffect` 在 `Dispatchers.IO` 调 `loadInstalledUserApps(packageManager, packageName)`；`getInstalledApplications(GET_META_DATA)` 过滤掉自己，只保留「非 system || updated-system || preset || 有 launcher」；`AppBypassPickerDialog` 的 query 同时匹配 label 与 packageName（lowercase），已勾选排最前，`LazyColumn heightIn(max = 360.dp)` + `key = packageName`，preset 打「常用」标记，packageName 等宽小字。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/ui/SettingsScreen.kt:97-108`、`:448-531`（排序 `:459`、搜索 `:470`、LazyColumn `:474-477`、preset `:504-510`）、`:533-556`。
   - 对 po0-clash 的适用性/落点：po0 的 `WhitelistScreen` 做应用选择时可照抄过滤条件（避免几百个系统条目）、`key=packageName`、已选的置顶；`Dispatchers.IO` 加载避免首屏卡顿。
   - 优先级：中

9. **Quick Settings 磁贴：requestListeningState 驱动刷新 + 完整状态机**
   - 做法：`requestTileRefresh()` 用 `requestListeningState(ComponentName, this)` 让系统重建 tile；`onStartListening → syncTile` 读 `TunnelRuntime.state` 更新 subtitle（无 active node 时显示 unavailable）；`onClick` 按 CONNECTED/CONNECTING→stop，否则 `VpnService.prepare`，能 root 就静默授权后重试 prepare，拿不到 consent 直接 return，最后 start。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/vpn/YamabikoTileService.kt:16-24`、`:28-31`、`:33-61`、`:63-81`。
   - 对 po0-clash 的适用性/落点：po0 已有 `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/vpn/VpnTileService.kt:23`，仅在 `VpnService.prepare != null → openApp()` 前就结束。补 `requestListeningState` 的即时刷新和连接中/已连接/无活动节点三态文案；点击沿用「无授权先打开 app」而非偷偷请求。
   - 优先级：中

10. **Compose 结构：一个 YamabikoRoot 收全部回调，rememberSaveable 的 tab + Scaffold 三 tab**
   - 做法：`YamabikoRoot` 的签名是全部动作 lambda（无状态展示层），`selectedTab` 用 `rememberSaveable`；`Scaffold` 的 TopAppBar title 随 tab 变并带主题切换，底部 `NavigationBar` 3 个 `NavigationBarItem`（运行/节点/设置），`when(selectedTab)` 分发三个 Screen；snackbar 与 lastError 用 `LaunchedEffect`，`pendingImportNode` 弹确认框。`YamabikoTheme` 从 `ShinkansenLine` 的 darkHex/lightHex 生成完整 Material color scheme。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/ui/YamabikoRoot.kt:56-186`；`android/app/src/main/kotlin/com/theslugger/yamabiko/ui/theme/Theme.kt:11-58`。
   - 对 po0-clash 的适用性/落点：po0 已有完整 Compose 壳（`ui/App.kt` 等），只参考「回调提升到根、对话框状态放根」；不要照搬三 tab 布局或 Shinkansen 配色（po0 的 UI 规范是 FlClash 0.9.3 对齐）。
   - 优先级：弱

11. **非 root Android 的 tsubasa 配置降级：faketcp→tcp，look 强制 SNI**
   - 做法：`NodeConfig.toTunnelConfig()` 把 `"faketcp" -> "tcp"`、`"faketcp-auto" -> "auto"`（注释：Non-root Android VpnService lacks CAP_NET_RAW for Fake-TCP）；`effLook` 非空时令 `tcpSNI=lookName`、`obfsEnabled=false`、`pqEnabled=true`。另有 `usesFakeTCPFallbackOnAndroid` 供深链确认框提示。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/model/NodeConfig.kt:43-52`、`:128-172`（`faketcp` 映射 `:136-142`，look `:150-159`）；`android/app/src/main/kotlin/com/theslugger/yamabiko/ui/YamabikoRoot.kt:248-261`。
   - 对 po0-clash 的适用性/落点：po0 的 tsubasa outbound 在 Android 上若无 CAP_NET_RAW 也会失败。在 Android 的配置生成层做同样的 transport 降级与 SNI 强制（并告知用户）；落点 `crates/core` 的 tsubasa 配置构造或 `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/Engine.kt`。
   - 优先级：中

12. **前台通知的 Android 14 类型：FOREGROUND_SERVICE_TYPE_SPECIAL_USE**
   - 做法：`promoteToForeground()` 在 API 34+ 用 `ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE` 调 `startForeground`；`startForeground` 前清旧通知；通知常驻。
   - 证据：`android/app/src/main/kotlin/com/theslugger/yamabiko/vpn/YamabikoVpnService.kt:550-584`（`:579-583`）。
   - 对 po0-clash 的适用性/落点：po0 targetSdk 35 的 VpnService 必须给对 foregroundServiceType 与配套权限；比照其 manifest 和 `Po0VpnService` 的 startForeground 调用检查。
   - 优先级：中

13. **Android 测试：SecurityHardeningTest 把安全断言写成纯 JVM 单测（但 CI 没跑 app 单测）**
   - 做法：app 侧唯一测试 `SecurityHardeningTest.kt`（124 行）3 个 `@Test`：`nodeConfigAndAppConfigToStringRedactPassword`（toString 必须 `***` 脱敏密码）、`nodeConfigUriRoundTripLookIpObfsAndFakeTcpFallback`（URI 往返 + look + fakeTCP 降级）、`rootHelperPackageNameValidationBlocksShellInjection`（拒绝 `; id`、`&& rm -rf /`、`$()`）。build.gradle.kts 配 JUnit5。
   - 证据：`android/app/src/test/kotlin/com/theslugger/yamabiko/SecurityHardeningTest.kt:14-40`、`:42-105`、`:107-123`；`.github/workflows/ci.yml:59-89` 只跑 `./gradlew :tsubasa-core:test :app:compileDebugKotlin --no-daemon --console=plain`（`:89`）——**app 的 `test` 任务没被 CI 执行**。
   - 对 po0-clash 的适用性/落点：这三类断言（日志/toString 脱敏、URI roundtrip、字符串进 shell 前的验证）便宜且直接可转为 po0 Android 单测；加测试时把 `:app:testDebugUnitTest` 也纳入 CI，否则等于没写。
   - 优先级：中

## Windows

14. **loopback HTTP 控制面的 token 模型：每次启动随机 256-bit，所有端点恒时校验，token 文件受保护**
   - 做法：控制服务器只 `TcpListener::bind(127.0.0.1:port)`（仅 loopback），启动时 `OsRng` 32 字节→64 hex token（`generate_control_token`），进程退出前删除自己写的 token 文件；service 用 `%ProgramData%\Yamabiko\control.token`，用户 daemon 用 `%LOCALAPPDATA%\Yamabiko\control.token`；写文件用 create_new 临时文件 + rename、Unix 0600、拒 symlink/reparse point、只删自己拥有的；`Authorization: Bearer` 的 `constant_time_eq` 对所有端点（含 `/health`）都要求。固定端口 service 19301 / user daemon 19302，另有端口候选。
   - 证据：`windows/crates/yamabiko-daemon/src/control.rs:25-52`、`:55-76`、`:78-153`、`:573-601`、`:856-874`；`windows/crates/yamabiko-app/src/backend.rs:15-21`。
   - 对 po0-clash 的适用性/落点：Yamabiko 用的是 loopback HTTP，不是命名管道。po0 的 pipe client 是 `Controller::new(Endpoint::Pipe(name), String::new())`（`crates/core/src/engine/controller/pipe.rs:183`），pipe 名随机（`crates/core/src/engine/mod.rs:88`）但没有 bearer。可把「每次启动新 credential、所有请求验证（含低成本健康端点）、恒时比较、凭据文件权限/链接检查」搬到 pipe 的握手或 ACL 设计里；loopback 专属的 Host/CSRF 除外。
   - 优先级：强

15. **HTTP 边界校验：Host 白名单、Origin/Sec-Fetch 一律 403、Content-Length 上限、16KB header 上限**
   - 做法：`handle_http_conn` 用 `MAX_HEADER_BYTES=16*1024`、`MAX_BODY_BYTES=2*1024*1024`、10 秒读超时；只要出现 `Origin` / `Sec-Fetch-Site` / `Sec-Fetch-Mode` / `Sec-Fetch-Dest` 任一就 403（挡浏览器 CSRF/DNS rebinding）；Host 必须等于 `127.0.0.1:{port}` 或 `localhost:{port}`（`is_allowed_host_header`）；拒绝重复 Host/Auth/Content-Length、拒绝 Transfer-Encoding，Content-Length 必须纯数字且 ≤MAX；不存在的端点 404；拒绝请求不进入 JSON 解析。测试覆盖 401/403/400/413。
   - 证据：`windows/crates/yamabiko-daemon/src/control.rs:18-19`、`:636-641`、`:643-1117`（Origin/Sec-Fetch `:730-746`，Host/长度 `:830-854`，auth `:856-874`，路由 `:922-1095`）。
   - 对 po0-clash 的适用性/落点：po0 的 Windows 控制走命名管道，这套 HTTP 主机/浏览器边界不能直接套；但若 po0 保留任何 loopback 调试口或本地 API，照单全收。纯函数 `is_allowed_host_header` 的边界测试可直接转成 po0 HTTP 服务的测试模板，优先级中。
   - 优先级：中

16. **入口请求先做严格 schema 校验，服务端不允许“相信本地调用方”**
   - 做法：`validate_connect_request` 在碰 WinTun/netsh/listener 之前检查：mode ∈ proxy|tun；socks/http 端口只能是 0 或 ≥1024；routing ∈ rule|global；host 字符集/长度、port 范围；`parse_strict_tun_cidr`（8..=30，拒 loopback/unspecified）；`parse_strict_ipv4_dns`（≤8 个，拒 127/0/224）；mtu 576..=1500；sni/look_name 字符集；transport ∈ auto|udp|tcp|faketcp|faketcp-auto；look ∈ quic|tls 且非空时必须 look_name。测试用 8 个恶意 `/connect` payload 断言 400。
   - 证据：`windows/crates/yamabiko-daemon/src/control.rs:156-224`（`validate_connect_request`）；`windows/crates/yamabiko-daemon/src/tun_win.rs:82-111`、`:114-135`；`windows/crates/yamabiko-daemon/src/control.rs:1211-1250`。
   - 对 po0-clash 的适用性/落点：po0 的 `crates/core` named-pipe controller 收到 `external-controller` JSON 时也应做同等 range/字符集校验再写 config/启动内核；把「所有入口都验、验前不动作」写成共同规则。落点 `crates/core/src/engine/controller/` + config。
   - 优先级：强

17. **Windows Service 的安装安全：ProgramFiles 白名单路径 + 反复验 wintun + TOCTOU 再验**
   - 做法：`install_service` 顺序：先 `verify_wintun_sha256(src)`（在停旧服务之前）→ `optional_windivert_pair`（必须成对）→ `ensure_safe_service_dir`（canonicalize，创建前后 `reject_symlink_or_reparse`，canonical 必须是 ProgramFiles 前缀；`resolve_service_dir_from` 拒 `..`、NUL、CR、LF）→ 停并删旧服务 → 复制 exe+wintun → **再验 staged wintun** 防 TOCTOU → ServiceInfo(OWN_PROCESS, AutoStart, `--service`, LocalSystem) → create service → start。`uninstall_service` 停删、删 token、按条件清目录。
   - 证据：`windows/crates/yamabiko-daemon/src/service_win.rs:24-68`、`:99-150`、`:205-266`、`:268-294`；测试 `:364-375`。
   - 对 po0-clash 的适用性/落点：po0 的 Windows 方案是无独立服务（应用管理员直启 mihomo），不要为了抄而加 Service。可借的是安装器/更新器的路径守卫与「停旧服务前验、复制后再验」的顺序；落点 `apps/windows/src-tauri/src/shell/` 的安装/更新命令与 NSIS script。
   - 优先级：中

18. **wintun.dll 固定 SHA-256、只从 exe 同目录动态加载、拒绝 PATH 劫持**
   - 做法：`EXPECTED_WINTUN_AMD64_SHA256` 写死；`verify_wintun_sha256` 先拒 symlink/非普通文件再读，比对失败带预期/实际值；`load_wintun` 只认 `current_exe().parent()/wintun.dll` 并 `wintun::load_from_path`；`resolve_netsh_path_from` 只用 SystemRoot 推出的 `C:\Windows\System32\netsh.exe`，不走 PATH；测试覆盖篡改 hash/CIDR/netsh 路径。
   - 证据：`windows/crates/yamabiko-daemon/src/tun_win.rs:7-11`、`:29-47`、`:52-72`、`:602-612`、`:844-892`。
   - 对 po0-clash 的适用性/落点：po0 若继续用 mihomo 自带 TUN 适配，仍可在安装/启动前复核 wintun 文件；自写 TUN 层时直接照这个 loader 的信任模型（同目录、不搜 PATH、固定 hash）。
   - 优先级：中

19. **Windows TUN 路由编排：物理网关 /32、LAN bypass、0/1+128/1 低 metric、IPv6 sink，并每 1.5s 跟网关变化**
   - 做法：`install_all_routes`：server /32 走物理网关 metric 5；`LAN_BYPASS_CIDRS` 5 条（10/8、172.16/12、192.168/16、169.254/16、100.64/10）；rule mode 的 `SplitRules::bypass_cidrs(32)` 经 `add_ipv4_route`（in-process iphlpapi，注释 ~50ms）；`0.0.0.0/1` + `128.0.0.0/1` 走 WinTun metric 1；IPv6 `2000::/3` 走 netsh `store=active` + `Refuser6`。`split_v4_and_refuse_v6` 对 v6 SYN 回 RST（不黑洞）。`WindowsTunDevice::start` 每 1500ms 对 `find_physical_default_gateway` 结果比对，变则重装路由并 `engine.handle_network_path_change()`；`clear_routes` 用 `DeleteIpForwardEntry2`。
   - 证据：`windows/crates/yamabiko-daemon/src/tun_win.rs:18-24`、`:187-206`、`:408-423`、`:503-568`、`:614-649`、`:666-688`；测试 `:798-892`。
   - 对 po0-clash 的适用性/落点：po0 Windows TUN 要求保留完整默认路由，照「/1 对 + 最低 metric」可把全部 v4 流量收进 TUN 而不改写原默认路由；「网关变了才重装+通知 core」可替换 `apps/windows/src-tauri/src/shell/netwatch.rs:11,31,58` 现在 5 秒 `GetBestRoute2` 的粗粒度探法；IPv6 sink+RST 比静默丢弃更好诊断。
   - 优先级：强

20. **smoltcp 用户态网络栈：无需管理员/TUN 的 Proxy 模式回退**
   - 做法：`UserspaceNetStack` 用内存 L3 IPv4 虚拟 NIC（`VirtualIpDevice`，Medium::Ip，MTU 可设）接 `smoltcp 0.12`（features：std、medium-ip、proto-ipv4、socket-tcp、socket-tcp-cubic、socket-udp、assembler-max-segment-count-16）；`control.rs:391-443` 的 proxy 模式起 `UserspaceNetStack::start` → `engine.start(...push_packets)` → `LocalProxyServer::start`（SOCKS5/HTTP）；`proxy.rs:60-64` 说明优先走原生 `TsubasaStream`，`engine.streams_available()` 为 false 时回退 `UserspaceNetStack`。文档称 Zero-Admin Proxy Mode，Windows/macOS 相同。
   - 证据：`windows/crates/yamabiko-daemon/src/netstack.rs:119-128`、`:13-74`；`windows/crates/yamabiko-daemon/Cargo.toml:13`；`windows/crates/yamabiko-daemon/src/proxy.rs:60-64`；`windows/crates/yamabiko-daemon/src/control.rs:391-443`。
   - 对 po0-clash 的适用性/落点：po0 的 Windows mihomo TUN 需管理员且每启动 UAC；可把「无管理员时退到仅本地 SOCKS/HTTP 代理」当 UX 回退选项（非核心路径）。需要自研用户态 TCP 栈时才值得抄，优先级中。
   - 优先级：中

21. **WinDivert 只做可选动态 FFI：同目录、非 symlink、可选 hash、无 PATH 回退、不能加载就降级**
   - 做法：头注释写清 WinDivert 因 LGPLv3/GPLv2 不进 repo，只从 `current_exe().parent()` 加载用户自带的 `WinDivert.dll`+`WinDivert64.sys`（必须成对、regular non-symlink、可选 SHA-256），Windows service 才有权限；`LoadLibraryExW(LOAD_WITH_ALTERED_SEARCH_PATH)` + `GetProcAddress(WinDivertOpen/Recv/Send/Shutdown/Close)`；`probe_windivert_availability` 返回不可用原因（非管理员/缺文件）；失败退回 UDP/TCP-TLS 并显示原因。
   - 证据：`windows/crates/yamabiko-daemon/src/faketcp_win.rs:3-18`、`:56-76`、`:78-147`、`:158`、`:285-289`；测试 `:453-494`。
   - 对 po0-clash 的适用性/落点：只有 po0 自己做 Fake-TCP 时才相关（否则 mihomo 已包含）。可借「可选依赖不进仓库 + 明确降级原因 + 不 PATH 搜索」三原则。
   - 优先级：弱

22. **GPUI 应用结构：single-instance、托盘线程 mpsc、400ms snapshot 刷新、显式退出钩子**
   - 做法：`main.rs` 先 `acquire_single_instance()`，`Backend::new()` 后起 tray thread + mpsc channel；Windows 用 `QuitMode::Explicit`，`on_app_quit` 调 `backend.shutdown_cleanly()`；每 400ms 的 loop 读 TrayCommand（OpenWindow/ToggleConnection/Quit）并 `view.refresh_snapshot`；窗口 1020x720，min 820x580。UI 的 `render` 从 `Palette::resolve(...)`→三 tab→侧栏 196px；无动画/无快捷键。
   - 证据：`windows/crates/yamabiko-app/src/main.rs:23-35`、`:48-75`、`:79-127`；`windows/crates/yamabiko-app/src/ui.rs:2393-2461`。
   - 对 po0-clash 的适用性/落点：po0 Windows 是 Tauri 2，不照搬 GPUI；可借「托盘事件走 mpsc 到唯一 UI 线程 / 单一 UiSnapshot 400ms 刷新 / 显式 Quit 必须走 shutdown_cleanly」的流程。
   - 优先级：弱

23. **系统代理的两道保险：dirty 标记启动恢复 + shutdown 先关代理再 disconnect**
   - 做法：`Backend::new` 和启动/重连路径调 `win_platform::recover_system_proxy_if_dirty()`（标记文件 `app_data_dir()/sysproxy.active` 存在即恢复此前被改的系统代理）；`shutdown_cleanly()` 先 `set_system_proxy(false, HTTP_PORT)`，再 2 秒超时 POST /disconnect，非 service 端口再 1 秒 POST /shutdown 并 kill child。`set_system_proxy` 可重复调用。
   - 证据：`windows/crates/yamabiko-app/src/win_platform.rs:67`、`:99-146`；`windows/crates/yamabiko-app/src/backend.rs:202`、`:618-644`、`:850`、`:1008`。
   - 对 po0-clash 的适用性/落点：po0 Windows 若操作系统代理，必须把「异常的全局状态恢复」做成启动时自愈，而不是只在正常退出时清；对应 `apps/windows/src-tauri/src/shell/` + startup 流程。
   - 优先级：中

24. **NSIS 安装器：admin、固定 AppId、打包全部 license，UninstallRun 先 --uninstall-service 再清目录**
   - 做法：`windows/installer/yamabiko.iss` 设 `PrivilegesRequired=admin`、`ArchitecturesAllowed=x64compatible`、`Compression=lzma2/max`、`CloseApplications=yes`、`RestartApplications=no`、固定 AppId；[Files] 收 `Yamabiko.exe`、`yamabiko-daemon.exe`、`wintun.dll`、LICENSE/NOTICE/THIRD_PARTY_NOTICES/WINTUN-LICENSE；[UninstallRun] 先跑 `{app}\yamabiko-daemon.exe --uninstall-service`（runhidden），[UninstallDelete] 再删 `{app}\Service` 与 `{commonappdata}\Yamabiko`；不打包 WinDivert。
   - 证据：`windows/installer/yamabiko.iss:17-37`、`:45-52`、`:62-67`。
   - 对 po0-clash 的适用性/落点：po0 有自己的 NSIS 安装器，可照它的卸载顺序借：先调用 daemon 的卸载子命令（若采用服务/守护进程）再删目录，别留下已注册服务；license 文件全量打包也符合 po0 已有版权合规要求。
   - 优先级：中

25. **Windows 测试：用 1 个端到端 HTTP 边界测试 + 路由纯函数 + 文件验证测试锁住关键攻击面**
   - 做法：`control.rs:1134-1279` 的 `control_server_enforces_auth_host_origin_sec_fetch_body_and_input_validation` 一条 async 测试打 401/错 token 401/evil Host 403/Origin 403/Sec-Fetch-Site 403/负 CL 400/超大 CL 413/localhost 200/8 个恶意 /connect 400/合法 look+faketcp-auto 通过；`tun_win.rs:799` 的 `tun_win_splits_ipv4_and_refuses_ipv6_tcp_syn_with_rst` 和 `:844` 的 helper 测试；`faketcp_win.rs:453`；`service_win.rs:364`。CI `windows-rust-test` 跑 `cargo test --locked -p tsubasa-core` + `-p yamabiko-daemon` + `cargo check --locked --workspace`（`.github/workflows/ci.yml:91-121`）；无 `yamabiko-app` 测试。
   - 证据：上述 file:line；`.github/workflows/ci.yml:91-121`。
   - 对 po0-clash 的适用性/落点：po0 的 Windows 侧可照「服务端边界请求逐条 401/403/400/413 断言」写一组 unit；`tun_win.rs` 的路由/CIDR/DNS/netsh/wintun hash 测试可直接改写成 po0 core 的测试。
   - 优先级：中

26. **UAC：ShellExecuteW runas 直接调 daemon exe（不经 cmd）**
   - 做法：`install_windows_service_uac()` 用 `ShellExecuteW`，verb `"runas"`，file=`daemon_binary_path()`，parameters `"--install-service"`，`SW_HIDE`；返回值 ≤32 报「管理员授权被取消或启动服务安装失败」，无 `cmd.exe` 字符串拼接。
   - 证据：`windows/crates/yamabiko-app/src/win_platform.rs:162-183`；`windows/crates/yamabiko-app/src/backend.rs:600`、`:672`。
   - 对 po0-clash 的适用性/落点：po0 自己以管理员运行；若安装时加 helper/service，可用这个无 shell 插值的提权模板。
   - 优先级：弱

27. **固定端口优先、冲突时逐候选临时端口，daemon 身份按端口判断**
   - 做法：`SERVICE_PORT=19301`、`USER_DAEMON_PORT=19302`，`FALLBACK_USER_DAEMON_PORTS=[29302,…,39402]`、`FALLBACK_PROXY_PORTS` 8 个；`pick_available_local_port` 逐个 `bind(127.0.0.1)` 试到可用，最后 port 0；`ensure_daemon_for_mode` 先 ping service，再试用户 daemon，最后 spawn；`control_token_path(port == SERVICE_PORT)` 决定读 service 还是 user token。
   - 证据：`windows/crates/yamabiko-app/src/backend.rs:15-38`、`:663-712`、`:524-551`。
   - 对 po0-clash 的适用性/落点：po0 的控制走命名管道不需要端口；但可选本地 SOCKS/HTTP 出口用同型「固定优先、候选回退、bind 试探」可避免与其它代理抢端口。
   - 优先级：弱

## Top 5

1. **Android API33+ 的 excludeRoute 路由拆分（#5，强）**——直接改 `VpnRoutes.kt`/`Po0VpnService.kt` 的 builder，解决 Binder 路由上限。
2. **Android `setUnderlyingNetworks` + `handleNetworkPathChange`（#6，强）**——po0 目前缺，网络切换回环/黑洞的现成补法。
3. **Android 深链先确认（#1，强）**——po0 完全没 deep link，确认框的安全字段/告警可直接当验收口径。
4. **Windows 控制面边界清单（#14–#16，强）**——token 恒时校验、Host/Origin/Sec-Fetch/CL 校验、入口严格 schema，映射到 po0 的命名管道 controller（不是 pipe 实现）。
5. **Windows 路径与 wintun 的信任链（#17–#19，强）**——ProgramFiles 路径守卫、staged wintun 再验、只同目录加载与 /1 路由编排，作为安装/TUN 的 fail-closed 基线。
