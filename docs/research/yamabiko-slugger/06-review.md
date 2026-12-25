# yamabiko-slugger 借鉴报告可行性复核

原报告适合作为源码索引。建议先做本地权限隔离、发布包核验和分享链接一致性测试，再试点只读诊断。暂缓 macOS Fake-TCP、全局 IPv6 拒绝和链路评分。

复核于 2026-12-25。源仓为 Yamabiko v3.2.0 `820f6f4`，本仓为 po0-clash `567bc17a`，mihomo 为 `3f27ef39` 加工作区补丁。指向 mihomo 子模块内文件的行号以本地应用补丁后为准。[总览](README.md)的 131 条和强 30 条、中 77 条、弱 24 条的计数正确。本次聚焦 12 项精选和各篇强项，按相同实现合并评审。以下为静态核对和建议的验收条件，未跑设备、构建或发布。文中编号对应原笔记。

## 先修正四个会改变排期的判断

- **Android 路由已经实现（02 #5–6）。** [VPN 构建器](../../../apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/vpn/Po0VpnService.kt#L221-L234)已从 API 33 起用默认路由加排除，旧版用补集。[两个必排地址](../../../apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/vpn/VpnRoutes.kt#L9-L11)必须精确保留为 `/32`。[源端的 /19 上限](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/android/app/src/main/kotlin/com/theslugger/yamabiko/vpn/YamabikoVpnService.kt#L381-L403)针对大规模地区表。[现有切网逻辑](../../../apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/Engine.kt#L558-L589)已合并事件，经[共享内核](../../../crates/core/src/lib.rs#L2399-L2420)通知出站和加白任务。按 [Android 官方实现](https://raw.githubusercontent.com/aosp-mirror/platform_frameworks_base/master/core/java/android/net/VpnService.java)，`setUnderlyingNetworks` 声明 VPN 实际使用的网络，默认网络可用 `null`。它不绑定套接字，也不能据此承诺修复断流。先测 Wi-Fi、蜂窝、无网恢复时的实际出口、加白和重复重连次数。

- **macOS 控制请求不经过 URLSession（01 #8）。** [主窗口](../../../docs/adr/0022-verge-rev-and-flclash-ui.md#L13-L19)用 WKWebView，Swift 与 Rust 同进程。[桌面 mihomo 是子进程](../../../crates/core/src/engine/mod.rs#L202-L215)，内核用[Unix 套接字](../../../crates/core/src/engine/controller.rs#L107-L131)控制。[源端的 URLSession 设置](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoMacApp/MacAppState.swift#L149-L153)在这条路径上没有作用。另开的 TCP 控制口[默认关闭](../../../crates/core/src/options.rs#L233)。

- **Fake-TCP 需要独立立项（01 #21–25）。** [Darwin 后端](../../../mihomo/tsubasa/internal/faketcp/raw_other.go#L3-L15)返回不支持，[本仓出站](../../../mihomo/patches/0002-tsubasa-outbound.patch#L1858-L1863)也拒绝接口路由或 TUN。[系统代理模式](../../../apps/macos/Sources/Po0Clash/AppModel.swift#L268-L275)用普通包内进程。源端[多个连接共享固定 PF anchor](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoDaemon/FakeTCPTransport.swift#L847-L885)，释放时清空该 anchor，不能据每连接有令牌就认定规则彼此隔离。

- **保持路由由 mihomo 管理（01 #16、#28，02 #17–19）。** [源端自行读取 utun](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoDaemon/UTUNDevice.swift#L166-L184)。本仓[系统代理模式关闭 TUN，桌面 TUN 启用自动路由](../../../crates/core/src/config.rs#L621-L648)，[Darwin 拨号器](../../../mihomo/upstream/component/dialer/bind_darwin.go#L14-L28)已有接口绑定，[IPv6 可以启用](../../../mihomo/upstream/config/config.go#L1680-L1685)。不叠加两条 /1 或统一拒绝 IPv6。Windows [打包 mihomo](../../../apps/windows/src-tauri/tauri.conf.json#L45-L52)并[委托 sing-tun](../../../mihomo/upstream/listener/sing_tun/server_windows.go#L9-L17)，先核实实际依赖加载方式，再决定是否需要[同目录 DLL 校验](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/windows/crates/yamabiko-daemon/src/tun_win.rs#L602-L611)。

## 建议优先排期

### 本地控制权限与安装完整性（01 #1–3，02 #14–16）

02 第 14 条用[管道测试桩](../../../crates/core/src/engine/controller/pipe.rs#L177-L184)推断生产环境没有凭据。实际[生产端生成随机密钥](../../../crates/core/src/engine/mod.rs#L87-L103)，[客户端发送 Bearer](../../../crates/core/src/engine/controller.rs#L150-L158)。关键在接收端。[Yamabiko 在 HTTP 服务端校验](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/windows/crates/yamabiko-daemon/src/control.rs#L856-L874)，mihomo 的[鉴权中间件](../../../mihomo/upstream/hub/route/server.go#L119-L123)仅在密钥非空时生效，[Unix 和管道监听](../../../mihomo/upstream/hub/route/server.go#L282-L324)均传空值。优先验证系统访问权限。

- Windows 的[默认管道权限](../../../mihomo/upstream/adapter/inbound/listen_windows.go#L13-L31)允许本机 Users 组和 SYSTEM 读写。应限定实际运行身份和必要系统主体，验收当前用户可用、其他普通用户被拒。macOS 的 Unix 套接字会设为 0666，应核对父目录权限，覆盖[长路径回退](../../../crates/core/src/engine/mod.rs#L60-L69)，确保回退路径也在应用私有目录。是否已能跨账户访问须在目标系统验证。
- 安装时借鉴[源文件预检](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoMacApp/MacAppState.swift#L391-L421)和[暂存复验](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoMacApp/MacAppState.swift#L469-L477)。本仓[已有暂存替换和事后比对](../../../apps/macos/Sources/Po0System/TunEngine.swift#L16-L50)。新增检查应覆盖复用旧文件，拒绝链接，验证父目录所有权与可写权限，在受控目录核对暂存摘要后才授予 4755 并替换。失败保留旧版。[ad-hoc 签名](../../../apps/macos/scripts/bundle.sh#L131-L133)只能辅助检查完整性，不能证明发布者身份。
- [源端先验证再连接](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/windows/crates/yamabiko-daemon/src/control.rs#L155-L173)的做法适合[共享设置入口](../../../crates/core/src/lib.rs#L802-L835)。例如非法路由前缀应在保存前报错，不触发重载。

### 发布包检查（04 #3、#7、#10–12、#17）

[原生发布流程](../../../.github/workflows/native-release.yaml)已有[版本校验](../../../.github/workflows/native-release.yaml#L26-L54)、三端构建、[冒烟测试依赖、草稿和校验和](../../../.github/workflows/native-release.yaml#L259-L290)。原文“Actions 只管 macOS”不符合当前发布流程。建议只补以下差距。

- 参考源端[按标签检出](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/.github/workflows/release.yml#L44-L53)和[仅发布任务可写](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/.github/workflows/release.yml#L416-L426)。本仓[工作流整体可写](../../../.github/workflows/native-release.yaml#L11-L20)，手动输入的标签只对版本字符串。应校验所选提交与标签一致，所有任务绑定同一提交。标签不匹配时在构建前失败。
- [现有许可证清单](../../../crates/core/src/licenses.rs#L8-L24)列出了 tsubasa，[自动检查](../../../tool/native_licenses.py#L16-L47)只覆盖 po0-ffi 的 Rust 依赖。借鉴[源端随包带声明](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/.github/workflows/release.yml#L390-L400)，解包核对 APK、Windows 安装内容和 macOS ZIP 中的[许可条款或网址](../../../mihomo/tsubasa/LICENSE#L30-L38)与[Required Notice](../../../mihomo/tsubasa/NOTICE#L1)。存在性检查不能判定 GPL 与非商业条款组合分发的许可兼容性，应单独核实授权。
- macOS [打包脚本](../../../apps/macos/scripts/bundle.sh#L121-L135)已验证签名，可加解压后的版本、架构和嵌套二进制校验。只查实际依赖的权限项。没有明确要定期更新的仓内规则快照时，暂缓周更机器人。

### 分享链接先预览再导入（02 #1、#11，03 #3）

源端[消费 Intent 后暂存](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/android/app/src/main/kotlin/com/theslugger/yamabiko/MainActivity.kt#L162-L173)，[确认前提示传输风险](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/android/app/src/main/kotlin/com/theslugger/yamabiko/ui/YamabikoRoot.kt#L248-L273)。先用于本仓[粘贴入口](../../../apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/ui/SubscriptionsScreen.kt#L117-L119)。预览不写盘、不连接，确认才[导入并按需重载](../../../crates/core/src/lib.rs#L1518-L1564)。按[实际 TLS 分支](../../../mihomo/upstream/adapter/outbound/tsubasa.go#L1868-L1884)区分未用外层 TLS 和跳过证书验证。带 via 的链接[不能直接改成 tcp 或 auto](../../../mihomo/upstream/common/convert/tsubasa.go#L62-L66)。

**补一组跨语言回归样例。** 两条同名 A 的链接，第一条含无效的 `transport=quic`，第二条合法。[Rust 命名](../../../crates/core/src/links.rs#L10-L28)只对这类链接[取地址与名称](../../../crates/core/src/links.rs#L62-L70)，按代码会列 A 和 A-01。[Go 先校验](../../../mihomo/upstream/common/convert/converter.go#L711-L744)，[跳过无效传输](../../../mihomo/upstream/common/convert/tsubasa.go#L10-L20)后才[分配名称](../../../mihomo/upstream/common/convert/converter.go#L1010-L1015)，只剩 A。验收应比对导入数量、显示名称、重命名和删除所指向的实际节点。

另测[源端会导出的参数](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/packages/YamabikoShared/Sources/YamabikoShared/NodeConfig.swift#L229-L246)。本仓[转换器](../../../mihomo/upstream/common/convert/converter.go#L711-L1147)未映射 `pq=0`、`faketcp=端口` 和 `hop=范围`。预览应列出未生效的字段名，隐藏凭据。不要把端口范围解释为[本仓按秒换会话](../../../docs/features/tsubasa.md#L74)。

## 验证后再做

### 协议测试（01 #51，03 #3–4、#8–9、#11）

- [源端互通工具](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/third_party/tsubasa/tools/interopserver/main.go#L3-L23)启动服务端，mihomo 出站是客户端。本仓已有[UDP 回环](../../../mihomo/upstream/adapter/outbound/tsubasa_test.go#L351-L371)、[回退](../../../mihomo/upstream/adapter/outbound/tsubasa_test.go#L460-L471)、[多路径测试](../../../mihomo/upstream/adapter/outbound/tsubasa_test.go#L2324-L2335)及[协议规范](../../../mihomo/tsubasa/PROTOCOL.md#L1-L11)。先在[原生 CI](../../../.github/workflows/native-core.yaml#L33-L44)应用补丁后明确跑 Go 转换和出站测试，再让真实 mihomo 读取 Rust 生成的配置，对接本地测试服务端验证回显与切换。必跑任务缺依赖应失败。
- [Go 流层](../../../mihomo/tsubasa/internal/stream/conn.go#L39-L68)已有发送与路径回调和[内存丢包测试](../../../mihomo/tsubasa/internal/stream/conn_test.go#L690-L712)。压力预算放在 Go 层。[源端压力测试](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/windows/crates/tsubasa-core/tests/verify_interop.rs#L305-L360)的 4 MiB 加 64 KiB 指解码器持有字节，3 秒是该测试的耗时门槛。不能当作整机内存或跨平台指标。Rust 侧聚焦配置与控制接口，无须新增协议栈或把套接字跨 FFI 传回 UI。

### 链路诊断（05 #1–3）

先打通 Go 出站到控制接口的只读快照，再接共享内核和 UI。[Go 已采集统计](../../../mihomo/tsubasa/relay/relay.go#L2774-L2812)，[出站内部使用路径计数](../../../mihomo/upstream/adapter/outbound/tsubasa.go#L929-L956)，但[代理信息](../../../mihomo/upstream/adapter/outbound/tsubasa.go#L2250-L2254)和[现有流量订阅](../../../crates/core/src/engine/monitor.rs#L42-L53)没有提供这些数据。按出站、会话和实际传输区分样本。可见时按需取 RTT、已恢复包数和多路径状态，复用[已有暂停机制](../../../crates/core/src/engine/monitor.rs#L109-L136)。切换、重连或计数回退时清窗，不能用全局流量推断当前节点。

**暂不显示应用残余丢包率和评级。** [源端公式](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/packages/YamabikoShared/Sources/YamabikoShared/NodeConfig.swift#L598-L620)用丢包估计的时间均值减去恢复包占交付包的比例，样本少时还混用累计值。[本仓 FEC 估计](../../../mihomo/tsubasa/internal/fec/fec.go#L520-L534)与[交付计数](../../../mihomo/tsubasa/link/link.go#L1425-L1435)分母和时间窗不同。[关闭 FEC](../../../mihomo/tsubasa/link/link.go#L958-L965)和[回退 TCP](../../../mihomo/tsubasa/relay/stream.go#L935-L939)都会产生丢包零值，此时显示“不可用”。源端 Swift 计算函数仅检查首尾样本存在，[单样本也会返回有效](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/packages/YamabikoShared/Sources/YamabikoShared/NodeConfig.swift#L644-L655)，与 05 #1 的“至少两个”不符。

### Windows 切网感知（02 #19）

本仓[网络监视器](../../../apps/windows/src-tauri/src/shell/netwatch.rs#L11-L59)假设探测地址已排除在 TUN 之外，[配置测试](../../../crates/core/src/config.rs#L823-L842)却明确 Windows 仅加 DIRECT 规则、未设路由排除。先在开启 TUN 时切换有线和 Wi-Fi，记录系统所选接口、下一跳和源地址。若探测一直指向虚拟接口，再借鉴[排除自身虚拟接口](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/windows/crates/yamabiko-daemon/src/tun_win.rs#L614-L648)的做法，保留断网和源地址变化检测。缩短轮询周期无法修正选错接口。

## 其余值得补充的做法

### 换网或退出时保留用户后来改过的设置

源端可借鉴[识别物理服务](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoDaemon/UTUNDevice.swift#L449-L486)。[其 Windows 标记恢复](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/windows/crates/yamabiko-app/src/win_platform.rs#L114-L139)只关闭代理。本仓[异常恢复](../../../crates/core/src/engine/mod.rs#L427-L433)已检查代理是否仍指向自己，[正常释放](../../../crates/core/src/engine/mod.rs#L318-L327)和[macOS DNS 恢复](../../../crates/core/src/engine/sysdns.rs#L53-L80)可补同样的保护。记录修改前和写入后的值，只撤销仍归本应用的修改。验收覆盖手改 DNS 或代理后换网、退出、崩溃重启。

### 停机更新 Geo 库时先验证再替换

源端在应用内[验证规则后切换快照](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/packages/TsubasaCore/Sources/TsubasaCore/Routing/SplitRules.swift#L163-L176)。本仓运行时由 mihomo 校验[MMDB](../../../mihomo/upstream/component/updater/update_geo.go#L60-L72)和[GeoIP](../../../mihomo/upstream/component/updater/update_geo.go#L124-L133)。停机时[下载有大小限制](../../../crates/core/src/profiles.rs#L104-L121)，随后[直接逐文件替换](../../../crates/core/src/lib.rs#L2228-L2241)。建议复用引擎的格式检查能力。验收时让服务器以 HTTP 200 返回 HTML 或截断数据，应报出失败库名，该库旧文件保持原样，正常数据仍可更新。

### 收紧 macOS 既有配置权限

源端[设置目录权限](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoMacApp/MacAppState.swift#L139-L144)，[读取旧配置后收紧权限](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoMacApp/MacAppState.swift#L1030-L1033)，写入时使用[独占临时文件](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/macos/Sources/YamabikoMacApp/MacAppState.swift#L1110-L1145)。本仓[设置含加白凭据](../../../crates/core/src/settings.rs#L71-L86)，[保存时](../../../crates/core/src/settings.rs#L219-L231)有同步和重命名，但[临时文件名固定且未指定权限](../../../crates/core/src/util.rs#L34-L45)。只处理应用自有目录和文件。验收覆盖首次保存和旧版升级，目录 0700、设置 0600，临时路径遇符号链接时不得改写链接目标。

### 限制桌面引擎日志单行大小

源端[限制单条日志长度](https://github.com/theslugger/yamabiko-slugger/blob/820f6f4b96df57956c8c303fa35fc0b0c183c6ff/windows/crates/tsubasa-core/src/transport/config.rs#L335-L359)。本仓按[2 MiB 轮转](../../../crates/core/src/logfile.rs#L6-L8)，但先[读完整行](../../../crates/core/src/engine/process.rs#L154-L159)，再[检查已有文件大小](../../../crates/core/src/logfile.rs#L27-L51)。建议读取管道时就限制缓冲，标记截断并跳过行尾前的剩余字节。验收输入超长无换行片段再接换行及正常中文行，缓冲不越界，下一行完整可读。
