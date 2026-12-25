# 07 — Yamabiko-slugger 建议复核与实施台账

复核：audit2（第三轮终审复验，board #134）与 audit（发布后验证更新，board #144）｜日期：2026-12-25｜状态：发布后验证更新定稿（native-v8.9.11-tsu 已发布）｜写入文件：docs/research/yamabiko-slugger/07-implementation.md、08-results.md
范围：docs/research/yamabiko-slugger/01-apple.md、02-android-windows.md、03-core.md、04-engineering.md、05-ux.md 的 131 条，及 README.md / 06-review.md 的口径。编号沿用原报告的 NN#m。06-review.md 已纠正的事实优先于 01–05 原报告。

## 1. 头部统计

- 建议总数：**131 条**（01-apple 54｜02-android-windows 27｜03-core 16｜04-engineering 21｜05-ux 13）。
- 原报告优先级：**强 30｜中 77｜弱 24**（逐篇：01 10/30/14，02 6/15/6，03 5/10/1，04 6/13/2，05 3/9/1）。
- 复核归类：**可直接落地 7｜需要适配后落地 57｜需要实验或实机验证 22｜与当前架构冲突 3｜收益不足，暂缓 17｜不适用 23｜已有实现，无需重复开发 2**。
- 一句话：可立即排的 7 条（5.3%）；适配后可做的 57 条（43.5%）；先验证的 22 条（16.8%）；不要按原文做的 43 条（32.8%：不适用 23 + 冲突 3 + 暂缓 17）；已有实现只回归的 2 条（1.5%）。

| 归类 | 数量 | 占比 | 强 | 中 | 弱 |
|---|---:|---:|---:|---:|---:|
| 可直接落地 | 7 | 5.3% | 7 | 0 | 0 |
| 需要适配后落地 | 57 | 43.5% | 3 | 53 | 1 |
| 需要实验或实机验证 | 22 | 16.8% | 15 | 6 | 1 |
| 与当前架构冲突 | 3 | 2.3% | 2 | 1 | 0 |
| 收益不足，暂缓 | 17 | 13.0% | 1 | 7 | 9 |
| 不适用 | 23 | 17.6% | 1 | 10 | 12 |
| 已有实现，无需重复开发 | 2 | 1.5% | 1 | 0 | 1 |
| **合计** | **131** | **100.0%** | **30** | **77** | **24** |

### 实施结果统计（2026-12-25 发布后验证更新，board #144）

| 实施状态 | 数量 | 占比 | 其中验证状态 |
|---|---:|---:|---|
| 本次完成 | 24 | 18.3% | 已验证 5｜部分验证 18｜未验证 1 |
| 部分完成 | 11 | 8.4% | 已验证 2｜部分验证 9｜未验证 0 |
| 未实施 | 53 | 40.5% | — |
| 暂缓及不适用（原不适用 23 + 原暂缓 16 + 原架构冲突 3） | 42 | 32.1% | — |
| 已有实现，无需重复开发 | 1 | 0.8% | — |
| **合计** | **131** | **100.0%** | 有代码落地 35 条中：已验证 7｜部分验证 27｜未验证 1 |

口径：**本次完成**＝已有代码与可运行验收落地的原报告编号；**部分完成**＝只覆盖原条部分验收项或部分平台；**未实施**＝本轮未改；**暂缓及不适用**＝原复核判定的不采纳项（原「收益不足，暂缓」17 中 05#12 经 coordinator 指派改判本次完成，余 16 计暂缓）；**已有实现，无需重复开发**＝只留回归。第二轮复验修正：02#4 原判「已有实现」因 S7 发现 onDestroy 绕过串行 worker 并已修复，改计本次完成；02#6 原判「未实施」因物理网络回调/防抖/generation 已落地（S6 修复），改计部分完成（仍缺 setUnderlyingNetworks）。第三轮复验修正：P16 #62 修复 macOS DNS 服务名来源（从 Setup 读取、不回退 UUID、active=true 缺服务不误恢复）；S8 #63 修复导入按钮 canImport=validCount>0u；ST1/S7 #63 将 Po0VpnService 实例内 start/stop/revoke/destroy/fail 统一到 serial worker+latestStart/startId 校验，但静态审查发现跨实例 onDestroy 清理与共享 vpnActive 仍缺所有权保护，02#4 由「本次完成」改计「部分完成」；01#17/01#19 源码缺陷已修但 Swift 未编译，验证状态不变（01#17 未验证、01#19 部分验证）。第四轮复验：第三轮跨实例竞态由 #69 以进程级 VpnLifecycleState/owner token 与独立 processWorker 修复；audit 复核发现 P23（状态锁内持锁执行 core.start/stop/pause 等阻塞操作，core wait_ready 45s，Android 主线程 claim/recordStart/onDestroy/onRevoke 可取同一锁 → ANR），02#4 保持部分完成。第五轮复验：#77 将状态锁收窄为短状态、阻塞调用移锁外并逐次 owner/generation 复核，补 10 个 JVM 单测，P23 关闭；02#4 恢复「本次完成」，ST1 收口为源码已修复（Android 无 JDK，验证仍为未验证）。**验证状态**：已验证＝本机可运行自动验收通过；部分验证＝辅助单测/静态检查通过但目标平台未编译或未实机；未验证＝无可执行验收或仅读码。有代码落地 35 条 = 本次完成 24 + 部分完成 11；未验证与部分验证不等于通过，逐条见 §2 与 §7。第六轮复验（第二轮复审，board #81–#106）：R1–R22、S1–S8、M1–M6 的源码修复已逐项核对（§12）；受影响原建议的归类、实施状态与验证状态均未变化（macOS 无 Swift/Xcode、Android 无 JDK、Windows 缺 mingw，Go/前端/core 已重跑），计数保持本次完成 24、部分完成 11、未实施 53、暂缓及不适用 42、已有实现 1；有代码落地 35 条中已验证 7、部分验证 12、未验证 16。第三轮终审复验（board #134，audit2）：F1–F14 与第三轮 S1–S8 已逐项核对（§13）；本机重跑 core lib 291 passed/11 ignored、Go 干净副本 29/29 subtests、live 1 passed、FEC 30.197605ms/7947.7Mbps、Windows 前端 62 tests、cargo test -p po0-clash 14 passed；Android 用临时 JDK 17+Kotlin 2.4.21 通过 53 项 JVM 单测、macOS grep 81 个 func test（无 Swift/Xcode 未编译）、工程脚本 6/13/19 cases。原 131 条与归类计数不变；实施状态计数保持本次完成 24、部分完成 11、未实施 53、暂缓及不适用 42、已有实现 1；有代码落地 35 条中 02#2、02#4、02#6 由未验证升为部分验证，验证状态为已验证 7、部分验证 15、未验证 13（第三轮时点历史）。**发布后更新（board #144，native-v8.9.11-tsu，run 51766069179）**：12 条由未验证升为部分验证（01#1、01#2、01#10、01#17、01#20、01#46、04#1、04#2、04#6、04#7、04#10、04#11）；04#9 的 build.yaml:276 rustup-init SHA-256 校验未被 release run 执行，仍未验证。当前验证状态为已验证 7、部分验证 27、未验证 1；详见 §14。


归类判据：**可直接落地**＝现状缺口已确认、改动在本仓且可自动验收；**需要适配后落地**＝值得做但要按 po0 架构改造，不能照搬；**需要实验或实机验证**＝收益依赖实测，先 spike；**与当前架构冲突**＝按报告原样做会与 mihomo 路由/现有架构冲突；**收益不足，暂缓**＝成本高或收益不明确；**不适用**＝平台/架构无落点（含 iOS 全量、loopback HTTP）；**已有实现，无需重复开发**＝只留回归。

### 复核采用的事实基线（06-review）

- Android 路由已实现：Po0VpnService.kt:221-234 已 API33+ 默认路由 + excludeRoute（旧版补集），VpnRoutes.kt:9-11 两个必排 /32 必须保留；Engine.kt:558-589 事件经 crates/core/src/lib.rs:2399-2420 通知。setUnderlyingNetworks 无调用且官方只声明实际网络、不绑定 socket，不能承诺修断流，02#6 先实测。
- macOS 控制请求不经过 URLSession（01#8 不适用）：主窗口是 WKWebView，Swift 与 Rust 同进程，mihomo 子进程走 Unix socket（controller.rs:107-131）。
- Fake-TCP 按 06-review 独立立项：Darwin 后端 raw_other.go:3-15 ErrUnsupported，出站拒绝接口路由/TUN；多连接共享固定 PF anchor（FakeTCPTransport.swift:847-885）不能认定每连接隔离；只写 07-macos-faketcp.md 可行性，不改系统防火墙。
- 路由继续由 mihomo 管理（01#16、01#28、02#17–19）：不叠 /1，不统一拒 IPv6；Windows 打包 mihomo 并向 sing-tun 委托，先核实实际依赖加载。

### 06-review 排期锚点（只引用，不另造排期）

- 先做：本地控制权限与安装完整性（01#1–3、02#14–16）→ 发布包检查（04#3、7、10–12、17）→ 分享链接先预览再导入（02#1、11、03#3）。
- 验证后再做：协议测试（01#51、03#3–4、8–9、11）、链路诊断（05#1–3）、Windows 切网感知（02#19）。
- 其余补充：换网/退出保留用户改过的设置；停机更新 Geo 先验证替换；收紧 macOS 配置权限；日志单行大小。
- 暂缓：Fake-TCP、全局 IPv6 拒绝、链路评分。

## 2. 总表（131 条）

列：编号｜简称｜归类｜优先级（原报告强/中/弱）｜现状/差距一句｜验收一句｜实施状态｜验证状态。实施状态与验证状态为 2026-12-25 发布后验证更新（board #144；第二轮复审 R1–R22、S1–S8、M1–M6 与第三轮 F1–F14、S1–S8 历史见 §12、§13），逐条对应 §5、§10、§11、§12、§13、§14 与 `08-results.md`。

| 编号 | 简称 | 归类 | 优先级 | 现状/差距一句 | 验收一句 | 实施状态 | 验证状态 |
|---|---|---|---|---|---|---|---|
| 01#1 | 特权 helper 安装预检 | 可直接落地 | 强 | TunEngine 安装前对包内 mihomo 做 lstat 普通文件、父目录链与属主权限、SHA-256、codesign 预检；第二轮 S1 修正 setuid 校验为 stat -f '%p' & 07777 == 04755，P18 补源父链检查；第三轮 F11 允许已安装 root:wheel 单链接但模式过期（丢 setuid，如 0755）的副本经校验重装，不安全副本仍拒。 | 链接或异常拒绝且不弹授权；安装脚本真实执行后权限 04755、内容一致（CI 81 XCTest 通过；真实安装未验证）。 | 本次完成 | 部分验证（CI XCTest 通过；真机安装未验证） |
| 01#2 | 同目录暂存与二次摘要 | 需要适配后落地 | 中 | 已有暂存替换与 chmod 4755 前二次 SHA-256 比对；第二轮 S1 修复 %Lp 只返回 755 导致 setuid 校验必失败，并加真实脚本执行测试；第三轮 F11 在同一安装脚本内对过期权限副本重暂存/授权，失败不清旧版。 | 受控目录暂存件在 chmod 4755 前重算摘要一致，安装后 stat -f '%p' & 07777 == 04755；失败保留旧版并清理临时文件（CI 81 XCTest 通过；真实安装未验证）。 | 本次完成 | 部分验证（CI XCTest 通过；真实安装未验证） |
| 01#3 | 本地 IPC 每启动 Bearer | 不适用 | 中 | po0 无本地 HTTP 控制口（同进程 FFI + mihomo Unix socket），每启动 Bearer token 无落点。 | 不适用；未来若新增本地控制口再按 0600、O_NOFOLLOW、恒时比较验收。 | 不适用 | — |
| 01#4 | localhost 控制面三道闸 | 不适用 | 中 | 没有 localhost HTTP server；WKWebView 走 message handler。 | 不适用。 | 不适用 | — |
| 01#5 | 连接参数白名单校验 | 需要适配后落地 | 中 | Wire→CoreClient 的 tunAddr、端口、主机字段无统一白名单校验，网页字符串直达底层命令。 | 非法 IPv4、CIDR、端口、DNS、MTU 在系统调用前被拒并报错，边界值有测试。 | 未实施 | — |
| 01#6 | 手写 HTTP 解析器边界 | 不适用 | 中 | po0 没有自写 HTTP server。 | 不适用。 | 不适用 | — |
| 01#7 | 阻塞 socket 独立线程 | 不适用 | 中 | 没有 Swift 本地 accept/阻塞 read 服务。 | 不适用。 | 不适用 | — |
| 01#8 | URLSession 关系统代理 | 不适用 | 强 | 06-review：macOS 主窗口 WKWebView，Swift/Rust 同进程，mihomo 走 Unix socket；无 URLSession 本机请求路径。 | 不适用，不改 URLSession。 | 不适用 | — |
| 01#9 | 状态轮询容错与 401 重试 | 不适用 | 中 | 无 helper 轮询与 token 文件。 | 不适用。 | 不适用 | — |
| 01#10 | 路径签名按接口类型 | 需要适配后落地 | 中 | NetworkPathSnapshot 已含接口类型、isExpensive/isConstrained、网关与 IPv4/IPv6，1s 去抖且只在 satisfied 触发；第二轮 P15 修 NetworkWatcher 串行队列与 didWake 重复通知。 | 签名变化且 satisfied 时触发一次，重复事件有测试（CI 81 XCTest 通过；真实路径事件未验证）。 | 本次完成 | 部分验证（CI XCTest 通过；真实路径未验证） |
| 01#11 | 系统代理 bypass 与主服务 | 需要适配后落地 | 中 | core sysproxy 第二轮 S3 改为 networksetup 枚举全部服务，逐服务逐协议+bypass 快照并只恢复仍匹配值；但默认 bypass 仍 7 条（缺 ::1/fe80/169.254/100.64/198.18/captive.apple.com），未用 SCDynamicStore 选主服务。 | 设置含 12 条 bypass，换服务先关旧服务并用 SCDynamicStore 选主服务；macOS 实机验收（未验证）。 | 部分完成 | 部分验证（纯函数单测与 CI 编译通过；macOS 实机未验证） |
| 01#12 | PF_SYSTEM utun 控制 socket | 不适用 | 中 | po0 macOS TUN 由 setuid mihomo 创建，无 Swift 自建 utun。 | 不适用。 | 不适用 | — |
| 01#13 | -ifscope 默认路由 | 不适用 | 中 | mihomo 管理路由，不走自建 Proxy Mode。 | 不适用。 | 不适用 | — |
| 01#14 | /1 split-default 与防环 host route | 与当前架构冲突 | 中 | 06-review：桌面 TUN 由 mihomo 自动路由，不叠加两条 /1。 | 不按报告新增路由；保持 mihomo 自动路由，回归断言无 /1 路由。 | 与当前架构冲突 | — |
| 01#15 | PF_ROUTE 批量加路由 | 不适用 | 中 | 路由由 mihomo 管，Swift 层无批量加路由。 | 不适用。 | 不适用 | — |
| 01#16 | IPv6 sink / Refuser6 | 与当前架构冲突 | 强 | 06-review：mihomo 双栈可启用，不统一拒绝 IPv6、不叠加 ::/1。 | 不按报告全局拒绝 IPv6；保持 mihomo 双栈，回归双栈可达。 | 与当前架构冲突 | — |
| 01#17 | SCDynamicStore 主服务与网关 | 需要适配后落地 | 中 | NetworkServiceProbe 用 SCDynamicStore ServiceOrder 读物理接口与 Router 并过滤虚拟接口；P16 发现 UserDefinedName 从 State IPv4 读取恒 nil，第三轮 #62 改为从 Setup:/Network/Service/<id> 读取并 trim 非空，Platform.primary 同时读 Setup 传入；第三轮 F9 再加稳定 serviceID，Platform.serviceName(forID:) 按当前服务名解析，更名不丢恢复目标。 | 用 SCDynamicStore ServiceOrder 读物理接口与 Router，过滤虚拟接口；替换失败走 netstat 回退（CI 81 XCTest 通过；真实 SCDynamicStore 未验证）。 | 本次完成 | 部分验证（CI XCTest 通过；真实系统 API 未验证） |
| 01#18 | utun 读循环批次与 4 字节头 | 不适用 | 中 | 无 Swift utun 读循环。 | 不适用。 | 不适用 | — |
| 01#19 | Tunnel DNS 旧值记录与恢复 | 需要适配后落地 | 中 | 第二轮 P16 后 macOS DNS 由 Swift PrimarySystemDNSController 唯一 owner（仅 current==applied 才恢复，stop 还原），core 只留 legacy Saved/restore 供 engine::recover；第三轮 #62 新增 serviceName 只接受可见名不回退 UUID，active=true 且服务缺失/不可见名时保持 idle 不误恢复，换服务 restoreThenApply；第三轮 F9/F10 增加稳定 serviceID、restorePending 兼容解码、更名按当前名、服务消失移除记录、用户接管停写与 restorePending 防误判；core F7/F8 区分损坏/不可读记录（保留并阻断启动）与已删除服务（不误报）、临时 IO 错误保留记录。 | 改 DNS 前记旧值，退出/换网只恢复仍由本应用写入的值，测试覆盖手改 DNS；macOS 实机验收（未验证）。 | 本次完成 | 部分验证（core 单测与 CI XCTest 通过；macOS 未验证） |
| 01#20 | 子进程双 Pipe 并发读 | 需要适配后落地 | 中 | macOS 调 networksetup/netstat 的子进程 pipe 可能单线程读塞满 64KB 死锁；第二轮 S6 在两个子 shell 各写 300KiB 并断言 5s 内不丢标记（TunEngineTests.swift:316 testRunToolDrainsLargeStdoutAndStderrConcurrently；旧文档 246-259 属于另一安装脚本测试尾部）。 | stdout/stderr 两 Pipe 并发 async 读再 waitUntilExit，大输出限时不挂、两标记与总字节齐全（CI 81 XCTest 通过；真机未验证）。 | 本次完成 | 部分验证（CI XCTest 通过；真机未验证） |
| 01#21 | Fake-TCP euid 门控 | 需要实验或实机验证 | 强 | 06-review：Darwin 后端 ErrUnsupported，须独立立项；本条为可行性候选。 | 先交 07-macos-faketcp.md 结论；未过立项不改系统防火墙。 | 未实施 | — |
| 01#22 | 每连接 pf anchor lease | 需要实验或实机验证 | 强 | 06-review：多连接共享固定 PF anchor，不能认定每连接隔离；随 Fake-TCP 立项评估。 | 只做可行性比对，不落实现。 | 未实施 | — |
| 01#23 | 私有 pf anchor | 需要实验或实机验证 | 强 | 不能 flush 主规则集的做法可参考；须随 Fake-TCP 独立立项。 | 记录风险与前置条件。 | 未实施 | — |
| 01#24 | XNU IP_HDRINCL 字节序 | 需要实验或实机验证 | 强 | XNU 要求 ip_len/ip_off 宿主字节序；属 Fake-TCP 前置知识。 | 记入可行性报告。 | 未实施 | — |
| 01#25 | BPF 抓包 | 需要实验或实机验证 | 强 | BPF 是 macOS 抓 SYN-ACK 的唯一途径；随 Fake-TCP 立项。 | 记入可行性报告。 | 未实施 | — |
| 01#26 | 出站网卡与源地址发现 | 需要实验或实机验证 | 中 | UDP connect getsockname + getifaddrs 可复用；随 Fake-TCP 立项。 | 记入可行性报告。 | 未实施 | — |
| 01#27 | TargetBinding 出站快照 | 需要适配后落地 | 中 | po0 本地代理与 mihomo 设置没有单点出站配置快照，切 mode 可能读到半新半旧。 | 出站决策单点快照，切 mode 原子生效，有并发测试。 | 未实施 | — |
| 01#28 | IP_BOUND_IF + bind(utunIP) | 与当前架构冲突 | 强 | 06-review：不叠加 /1 路由，mihomo 已有接口绑定。 | 不按报告叠加 /1 或 bind；保持 mihomo 现有接口绑定。 | 与当前架构冲突 | — |
| 01#29 | 0-RTT remote DNS | 收益不足，暂缓 | 中 | mihomo 的 DNS 策略已有类似能力，新增收益不明确。 | 记录为参考，不排期。 | 暂缓 | — |
| 01#30 | Rule Mode Smart-DNS | 收益不足，暂缓 | 弱 | mihomo DNS 已有类似策略，阈值不移植。 | 记录为参考，不排期。 | 暂缓 | — |
| 01#31 | Swift 混合 SOCKS5/HTTP 代理 | 不适用 | 弱 | mihomo 自带 listener。 | 不适用。 | 不适用 | — |
| 01#32 | 菜单栏完整控制面 | 需要适配后落地 | 中 | po0 的 MenuView.swift:5-36 是自绘弹窗；动作集合可对照重排。 | 菜单栏有状态、连接开关、模式/策略 Picker、节点菜单、打开与退出。 | 未实施 | — |
| 01#33 | 单主窗口 Window(id:) | 需要适配后落地 | 中 | po0 MainWindow 自建窗口，改 SwiftUI scene 时用 Window(id:"main") 避免多实例。 | 重复点「打开主窗口」仍是同一实例，窗口恢复前台。 | 未实施 | — |
| 01#34 | 全局 @Observable store | 需要适配后落地 | 中 | AppModel 大 store 用 ObservableObject；@Observable 需 macOS 14 availability 分支。 | macOS 13 分支可用；全局单实例，状态刷新测试通过。 | 未实施 | — |
| 01#35 | NavigationSplitView 侧栏 | 收益不足，暂缓 | 弱 | po0 主窗口是 WKWebView，不搬布局。 | 参考。 | 暂缓 | — |
| 01#36 | SwiftPM 拆 Daemon/App | 需要适配后落地 | 中 | apps/macos 单 SwiftPM target，可拆 tun/helper 与 UI 便于单测。 | 包结构与依赖边界检查通过，测试不依赖 UI。 | 未实施 | — |
| 01#37 | NodeConfig 容错解码 | 需要适配后落地 | 中 | Wire.swift 解析字段增删无 decodeIfPresent 默认值，description 未打码。 | 旧 JSON 缺字段可读，密码字段在 description 中打码。 | 未实施 | — |
| 01#38 | 随机 tun 地址与 Scorecard | 收益不足，暂缓 | 弱 | po0 无多设备同步需求，Scorecard 已暂缓。 | 参考。 | 暂缓 | — |
| 01#39 | 打包脚本 App+Daemon | 收益不足，暂缓 | 弱 | po0 无独立 daemon，打包已有。 | 参考。 | 暂缓 | — |
| 01#40 | iOS PacketTunnelProvider 内存 | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#41 | iOS 无 App Group | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#42 | iOS 签名 entitlement | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#43 | iOS startTunnel 顺序 | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#44 | iOS CIDR subtract 预算 | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#45 | iOS 包流循环 | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#46 | iOS 双路路径监控 | 需要适配后落地 | 中 | macOS NetworkWatcher 已带 isExpensive/isConstrained 与串行 queue；第二轮 P15 修 didWake 重复通知，resume 重新 synchronize baseline。 | macOS 路径监视补 isExpensive 与唤醒重同步，测试覆盖（CI 81 XCTest 通过；真实路径事件未验证）。 | 本次完成 | 部分验证（CI XCTest 通过；真实路径事件未验证） |
| 01#47 | iOS TelemetrySnapshot 小 DTO | 需要适配后落地 | 中 | 与 05#3 同一机制，合并到 TelemetrySnapshot（1 Hz 小 DTO、日志按需）。 | 见 05#3。 | 部分完成 | 部分验证（core 编译/单测通过） |
| 01#48 | iOS VPNManager 缓存 | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#49 | iOS PSK 派生 Task.detached | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#50 | iOS 无 raw socket 回落 | 不适用 | 弱 | po0 不做 iOS。 | 不适用。 | 不适用 | — |
| 01#51 | TsubasaCoreTests 分层 | 需要实验或实机验证 | 强 | 06-review：验证后再做；golden/协议测试可分向量→流→live→吞吐四层。 | 先补测试分层；分层用例可跑且缺依赖显式失败。 | 未实施 | — |
| 01#52 | TsubasaVerify 独立套件 | 需要实验或实机验证 | 中 | 同上，standalone 验证套件可作跨语言入口。 | 可独立运行并打印 PASS。 | 未实施 | — |
| 01#53 | Go live oracle 与 NEON | 需要实验或实机验证 | 中 | 以 mihomo Go 出站为 oracle 的 live 对拍已通过；第二轮 P11 将共享 fixture 与 Go 测试放入 patch 0004；第三轮 F5 增加 hysteria2 端口语义用例（8 有效/10 无效）与 links.rs 名称/fragment 对齐，fixture 29 subtests，patch 0004 共 1429 行；干净副本 apply 0001–0004 后 go test 29/29 PASS，ST5 文档命令已修正。 | live 对拍与 29 例 fixture 可重复通过（已跑通 Rust/Go/live）。 | 本次完成 | 已验证（Rust/Go/live） |
| 01#54 | 测试同仓同 target | 需要实验或实机验证 | 中 | Swift 测试同 target 可直接 swift test。 | 测试不依赖 UI 可独立跑。 | 未实施 | — |
| 02#1 | 深链导入确认 | 可直接落地 | 强 | Android 仍只有 ACTION_CONNECT，无 tsubasa:// 深链；第二轮 S8 新增 core 只读脱敏 preview API，Android ShareLinkPreview 改为消费 ShareLinkReview，不再本地推断/展示原始凭据；第三轮 #63 导入按钮改为 canImport=validCount>0u；第三轮 S7 将预览提取统一到 profiles::extract_links_with_source，并新增 Android showShareLinkImport 作为 OverrideScreen/SubscriptionsScreen 唯一确认/导入入口，M6 建议关闭。 | 深链先弹确认（字段、SNI 告警），确认前不写盘不连接；粘贴预览已做，深链未做（JVM 53 项与完整 Gradle/APK 构建通过；真机未验证）。 | 部分完成 | 部分验证（core 单测与 Android JVM/完整构建通过；真机未验证） |
| 02#2 | VpnService 授权续接 | 需要适配后落地 | 中 | MainActivity 已保存 pendingConnectAfterConsent/时间到 savedInstanceState；第二轮 P20 要求 awaiting=true 且 5 分钟内才接受 RESULT_OK，VpnConsentTest 4 例；第三轮 F1 将 Engine.restoreConnection(trigger) 收窄 internal 以消除 public 暴露 internal StartupTrigger 的编译错误（#120 最小复现 rc0）。 | 拒绝授权后状态保留，onActivityResult 同意即续接连接（JVM 53 项通过；完整 Gradle/APK 构建通过；真机未验证）。 | 本次完成 | 部分验证（JVM 53 项与完整 Gradle/APK 构建通过；真机未验证） |
| 02#3 | 先启引擎再建 TUN | 需要适配后落地 | 中 | Po0VpnService 启动前序未确认：mihomo 未接管前 establish 抢路由会有短暂黑洞。 | 按「先引擎就绪、再 establish」顺序，失败完整回收。 | 未实施 | — |
| 02#4 | VpnService 生命周期串行 | 已有实现，无需重复开发 | 弱 | 实例内 start/stop/revoke/destroy/fail 已走同一 serial worker+latestStart/startId 校验（S7/#63）；跨实例竞态已由 #69 进程级 VpnLifecycleState（owner token/latestStart/lastStartId/resourceOwner/tunFd）与独立 processWorker 修复；#77 将状态锁内阻塞调用移出并逐次 owner/generation 复核，P23 关闭；第三轮 F2 修 claimResources 同 owner 已持有 fd 时误置 resourcesInvalid，换 owner 残留才置，VpnLifecycleStateTest 14 例。 | 同一实例与跨实例的 start/destroy/TUN 回收均经串行 worker、owner/generation 校验，旧实例不改新实例资源；阻塞调用不在状态锁内（JVM 53 项与完整 Gradle/APK 构建通过；真机未验证）。 | 本次完成 | 部分验证（JVM 53 项与完整 Gradle/APK 构建通过；真机未验证） |
| 02#5 | Android API33+ excludeRoute | 已有实现，无需重复开发 | 强 | 已实现：Po0VpnService.kt:221-234 API33 起 addRoute 0/0 + excludeRoute，旧版补集；VpnRoutes.kt:9-11 两个必排 /32 必须保留。 | 不重复开发；回归断言 API33 走 excludeRoute 且 /32 精确保留。 | 已有实现，无需重复开发 | — |
| 02#6 | setUnderlyingNetworks | 需要实验或实机验证 | 强 | 物理网络回调+1s 防抖/Doze 延迟/乱序 generation 已实现（S6 修复 screenOn 阻断）；第三轮 F3 修 NetworkSwitchTest key（eth→ethernet）、F4 以 pendingGeneration 防旧代次覆盖新路径，NetworkSwitchTest 17 例；仍无 setUnderlyingNetworks，官方语义只声明 VPN 使用网络、不绑定 socket。 | 先测 Wi-Fi、蜂窝、无网恢复时的实际出口、加白与重连次数再决定是否加 setUnderlyingNetworks（JVM 53 项与完整 Gradle/APK 构建通过；真机未验证）。 | 部分完成 | 部分验证（JVM 53 项与完整 Gradle/APK 构建通过；真机未验证） |
| 02#7 | 分应用直连三层模型 | 需要适配后落地 | 中 | 只借 preset−excluded+custom 三层模型与仅 RULE 显示；不能把 addDisallowedApplication 当 po0 白名单（ADR 0012）。 | 分应用筛选模型仅规则模式显示，白名单仍走 po0-direct。 | 未实施 | — |
| 02#8 | 应用选择器 | 需要适配后落地 | 中 | po0 WhitelistScreen 应用选择缺系统应用过滤、IO 加载、已选置顶。 | Dispatchers.IO 加载，过滤系统项，搜索匹配 label/package，已选置顶。 | 未实施 | — |
| 02#9 | Quick Settings 磁贴 | 需要适配后落地 | 中 | VpnTileService.kt:23 只有 prepare != null → openApp()，缺 requestListeningState 与三态文案。 | 磁贴 state 随连接态刷新，点击走无授权打开 app 的流程。 | 未实施 | — |
| 02#10 | Compose 根结构 | 收益不足，暂缓 | 弱 | po0 已有完整 Compose 壳，只参考回调提升；不照搬三 tab 与配色。 | 参考。 | 暂缓 | — |
| 02#11 | Android tsubasa 降级 | 需要适配后落地 | 中 | 非 root Android 无 CAP_NET_RAW，po0 配置层未做 faketcp→tcp 降级与 look 强制 SNI。 | Android 配置生成对 faketcp 降级 tcp 并向用户提示；SNI 强制生效。 | 未实施 | — |
| 02#12 | Android 14 前台服务类型 | 需要适配后落地 | 中 | 需核对 targetSdk 35 VpnService 的 foregroundServiceType 与配套权限。 | foregroundServiceType=special_use 且权限齐全，API34+ 不抛异常。 | 未实施 | — |
| 02#13 | Android 安全单测 | 需要适配后落地 | 中 | 可转三类 JVM 断言：toString 脱敏、URI 往返、shell 前校验；CI 已跑 testDebugUnitTest，三类断言仍未补。 | 三类单测落地；:app:testDebugUnitTest 已在 CI 运行。 | 未实施 | — |
| 02#14 | loopback 控制 token 模型 | 需要适配后落地 | 强 | 生产已随机密钥+Bearer，但 mihomo Unix/管道监听传空值，关键在接收端；第二轮 S10 将 Windows 命名管道 ACL 改为 fail-closed（忽略继承 env、SID 缺失报错、读回校验）；第二轮 S2 已将 docs/development/native-windows.md:46-48 修正为每次启动强制覆盖 LISTEN_NAMEDPIPE_SDDL、设置后读回校验、取不到 SID 或失败即退出；M5 清理 controller_acl 单参。 | 先验证 Unix socket 父目录与管道 ACL 的访问权限；不照搬 loopback HTTP（Windows 目标已编译/安装运行；ACL 越权未单测）。 | 本次完成 | 部分验证（纯函数单测与 CI Windows 构建/安装运行通过；ACL 越权未单测） |
| 02#15 | HTTP 边界校验 | 不适用 | 中 | po0 走命名管道，HTTP 主机/浏览器边界不能直接套。 | 不适用；若新增 loopback 调试口才用。 | 不适用 | — |
| 02#16 | 入口 schema 校验 | 需要适配后落地 | 强 | 共享设置入口 crates/core/src/lib.rs:802-835 未先验证，非法路由前缀可触发重载。 | 所有入口先校验再动作，非法路由前缀在保存前报错。 | 未实施 | — |
| 02#17 | Windows 服务安装安全 | 需要适配后落地 | 中 | po0 无独立服务；可借路径守卫与「复制后再验」顺序到安装/更新命令。 | 安装路径限 ProgramFiles、拒链接、复制后复验，失败保留原样。 | 未实施 | — |
| 02#18 | wintun 固定 hash 与同目录加载 | 需要实验或实机验证 | 中 | 06-review：Windows 打包 mihomo 并委托 sing-tun，先核实实际依赖加载方式再决定同目录校验。 | 先核实实际依赖加载；有差距再补同目录与 hash 校验。 | 未实施 | — |
| 02#19 | Windows TUN 路由编排 | 需要实验或实机验证 | 强 | 06-review：保持 mihomo 管路由，不叠加 /1；第二轮 P14 补 InterfaceMetric 排序、TUN LUID 过滤、源地址选择与唤醒间隔判定，Linux 纯函数测试通过。 | 先测 TUN 开启时切换有线 Wi-Fi 的实际出口；按结果再定（Windows 目标已编译/安装运行；真实切网未验证）。 | 本次完成 | 部分验证（纯函数单测与 CI Windows 构建/安装运行通过；真实切网未验证） |
| 02#20 | smoltcp 用户态栈 | 收益不足，暂缓 | 中 | 需自研用户态 TCP 栈，po0 无此需求。 | 参考。 | 暂缓 | — |
| 02#21 | WinDivert 可选 FFI | 需要实验或实机验证 | 弱 | 只在 po0 自做 Fake-TCP 时相关。 | 随 Fake-TCP 立项。 | 未实施 | — |
| 02#22 | GPUI 应用结构 | 不适用 | 弱 | po0 是 Tauri 2，不照搬 GPUI。 | 不适用。 | 不适用 | — |
| 02#23 | 系统代理 dirty 恢复 | 需要适配后落地 | 中 | 第二轮 S2/S3/P17：Windows 改读写 ProxyEnable/ProxyServer/ProxyOverride 原始注册表值，macOS 逐服务逐协议+bypass 快照；第三轮 F6 改为字段级恢复计划与 readback 校验（MacRestoreMissed→error，部分失败保留可重试），F7 损坏/不可读 session.json 保留并阻断启动、仅 NotFound 当无记录；Linux 单测 291 passed。 | 有 dirty 标记，启动/重连时恢复此前改过的系统代理，失败可重试（Windows smoke 设置/清除通过；macOS networksetup 与失败路径未验证）。 | 本次完成 | 部分验证（Linux 单测与 Windows smoke 设置/清除通过；macOS 与失败路径未验证） |
| 02#24 | NSIS 安装器 | 需要适配后落地 | 中 | po0 有自己 NSIS 安装器，可借卸载顺序与法务文件全量打包。 | 卸载先调卸载子命令再删目录，license 全量入包。 | 未实施 | — |
| 02#25 | Windows 边界测试 | 需要适配后落地 | 中 | 可照 401/403/400/413 边界断言组与路由纯函数测试改写。 | 边界单测与路由纯函数测试落地。 | 未实施 | — |
| 02#26 | UAC ShellExecute | 收益不足，暂缓 | 弱 | po0 以管理员运行，无 helper/service。 | 参考。 | 暂缓 | — |
| 02#27 | 固定端口回退 | 不适用 | 弱 | po0 控制走命名管道，不需要端口。 | 不适用。 | 不适用 | — |
| 03#1 | PROTOCOL.md 规范文本 | 需要适配后落地 | 中 | docs/features/tsubasa.md:3-7 只有上游说明，无 wire 规范与代码回指。 | 建 docs/development 规范页并让 crates/core 注释回指章节号。 | 未实施 | — |
| 03#2 | 三端模块地图 | 需要适配后落地 | 中 | crates/core 未按层命名，也没有三端对应表。 | 按 crypto/fec/stream/transport/wire 分层并补对应表。 | 未实施 | — |
| 03#3 | Golden vectors | 需要实验或实机验证 | 强 | crates/core 66 个单测全是本地单测，无跨语言 oracle。 | crates/core/tests/tsubasa_golden.rs + 版本化 JSON 向量表，Go 侧同跑。 | 未实施 | — |
| 03#4 | Go interopserver | 需要实验或实机验证 | 强 | 有 MIHOMO_BIN 集成门，可直接用 mihomo 的 Go tsubasa 出站当 oracle；第三轮 S1 给 interopserver 新增 /echo（POST 原样回显，/ 仍 204），live 测试以五节点（UDP/FEC/丢包/no_pq/TCP）×五组载荷逐字节比对并断言节点；本机 1 passed（0.98s）。 | 本地 helper 读首行 JSON 端口，覆盖 echo/loss/no_pq；本机 live 1 passed。 | 本次完成 | 已验证（live 对拍） |
| 03#5 | TsubasaVerify 四级梯子 | 需要实验或实机验证 | 中 | 可加 examples/tsubasa_verify.rs 依次跑四层并打 PASS。 | 四级依次执行，缺层可见。 | 未实施 | — |
| 03#6 | 纯语言密码算法 | 收益不足，暂缓 | 中 | 不复刻 tsubasa wire codec，crypto 不搬第二份。 | 不排期。 | 暂缓 | — |
| 03#7 | FEC GF 三层 | 收益不足，暂缓 | 中 | crates/core 没有 FEC 热点。 | 参考。 | 暂缓 | — |
| 03#8 | FEC 压力测试 | 需要实验或实机验证 | 强 | 照数值预算模板（25k 包×1200B、10% 丢包、4 MiB 峰值）到 crates/core 测试；第三轮 S4 复跑 TestFECLossWorkload：25000 包×1200B、10% 丢包、30.197605ms、7947.7 Mbps（x86_64 32 线程 9950X，仅合成基准）。 | 阈值先测基线再定；命中预算并打印 Mbps（本机 PASS，数据见 §9）。 | 本次完成 | 已验证（Go 压测） |
| 03#9 | StreamConfig 闭包注入 | 需要实验或实机验证 | 强 | 传输层应回调 trait 注入而不是绑 tokio::net；现有测试还在真端口。 | 单测用内存队列与假时钟，无需真端口。 | 未实施 | — |
| 03#10 | 分层 error 类型 | 需要适配后落地 | 中 | crates/core 未按层分组稳定 error code。 | 按层错误枚举 + 稳定 code，FFI 只用 code。 | 未实施 | — |
| 03#11 | 平台差异 trait 注入 | 需要适配后落地 | 强 | crates/core 不要散落 cfg(target_os)；平台能力做 trait 默认回退。 | 平台能力 trait 注入，默认实现可回退。 | 未实施 | — |
| 03#12 | 生命周期 API | 需要适配后落地 | 中 | crates/core 未暴露 on_network_change/on_sleep/on_wake 给三端。 | 三端系统事件走公开 API，睡眠恢复有测试。 | 未实施 | — |
| 03#13 | 0 Hz 定时器 | 需要适配后落地 | 中 | crates/core 定时器无 turns/wake counter 可断言。 | 静默 8 秒 timerTurns==0 的回归测试。 | 未实施 | — |
| 03#14 | engineVersion 后缀 | 需要适配后落地 | 弱 | crates/core 的 EngineInfo 未同时报 version/build/protocol_min/max。 | 启动日志与诊断可看版本号。 | 未实施 | — |
| 03#15 | THREAT-MODEL | 需要适配后落地 | 中 | crates/core 无威胁模型与安全测试回链。 | 按 mechanism+status+test 表写出并补 parser fuzz 入口。 | 未实施 | — |
| 03#16 | how-it-works | 收益不足，暂缓 | 中 | 无测量不写断言；文档拆分另议。 | 参考。 | 暂缓 | — |
| 04#1 | CI job 拆分 timeout | 需要适配后落地 | 中 | native workflow 补每 job timeout/顶层最小权限/并发取消；第二轮 S5 将 reusable 子工作流 concurrency 改为独立前缀，避免取消 caller。 | 逐 job timeout-minutes、permissions: contents: read、concurrency cancel（release run 9 job success；concurrency cancel 未触发）。 | 本次完成 | 部分验证（release run 9 job success；concurrency cancel 未触发） |
| 04#2 | 工具链版本推导 | 需要适配后落地 | 中 | 第二轮 S4 将 Go 版本统一为 go-version-file: mihomo/tsubasa/go.mod；Rust 1.95.0/--locked/go cache 已有；Java 仍硬编码 17/21，Gradle 缺 cache cleanup。 | go/java 版本读仓库文件；cargo --locked（Go 已修；Java/Gradle 仍缺；release run 已验证 Go/Java 路径）。 | 部分完成 | 部分验证（Go/Java 路径已云端运行；Java/Gradle 仍缺） |
| 04#3 | hygiene-and-license job | 可直接落地 | 强 | tool/native_licenses.py --check 只覆盖 po0-ffi 依赖；第二轮 P22 补 repo-hygiene 触发路径与全仓 *.sh/*.py 递归检查（30 shell/9 py）。 | 新增 job：bash -n、py_compile、license grep、三份 test -s、禁用数据 grep；本地脚本与 6 cases 通过；release checks job 云端通过。 | 本次完成 | 部分验证（脚本与 release checks job 通过；job 内各断言未单独记录） |
| 04#4 | self-hosted runner vars | 需要适配后落地 | 中 | 构建机不跑 Actions，可用 vars.MACOS_RUNNER \|\| 'macos-15' 留入口。 | 变量回退写法落地，不影响现有 macOS runner。 | 未实施 | — |
| 04#5 | CI 跨语言 interop | 需要适配后落地 | 中 | native-core 无跨语言对拍 job；MIHOMO_BIN 可作入口。 | native-core 增跨语言对拍 job，缺依赖显式失败。 | 部分完成 | 部分验证（本地 live 通过；native-core run core success，不含 live） |
| 04#6 | 构建 workflow 输入校验 | 需要适配后落地 | 中 | dispatch 参数未校验，版本号从版本真源读；第二轮 R16 在 native-release.yaml:13-16 给 dispatch tag 必填，:39-90 校验 native-v 格式、存在且与 HEAD/versionName 一致；第三轮 S5 核实 :62 已有标签格式正则（旧文档“无独立正则”错误），其余 dispatch 输入仍未校验。 | 正则/枚举校验输入，版本读 tool/bump_version 真源（tag 已校且 release run 通过，其他输入未校）。 | 部分完成 | 部分验证（tag 路径 release run 通过；其他输入未校） |
| 04#7 | 构建后强断言 | 可直接落地 | 强 | native-macos 打包后缺 version、codesign、entitlement、法务文件必过 step；第二轮 R19 新增 scripts/verify-macos-native.sh 共用步骤并接入 native-macos/native-release；第三轮 F13 增加逐架构 entitlements 校验（codesign -d --entitlements - --xml --arch），自测 13 cases。 | build 后独立断言 step 通过才 upload（本机 13 cases 与 release verify step 云端通过）。 | 本次完成 | 部分验证（verify step 云端通过；本机 13 cases） |
| 04#8 | 签名材料临时化 | 需要适配后落地 | 中 | Android 签名在构建机脚本，照临时文件+umask+always 清理。 | 签名临时文件 600、always 清理、缺 secret fail-closed。 | 未实施 | — |
| 04#9 | 外部下载 SHA-256 | 需要适配后落地 | 中 | 构建机下载 NSIS/NDK 未校验 sha256。 | 外部下载固定 SHA-256 不符即失败。 | 本次完成 | 未验证（release run 不执行 build.yaml） |
| 04#10 | tag 驱动 release | 可直接落地 | 强 | native-release 无 tag→meta→build 同 ref 的 meta job 结构；第二轮 R16 给 dispatch tag 必填/格式/存在/与 HEAD 和 versionName 一致，push 仅接受 native-v*，tag→version/commit 输出，7 个 job 用 version.commit 检出；第三轮 F14 对 Android APK versionName 提取后全等比较（sed + [[ != ]]）。 | meta job 校验 tag 写 outputs，所有 job needs 它并 checkout 同 ref（本机静态/自测与 release run 云端通过）。 | 本次完成 | 部分验证（release run 云端通过） |
| 04#11 | publish-release | 可直接落地 | 强 | 缺全绿才发、唯一 contents:write、SHA256SUMS、CHANGELOG notes；第二轮 R18 checks job 纳入 publish needs，R17 ProductVersion 严格比较；第三轮 S3 用 scripts/verify-windows-installer-version.mjs 精确比较安装器 ProductVersion（exit 0/1/2），F14 验包接入与 F13 一致；release 已云端成功。 | verify job 全绿才发，SHA256SUMS 与 notes 生成，可重跑（发布成功；重跑未验证）。 | 本次完成 | 部分验证（publish 云端成功；重跑未验证） |
| 04#12 | 每周规则同步 bot | 收益不足，暂缓 | 强 | 06-review：无明确定期更新规则快照前，暂缓周更机器人。 | 不排期。 | 暂缓 | — |
| 04#13 | 规则生成闸门 | 需要适配后落地 | 中 | 规则生成脚本缺双源 fallback、数量阈值与生成头。 | 双源+阈值+生成头写来源，测试覆盖异常输入。 | 未实施 | — |
| 04#14 | README 组织 | 收益不足，暂缓 | 中 | README 骨架可选。 | 参考。 | 暂缓 | — |
| 04#15 | CHANGELOG 规范 | 需要适配后落地 | 中 | po0 的 CHANGELOG 是旧写法，可补 Keep a Changelog/Semver 声明。 | 加声明与 [Unreleased] 并把 release notes 接 CHANGELOG。 | 未实施 | — |
| 04#16 | 三份治理文档 | 需要适配后落地 | 中 | 缺 CONTRIBUTING/SECURITY/CODE_OF_CONDUCT。 | 三份文档落地，SECURITY 写 out-of-scope。 | 部分完成 | 部分验证（文件存在；无自动验收） |
| 04#17 | THIRD_PARTY_NOTICES | 可直接落地 | 强 | 有 GPL-3.0 与 tsubasa PolyForm NOTICE，但无 THIRD_PARTY_NOTICES 与随包检查。 | 按八节结构补 THIRD_PARTY_NOTICES，法务文件随包并进发布断言（Android cmp 与 Windows 安装包存在性断言云端通过；法务复核未完成）。 | 本次完成 | 部分验证（hygiene 与 Android/Windows 打包断言云端通过；THIRD_PARTY_NOTICES 法务复核未完成） |
| 04#18 | Issue Forms | 需要适配后落地 | 中 | 现有模板是上游 FlClash 泛化中文版，无 PR 模板。 | 按 native 平台重做 issue forms 与 PR 模板。 | 未实施 | — |
| 04#19 | Monorepo Layout 注释树 | 收益不足，暂缓 | 弱 | 文档可选。 | 参考。 | 暂缓 | — |
| 04#20 | 打包逻辑放仓库脚本 | 需要适配后落地 | 中 | 构建机脚本可本地复现；Actions 只做入口。 | 打包脚本在 repo 内可本地跑，workflow 只调用。 | 未实施 | — |
| 04#21 | artifact 命名与 retention | 收益不足，暂缓 | 弱 | 命名与 retention 约定成本低。 | 参考。 | 暂缓 | — |
| 05#1 | 抗丢包 Scorecard | 需要实验或实机验证 | 强 | 06-review：残余丢包率与 FEC 统计口径/时间窗/分母不同，暂不显示评级。 | 先做只读快照；评分公式不照搬。 | 未实施 | — |
| 05#2 | 多路径健康轨道 | 需要实验或实机验证 | 强 | per-path 数据未暴露；paths 默认 1、>1 只支持 UDP 且只冗余不聚合。 | 遥测有 PathStat 后，paths>1 才显示。「不写并发加速」。 | 未实施 | — |
| 05#3 | TelemetrySnapshot | 需要实验或实机验证 | 强 | model.rs 的 Status/Traffic 无 RTT/loss/重传；monitor.rs 只记 Traffic。 | 1 Hz 小 DTO + 日志按需 + 回退清窗，暂停机制复用。 | 部分完成 | 部分验证（core 编译/单测通过） |
| 05#4 | 能力徽标 | 需要适配后落地 | 中 | Node 只有 name/kind/delay，无能力与 pqSecured 字段。 | 只对 tsubasa 节点显示；区分已配置与已协商。 | 未实施 | — |
| 05#5 | 吞吐图规格 | 需要适配后落地 | 中 | TrafficChart 已改 45 固定槽、niceCeiling 量程、3 个 y 刻度，下行填充+2pt 实线、上行 1.25pt 虚线，图高 88，无数据占位；chart-scale 单测通过。 | 固定 45 槽 + niceCeiling + 3 个 y 刻度，上下行样式分（npm test/typecheck/build 通过）。 | 本次完成 | 已验证（npm test/build） |
| 05#6 | 状态优先 Dashboard | 需要适配后落地 | 中 | HOME_CARDS 可排序，不能改用户排序；可加不可藏的健康带。 | 页首加 tsubasa 健康带，未接入隐藏。 | 未实施 | — |
| 05#7 | 设置分组与服务真值 | 需要适配后落地 | 中 | RuntimeCard 从 Status 实时派生引擎/TUN/路由/节点；第二轮 ST7 删除无数据内核版本/规则库行与内部说明；原验收的内核版本/规则库/服务在线仍缺现有字段。 | 内核版本/tun/规则库/服务在线用派生布尔，日志独立按需（前端已验收，缺字段部分未完成）。 | 部分完成 | 已验证（npm test/build） |
| 05#8 | 新干线主题 | 收益不足，暂缓 | 中 | po0 设计语言不照搬，保留 ADR 0022 默认主题。 | 参考。 | 暂缓 | — |
| 05#9 | 指标网格 | 需要适配后落地 | 中 | TrafficCard 的 StatBox 缺 sub 文案，RTT/PMTU 等要等 telemetry。 | 每个值一大值一小字上下文，monospace 数字。 | 未实施 | — |
| 05#10 | 空态与可行动错误 | 需要适配后落地 | 中 | Windows 错误 banner 按 6 类引擎错误给跳转；第二轮 P21 修直连误提示去订阅，区分 stopped/direct/noGroup；单路径仍缺字段。 | 空态区分未连接/单路径；错误写缺什么怎么修（前端已验收，单路径未完成）。 | 部分完成 | 已验证（npm test/build） |
| 05#11 | macOS 菜单栏面板 | 需要适配后落地 | 中 | MenuView.swift 是落点，照信息层级改，不搬主窗口布局。 | 面板状态、连接按钮、两个 Picker、节点菜单、打开退出齐全。 | 未实施 | — |
| 05#12 | 侧栏底部常驻状态 | 收益不足，暂缓 | 弱 | Layout.tsx 侧栏底部已加 live status pill：连接中/已连接+uptime/未连接+节点名；useNow 仅连接时每秒 tick，页面隐藏暂停。 | 三态 pill 与 uptime 正确显示（npm test/typecheck/build 通过；未截图）。 | 本次完成 | 已验证（npm test/build） |
| 05#13 | 节点编辑高级选项 | 需要适配后落地 | 中 | tsubasa 新参数若平铺十几项，应折叠进高级网络选项。 | 高级网络选项默认折叠，常用项在前。 | 未实施 | — |

## 3. 合并后的机制组

同一机制的多条原建议共用一个实施单元（覆盖 131 条、不重不漏；组内单条仍各自验收）。组名是复核归并，不是新编号。

| 组 | 机制组 | 覆盖原编号 | 合并结论 |
|---|---|---|---|
| G1 | macOS 安装可信链与本地控制面 | 01#1、01#2、01#3、01#4、01#5、01#6、01#7、01#8、01#9、01#10、02#14、02#15、02#16 | 只做 01#1 安装预检与 01#2/01#5/01#10、02#16 的适配；01#3–4/6–7/9 的 loopback HTTP、Bearer 轮询模型不适用（po0 同进程 FFI+命名管道），不重复建设。 |
| G2 | macOS TUN、路由与网络状态 | 01#11、01#12、01#13、01#14、01#15、01#16、01#17、01#18、01#19、01#20、01#27、01#28、01#29、01#30、01#31 | 01#17/19/20 是状态恢复与子进程并发读的适配点，01#11/27 小改；01#14/16/28 与 mihomo 路由冲突，其余不适用。 |
| G3 | macOS Fake-TCP（独立立项） | 01#21、01#22、01#23、01#24、01#25、01#26 | 六条是同一机制的拆分，只能按 06-review 做 07-macos-faketcp.md 可行性，未过立项不改系统防火墙。 |
| G4 | macOS UI、窗口与打包 | 01#32、01#33、01#34、01#35、01#36、01#37、01#38、01#39 | 按 po0 的 AppKit/WKWebView 外壳取菜单、窗口单实例与打包小改；@Observable 需 macOS14 availability；其余参考。 |
| G5 | iOS 参考（全部不适用） | 01#40、01#41、01#42、01#43、01#44、01#45、01#46、01#47、01#48、01#49、01#50 | po0 不做 iOS，只作设计参考，不投入。 |
| G6 | 跨语言协议与测试体系 | 01#51、01#52、01#53、01#54、03#3、03#4、03#5、03#8、03#9 | 同机制：golden vectors → Go interopserver → 四级梯子 → FEC 压测 → StreamConfig 闭包；先验证再立项，不能宣称已覆盖。 |
| G7 | Android VPN 生命周期与入口 | 02#1、02#2、02#3、02#4、02#5、02#6、02#7、02#8、02#9、02#10、02#11、02#12、02#13 | 02#1 可直做，02#5 已有只回归，02#6 先实测；其余适配后落。 |
| G8 | Windows 平台集成 | 02#17、02#18、02#19、02#20、02#21、02#22、02#23、02#24、02#25、02#26、02#27 | 先核实 TUN 依赖加载与 wintun 链（02#18/19 实验），02#22/27 不适用，其余适配。 |
| G9 | 共享核心与协议文档 | 03#1、03#2、03#6、03#7、03#10、03#11、03#12、03#13、03#14、03#15、03#16 | 文档、错误类型、生命周期 API 等适配；03#6–7/16 收益不足。 |
| G10 | Engineering CI 与发布治理 | 04#1、04#2、04#3、04#4、04#5、04#6、04#7、04#8、04#9、04#10、04#11、04#12、04#13、04#14、04#15、04#16、04#17、04#18、04#19、04#20、04#21 | 04#3/7/10/11/17 可立即落地优先；04#12 周更暂缓；其余适配。 |
| G11 | 遥测与链路诊断 UI | 05#1、05#2、05#3、05#4、05#5、05#9 | 都依赖 05#3 TelemetrySnapshot 试点：先只读快照，不做评分；其余是呈现。 |
| G12 | 界面信息架构与文案 | 05#6、05#7、05#8、05#10、05#11、05#12、05#13 | 按 ADR 0022 默认主题；只取状态优先 Dashboard、空态和菜单栏小项；05#8/12 暂缓。 |

合并覆盖校验：12 组覆盖 131 个编号，无缺、无多。

## 4. 新发现借鉴点

以下 3 条是审计自扫 yamabiko-slugger 源码得到的、原 01–05 报告未单列的候选，不进入 131 条统计，也不改总表归类；每条给双方源码证据、差距与建议。

| 编号 | 借鉴点 | yamabiko 源码依据 | 当前项目现状/差距 | 建议与优先级 |
|---|---|---|---|---|
| NF-01 | RingLogger 有界日志：容量上限 + 单行上限 + 序号游标 | `windows/crates/tsubasa-core/src/transport/config.rs:329-417`：`DEFAULT_CAPACITY = 120`、`MAX_LINE_LEN = 320`、`meta() -> (count, seq, cap)`、`snapshot() -> LogsSnapshot{logs, log_seq, log_cap}`；`transport/engine.rs:862-910,968-975` 遥测带 `log_seq/log_count/log_cap`。 | `crates/core/src/engine/monitor.rs:20` `KEPT: usize = 500`；`monitor.rs:296-298` `logs()` 全量 clone；`monitor.rs:461-466` push_capped；`crates/core/src/model.rs:269-277` LogEntry 只有 level/message/at，无 seq 无单行上限；`monitor.rs:484-503` parse_log 不截断；只有 `monitor.rs:208-214` only_proxy 切换才 clear。 | 给 LogEntry 加 log_seq 游标、日志改有界快照并限单行（120/320 可参数化，先对齐现有 KEPT）；单测覆盖环绕/截断/seq 重同步。需要适配后落地，中。 |
| NF-02 | StreamStats：每流 35+ 字段的只读统计 DTO | `windows/crates/tsubasa-core/src/stream/conn.rs:44-96`：srtt_ms、min_rtt_ms、bandwidth_bps、cwnd、inflight、streams、tail_repairs、tail_rebuilt、repairs、repaired、rebuilt、lost、loss_rate、packet_loss、pacing_rate_bps、loss_factor、knee_bps、overdriven、sent_bytes、sent_packets、lost_bytes、delivered_bytes、datagrams_* 等；`transport/engine.rs:577-584` `pub fn stream_stats(&self) -> Option<StreamStats>`，仅 stream_conn 存在且未关；ensure_stream_conn 只在 ActiveTransport::Udp 且 CAP_STREAM 有。 | `mihomo/tsubasa/internal/stream/conn.go:573` 只有一行 fmt.Fprintf debug 输出；crates/core/src/engine/monitor.rs:42-53,109-136 只有 Traffic/Connections；全仓 grep StreamStats/stream_stats 无命中。 | 不新建测量子系统：05#3 TelemetrySnapshot 已预留后，把现有 estimator 以 stream_id 键的只读 DTO 挂上（1 Hz，feature 开关）；先做数据合同，不做评分。需要适配后落地，中。 |
| NF-03 | StreamConn.set_event_observer：锁外事件回调代替轮询 | `windows/crates/tsubasa-core/src/stream/conn.rs:492-511`：`pub fn set_event_observer(&self, handler: Option<ObserverFn>)`，inbound bytes / EOF / reset-error / send-buffer space 时锁外调用，注册时已有待处理事件立即触发。 | crates/core 无 ObserverFn/set_event_observer 命中，monitor 只有 pull 1 Hz/notify_wake；无等价流级唤醒 API。 | 若之后暴露流级读路径，用该回调契约唤醒调度而非加轮询；当前只在流 API 设计稿验证，不当 05#3 前置。需要实验或实机验证，弱。 |

### 排查后不列为新发现的候选（避免重复投入）

- DNS 抑制（原候选 NF-03）：mihomo/upstream/dns/middleware.go:179-180 的 fake-ip 路径已对 SVCB/HTTPS 回空，:206-208 在 ipv6=false 时已回空 AAAA；不是空白。非 fake-ip 路径是否需补齐待确认，不冒充新发现。
- 重连/切路径：mihomo/upstream/adapter/outbound/tsubasa.go:1536-1577 的 reconnectLoop 有 backoff+attemptID token，:1065-1121 Reset/rehandshake，:1123-1166 switchWithDeadline 250ms；不构成 po0 缺口。
- StreamTally：po0 的 mihomo/tsubasa/internal/stream/tally.go 已有同实现，非差距。TunnelRuntime 的 60s 窗口/断开清空属 05#3 的采样状态机，已覆盖。

## 5. 实施结果汇总

2026-12-25 发布后验证更新（board #144；第三轮终审与之前轮次见 §10–§13 历史）；逐条状态与验证状态以 §2 总表末两列为准，发布后验证事实见 §14。

### 5.1 本次完成 24 条

- macOS：01#1、01#2、01#10、01#17、01#20、01#46（release macOS job 编译并运行 81 XCTest / 0 failures；真实安装/DNS/路径未实机）；01#19（core 单测与 CI XCTest 通过，macOS 实机未验证）。
- Windows：02#14、02#19（Linux 纯函数测试通过，Windows 目标已编译、安装运行与 windows-smoke 11 项通过；ACL 越权/真实切网未验证）；05#5（npm 验收通过）。
- Android：02#2、02#4（F1/F2 修复；JVM 53 项通过，release Android job 的 `./gradlew testDebugUnitTest assembleRelease assembleDebug assembleDebugAndroidTest --no-daemon` BUILD SUCCESSFUL 4m2s，APK versionName/licenses/apksigner 校验通过，android-motion 模拟器 OK (11 tests)；真机未验证）。
- core：02#23（Linux 单测通过，Windows smoke 已验证系统代理设置/直连/TUN 切换/停止清除且无残留 mihomo；macOS networksetup 与失败路径未验证；F6 字段级恢复+readback）。
- 跨语言协议：01#53、03#4、03#8（Rust/Go/live 已跑通；第三轮 F5 fixture 29 项、S1 live 1 passed、FEC 复跑；release macOS job core lib 291 passed / 0 failed / 6 ignored、share_links 1 passed、live_interop 0 passed / 1 ignored，native-release 不执行 darwin ignored 测试）。
- Engineering：04#1、04#3、04#7、04#9、04#10、04#11、04#17（release run 51766069179 全 9 job success；04#9 的 build.yaml:276 rustup-init SHA-256 校验未被 release run 执行，仍未验证；F13/F14/S3 已核对）。
- UX：05#12（npm 验收通过）。

### 5.2 部分完成 11 条

- 01#11：S3 已加逐服务逐协议+bypass 快照/仅恢复匹配值；默认 bypass 仍 7 条且未用 SCDynamicStore 选主服务。
- 01#47、05#3：TelemetrySnapshot 只读小 DTO 已加（model.rs / ffi Record）；无 RTT/loss/path/pq/harq/uptime，无 1 Hz 定时器。
- 02#1：S8 core 只读脱敏 preview API + Android 消费已做；第三轮 S7 收口 `profiles::extract_links_with_source` 与 Android `showShareLinkImport` 单入口，M6 建议关闭；无 tsubasa:// 深链。release：JVM 53 项通过、完整 Gradle/APK 构建通过；真机未验证。
- 02#6：物理网络回调/1s 防抖/Doze 延迟/乱序 generation 已做（S6 修复 screenOn 阻断）；F3/F4 修复测试 key 与 pendingGeneration；JVM 53 项与完整 Gradle/APK 构建通过；缺 setUnderlyingNetworks，真机未验证。
- 04#2：S4 Go 版本推导已修；Java 仍硬编码 17/21，Gradle 缺 cache cleanup；release 已跑通 Go/Java 路径。
- 04#5：native-core 覆盖 Go+tsubasa 单元与 engine，不含 live interop；native-core run 51758974928 core success（2026-12-25T08:56:57Z），本地 live 1 passed；无 Swift/Kotlin。
- 04#6：version 从 build.gradle.kts、dispatch tag native-v<version>；native-release.yaml:62 已有标签正则，R16 另加 dispatch tag 必填与存在/commit/versionName 一致校验；release tag 路径已跑通；其他 dispatch 输入仍未校验。
- 04#16：SECURITY+CONTRIBUTING，无 CODE_OF_CONDUCT。
- 05#7：RuntimeCard 实时派生；ST7 删除无数据项，内核版本/规则库版本/服务在线仍缺现有字段。
- 05#10：未连接/直连/无策略组空态与可行动错误 banner 已做（P21 修直连误提示）；单路径仍缺字段。

### 5.3 未实施与不采纳

未实施 53 条 = 原「需要适配后落地」37 + 原「需要实验或实机验证」16（原 17 中 02#6 改部分完成）。未采纳 42 条 = 原「不适用」23 + 原「收益不足，暂缓」16 + 原「与当前架构冲突」3；另有原「已有实现，无需重复开发」1 条（02#5）只留回归。逐条原因见 §2 的「现状/差距一句」与「验收一句」。

备注：01#21–25 只有 `docs/research/yamabiko-slugger/07-macos-faketcp.md` 可行性评估（结论本轮不做），无实现，计未实施；02#12 所述 Android 14 foregroundServiceType 在 HEAD 已存在 specialUse、本轮 manifest 未改，计未实施；02#18 的 sing-tun wintun 是 go:embed 内存加载，已核实无需同目录 hash。

### 5.4 验证状态（35 条有代码落地）

- **已验证 7 条**：01#53、03#4、03#8、05#5、05#7、05#10、05#12。
- **部分验证 27 条**：01#1、01#2、01#10、01#11、01#17、01#19、01#20、01#46、01#47、02#1、02#2、02#4、02#6、02#14、02#19、02#23、04#1、04#2、04#3、04#5、04#6、04#7、04#10、04#11、04#16、04#17、05#3。
- **未验证 1 条**：04#9。

验证状态定义见 §1；未验证与部分验证均不等于验收通过，具体缺口见 §7、§8、§10–§14。第三轮终审将 02#2、02#4、02#6 从「未验证」升为「部分验证」（当时仅 JVM 53 项；现完整 Gradle/APK 构建通过、真机未验证）。**发布后（board #144）**将 01#1、01#2、01#10、01#17、01#20、01#46 与 04#1、04#2、04#6、04#7、04#10、04#11 由「未验证」升为「部分验证」；04#9 仍为未验证（release run 不执行 build.yaml 的外部下载校验）。已验证 7 条不变，部分验证 27 条，未验证 1 条。

## 6. 修改文件范围

各 owner 改代码、配置、测试与文档；audit 第五轮、audit2 第六轮与第三轮终审只复核并修订 07/08（第六轮与第三轮另修订 `docs/development/release.md`），未改代码；未改版本号。上述工作树已由 coordinator 提交为 `dc358f59a49f22337e4aa3d5195c8ab7e08612b5` 并打 tag `native-v8.9.11-tsu` 发布（release 2026-12-25T10:41:59Z）；发布后验证更新（`docs/native-release-notes.md`、07/08）由 coordinator 提交为 `627905494d5e64b5021203ef11058835ae77e920`（`docs: record 8.9.11-tsu release verification`）并 push `origin/main`，tag `native-v8.9.11-tsu` 仍指 `dc358f59`。按域（第三轮终审时 `git status --short` 的工作树范围；发布后 HEAD 见下）：

- 共享核心：`crates/core/src/engine/{controller,mod,monitor,process,sysdns,sysproxy}.rs`、`lib.rs`、`links.rs`、`logfile.rs`、`model.rs`、`profiles.rs`、`settings.rs`、`tests.rs`、`util.rs`、`whitelist/{client,mod,route}.rs`、`share_link_preview.rs（新）`、`crates/core/Cargo.toml`、`crates/ffi/src/lib.rs`、`crates/core/tests/{tsubasa_live_interop.rs,tsubasa_share_links.rs,tsubasa_share_links.json}`。
- macOS：`apps/macos/Sources/Po0Clash/{AppModel.swift,Platform.swift,Bridge.swift}`、`apps/macos/Sources/Po0System/{TunEngine.swift,NetworkPathModel.swift（新）,PrivatePermissions.swift（新）,SystemDNSPlanner.swift（新）,SystemDNSRecordStore.swift（新）,PrimarySystemDNSController.swift（新，在 Po0System 不在 Po0Clash）,SettingsSaveDrainer.swift（新）,SystemDNSAutoSwitch.swift（新）}`、`apps/macos/Tests/Po0SystemTests/{TunEngineTests,NetworkPathModelTests,PrivatePermissionsTests,SystemDNSPlannerTests,SystemDNSRecordStoreTests,PrimarySystemDNSControllerTests,SystemDNSAutoSwitchTests,SettingsSaveDrainerTests,MacOSWiringTests}.swift`（共 81 个 `func test`）、`apps/macos/Package.swift`、`apps/macos/scripts/bundle.sh`、`docs/development/native-macos.md`。
- Windows：`apps/windows/src-tauri/src/{main.rs,controller_acl.rs,netwatch_route.rs,tray_text.rs,shell/{commands.rs,mod.rs,netwatch.rs,tray.rs}}`、`apps/windows/src-tauri/tauri.conf.json`、`apps/windows/src/{pages/Home.tsx,pages/Settings.tsx,pages/settings/Cards.tsx,layout/Layout.tsx,lib/chart-scale.ts,lib/connection-status.ts,lib/engine-error.ts,lib/clock.ts（新）,lib/use-now.ts（新）,lib/locales/parts/home.js,lib/locales/parts/settings.js}`、`apps/windows/tests/{chart-scale,connection-status,clock,engine-error,legal-resources}.test.mjs`（5 个新文件）、`docs/development/native-windows.md`。
- Android：`apps/android/app/src/main/AndroidManifest.xml`、`Engine.kt`、`MainActivity.kt`、`StartupAutoConnect.kt（新）`、`vpn/{Po0VpnService.kt,VpnLifecycleState.kt（新）,RestoreReceiver.kt}`、`ui/{OverrideScreen.kt,SubscriptionsScreen.kt,ShareLinkPreview.kt,AppViewModel.kt}`、`NetworkPath.kt`、`VpnConsent.kt`、`res/values*/strings.xml`、`res/xml/{backup_rules.xml,data_extraction_rules.xml}`、`app/src/test/...`（NetworkSwitchTest 17/VpnConsentTest 4/ShareLinkPreviewTest 6/RestoreReceiverTest 3/StartupAutoConnectTest 13/VpnLifecycleStateTest 14 等，另有原有 DelayBatchState/EngineConnectedAt/ProfilePreview/AllowedApplications/VpnIntent/VpnRoutes/DashboardBlocks 用例）、`app/src/main/assets/licenses/*`（5 文件）。
- Engineering/docs：`.github/workflows/`（8 个原有 yaml 改动 + 新增 `repo-hygiene.yaml`）、`tool/check_repo_hygiene.sh`、`tool/check_repo_hygiene_test.sh`、`scripts/verify-macos-native.sh（新）`、`scripts/verify-windows-installer-version.mjs（新）`、`tool/verify_macos_native_test.sh（新）`、`tool/native_release_version_test.sh（新）`、`tool/check_comment_density.sh`、`.gitignore`（新增 `/mihomo/tsubasa/interopserver` 忽略项）、`docs/development/release.md`、根 `SECURITY.md`/`CONTRIBUTING.md`/`NOTICE`/`THIRD_PARTY_NOTICES.md`、`docs/features/tsubasa.md`、`docs/features/share-link-nodes.md`、`mihomo/patches/0004-tsubasa-share-link-fixture.patch（新）`、`mihomo/tsubasa/cmd/interopserver/main.go`、`mihomo/tsubasa/internal/fec/loss_workload_test.go`。
- 研究文档：`docs/research/yamabiko-slugger/07-implementation.md`（本文件）、`08-results.md`。

不属于本轮修改范围，内容保留不变：`docs/README.md`、`docs/research/yamabiko-slugger/01–06` 等用户文件（第三轮时点未提交，随后随 `dc358f59` 提交），以及 `mihomo/upstream` 子模块的 dirty 状态（21 个 tracked 文件修改 + 多项未跟踪；子模块 HEAD 仍 `3f27ef39f8c96bbfbc8b0b9bb10f5c9ef60149d8`，主仓 gitlink 指针未变）。第三轮复验检查：**`mihomo/tsubasa/interopserver` 已删除，不存在构建产物**；`.gitignore:94-95` 增加 `/mihomo/tsubasa/interopserver` 忽略项；`mihomo/tsubasa/cmd/interopserver/main.go` 7437B；第三轮时点未跟踪最大为 `docs/research` 与 `apps/android/app/src/main/assets` 等目录（不含二进制）。

`git status` 快照（第三轮）：68 个 tracked 条目改动（67 个 tracked 文件修改 + 1 个子模块指针），75 个 untracked 文件（`git status --porcelain -uall`；`--short` 因目录折叠计 119 项），含新测试、新模块、patch、法务文档、研究文档；`git diff --cached` 为空。**发布后当前状态（文档提交后）**：HEAD `627905494d5e64b5021203ef11058835ae77e920`（`docs: record 8.9.11-tsu release verification`，已 push `origin/main`；tag `native-v8.9.11-tsu` 指 `dc358f59a49f22337e4aa3d5195c8ab7e08612b5`）；`git status --short --untracked-files=all` 仅 ` m mihomo/upstream`（既有 dirty，非本轮）；无 staged、无未跟踪文件。

## 7. 测试与验证

2026-12-25 第三轮终审复验（audit2）本地执行记录 + 发布后（board #144）native-v8.9.11-tsu release CI 记录；标注「前轮」的为此前轮次记录；未执行者明确标注「未验证」。本轮只改文档，未改代码；文档提交 `62790549` 并 push `origin/main`。

| 范围 | 实际执行 | 结果 |
|---|---|---|
| **发布 CI（board #144）** | release workflow run `51766069179`（tag push `native-v8.9.11-tsu`，headSha `dc358f59a49f22337e4aa3d5195c8ab7e08612b5`，9 个 job：version/checks/ui/android/android-motion/windows/windows-smoke/macos/publish） | **全部 9 个 job success，完成 2026-12-25T10:38:47Z**；release `native-v8.9.11-tsu` 已发布（isDraft=false、isPrerelease=false、Latest，8 资产：3 APK、Windows setup exe、macos.zip、install.sh、install.ps1、SHA256SUMS.txt）；本地下载全部资产 `sha256sum -c SHA256SUMS.txt` **7 文件全部 OK**；publish 日志 7 资产 : OK |

| 范围 | 实际执行 | 结果 |
|---|---|---|
| core | `cargo fmt -p po0-core -p po0-ffi -- --check`；`cargo clippy --locked -p po0-core -p po0-ffi --all-targets -- -D warnings` | 均 exit 0 |
| core | `cargo test -p po0-core -p po0-ffi` | exit 0：po0-core lib **291 passed / 0 failed / 11 ignored**（共 302，15.97s）；tests/tsubasa_share_links **1 passed**；tests/tsubasa_live_interop 0 passed / 1 ignored；po0-ffi lib **1 passed**；doc-tests 0 |
| core | `bash tool/check_comment_density.sh < /dev/null` | exit 0（全仓） |
| Go / tsubasa fixture | 干净副本 `/tmp/audit2-r3-go.2gPkim/mihomo/upstream`：`git -C mihomo/upstream archive HEAD \| tar -x -C ...`（`git archive HEAD mihomo/upstream` 只导出空目录，因 submodule gitlink；未用子模块 dirty 内容）+ 复制 `mihomo/tsubasa` + `bash mihomo/patches/apply.sh` 应用 0001–0004 + `go test ./common/convert -run '^TestTsubasaShareLinkFixture$' -count=1 -v` + 完整 `go test ./common/convert -count=1` | APPLY_RC=0；**29/29 subtests PASS**（ok 0.013s）；完整 convert 包测试 rc0（ok 0.016s）；crate/testdata/工作区 testdata 三方 fixture sha256 均 `d34b6b6297ddf725d4d014a9c124b9549f18142bc63c44a44fcbe685f2a6bb3b`（diff=0）；Go 测试文件与工作区 `tsubasa_share_fixture_test.go` sha256 均 `6aee62e6c696a101f8aa1f461c503ad7400f23bfc4b791ee96baf2b60700f725`；patch 0004 共 1429 行（2 files/1387 insertions）；`common/convert` 不需要 sibling `../tsubasa`（全量构建/互通另需） |
| Go / tsubasa live | `MIHOMO_BIN=/tmp/mihomo-tsubasa-debug cargo test -p po0-core --test tsubasa_live_interop -- --ignored --nocapture` | **1 passed / 0 failed**（0.98s）；五节点（UDP/FEC/丢包/no_pq/TCP）×五组载荷逐字节回显，日志 `/tmp/audit2-r3-live.log` |
| Go / tsubasa FEC | `go test ./internal/fec -run '^TestFECLossWorkload$' -count=1 -v` | **PASS**：packets=25000 payload=1200 lost=2500 delivered=25000 reconstructed=2500 peakDecoder=18000 peakEncoder=2092800 elapsed=30.197605ms throughput=7947.7 Mbps；环境 x86_64、32 线程、AMD Ryzen 9 9950X 16-Core；日志 `/tmp/audit2-r3-fec.log` |
| Windows | `cargo test -p po0-clash`（Linux 宿主）；`cargo fmt -p po0-clash -- --check`；发布后 release Windows job + windows-smoke | **14 passed / 0 failed**（controller_acl 5、netwatch_route 7、tray_text 2）；**Windows 原生构建成功**；Verify installer 用 ProductVersion 精确比较 8.9.11-tsu（`scripts/verify-windows-installer-version.mjs`）通过；**windows-smoke 安装并运行打包应用通过**：saved nodes visible before connecting、system proxy set while running、direct mode applied without a test proxy、traffic overview includes bounded history/connection counts、system proxy cleared in tun mode、tun adapter po0-clash is up、tun adapter owns an IPv4 default route、saved nodes remain visible after disconnecting、system proxy clear after stop、tun adapter removed、no mihomo.exe left；ACL 越权/真实切网/桌面休眠未验证 |
| Windows 前端 | `cd apps/windows && npm run typecheck && npm test && npm run build`；发布后 ui job `npm test`、`npm run build`、`npm run test:ui` | typecheck exit 0；**62 tests / 62 pass / 0 fail**；`vite build` 成功（575ms）；**发布后 ui job：npm test 62 pass / 0 fail；npm run build 通过；Playwright `test:ui` 36 passed**；未截图 |
| macOS | 本机无 Swift/Xcode（`command -v swift swiftc xcodebuild` 为空）；审计 grep `func test` 共 **81**；`bash -n apps/macos/scripts/bundle.sh`、`bash -n scripts/verify-macos-native.sh` 通过；**发布后 release macOS job（macos-26-intel）**：`bundle.sh` 编译并运行 9 个 XCTest suite 共 **81 tests，0 failures**（MacOSWiring 3、NetworkPathModel 16、PrimarySystemDNSController 21、PrivatePermissions 3、SettingsSaveDrainer 2、SystemDNSAutoSwitch 2、SystemDNSPlanner 7、SystemDNSRecordStore 9、TunEngine 18）；core lib 291 passed/0 failed/6 ignored；tests/tsubasa_share_links 1 passed；tests/tsubasa_live_interop 0 passed/1 ignored；Verify macOS package 通过；po0-e2e artifact 已上传但未启动运行 GUI/E2E | **XCTest 已编译并全部通过**；真实安装脚本/DNS/系统代理切换未实机；native-release 的 macos job 不含 `native-macos.yaml` 的 `Test core with the darwin engine`，ignored 测试未跑 |
| Android | 发布后 release Android job：`./gradlew testDebugUnitTest assembleRelease assembleDebug assembleDebugAndroidTest --no-daemon` | **BUILD SUCCESSFUL in 4m 2s**；Verify APKs 断言每个 APK versionName == 8.9.11-tsu、apksigner verify、内嵌 assets/licenses/{LICENSE,NOTICE,THIRD_PARTY_NOTICES.md,mihomo/tsubasa/LICENSE,mihomo/tsubasa/NOTICE} 与源文件 cmp 一致；android-motion/motion 模拟器测试 **OK (11 tests)**；临时 JDK 17 下本地 JVM 53 项仍通过；真机 TUN/授权/切网未验证 |
| Engineering | `bash tool/check_repo_hygiene.sh` exit 0；`bash tool/check_repo_hygiene_test.sh` → 6 cases passed；`bash tool/verify_macos_native_test.sh` → 13 cases passed；`bash tool/native_release_version_test.sh` → 19 cases passed；`CARGO_NET_OFFLINE=true python3 -B tool/native_licenses.py --check` exit 0；`actionlint` exit 0；`shellcheck` 6 脚本 exit 0；`bash -n` 6 脚本无错；`node --check` exit 0；`git diff --check` exit 0；发布后 release run 9 job success；checks job `tool/check_repo_hygiene.sh` 与 `tool/native_licenses.py --check` 通过 | 本地全部通过；**release workflow 已云端运行**；未运行 `build.yaml`（04#9 外部下载 SHA-256 校验仍未验证）；真机 macOS codesign 验包与 Windows 普通用户休眠/切网未验证 |
| 交付卫生 | `git status --short`、`git status --porcelain -uall`、`git diff --check` | 发布后（文档提交后）1 项：` m mihomo/upstream`（既有 dirty，21 M + 14 ??）；`-uall` 无未跟踪文件；`git diff --cached` 0 文件；HEAD `62790549`（`docs: record 8.9.11-tsu release verification`，已 push `origin/main`；tag `native-v8.9.11-tsu` 指 `dc358f59`，已发布）；`docs/native-release-notes.md` 已随 `dc358f59` 提交，07/08 文档提交 `62790549`；`mihomo/tsubasa/interopserver` 不存在（已删除，`.gitignore:94-95` 忽略） |

未做 GUI 视觉截图验证；未跑完整端到端/真机。上表只有实际执行过的结果，未执行者已标注。前轮的 273/60/23 与第六轮的 284/62/26 为当时记录，第三轮实跑为 291/62/29，Android JVM 53 项、macOS grep 81 项、live 1 passed、FEC 30.197605ms。**发布后（board #144）**：release macOS job 81 XCTest 全部通过、core lib 291 passed/6 ignored；Android 完整 Gradle/APK 构建成功、模拟器 11 tests OK；Windows 构建/安装/11 项 smoke 通过；ui job 62 tests + Playwright 36 passed；publish 8 资产发布。

## 8. 剩余风险与待实机验证

**发布后当前状态（board #144）**：release run 51766069179 全部 9 个 job success（version/checks/ui/android/android-motion/windows/windows-smoke/macos/publish）；macOS job 编译并运行 81 XCTest / 0 failures；Android 完整 Gradle/APK 构建成功、模拟器 11 tests OK；Windows 原生构建成功、安装器 ProductVersion 精确校验、windows-smoke 11 项通过；ui job npm test 62 + Playwright 36 passed；release 8 资产已发布并本地 `sha256sum -c` 7 文件 OK。**仍未验证**：macOS 真机 GUI/特权安装/DNS 与系统代理切换；Android 真机 TUN/授权/切网；Windows 普通用户桌面休眠与切网；GUI 截图；产品级性能对比（§9）；`build.yaml` 外部下载 SHA-256 校验（04#9）；`native-macos.yaml` 的 darwin engine ignored 测试（release macOS job 不执行）；po0-e2e artifact 未启动。

**发布后仍存风险**：
- macOS 真机：TunEngine 源预检到提权 shell `cp` 之间 TOCTOU；root shell 不重跑 codesign 与父目录链；`netstat` 失败时回退启发式；interopserver 通过 reflect/unsafe 访问未导出 `relay.Config.noPQ`；sysproxy/sysdns 的真实 `networksetup` 服务名/错误文案/IO 未实机；`autoSetSystemDns` 仅 tun 且 isRunning 接线；F9/F10 更名/接管语义仅单测；81 XCTest 全过但上述未实机。
- Android 真机：TUN/授权/开机恢复/Always-on/撤销/快速 stop→start/系统销毁重建未验证；未调用 `setUnderlyingNetworks`；P23 低风险残余（fail/revoke 锁外复核与副作用间新 start 到达可能短暂覆盖/一次多余 disconnect；`engine.vpnOptionsLock` 仍跨 core.start 仅 IO；进程立即被杀来不及异步清理）；界面未直接展示 core `warnings` 文本。
- Windows：真实切网/休眠/ACL 越权未验证；`shell/netwatch.rs` 依赖 TUN 别名 `po0-clash`；`default_routes()` 失败返回空使 `uplink()` 为 None，会触发一次 `core.network_changed()`；netwatch 路由 API 与 controller_acl 为 cfg(windows)；PowerShell 本地无 pwsh；真实 codesign 未运行；Tauri 目标已编译，但 `x86_64-w64-mingw32-gcc` 交叉检查仍缺。
- core/工程：`build.yaml` 外部下载 SHA-256 校验未由 release run 执行（04#9 未验证）；`mihomo/upstream` 子模块 dirty（非本轮，需确认归属）；`THIRD_PARTY_NOTICES` 有 TODO，GPL-3.0+PolyForm 组合需单独法务；TelemetrySnapshot 无 RTT/loss/path 字段、无 1 Hz 定时器；core cfg 分支未在目标平台逐个编译；ci 只覆盖 native-release，native-core 不含 live interop。
- 交付：本机无 Swift/Xcode、JDK 17 仅临时；本机 run 53 JVM 仍在，完整 Gradle 由 CI 跑；Go 全量测试/互通构建需 sibling `../tsubasa`（`common/convert` 不需要）；未做 GUI 截图/端到端/真机；无产品级性能对比。

### 8.1 第三轮终审时详细记录（历史，发布后已由 §14 更新）

以下「未编译/未跑/未云端」等为第三轮时点；发布后 release CI 已编译运行 macOS XCTest、Android 完整 Gradle、Windows 构建/安装/smoke 与 Actions，仍存风险以上文「发布后当前状态」为准。
- **第三轮终审后的残余风险**：macOS TunEngine 从源预检到提权 shell `cp` 之间仍有 TOCTOU 窗口（安装脚本只依赖预检与自身重验）；root shell 只重验属主/大小/模式/链接数与 SHA-256（三次），不重跑 codesign 与父目录链；R9 `netstat` 解析失败时回退为“第一个 Router 非空的候选接口”启发式（非真实默认路由）；interopserver 通过 reflect/unsafe 访问未导出的 `relay.Config.noPQ`（字段/包变化即失败）；`native-release` 的 `checks` 在干净 runner 上跑 `cargo metadata --locked`（`native_licenses.py`）需要网络索引；sysproxy/sysdns 的真实 `networksetup` 服务名、删除服务文案与 IO 未在 macOS 实机验证，macOS/Windows cfg 分支未在目标平台编译；Windows PowerShell 外层未运行（无 pwsh），macOS 真实 codesign 未运行（fake codesign 覆盖）；F14/S3 的 workflow 未云端运行；Android F1–F4/S7 的 53 项 JVM 通过但 Engine/Po0VpnService/ShareLinkPreview/Override/Subscriptions 未纳入真实编译，S7 helper 仅静态，真机未验证；macOS F9/F10 在“其他稳定 ID 服务有记录且 networksetup 读失败”时保守阻断新目标应用，S2 的 Bridge/AppModel 接线为源码断言测试（非运行时端到端），所有 XCTest 未编译/未跑。
- **第二轮复审修复后的残余风险（保留）**：macOS TunEngine 从源预检到提权 shell `cp` 之间为 TOCTOU 窗口（安装脚本只依赖预检结果与自身重验）；root shell 只重验属主/大小/模式/链接数与 SHA-256（三次），不重跑 codesign 与父目录链预检；R9 `netstat` 解析失败时回退为“第一个 Router 非空的候选接口”启发式（非真实默认路由）；R7/R8 依赖真实 `networksetup` 输出与错误文案，未在 macOS 实机验证；R18 的 `checks` job 在干净 runner 上跑 `cargo metadata --locked`（`native_licenses.py`）需要网络索引；S3/R21 的 interopserver 通过 reflect/unsafe 访问未导出的 `relay.Config.noPQ`（字段/包变化即 `log.Fatal`）；R21 对 `auto+sni+无 look` 标 `tls=true` 只对应 Go 的 TCP 回退，已在 tsubasa 文档注明；Go 全量测试/互通构建需要 sibling `../tsubasa`（`common/convert` 不需要）。
- **P16 源码缺陷已由 #62 修复，但 Swift 未编译/未实机，第三轮 F9/F10 继续扩展**：`NetworkPathModel.swift:106-116` 新增 `setup` 参数，`:108-114` 只从 `Setup:/Network/Service/<id>` 的 `UserDefinedName` 读取并 trim；`Platform.swift:165-180` 同时读 State IPv4 与 Setup 并传入；第三轮 `SystemDNSPlanner.swift:5-48` 增加稳定 `serviceID`/`restorePending` 兼容解码，`PrimarySystemDNSController.swift:177-207,215-221` 按稳定 ID 解析当前名、更名/消失/用户接管/恢复 pending，测试补 `PrimarySystemDNSControllerTests.swift:276-413`；无 Swift 工具链，Swift 未编译、XCTest 未跑、macOS 未实机。
- **P16 旧路径已删除**：core 已删 macOS DNS apply 路径（launch `sysdns::apply`、network_changed `sysdns::refresh`、`patches_system_dns`），macOS DNS 由 Swift PrimarySystemDNSController 唯一 owner；`crates/core/src/engine/sysdns.rs` 只留 legacy Saved/restore 供 `engine::recover` 恢复旧版本遗留记录；core 单测通过，但 Swift/macOS 未编译/未实机。
- **01#11**：默认 bypass 仍 7 条，缺 `::1`、`fe80::/10`、`169.254.0.0/16`、`100.64.0.0/10`、`198.18.0.0/15`、`captive.apple.com`，且未用 SCDynamicStore 选主服务/换服务先关旧；sysproxy 的 macOS/Windows cfg 分支未在目标平台编译。
- **02#6**：物理网络回调、1s 防抖、Doze 延迟与 generation 已做，F3/F4 修复测试 key 与 pendingGeneration；未调用 `setUnderlyingNetworks`；Android 真机 Wi-Fi↔蜂窝/无网恢复未验证。
- **Windows 残余**：`shell/netwatch.rs` 依赖 TUN 别名 `po0-clash`；`default_routes()` 失败返回空使 `uplink()` 为 None，会触发一次 `core.network_changed()`；`controller_acl.rs` 的 SID 读取/ACL 设置与 netwatch 路由 API 是 `cfg(windows)`，Linux 只跑纯函数单测，Windows 目标未编译/未实机；R17 PowerShell 版本校验未运行；S2 文档已改（强制覆盖 LISTEN_NAMEDPIPE_SDDL、读回、失败退出）。
- **P23 已由 #77 修复，第三轮 JVM 部分验证**：第五轮 #77 将状态锁收窄为短状态、CI 之外全部经 `processWorker=Dispatchers.IO.limitedParallelism(1)` 串行并逐次 owner/generation 复核；`VpnLifecycleStateTest.kt` 14 个 JUnit4 用例（第三轮 F2 回归 :427-442）；临时 JDK 17+Kotlin 2.4.21 下 53 项 JVM 通过；完整 Android 编译/真机未验证。低风险残余：fail/revoke 在锁外复核与副作用之间新 start 到达时可能出现短暂状态覆盖或一次多余 disconnect，随后同 serial worker 收敛；`engine.vpnOptionsLock` 仍跨 core.start（既有设计，仅 IO 线程获取）；进程立即被杀仍可能来不及异步清理。
- **Android 残余**：`ShareLinkPreviewSheet` 导入按钮 #63 已改 `canImport = validCount > 0u`（`ShareLinkPreview.kt:24-25`，`:107`）；第三轮 S7 新增 `showShareLinkImport`（`ShareLinkPreview.kt:121-128`）并被 `OverrideScreen.kt:278`、`SubscriptionsScreen.kt:118` 调用，M6 关闭；界面未直接展示 core `warnings` 文本；临时 JDK 下 JVM 53 项通过，但完整 Android 构建未验证；真机授权、开机恢复、Always-on/撤销、快速 stop→start/系统销毁重建未验证。
- **macOS 其他**：`TunEngineTests`（18 例，含 F11 过期权限副本 :100/:265）、`NetworkPathModelTests`（16 例）、`PrimarySystemDNSControllerTests`（21 例）、`SystemDNSRecordStoreTests`（9 例）、`SystemDNSPlannerTests`（7 例）、`SystemDNSAutoSwitchTests`（2 例）、`SettingsSaveDrainerTests`（2 例）、`MacOSWiringTests`（3 源码断言例）、`PrivatePermissionsTests`（3 例）均未编译/未跑；无 Swift 编译。
- **core**：`cargo clippy --locked -p po0-core -p po0-ffi --all-targets -- -D warnings` 通过；`cargo test -p po0-core -p po0-ffi` 291 passed/11 ignored；F5/F6/F7/F8/S7 单测通过；TelemetrySnapshot 无 RTT/loss/path 等字段、无 1 Hz 定时器；R11–R14 与 F6 的平台 cfg 分支未在目标平台编译。
- **Engineering**：`actionlint`（`/tmp/tmp.HDglLDIKgU/actionlint`）exit 0、`shellcheck` 6 脚本 exit 0、`bash -n` 6 脚本 exit 0、`node --check` exit 0；所有 workflow 未云端运行；`repo-hygiene.yaml` 仅脚本本地通过（6/13/19 cases）；`mihomo/upstream` 子模块 dirty（非本轮，需确认归属）；`THIRD_PARTY_NOTICES` 有 TODO，GPL-3.0+PolyForm 组合需单独法务；未 commit/push/tag。
- **ST1 生命周期所有权已收口**：实例内 start/stop/revoke/destroy/fail 已统一 serial worker+latestStart/startId 校验（#63）；跨实例由 #69 进程级 owner+processWorker 修复、P23 锁内阻塞由 #77 修复；02#4 经第三轮 F2 与 JVM 53 项部分验证（完整 Android 未验证）。

## 9. 性能对比数据

**未做产品级性能对比**：本轮与第三轮终审没有优化前后基线、端到端吞吐、内存或延迟测量。2026-12-25 复跑的 Tsubasa FEC 合成负载单元测试/benchmark（`go test ./internal/fec -run '^TestFECLossWorkload$' -count=1 -v`）为 packets=25000 payload=1200 lost=2500 delivered=25000 reconstructed=2500 peakDecoder=18000 peakEncoder=2092800 elapsed=30.197605ms throughput=7947.7 Mbps（x86_64，32 线程，AMD Ryzen 9 9950X 16-Core）；它不是产品性能对比，不能外推。前轮记录 37.45ms/6409.1 Mbps 未记录主机 CPU，不能直接比较。

## 10. 第二轮至第五轮审查发现与修复记录

以下 28 项来自第二轮用户 review（10 P1：S1–S10；12 P2：P11–P22；7 Standards/可维护性：ST1–ST7；ST1 在第二轮 board #40–#45 未出现，第三轮 board #61 指派 Android 修复并在 §10.1 复核；第四轮 board #68 指派跨实例修复、#69 回报并在 §10.2 记录；第五轮 board #76 指派 P23、#77 回报）。以下各轮改动当时均位于工作树、未 commit/push/tag（最终由 coordinator 提交为 `dc358f59` 并打 tag `native-v8.9.11-tsu`；发布后验证文档提交 `62790549`）；表中「未提交/当前工作树」「未云端运行/未编译/未验证」为当时快照，发布后验证见 §14。每项给出 finding、修复文件/行号与状态、实际验证、剩余风险。

| 项 | finding | 修复（文件:行号，未提交） | 验证 | 剩余风险/关联原编号 |
|---|---|---|---|---|
| S1【P1】 | TunEngine.swift:337-343 用 `stat -f '%Lp'` 且 `&0777` 只返回 755，setuid 校验必 exit 31，首次安装/升级必失败 | `apps/macos/Sources/Po0System/TunEngine.swift:350-351` 改为 `[ $(( 0$(/usr/bin/stat -f '%p' "$tmp") & 07777 )) -eq $((04755)) ]` 否则 exit 31；`TunEngineTests.swift:158-190` 断言新表达式、拒绝旧 `%Lp` 并真实执行安装脚本；01#1/01#2 验收同步更新 | 无 Swift 工具链：tree-sitter 11 个 Swift 文件语法 OK、comment density、`bash -n`、`git diff --check`；`swift test`/XCTest 未跑，未验证 | macOS 实机首次安装/升级未验证；01#1、01#2 |
| S2【P1】 | sysproxy.rs:59-70 要求先读旧代理成功才能设置；sysproxy 0.3 Windows 在无 ProxyServer/域名代理/分协议配置时读取失败，lib.rs:475-495 直接停引擎 | `crates/core/src/engine/sysproxy.rs:475-680` 改 winreg 直接读写 `ProxyEnable`/`ProxyServer`/`ProxyOverride` 原始值（保留 vtype/bytes、缺失 delete），保存 before/after 快照，不再要求 `get_system_proxy`；`crates/core/Cargo.toml` 加 winreg 0.56 + windows-sys WinInet | Linux `cargo test -p po0-core --lib` 273 passed（含 sysproxy 单测）；`cargo check --target x86_64-pc-windows-gnu` 缺 mingw gcc exit 101，Windows cfg 分支未编译，未验证 | Windows 真实注册表读写/恢复未实机；02#23 |
| S3【P1】 | sysproxy.rs:1-13,73-76 单一状态折叠 macOS HTTP/HTTPS/SOCKS 三协议且未记网络服务，恢复会全启用 | `crates/core/src/engine/sysproxy.rs:206-473` 改 networksetup 枚举全部服务，逐服务逐协议 enabled/host/port+bypass 保存 before/after；恢复只写仍等于 after 的字段；legacy Saved 回退旧 restore | Linux 单测通过（mac_restore_plan 逐服务逐协议/bypass、networksetup 输出解析、旧记录兼容）；macOS cfg 未编译，未验证 | macOS 实机未验证；01#11 默认 bypass 仍缺 6 条且未用 SCDynamicStore 选主服务；02#23 |
| S4【P1】 | native-core:39、native-macos:68、native-windows:63、native-release:113 在 apply patches 前用 mihomo/upstream/go.mod(1.20)，补丁后要求 1.27.3 | `.github/workflows/native-core.yaml:39`、`native-macos.yaml:68`、`native-windows.yaml:63`、`native-release.yaml:113,190,267` 统一 `go-version-file: mihomo/tsubasa/go.mod`，cache-dependency-path 同时列 mihomo/tsubasa/go.sum 与 mihomo/upstream/go.sum；build/release 的 GO_VERSION 1.27.3 | 静态 grep 无 `go-version-file: mihomo/upstream`；`actionlint` 未安装、workflow 未云端运行，未验证 | 云端 Actions 未验证；04#2 |
| S5【P1】 | native-release:22-24 与 native-android-motion:26-28 共用 concurrency group，reusable 子工作流可能 cancel caller | `.github/workflows/native-android-motion.yaml:27` concurrency group 改 `native-android-motion-${{ github.ref }}`；native-release 不是 reusable workflow | 静态读码；workflow 未云端运行，未验证 | 云端未验证；04#1 |
| S6【P1】 | Engine.kt:593-605 用 screenOn 阻断 networkChanged，普通熄屏 Wi-Fi→蜂窝不通知 | `apps/android/.../Engine.kt:573-613,644-670` 删 screenOn 阻断，仅真 Doze/suspended 时 DEFERRED→wake flush；`NetworkPath.kt:44-81` 1s 防抖+generation 乱序失效；`NetworkSwitchTest.kt` 15 tests | 无 JDK/JAVA_HOME：`./gradlew test --no-daemon` exit 1；Kotlin 编译/JVM 单测未验证 | Android 真机/Doze/乱序未验证；02#6 仍缺 setUnderlyingNetworks |
| S7【P1】 | Po0VpnService.kt:156-176,273-286 onDestroy 主线程 core.stop 绕过串行 worker、tunFd 清理/启动闹钟竞态、core.stop 清用户连接意图 | 第三轮 #63 重构 `apps/android/.../vpn/Po0VpnService.kt:44-53,88-153,155-239,289-324`：`worker=Dispatchers.IO.limitedParallelism(1)`、`latestStart`、`lastStartId`、`stateLock`；onStartCommand/connectLocked/disconnect/pause/fail/onRevoke/onDestroy 全走 serial worker 并校验 startId/generation；onDestroy 先 latestStart=-1、vpnActive=false，worker 内 core.pause/updateTile/releaseTun/disarm，finally cancel；不再 core.stop；stale establish 关 pfd/adoptFd，stale core.start 后 pause | 无 JDK 未编译/未跑；仅 `git diff --check` 与静态审查 | 跨实例 onDestroy 清理与共享 vpnActive 无所有权保护（第三轮新发现，见 §10.1）；系统立即杀进程仍可能来不及异步清理；Android 实机未验证；02#4 |
| S8【P1】 | ShareLinkPreview.kt:174-209 通用 URI 推断 tsubasa 语义错误、旧 SS Base64 可能把完整凭据当 host 展示；缺共享脱敏预览 API | 新增 `crates/core/src/share_link_preview.rs:11-74` 与 `crates/ffi/src/lib.rs:988-1040,1563-1565` `previewShareLinks(text)->ShareLinkReview`（valid/name/scheme/host/port/sni/transport/tls/risks/warnings/error/validCount/invalidCount/fromBase64，无凭据）；Android `ShareLinkPreview.kt:16-18,24-25,32-112`、`AppViewModel.kt:334`、`SubscriptionsScreen.kt:120`、`OverrideScreen.kt:280` 消费；#63 导入按钮 `enabled = review.canImport`（validCount>0u），测试 `ShareLinkPreviewTest.kt:65-77`；接口见 board #55 | core 7 个 preview 单测随 273 passed；UniFFI 生成命名与 Android 一致；Android 无 JDK 未编译，未验证 | Android 编译/真机未验证；界面只显示 risks 数量，未直接展示 warnings 文本；02#1 |
| S9【P1】 | profiles.rs:214-239 protobuf 只查外层 CN，嵌套截断真反例仍替换 | `crates/core/src/profiles.rs:163-249` 用 prost 0.14 解析 GeoIpList/GeoSiteList 嵌套 CIDR/domain，校验 CIDR/domain；`:631-645` 新增嵌套截断与库类型错配测试；删除 ST6 过度等价声明 | `cargo test -p po0-core --lib` 273 passed（含新测试） | 无；关联 06-review Geo 更新，不属 131 单独条目 |
| S10【P1】 | controller_acl.rs:22-30 遇已有 env/SID 失败继续启动 fail-open；mihomo 管道默认 ACL 含普通用户组且控制面无 Bearer | `apps/windows/src-tauri/src/controller_acl.rs:17-45,48-85` 始终覆盖 `LISTEN_NAMEDPIPE_SDDL`、无 SID/空白报错、写后读回校验，`controller_pipe_sddl` 去 BU；`shell/mod.rs:134-139` Err→fatal；测试当前 5 例（M5 后 `:87/:98/:103/:110/:120`；第二轮复审 S2 文档同步、M5 删 inherited 参数） | Linux `cargo test -p po0-clash` 14 passed（含 5 个 ACL 纯函数测试）；Windows SID/ACL 函数为 cfg(windows) 未编译，未验证 | Windows 真实管道 ACL 未实机；02#14 |
| P11【P2】 | mihomo/upstream/common/convert/tsubasa_share_fixture_test.go 只在本地子模块，干净 checkout apply 后 go test no tests to run | 新增 `mihomo/patches/0004-tsubasa-share-link-fixture.patch`（63 行 Go test + 541 行 JSON，sha256 c00fcd61…5c6e） | 干净 archive/clone + `mihomo/patches/apply.sh` APPLY_OK、重复 apply rc0；`go test -run '^TestTsubasaShareLinkFixture$'` 23/23 subtests PASS（0.005s）；当前树 `git apply --check --reverse` rc0；已验证 | patch 内 JSON 需与 crates/core/tests/tsubasa_share_links.json 同步（full checkout 测试做字节比较）；01#53 |
| P12【P2】 | lib.rs:1524-1545 无效链接仍计入导入成功数 | `crates/core/src/lib.rs:1519-1526` `import_links` 先按 `links::names` 过滤 mihomo 会跳过的链接，`:1534-1542` `added=merged.len()-before` 只计有效新增；`crates/core/src/tests.rs:67` 回归测试（5 输入 3 有效） | `cargo test -p po0-core --lib` 273 passed | 无；非 131 单独条目 |
| P13【P2】 | whitelist/mod.rs:894-914 先快照再锁，旧结果可覆盖新凭据 | `crates/core/src/whitelist/mod.rs:896-933` `store_round` 先持 settings 锁再过滤 entries/secret，只有 recorded 才 notify；500 轮并发测试 | `cargo test -p po0-core --lib` 273 passed | 无；非 131 单独条目 |
| P14【P2】 | netwatch_route.rs:13-24 未计算 InterfaceMetric，可能选错默认出口网卡 | `apps/windows/src-tauri/src/netwatch_route.rs:10,24-29` 加 `interface_metric` 并按 `metric+interface_metric` 再 interface_index 排序；`shell/netwatch.rs:34-42` `GetIpInterfaceEntry`，`:56-67` 填充；测试 `:75-83` | Linux `cargo test -p po0-clash` 14 passed（含 netwatch 7 测试）；Windows 路由 API 未编译/未实机，未验证 | Windows 目标未编译；02#19 |
| P15【P2】 | Platform.swift:76-116 NetworkWatcher 主线程与 NWPathMonitor queue data race、didWake 重复通知 | `apps/macos/Sources/Po0Clash/Platform.swift:84-132` 状态只在串行 queue 访问；`:110-118` resume 用 currentPath synchronize 成新 baseline 且只通知一次；`AppModel.swift:714-718` didWake 仅 `network.resume()`；`NetworkPathModel.swift:87-90`、`NetworkPathModelTests.swift:85-94` | 无 Swift 工具链未编译/未跑 XCTest，未验证 | macOS 实机唤醒未验证；01#10、01#46 |
| P16【P2】 | AppModel.swift:683-693 SCDynamicStore 主服务探针仅打印日志，DNS 仍用旧默认路由逻辑；core sysdns 与 Swift 双路径 | 新增 `apps/macos/Sources/Po0System/SystemDNSPlanner.swift:1-57`、`apps/macos/Sources/Po0System/PrimarySystemDNSController.swift:4-74`；`AppModel.swift:105-106,134-135,183,689-706,893-895` 接入 `autoSetSystemDns && isRunning && routeMode == .tun`；core 删 macOS apply 路径（launch `sysdns::apply`、network_changed `sysdns::refresh`、`patches_system_dns`），`sysdns.rs` 只留 legacy Saved/restore 供 engine::recover；第三轮 #62 修复服务名来源：`NetworkPathModel.swift:106-116` 只从 `setup` 读取并 trim `UserDefinedName`，`Platform.swift:165-180` 同时读 `Setup:/Network/Service/<id>` 并传入；`SystemDNSPlanner.swift:42-57` `serviceName(for:)` 不回退 UUID、`reconcileAction` active=true 缺服务/可见名时 `.idle` 保留 saved、换服务 `.restoreThenApply`；`PrimarySystemDNSController.swift:20-43` 按 action 分派 | core sysdns 2 个单测随 273 passed；Swift 未编译/未实机；SystemDNSPlannerTests（含 #62 分支）与 NetworkPathModelTests（含 #62 断言）未跑，未验证 | 源码缺陷已修但无 Swift 工具链，Swift 未编译、XCTest 未跑、macOS DNS 应用/恢复未实机；01#19、01#17、01#11 |
| P17【P2】 | engine/mod.rs:442-450 恢复失败也删记录，无法重试 | `sysproxy/sysdns restore` 改 Result；`engine::release` 失败返回 Err 并保留 record；`engine::recover` 用 restore_system_settings+finish_recovery；新增 `a_failed_restore_keeps_the_record_for_retry`（engine/mod.rs:578+） | `cargo test -p po0-core --lib` 273 passed | 平台分支未编译/实机；02#23、01#19 |
| P18【P2】 | TunEngine.swift:206-221 安装源父目录链未校验 | `apps/macos/Sources/Po0System/TunEngine.swift:206-210` `directoryChainIsSafe(parent, allowedOwners:[0,geteuid()])`；`TunEngineTests.swift:192-201` group-writable parent 拒绝 | 无 Swift 工具链未编译/未跑，未验证 | macOS 实机未验证；01#1 |
| P19【P2】 | AndroidManifest.xml:84-89 开机恢复可能绕过 autoConnect 设置 | `AndroidManifest.xml:17,83-89` 加 `RECEIVE_BOOT_COMPLETED`/BOOT_COMPLETED filter；`vpn/RestoreReceiver.kt:13-16,44-45` `shouldRestoreConnection(action,autoConnect)=action!=BOOT_COMPLETED 或 autoConnect`；`RestoreReceiverTest.kt` 2 tests | 无 JDK 未编译/未跑，未验证 | Android 实机开机恢复未验证；非 131 单独条目 |
| P20【P2】 | VpnConsent.kt:7-10 任意 RESULT_OK 都会启动 | `apps/android/.../VpnConsent.kt:5-21` 新增 `VpnConsentOutcome`/`VPN_CONSENT_TIMEOUT_MS=5*60*1000`/`isVpnConsentFresh`/`classifyVpnConsent`（awaiting=true 且 5 分钟内）；`MainActivity.kt:37-63,86-89,105-119` 保存 pending 与 savedInstanceState；`VpnConsentTest.kt` 4 tests | 无 JDK 未编译/未跑，未验证 | Android 真机授权流程未验证；02#2 |
| P21【P2】 | Home.tsx:189-198 直连模式本无策略组，却提示去订阅 | `apps/windows/src/lib/connection-status.ts:22-28` `currentProxyView`；`Home.tsx:168,190-203` running 且 direct 只显示 `proxies.direct`，stopped/noGroup 保留；`connection-status.test.mjs:32-38` | `cd apps/windows && npm run typecheck && npm test && npm run build`：typecheck 通过、60 pass/0 fail、build 成功 | 无；05#10 仍缺单路径字段 |
| P22【P2】 | repo-hygiene.yaml 触发路径与 check_repo_hygiene 清单未覆盖文档声称全部脚本/入口 | `.github/workflows/repo-hygiene.yaml:9-10,23-24` paths 加 `**/*.sh`、`**/*.py`；`tool/check_repo_hygiene.sh:9-19` 递归扫描全仓 *.sh/*.bash/*.py（30 shell/9 py，排除 .git/node_modules/target/.build/.venv/.dart_tool/mihomo/upstream）；`tool/check_repo_hygiene_test.sh` 增 nested 负例 | `bash tool/check_repo_hygiene.sh` exit 0；`bash tool/check_repo_hygiene_test.sh` → `check_repo_hygiene_test: 6 cases passed`；`git diff --check` exit 0；workflow 未云端运行，未验证 | 云端未验证；04#3 |
| ST2 | controller.rs:681-687 超大响应测试只验响应头没验 body 拒绝 | `crates/core/src/engine/controller.rs:204-238` 对 Content-Length 与 chunked 限制总长；`:680-712` 测试覆盖 chunked 与 Content-Length 超限 body 拒绝 | `cargo test -p po0-core --lib` 273 passed | 无；非 131 单独条目 |
| ST3 | sysdns.rs:183-188 缺手动改 DNS/代理后的恢复测试 | `crates/core/src/engine/sysdns.rs:36-38` `should_restore` 仅 current==applied；`:103-120` 新增手动改 DNS 不恢复测试；sysproxy 有 `mac_restore_plan` 等单测 | `cargo test -p po0-core --lib` 273 passed；macOS/Windows 平台未编译 | 真实 networksetup/注册表未实机；01#19、02#23 |
| ST4 | NetworkSwitchTest 只测候选选择，缺防抖/乱序/熄屏唤醒交错 | `apps/android/.../NetworkSwitchTest.kt:76-125` 新增 5 tests（乱序 STALE、重复不重触发、普通熄屏仍 CHANGED、Doze DEFERRED→wake takePending、无 pending noop），总 15 tests | 无 JDK 未编译/未跑，未验证 | Android 实机未验证；02#6 |
| ST5 | docs/features/tsubasa.md:134-139 Rust 命令不运行 23 条共享 fixture 单元测试 | `docs/features/tsubasa.md:134-143` 明确 `links::tests::shared_fixture_matches_mihomo_names` 的 `--lib` 测试并给命令；Go 命令加 `'^TestTsubasaShareLinkFixture$' -count=1 -v`；补 testdata/patch 位置 | 实跑 Rust `--lib ... --exact` → 1 passed（283 filtered out）；`--test tsubasa_share_links` → 1 passed；Go 23/23 PASS；已验证 | 文档与 patch 需同步维护；01#53 |
| ST6 | profiles.rs:139-171 过度等价声明 | 已删除过度等价声明，改为 schema mirror 说明 | 读码确认；`cargo test -p po0-core --lib` 273 passed | 无；随 S9 |
| ST7 | Cards.tsx:78-95 长期显示无数据项+内部实现说明；Android ShareLinkPreview 连续空格分隔字段 | `apps/windows/src/pages/settings/Cards.tsx:74-87` 删除内核版本/规则库行与 runtimeNote，`settings.js` 四语删 4 key；`ShareLinkPreview.kt:24-29,32-110` `shareLinkDetailLines` 多行，`ShareLinkPreviewTest.kt` 增断言 | Windows npm test 60 pass/typecheck/build 通过；Android 无 JDK 未编译，未验证 | Windows 未截图；Android 未验证；05#7、02#1 |

说明：S1–S10、P11–P22、ST2–ST7 均已有对应源码改动；ST1 于第三轮 board #61 指派并在 §10.1 复核；第四轮跨实例修复与 P23、第五轮 #77 收口见 §10.2。§10.1 中「未关闭」行保留第三轮当时状态，现已由 §10.2 收口。**编号区分**：§10 的 S1–S10/P11–P22/ST1–ST7 属前几轮用户 review 后的复审编号；第二轮复审（board #79–#106，本轮）另用 R1–R22、S1–S8、M1–M6，见 §12（S7 仅文档修正，M6 仅部分落点）。

### 10.1 第三轮（board #60–#66）复核记录

| 项 | 第三轮 finding/要求 | 修复（文件:行号，未提交） | 验证 | 剩余风险 |
|---|---|---|---|---|
| P16 | 上轮新发现：`UserDefinedName` 从 IPv4 State 读取恒 nil，controller 回退 UUID，active=true 缺服务时误恢复 | #62：`NetworkPathModel.swift:106-116` 增加 `setup` 参数，`:108-114` 只读 Setup 并 trim，空为 nil；`Platform.swift:165-180` `primary()` 同时读 Setup 并传 `record(setup:)`；`SystemDNSPlanner.swift:42-57` `serviceName` 不回退 UUID，`reconcileAction` 缺服务/可见名返回 `.idle`，换服务 `.restoreThenApply`；`PrimarySystemDNSController.swift:20-43` 按 action 分派；测试 `NetworkPathModelTests.swift:74-95`、`SystemDNSPlannerTests.swift:29-57` | 源码/行号复核通过；tree-sitter 11 Swift OK、comment density、`bash -n`、`git diff --check`；无 Swift 工具链，未编译/未跑/未实机 | macOS DNS 应用/恢复未实机；01#19、01#17、01#11 |
| S8 按钮 | 上轮小问题：`enabled=review.items.isNotEmpty()` 全 invalid 仍可导入 | #63：`ShareLinkPreview.kt:24-25` `internal val ShareLinkReview.canImport get() = validCount > 0u`；`:107` `enabled = review.canImport`；`ShareLinkPreviewTest.kt:7,65-77` 增断言与用例 | 源码/测试复核；无 JDK 未编译/未跑 | Android 编译/真机未验证；02#1 |
| ST1 / S7 | 生命周期所有权：start/stop/revoke/destroy/fail 是否都经同一 worker+generation | #63：`Po0VpnService.kt:44-53` 增 `stateLock`/`lastStartId`；`:88-153` onStartCommand 锁内更新 startId/latestStart，停止分支 worker 校验；`:155-239` connectLocked/fail 校验 generation 与 startId，陈旧 establish 关 pfd/adoptFd、陈旧 core.start 后 pause；`:289-303` onRevoke 锁内 latestStart=-1 并记录 stopAfter，worker 仅 latestStart==-1 时 disconnect+stopSelf；`:305-324` onDestroy 锁内 latestStart=-1/vpnActive=false/foreground 清理，worker core.pause/updateTile/releaseTun/disarm，finally scope.cancel | 源码复核；无 JDK 未编译/未跑；`git diff --check` | 实例内已收口；跨实例 onDestroy 清理与共享 `vpnActive` 无 owner/generation，旧实例可误停新实例（下条）；onDestroy 异步清理在进程立即被杀时可能来不及 |
| 第三轮新发现（第四、五轮已修复） | Android VpnService 跨实例生命周期竞态 | 第四轮 #69 新增 `VpnLifecycleState.kt` 进程级 owner/资源所有权并让全部 engine/闹钟/TUN 路径走 processWorker；第五轮 #77 修复 audit 新发现的 P23（状态锁内阻塞调用），详见 §10.2 | 第四/五轮静态复核通过（无 JDK，Kotlin/JVM/真机未验证） | 低风险锁外微窗口残余（见 §10.2）；Android 实机验收待办；02#4 |

### 10.2 第四轮与第五轮（board #68–#78）复核记录

| 项 | finding/要求 | 修复（文件:行号，未提交） | 验证 | 剩余风险 |
|---|---|---|---|---|
| 跨实例生命周期（S7/ST1 续） | 第三轮新发现：onDestroy 异步清理无跨实例 owner/generation，旧实例可 core.pause、撤闹钟、误关复用 TUN fd、无条件清共享 vpnActive | 第四轮 #69：新增 `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/vpn/VpnLifecycleState.kt`（进程级 owner token、latestStart/lastStartId、resourceOwner、tunFd、lock）；`Po0VpnService.kt` onCreate claim，onStartCommand 原子写状态，core.start/pause/stop、vpnActive、arm/disarm、TUN fd 走进程锁/独立 `processWorker` 并校验 owner/generation；onDestroy 仅当前 owner 清 vpnActive+disarm 后 pauseTun/releaseTun；onRevoke 同 worker，仅当前 owner 且未停止时 disarm→disconnect→stopSelf；旧实例接管后零回调；`releaseTun` 只关 coordinator 当前 fd 且 `/proc/self/fd/$fd` 指向 `/dev/tun` | 第四轮静态复核（无 JDK）；三文件括号配对通过、`git diff --check` exit 0；Kotlin 编译/JVM/真机未验证 | 该实现曾持状态锁调用 core（见 P23）；第四轮发现 P23 后由 #77 修复 |
| P23【第四轮新发现，第五轮修复】 | `VpnLifecycleState.withOwner` 持状态锁执行 core.start/stop/pause（core `wait_ready` 45s）、stopSelf、disarm、通知；Android 主线程 `claim`/`recordStart`/`onDestroy`/`onRevoke` 同步取同一锁 → ANR/停止请求无法登记 | 第五轮 #77：`VpnLifecycleState.kt:38-42` withOwner 仅短状态；`Po0VpnService.kt:82-182,184-264,266-351` 状态锁仅用于 owner/generation/短状态（全部 withOwner 块位于 :106/:128/:132/:144/:156/:323/:445，无 core.*/stopSelf/notify/arm/releaseTun/pause/disconnect/establish）；`core.start/stop/pause`、`stopSelf`、`disarm`、通知、`releaseTun` 移锁外，全部经 `processWorker` 串行并在前后复核 owner/generation；`VpnLifecycleStateTest.kt:98-154` `takeoverDuringCleanupDoesNotBlockClaimAndStopsStaleCleanup` 等 13 个 JUnit4 测试（#77 时 10 个；第二轮复审 R3 增 :270-401 四个用例后 grep 实测 13 个）替换旧阻塞断言 | 静态复核通过；自写 Python lexer 括号配对 `VpnLifecycleState.kt`/`Po0VpnService.kt`/`VpnLifecycleStateTest.kt` 通过（unclosed=0）；`git diff --check -- apps/android` exit 0；无 JDK，未编译/未跑/未实机 | fail apply 与 revoke disconnect 的锁外微窗口可短暂覆盖状态或多余 disconnect，随后 serial worker 收敛；`engine.vpnOptionsLock` 仍跨 core.start（仅 IO 线程）；进程立即被杀可能来不及异步清理；Android 实机未验证；02#4 |

### 10.3 第二轮复审（R1–R22、S1–S8、M1–M6，board #79–#106）

见 §12；该轮为本文件所指「第二轮复审」，与 §10/§10.1/§10.2 的其他轮次复审编号区分。

## 11. 收口复验结论（第五轮）

- **已修复且有本机可运行验证（可直接采信）**：S9、P12、P13、P17、ST2、ST3（第五轮重跑 `cargo test -p po0-core --lib`：273 passed / 0 failed / 11 ignored）；P11（干净副本 `/tmp/mihomo-clean-audit.Pw2g96` apply rc0 + Go 23/23 subtests PASS + 两边 fixture sha256 一致）；ST5（文档命令前轮实跑通过，第五轮未重跑）；P21、ST7 Windows（第五轮重跑 `npm run typecheck && npm test && npm run build`：typecheck 通过、60 pass / 0 fail、build 成功）；P22（第五轮重跑 `bash tool/check_repo_hygiene.sh` exit 0、`bash tool/check_repo_hygiene_test.sh` 6 cases passed）；S10/P14 的 Linux 纯函数测试（第五轮重跑 `cargo test -p po0-clash` 14 passed）仅覆盖纯函数，Windows cfg 未编译。第五轮另重跑 shared fixture 1 passed（283 filtered out）、`cargo test -p po0-ffi` 0 tests、`cargo fmt --all -- --check`、`cargo clippy -p po0-core -p po0-ffi -- -D warnings` 均 exit 0。
- **已修复但目标平台未编译/未实机（不能算通过）**：S1、P18、P15、P16 含 #62（macOS Swift 未编译）；S2（Windows cfg 未编译）；S3（macOS cfg 未编译）；S6、S7 含 #63/#69/#77、P19、P20、ST4、ST7 Android、S8 含 #63、P23（无 JDK，Kotlin/JVM 未编译）；S10、P14（Windows SID/ACL 与路由 API 未编译）；P16 core 旧路径删除（core 单测通过，但 macOS 行为未验证）。
- **仍阻断/未关闭**：
  1. **平台验证缺口**：macOS Swift 未编译、Android Kotlin/JVM 未编译、Windows 目标缺 mingw 未编译；所有 workflow 未云端运行；无真机/端到端/GUI 截图；性能对比未实测（§9）。
  2. **P16 源码缺陷已由 #62 修复，但 Swift 未编译、XCTest 未跑、macOS 未实机**：不再列未关闭源码缺陷，但 macOS DNS 应用/恢复验收缺实机证据。
  3. **未完成原建议**：01#11 缺 6 条 bypass 与 SCDynamicStore 选主服务；02#6 缺 setUnderlyingNetworks；02#1 缺 tsubasa:// 深链；05#7 缺内核版本/规则库/服务在线字段；05#10 缺单路径字段；04#2 Java 版本仍硬编码/Gradle 缺 cache cleanup。
  4. **Android P23 修复后的低风险残余**：fail/revoke 在锁外复核与副作用之间新 start 到达时，可能出现短暂状态覆盖或一次多余 disconnect，随后同一 serial worker 收敛；进程立即被杀仍可能来不及异步清理；需 Android 实机快速 stop→start/系统销毁重建验证。
- **对 131 条的影响**：第五轮未新增/删除 131 条；原归类计数保持 7/57/22/3/17/23/2（强30中77弱24）。实施状态重校准为本次完成 24、部分完成 11、未实施 53、暂缓及不适用 42、已有实现 1（02#4 经 #69 跨实例修复与 #77 P23 修复，由部分完成恢复本次完成；02#5 仍为已有实现）；35 条有代码落地中已验证 7、部分验证 12、未验证 16（02#4 因 Android 无 JDK 仍为未验证）。ST1 至此收口为已修复；P23 为第四轮新发现、第五轮已修复的独立 finding，不占 131 编号。详见 §1、§2、§5。
- **验收建议**：源码级复核通过，可接受为「源码修复完成」；但不可宣布「全部通过/平台验收通过」。最终平台验收前置：macOS Swift 编译与 XCTest/真实安装与 DNS 实机；Android Kotlin/JVM 编译、VpnLifecycleStateTest（13 个）与其他 JVM 单测、真机快速 stop→start/系统销毁重建/授权/开机恢复；Windows 目标编译（mingw 或 CI）与命名管道/路由实机；云端 workflow 运行；补齐或明确接受未完成原建议。

### 11.1 第六轮收口复验结论（2026-12-25，audit2，board #106）

- **源码落点**：第二轮复审 22 条 Spec（R1–R22，12 P1 + 10 P2）、8 条 Standards（S1–S8）与 6 条可维护性建议（M1–M6）逐项核对：R1–R22、S1–S6、S8、M1–M5 均有源码/工作流/文档落点；S7 由本文件与 08-results 文档修正（ACL 5 例、路由 7 例、托盘 2 例）；**M6 仅部分落点**（第二轮末；R20/S4 已让预览与导入共用 `link_is_valid`/`valid_share_links` 与命名；`crates/core/src/profiles.rs:465-468` 的 `classify`/`extract_links` 仍独立判前缀，Android `OverrideScreen.kt:280` 与 `SubscriptionsScreen.kt:120` 仍各自 `previewShareLinks` 后把原文交给 `importLinks`，未按建议改为解析结果携带来源与可导入项并共用确认逻辑；**第三轮终审 S7 后 M6 已关闭，见 §13**）。
- **本机可运行复验（全部退出码 0）**：`cargo fmt -p po0-core -p po0-ffi -- --check`；`cargo clippy --locked -p po0-core -p po0-ffi --all-targets -- -D warnings`；`cargo test -p po0-core -p po0-ffi`（lib 284 passed / 11 ignored；share_links 1；live_interop 0 passed / 1 ignored；ffi 1；doc-tests 0）；`bash tool/check_comment_density.sh < /dev/null`；`bash tool/check_repo_hygiene.sh`；`check_repo_hygiene_test.sh` 6 cases；`verify_macos_native_test.sh` 11 cases；`native_release_version_test.sh` 10 cases；`CARGO_NET_OFFLINE=true python3 -B tool/native_licenses.py --check`；`actionlint`；`shellcheck` 7 脚本；`bash -n` 7 脚本；`git diff --check`；Windows 前端 typecheck + 62 tests + build；`cargo test -p po0-clash` 14 passed；干净副本 apply 0001–0004 后 Go fixture 26/26 subtests PASS 且 crate/testdata/patch 三方 sha256 一致（`f36d0400…`）。
- **仍未验证/不能算通过**：macOS 无 Swift/Xcode（63 个 XCTest 未编译未跑，真实安装/DNS/netstat/路径未实机）；Android 无 JDK/Android SDK（Kotlin/JVM 未编译，R1/R3/R4 等 13+13+15 例未跑，无真机/模拟器）；Windows 目标无 `x86_64-w64-mingw32-gcc`（cfg 分支未编译，仅纯函数 14 例；R17 PowerShell 未运行）；Actions 未云端运行；live interop 与 FEC 压测本轮未重跑；无 GUI 截图；性能未实测；Go 全量测试/互通构建需要 sibling `../tsubasa`。工作树残留 16,218,697 B 未跟踪 `mihomo/tsubasa/interopserver`。
- **仍阻断/未关闭**：平台验证缺口同上；R5 预检→cp 的 TOCTOU、root shell 不重跑 codesign/父目录链、R9 netstat 解析失败启发式回退、interopserver 用 reflect 访问未导出 `noPQ`（relay.Config 字段变更即失败）、R18 干净 runner 的 `cargo metadata --locked` 需网络索引、R7/R8 真实 networksetup 文案/IO 未验证、R17 Windows 版本检查仅静态、M6 建议项第二轮末未完成（**第三轮终审 S7 已关闭，见 §13**）；工作树卫生（构建产物）第二轮末待清理（**第三轮终审 S6 已删除产物并加入 .gitignore，见 §13**）。源码级第二轮复审 P1/P2 已消除或降为上述残余，**仍不可宣布平台验收通过**。
- **对 131 条的影响**：第六轮未新增/删除 131 条，归类计数保持 7/57/22/3/17/23/2（强 30/中 77/弱 24）；实施状态与验证状态计数保持本次完成 24、部分完成 11、未实施 53、暂缓及不适用 42、已有实现 1；有代码落地 35 条中已验证 7、部分验证 12、未验证 16。受影响原建议重新判定见 §12.2（均维持原状态，未升级：无平台编译/实机证据）。

### 11.2 第三轮终审复验收口（2026-12-25，board #134）

- 逐项核对 F1–F14 与第三轮 S1–S8，落点与未验证项见 §13.1；旧回报/文档不一致修正见 §13.3。
- 本机实测全部通过：core lib 291 passed/11 ignored、share_links 1、ffi 1；Go 干净副本 29/29 subtests；live 1 passed（0.98s）；FEC 30.197605ms/7947.7 Mbps；Windows 前端 62 tests 与 cargo test -p po0-clash 14 passed；Android 临时 JDK 17+Kotlin 2.4.21 下 JVM 53 项；工程自测 6/13/19 cases；fmt/clippy/comment-density/hygiene/licenses/actionlint/shellcheck/bash -n/git diff --check 均 exit 0（§7）。
- 仍未验证/不能算通过：macOS 无 Swift/Xcode（81 个 XCTest 未编译/未跑，S2 的“运行时”测试亦未运行）、完整 Android Gradle/Android SDK/Compose/APK 未验证（仅临时 JDK JVM 53 项）、Windows 目标缺 x86_64-w64-mingw32-gcc 未编译、Actions 未云端运行、无真机/模拟器/GUI 截图、性能无产品级实测；剩余风险见 §8/§13。
- 计数：原 131 条与归类不变；本次完成 24、部分完成 11、未实施 53、暂缓及不适用 42、已有实现 1；有代码落地 35 条中已验证 7、部分验证 15、未验证 13（02#2/02#4/02#6 由未验证升部分验证；§13.4）。
- 第三轮未改代码、未 commit/push/tag（发布前快照；随后 coordinator 提交 `dc358f59` 并打 tag `native-v8.9.11-tsu`，发布后文档提交 `62790549`；见 §14）；mihomo/tsubasa/interopserver 不存在（已删除并加入 .gitignore:94-95）。

## 12. 第二轮复审（R1–R22、S1–S8、M1–M6）修复与复验记录（2026-12-25，board #79–#106）

依据：/tmp/po0-rereview-nYxuf7lp/yamabiko-review.md（基线 `567bc17a`；一审结论「建议暂缓合并」；当时快照 64 tracked 改动 + 58 untracked）。各域回报：windows #87、engineering #91、core #99、macos #102、android #96、tsubasa #97；R21 语义由 #89/#90 决定（obfs/look/tls 拆分，sni 保留原 query）。audit2 逐项读源码/回报并以本机命令复验（§7）；未改任何代码。下表「修复落点」为当时未提交工作树行号（最终随 `dc358f59` 提交）；表中「workflow 未云端运行」为发布前审计时点，native-release run `51766069179` 已于 2026-12-25 云端通过（见 §14）。

| 项 | 复审 finding/要求 | 修复落点（文件:行号，未提交） | audit2 复验 | 剩余风险/关联 |
|---|---|---|---|---|
| S1 | 自动 DNS 开关只在启动读入，保存只改 core，界面缓存过期；用 core 变更通知，覆盖开关双向切换 | macos：`apps/macos/Sources/Po0Clash/AppModel.swift:105-106,611-641,702-731,906-909` 删启动缓存，保存/恢复/状态/`engineOptionsDidChange` 从 `client.engineOptions()` 同步；`Bridge.swift:218-221` 在 `set_engine_options` 后通知；`SystemDNSPlannerTests.swift` 覆盖 current 开关。R6 同修 | 无 Swift 工具链，未编译/未跑；源码行号抽查通过 | 01#19；macOS 实机 |
| S2 | 文档称已有同名环境变量不覆盖，代码却强制替换；保留收紧 ACL 行为并更新说明 | windows：`docs/development/native-windows.md:46-48` 改为“每次启动强制覆盖 LISTEN_NAMEDPIPE_SDDL，设置后读回校验，取不到 SID 或失败即退出”；`controller_acl.rs:21-26` 单参 `resolve_controller_pipe_sddl`、`:34-40` 删 inherited 读取、测试 `:87/:98/:103/:110/:120` 5 例 | 文档与代码一致；`cargo test -p po0-clash` 14 passed（含 ACL 5）；Windows 未编译 | 02#14 |
| S3 | 03#4 验收含 echo/loss/no_pq，原四组只查 HTTP 延迟>0，不能整项记为已验证 | tsubasa：`mihomo/tsubasa/cmd/interopserver/main.go:44` 通告 no_pq_port、`:183-190` 以 reflect/unsafe 在配置副本上设未导出 `noPQ`（不改 relay 库）、`:290-293` 起 UDP；`crates/core/tests/tsubasa_live_interop.rs:155-171` 新增 `interop-no-pq` 节点并断言延迟 | #97 前轮实跑 live 1 passed（0.46s，含 no_pq）；本轮未重跑；Go fixture 26/26 PASS | 03#4；interopserver 依赖未导出字段（见 §8） |
| S4 | P12 测试只排除不支持协议和非法 tsubasa 参数；需同一输入断言实际存储数和节点名 | core：`crates/core/src/share_link_preview.rs:114` `valid_share_links` 由 `crates/core/src/lib.rs:1525` `import_links`、`:1537` 已有链接重读与 `:1633` `share_links` 复用；`crates/core/src/tests.rs:88` `preview_and_import_agree_on_validity_and_names`；`share_link_preview.rs:687` `invalid_candidates_do_not_reserve_names` | `cargo test -p po0-core -p po0-ffi` lib 284 passed / 11 ignored；测试存在 | 无 |
| S5 | 01#17 标完成，但查不到 ServiceOrder 返回 nil，未实现验收栏的 netstat 回退 | macos：`apps/macos/Sources/Po0Clash/Platform.swift:174-230` 合并 ServiceOrder 与发现的 IPv4 服务并去重，`/usr/sbin/netstat -rn -f inet` 取默认路由；`NetworkPathModel.swift:144-189` 默认路由接口优先、否则选 Router 非空候选、跳过 utun/lo 等虚拟接口；`NetworkPathModelTests.swift:160-215` 多网卡/无 ServiceOrder/跳过虚拟接口 | 无 Swift 未编译/未跑；行号抽查通过 | 01#17；netstat 解析失败回退启发式 |
| S6 | 01#20 已并发读但无大输出回归测试；子进程同时写超缓冲数据断言限时无丢失 | macos：`TunEngine.swift:287-326` `runTool` 两队列并发读 stdout/stderr + 锁，超时 kill 返回 124；`TunEngineTests.swift:316` 两个子 shell 各写 300KiB + 标记，断言 5s 内结束、600KiB+20 字节与两标记齐全（原记 246-259 有误，见 §13.3） | 无 Swift 未编译/未跑；测试存在 | 01#20 |
| S7 | 桌面测试实跑 14 项；报告称 ACL 4 项，实际 5 项，另有路由 7 项、托盘 2 项 | audit2 文档修正：本文件 §7/§10 S10 与 08-results §7/§9 改 ACL 5 例、路由 7、托盘 2、合计 14；`controller_acl.rs` 当前 5 个 `#[test]`（`:87/:98/:103/:110/:120`） | 本轮重跑 `cargo test -p po0-clash` 14 passed 与 `cargo fmt -p po0-clash -- --check` exit 0；grep 计数确认 | 无 |
| S8 | 侧栏用连续两个空格分隔速率；改两个布局元素 + gap | windows：`apps/windows/src/layout/Layout.tsx:156-163` `<Box gap={1}>` + 两个 Typography（↑/↓）；`npm run typecheck && npm test && npm run build` | 62 tests pass、build 成功；未截图 | 05#12 |
| M1 | 两个桌面分支 `restore_legacy` 相同，可共用 | core：`crates/core/src/engine/sysproxy.rs:178` `legacy_restore_target`、`:186` `restore_legacy` 共用；`engine/mod.rs:459/:468` 调用 `restore_port` | core 测试通过 | 02#23 |
| M2 | 首页与侧栏各实现 `useNow`，重复定时器/可见性监听 | windows：`apps/windows/src/lib/clock.ts:1-41` 单一时钟源（每秒 tick、visibility 校正、`subscribeClock/clockNow`）、`lib/use-now.ts:1-8` `useSyncExternalStore`；`Layout.tsx:38`/`Home.tsx:38` 共用；`tests/clock.test.mjs:5-58` | npm 62 pass；未截图 | 05#12 |
| M3 | native-core 专门跑互通后又用 engine 过滤词命中同一测试名 | engineering：`.github/workflows/native-core.yaml:57-63` 删除重复 `cargo test -p po0-core --test tsubasa_live_interop -- --ignored`，保留 `cargo test -p po0-core -- --ignored engine`（8 个 `#[ignore]` 名称均含 engine） | actionlint exit 0；workflow 未云端 | 04#5 |
| M4 | 错误按钮跳转目标与标签分别判断相同条件，单一映射 | windows：`apps/windows/src/lib/engine-error.ts:13-26` `EngineErrorView`/`engineErrorViews` 单一映射；`tests/engine-error.test.mjs:16-25` | npm 62 pass | 05#10 |
| M5 | `controller_acl` 读取 inherited_sddl 后传入从未消费的形参 | windows：`controller_acl.rs:21-26` `resolve_controller_pipe_sddl(user_sid)` 单参，`:34-40` 删 inherited 读取，保留拒绝宽松继承的测试（`:111-118`） | `cargo test -p po0-clash` 14 passed（ACL 5）；Windows 未编译 | 02#14 |
| M6 | 预览与提取分别判断协议前缀，两个 Android 入口各自提交原文；让解析结果同时携带来源和可导入项并共用确认逻辑 | **未单列指派、源码未改**：`crates/core/src/profiles.rs:465-468` `classify` 仍用 `extract_links` 自行判前缀；`OverrideScreen.kt:280` 与 `SubscriptionsScreen.kt:120` 仍各自 `showShareLinkPreview(sheets, vm.previewShareLinks(text)) { vm.importLinks(text) }`。R20/S4 只让预览/导入共用 `link_is_valid`/`valid_share_links` 与命名 | 部分落点（核心校验/命名共用）；Android 未编译；Android 两入口仍交原文 | 02#1；第三轮终审 S7 已关闭，见 §13 |
| R1 | Android 开机广播冷启动在 Engine 构造即尝试连接，绕过 autoConnect；把恢复决策放到知道来源的入口 | android：新增 `StartupAutoConnect.kt:3-41`（`StartupTrigger` FOREGROUND/BOOT_COMPLETED/SCHEDULED_RESTORE；BACKGROUND 需 lastIntent 且无 pending consent；FOREGROUND 需已选 profile；`settleIfIdle` 收尾）；`Engine.kt:162-204` 移除 init 无条件 restore，`restoreConnection(trigger)`/`mayAutoConnect()`；`RestoreReceiver.kt:14-22,49-53` action→trigger；`MainActivity.kt:72-78` ACTION_CONNECT 才 connect()；`StartupAutoConnectTest.kt` 13 例、`RestoreReceiverTest.kt` 3 例 | 无 JDK/JAVA_HOME，未编译/未跑；行号与用例数抽查 | 02#2 |
| R2 | `NetworkSwitchTest` 中 wifi()/cell() 返回 NetworkCandidate 却直接传只收 EffectiveNetwork 的 offer | android：`NetworkSwitchTest.kt:20-21` `effective(vararg NetworkCandidate)` helper、`:79-163`；静态检查 13 个 JVM 测试文件 | 无 JDK 未跑；grep 15 个 `@Test` | 02#6 |
| R3 | 撤销授权后新 start 见同一 owner fd 返回 NONE，复用失效接口；资源失效 + epoch，claim 重建 generation，revoke 校验 owner/revocation epoch/resourceGeneration 且 disarm 后再校 | android：`VpnLifecycleState.kt:3-7,37-55,67-112,136-161` 撤销使资源失效并推进 epoch，`claimResources` 重建 generation，`revokeVpn` 校验 owner/revocation epoch/resourceGeneration 并在 disarm 后复查（`:150`），`disconnect` 按 resourceEpoch 清资源，`stopSelf` 仅当仍为 owner 且已停止；`Po0VpnService.kt:184-264,413-460` onRevoke→串行 worker，connect 遇陈旧资源先 pause/disarm 再 claim，失效 TUN 重建，`:527-529` start/revoke/destroy 共享 `limitedParallelism(1)` worker；`VpnLifecycleStateTest.kt:270-401`（R3 回报称新增 4 例，grep 实测全文件 13 个 `@Test`，与 10+4 不符，按实测 13 记录） | 无 JDK 未编译/未跑；行号抽查通过 | 02#4；锁外微窗口残余 |
| R4 | Doze 中已上报 A、休眠中延迟 B 后回 B，pending 被清空，唤醒漏报 A→B；分别保存已发送/待发送，醒来只发一次 | android：`NetworkPath.kt:47-87` reported/pending 分离 + generation，suspended DEFERRED 保留 reported，wake `takePending` 一次，回到 reported 清 pending；`Engine.kt:580-677` 1s 防抖 + generation，仅 `deviceIdle` 延迟（普通熄屏不抑制）；`NetworkSwitchTest.kt:103-157` | 无 JDK 未跑；行号抽查 | 02#6 |
| R5 | macOS `/Applications` 为 root:admin 0775 时父目录链检查因组可写失败；区分系统管理父目录与应用自有目录，保留源/目标校验 | macos：`TunEngine.swift:111-393` `ensureInstalled`/`isSafeDirectory` 区分系统管理父目录（root uid0 + gid 80 组可写如 0775）与应用自有严格；lstat 普通文件/无符号链接/属主权限/`:200-218` SHA-256/`:242-263` codesign（只证 ad-hoc 完整性）/`:334-393` 同目录独占临时、失败清理并保留旧版、提权 shell 内 SHA-256 三次（`:366/:371/:377`）+ 属主/大小/模式/链接数；`TunEngineTests.swift:110,134,143,167,197,225,246`（16 例） | 无 Swift 未编译/未跑；行号抽查；#102 所称“只重验 SHA-256”实为三次摘要+文件属性，不重跑 codesign/父目录链 | 01#1/01#2；预检→cp TOCTOU；root shell 不重跑 codesign/父目录链 |
| R6 | 自动 DNS 开关启动读入后保存只改 core，界面缓存过期；保存/恢复配置后立即从 core 同步并重新判断 | macos：`AppModel.swift:611-641,702-731,906-909` 保存/恢复/状态/`engineOptionsDidChange` 从 `client.engineOptions()` 同步 `autoSetSystemDns`；`Bridge.swift:218-221`；`shutdown` `AppModel.swift:173-184` 先停路径/DNS；`SystemDNSPlanner.swift:38-40` current 值；`SystemDNSPlannerTests.swift:59-65` 等 | 无 Swift 未编译/未跑 | 01#19 |
| R7 | 写入成功后才把原值留在内存，强杀即丢；停止/切服务读写失败仍清记录；重启见已有 223.5.5.5 不建记录；首写前持久化每个服务原值+目标值，恢复失败保留重试 | macos：`apps/macos/Sources/Po0System/PrimarySystemDNSController.swift:26-140`（**在 Po0System**）首写前 `commit` 原值/目标，写失败回滚记录，`stop` 为终态，迟到工作不写，切服务先恢复旧服务，恢复需读回确认后才删记录（`:92-110`）；`SystemDNSRecordStore.swift:19-93` `O_NOFOLLOW`/普通文件/大小上限，同目录随机临时 `O_EXCL 0600 + fsync + rename`，失败清理；`PrimarySystemDNSControllerTests.swift:63-251` 13 例（含 `:237` stop 终态）、`SystemDNSRecordStoreTests.swift:24-98` 8 例 | 无 Swift 未编译/未跑；实际 13 例 vs #102 报告 12 例（总数 63 一致，文档按实测） | 01#19；真实 networksetup 错误文案/IO 未实机 |
| R8 | 同一网络手改 DNS 后 verify 清空保存值，网络事件再触发同步会重新追加 223.5.5.5；记住会话内用户接管 | macos：`PrimarySystemDNSController.swift` 校验不一致→记为会话内用户接管、不再自动重写（`:58-89` 分支）；`SystemDNSPlanner.swift:42-63`；`SystemDNSPlannerTests.swift:67-92` takeover 用例；`PrimarySystemDNSControllerTests.swift:121,212` | 无 Swift 未编译/未跑 | 01#19 |
| R9 | 记录有 Router 时只看顺序和接口前缀，局域网有线排在 Wi-Fi 前可能被写 DNS；缺 ServiceOrder 也无回退 | macos：`Platform.swift:174-230` 合并 ServiceOrder + 发现的 IPv4 服务去重，`/usr/sbin/netstat -rn -f inet` 取默认路由接口；`NetworkPathModel.swift:144-189` 默认路由接口优先，否则 Router 非空候选，跳过 utun/lo/gif/stf/awdl/llw/anpi/ipsec/ppp/bridge，缺 ServiceOrder 回退；`NetworkPathModelTests.swift:160-215`（en1 先于 en0 仍选 en0、跳过 utun、无 ServiceOrder 回退） | 无 Swift 未编译/未跑；行号抽查 | 01#17；netstat 解析失败回退启发式 |
| R10 | resume 无条件通知，路径回 satisfied 又通知一次；合并唤醒与有效路径事件 | macos：`Platform.swift:80-172` 1s 防抖 watcher（stop/suspend/resume）；`NetworkPathModel.swift:56-116` wake pending 合并只通知一次；`NetworkPathModelTests.swift:108-158`（离线唤醒/在线唤醒/迟到 wake/离线后满足） | 无 Swift 未编译/未跑 | 01#10/01#46 |
| R11 | 系统设置已改才写会话记录，写盘错误被忽略，崩溃/写盘失败留本地代理；先持久化原值/计划值，落盘失败停止接管 | core：`crates/core/src/engine/mod.rs:413` `save_record -> Result<()>`、`:429-436` `engage_system_proxy` 先持久化再 apply，写失败清回 None 且不 apply；`:444` `start_system_proxy` 用 `sysproxy::prepare`；`crates/core/src/lib.rs:478,489,502`；测试 `engine/mod.rs:667` `proxy_persistence_failure_does_not_touch_system_settings`、`:686` `a_failed_proxy_apply_keeps_the_record_and_saved_state_for_retry` | core 测试通过（284 passed）；行号抽查 | 02#23 |
| R12 | 仅手改 ProxyOverride 整组比较失配后返回成功，ProxyEnable/ProxyServer 仍指向停用端口；逐项写入中途失败使下次重试失配 | core：`crates/core/src/engine/sysproxy.rs:129` `windows_restore_plan` 逐项 `before != after && current == after`，`:154` `windows_apply_with` 按成功项更新 current；`:884/:925` 两测试 | core 测试通过；Windows cfg 未编译 | 02#23 |
| R13 | 两次枚举间新增服务导致 after 有无 before 的条目，恢复每次报错，Core 初始化持续失败；只记录实际修改服务，区分删除与瞬态读取失败 | core：`sysproxy.rs:75` `mac_snapshot` 只记 `service != target`，`:109` `mac_restore_targets` 跳过无 before 的 after，`:379` `run_for_service`/`:396` `read_service` 缺服务 `Ok(None)`、瞬态 `Err`，`:1057/:1101` 两测试 | core 测试通过；macOS cfg 未编译 | 02#23 |
| R14 | 旧会话只有 system_proxy 布尔值，走 points_at/clear，读错误当未命中、写错误不上抛；返回错误并验证升级后首次恢复失败仍可重试 | core：`engine/mod.rs:459,468` `restore_system_settings(_with)` 用 `restore_port(record.mixed_port)` 错误上抛、`finish_recovery` 保留 session.json；`sysproxy.rs:186` `restore_legacy` 上抛（与 M1 共用 `legacy_restore_target`）；测试 `engine/mod.rs:702`、`sysproxy.rs:1114` | core 测试通过 | 02#23 |
| R15 | 本机 `native_licenses.py --check` 退出码 1，新增 prost/url/winreg 后清单过期，CI 在真实引擎测试前停止 | engineering：`crates/core/licenses.tsv` 更新（208 行；prost 0.14.6 `:96`、prost-derive `:97`、url 2.5.8 `:167`、winreg 0.10.1 `:194` 与 0.56.0 `:195`）；`.github/workflows/native-core.yaml:48` 保留检查 | 本轮 `CARGO_NET_OFFLINE=true python3 -B tool/native_licenses.py --check` exit 0 | 04#3/04#11；干净 runner 需网络索引（R18） |
| R16 | 标签 ref 上手动触发时 `tag` 空/错误输入被忽略，版本与提交吻合且构建通过时已有资产可被 `--clobber` 覆盖；仅 push 从 ref 取标签，手动另行验证 | engineering：`.github/workflows/native-release.yaml:13-16` `tag` 输入必填/type string；`:39-90` push 只接受 `refs/tags/native-v*`（否则报 `pushed tag ... is not native-v<version>`），dispatch 读 `INPUT_TAG`（空→`workflow_dispatch requires a non-empty tag input; push the native branch to build without publishing`，非法格式→报错，合法格式 `native-v<digits>.<digits>.<digits>(-<pre>)?`），要求 `tag=native-v$version`、tag 存在且 `git rev-list` 等于 HEAD，输出 version/build/tag/commit；`checks`/`ui`/`macos`/`android`/`windows`/`windows-smoke` 与 `publish` 共 7 个 job 用 `needs.version.outputs.commit` 检出（`android-motion` 复用 `android` 产物）；新增 `tool/native_release_version_test.sh`（提取真实 version 脚本）10 cases；`docs/development/release.md` 已由 audit2 同步 | `native_release_version_test.sh` 10 cases passed、actionlint exit 0；workflow 未云端运行 | 04#10/04#6 |
| R17 | 目标 8.9.10-tsu 被截为 8.9.10 后子串匹配，8.9.100 也会通过；按安装器字段格式逐段精确比较 | engineering：`native-release.yaml:316-318` ProductVersion 改全串严格比较（`-cne`）；Tauri v2.12.2 NSIS 把完整 VERSION 写入 ProductVersion/FileVersion | 无 pwsh，仅静态审查；workflow 未云端运行 | 04#11 |
| R18 | 只改 YAML/Rust 引入禁用数据源时 paths 过滤跳过全仓检查；发布也不依赖该检查及许可校验 | engineering：`.github/workflows/repo-hygiene.yaml:3-7` 去掉 PR/push paths 过滤（每个 PR、main/native* push 与 dispatch 都触发），`:23-26` 同一 job 跑 `check_repo_hygiene.sh`、`check_repo_hygiene_test.sh`、`verify_macos_native_test.sh`、`native_release_version_test.sh`；`native-release.yaml:96-108` 新增 `checks` job（检出 `version.commit`、hygiene、Rust 1.95.0、license check），`:364` `publish` needs 含 `checks` | 本轮重跑 4 脚本：hygiene exit 0、自测 6/11/10 cases；actionlint exit 0；workflow 未云端；clean runner 的 `cargo metadata --locked` 需网络索引 | 04#3/04#11 |
| R19 | 独立构建只查网页入口与引擎测试就上传；把包内容、签名、版本、权限抽成共用步骤并核对 entitlement | engineering：新增 `scripts/verify-macos-native.sh`（zip/app 解包、唯一 po0-clash.app、bundle id/executable/version/build 对齐 Info.plist、`web/index.html`、5 个法务文件与仓库逐字节一致、二进制非符号链接/可执行/无 setuid+setgid、arm64+x86_64、逐二进制 `codesign --strict` + app `--deep --strict`、空 entitlements）；接入 `.github/workflows/native-macos.yaml:19,102-120`（新增版本解析/build/verify）与 `native-release.yaml:168-173`；新增 `tool/verify_macos_native_test.sh`（假 plutil/lipo/codesign/ditto）11 cases；未改 `apps/macos/scripts/bundle.sh` | `verify_macos_native_test.sh` 11 cases passed、`bash -n`/shellcheck exit 0；workflow 未云端；真机 macOS 未验证 | 04#7/04#11 |
| R20 | 独立调用公开 API：先预览后导入，预览 1 有效 1 无效且合法项命名为 A-01，实际 added=2、节点为 A 与 A-01（无效项占名）；两处共用解析结果，无效项不占名 | core：`share_link_preview.rs:61-114` 先 `link_is_valid` 再只对有效链接 `links::names`，无效项 `name` 清空且不占号；`valid_share_links` 由 `lib.rs:1525`、`:1537`、`:1633` 复用；测试 `share_link_preview.rs:687`、`tests.rs:88`；S4 同源 | core 测试通过（284 passed）；行号抽查 | 02#1 |
| R21 | 默认参数显示 NoTls，追加 look=none 或 obfs=plain 变 tls=true+NoSni；transport=tcp+sni+无 look 实际开 TLS 预览判关；分开混淆/伪装握手/外层 TLS，加跨语言断言 | core：`share_link_preview.rs:20` `ShareLinkItem` 增 `obfs`/`look`，`:54` `ParsedDetails{details,obfs,look}` 分层，`:545` `parse_tsubasa` 归一化（obfs 空串=off，plain/tls/quic/dtls=on+前缀；look 空串=off，quic/tls；tls 仅外层 Go streamDialer TLS：transport=tcp 或 auto 的 TCP 回退、sni 非空、look 空；sni 保留原 query；auto+sni+无 look 标 tls=true 仅因 TCP 回退）；`:166-187` 风险：有效 `!tls`→NoTls、外层 TLS+insecure→SkippedCertCheck、无效→Unparsed，NO_SNI 泛化且 tsubasa 下永不出现。fixture `crates/core/tests/tsubasa_share_links.json:4` 增 3 组 preview_cases（TLS 12、obfs 12、无效与命名一致 9），总 988 行；Rust 断言 `share_link_preview.rs:732`；Go 测试 `tsubasa_share_fixture_test.go:23,52,115`；testdata 副本一致；patch 0004 增至 1154 行（仅 testdata `:1` 与 Go test `:995`）。FFI `crates/ffi/src/lib.rs:989,998-999,1705` 加 `obfs`/`look` 与测试；Kotlin/Swift 绑定在 `/tmp/core-r2-bindings/` 生成含字段。Android `ShareLinkPreview.kt:27-34` 仅非空时追加 OBFS/LOOK 行；`ShareLinkPreviewTest.kt:29-43,103-132` | 本轮 Go 干净副本 26/26 subtests PASS；Rust lib 284 passed；无 JDK/Swift 未编译；行号抽查 | 03#4；auto+sni+无 look 的 tls=true 语义已在 `docs/features/tsubasa.md:132-141,144-160,195-198` 记录；02#1；M6 部分 |
| R22 | 停机更新两目标共用结构校验，现有测试用两份 ASN 数据且断言国家库也接受成功；URL 误配会覆盖可用国家库；分别验证用途并加错配保留旧文件测试 | core：`crates/core/src/profiles.rs:141` `validate_geo_file(name, bytes)` 对 `.mmdb/.db/.metadb` 用 `lower.contains('asn')` 定目标，`:368` `mmdb_metadata` 返回 `database_type`，`:420` `ASN_DATABASE_TYPES`，`:426-456` `valid_mmdb` 以 `is_asn != asn_target` 拒绝错配；测试 `profiles.rs:650,675`、`tests.rs:3249,3286`（保留旧 4 文件） | core 测试通过（284 passed） | 无 |

### 12.1 复验发现的回报/文档不一致（如实记录）

- **macOS 测试计数**：#102 回报 `PrimarySystemDNSControllerTests` 12 例、`SystemDNSPlannerTests` 8 例；audit2 grep `func test` 实测为 **13 例与 7 例**（总数 63 一致：TunEngineTests 16、NetworkPathModelTests 16、PrimarySystemDNSControllerTests 13、SystemDNSRecordStoreTests 8、SystemDNSPlannerTests 7、PrivatePermissionsTests 3）。07/08 按实测计数。（第三轮终审实测 81 例，见 §13.3。）
- **PrimarySystemDNSController 路径**：实际在 `apps/macos/Sources/Po0System/PrimarySystemDNSController.swift`，旧 07/08 文本与 §10 P16 行曾写在 `Po0Clash/`，已改。
- **TunEngine 提权 shell 校验**：#102 摘要写“只重验 SHA-256”；实际 `installCommand` 在 chmod 4755 前后共三次 SHA-256（`:366/:371/:377`）并校验属主/大小/模式/链接数，但不重跑 codesign 与父目录链预检。§8 按实际写。
- **Android 测试计数**：`VpnLifecycleStateTest.kt` grep 为 **13 个 `@Test`**（#96 称“四个新用例”与旧记 10 个合计不一致）；`NetworkSwitchTest` 15、`ShareLinkPreviewTest` 6、`StartupAutoConnectTest` 13、`RestoreReceiverTest` 3、`VpnConsentTest` 4。旧文档的 10/13/5/2 已更新。（第三轮终审实测 NetworkSwitchTest 17、VpnLifecycleStateTest 14、JVM 53 项，见 §13.3。）
- **M6**：全部域回报未提及；只有 R20/S4 的 `link_is_valid`/`valid_share_links` 降低了预览/导入重复判据，`crates/core/src/profiles.rs:465-468` 与 Android 两入口 `OverrideScreen.kt:280`、`SubscriptionsScreen.kt:120` 仍未按建议改（见 M6 行）。列为未完成建议项。（第三轮终审 S7 已关闭该建议，见 §13.1/§13.3。）
- **S7**：由 audit2 在本文与 08-results 修正（ACL 5 例、路由 7 例、托盘 2 例、合计 14）；`cargo test -p po0-clash` 重跑 14 passed。（第三轮自测数更新为 6/13/19 cases，见 §11.2。）
- **工作树卫生**：`mihomo/tsubasa/interopserver` 存在且为 16,218,697 B 未跟踪 ELF 构建产物（14:25 生成）；旧 07/08 “`mihomo/tsubasa/interopserver` 不存在”已过时。当前 `git status --porcelain -uall`：67 tracked 改动 + 70 untracked（`--short` 折叠 49 项）；`mihomo/upstream` 子模块 dirty。（第三轮终审 S6 已删除该产物并加入 .gitignore:94-95，见 §13.3。）

### 12.2 受影响原建议的重新判定

受影响：01#1、01#2、01#10、01#17、01#19、01#20、01#46、02#1、02#2、02#4、02#14、02#15、02#16、02#19、02#23、03#3、03#4、04#4、04#6、04#7、04#10、04#11（另 04#3、02#6、05#10、05#12 备注更新）。**结论：归类、实施状态与验证状态均不变**，逐条：

- **01#1 / 01#2（本次完成 / 未验证）**：R5 改安装预检与提权 shell（系统管理父目录放行、三验 SHA-256、失败清临时保留旧版），源码满足原验收；仍无 Swift/Xcode，维持未验证。
- **01#10 / 01#46（本次完成 / 未验证）**：R10 合并唤醒 pending、去重通知、1s 防抖；`NetworkPathModelTests.swift:108-158` 已写未跑，维持未验证。
- **01#17（本次完成 / 未验证）**：R9/S5 落实 netstat 默认路由回退（`Platform.swift:174-230`、`NetworkPathModel.swift:144-189`），原验收“替换失败走 netstat 回退”在源码层已满足（此前缺实现）；仍无 Swift 未验证；netstat 解析失败启发式回退记为残余。
- **01#19（本次完成 / 部分验证）**：R7/R8 记录持久化/回读确认/用户接管，R6/S1 开关同步；core 单测通过，Swift 未编译，维持部分验证。
- **01#20（本次完成 / 未验证）**：S6 补 `TunEngineTests.swift:316` `testRunToolDrainsLargeStdoutAndStderrConcurrently` 双管道大输出回归测试（原 §12 行号 246-259 有误，见 §13.3），验收叙述补上双管道测试；未跑，维持未验证。
- **02#1（部分完成 / 部分验证）**：R21 追加 OBFS/LOOK 行；仍无 tsubasa:// 深链、Android 未编译，维持。
- **02#2（本次完成 / 未验证）**：R1 触发来源化恢复（StartupAutoConnect 13 例 + RestoreReceiver 3 例），无 JDK，维持未验证。
- **02#4（本次完成 / 未验证）**：R3 撤销失效接口修复（回报称 4 个新测试；实测全文件 13 例，与 10+4 不符）；无 JDK，维持未验证。
- **02#14（本次完成 / 部分验证）**：S2 更新管道文档、M5 清理参数；纯函数 5 例通过，Windows 未编译，维持部分验证。
- **02#15（不适用 / —）**：未受本轮影响。
- **02#16（未实施 / —）**：仍未做入口 schema 校验；R16 只校验 dispatch tag，不改变本条。
- **02#19（本次完成 / 部分验证）**：R4（Android 网络路径，归 02#6）与本条无关；本条 Windows TUN 路由未受本轮影响；Windows 目标未编译，维持部分验证。
- **02#23（本次完成 / 部分验证）**：R11–R14 修正 core 持久化顺序与 Windows/macOS 恢复规划（含第三项写失败重试、服务增删、旧版恢复上抛）；Linux 单测通过，平台分支未编译，维持部分验证。
- **03#3（未实施 / —）**：Golden vectors 仍未做，未变。
- **03#4（本次完成 / 已验证）**：S3 补 no_pq 节点与断言、R21 跨语言 preview 用例；#97 前轮 live 1 passed（含 no_pq），本轮未重跑 live 但 Go fixture 26/26 重跑通过；维持已验证（依据前轮实测）。
- **04#4（未实施 / —）**：self-hosted runner vars 仍未做，未变。
- **04#6（部分完成 / 未验证）**：R16 给 dispatch tag 加必填+正则校验，其余 dispatch 输入仍未校验；workflow 未云端，维持部分完成/未验证。
- **04#7（本次完成 / 未验证）**：R19 接入 `scripts/verify-macos-native.sh` 共用验包（11 cases 自测通过）；workflow 未云端，维持未验证。
- **04#10（本次完成 / 未验证）**：R16/R18 手动 tag 必填、tag→version/commit 校验、checks job 纳入 publish 依赖；workflow 未云端，维持未验证。
- **04#11（本次完成 / 未验证）**：R17 ProductVersion 全串严格比较（PowerShell 未运行）、R18 checks 依赖、R19 验包脚本；workflow 未云端，维持未验证。
- **备注**：04#3（部分验证，R18 去 paths 过滤并扩自测）；02#6（部分完成/未验证，R4 Doze 修复）；05#10（部分完成/已验证，M4 单一映射）；05#12（本次完成/已验证，S8 间距 + M2 共享时钟，62 tests）；均不改状态。

**计数对账**：归类计数保持 7/57/22/3/17/23/2（强 30/中 77/弱 24）；实施状态保持本次完成 24、部分完成 11、未实施 53、暂缓及不适用 42、已有实现 1（02#5）；有代码落地 35 条中已验证 7、部分验证 12、未验证 16。第六轮未新增/删除 131 条编号。第三轮终审复核见 §13.4：验证状态改为已验证 7、部分验证 15、未验证 13（02#2/02#4/02#6 升部分验证），归类与实施状态计数不变。

---
定稿记录：2026-12-25 audit（第五轮 review-verify 收口；基于 board #68–#78、各 owner 回报与工作区只读复核，只改 07/08 文档，未改代码、未 commit）。

第六轮定稿记录：2026-12-25 audit2（board #106 复验；核对第二轮复审 R1–R22、S1–S8、M1–M6 与各域回报 #87/#91/#96/#97/#99/#102/#89/#90；重跑 core/Go/前端/工程脚本并记录实测；只改 07/08 与 `docs/development/release.md`，未改代码、未 commit/push/tag）。

---
第三轮终审定稿记录（收口）：2026-12-25 audit2（board #134；只改 07/08 与 docs/development/release.md，未改代码、未 commit/push/tag；F1–F14/S1–S8 与实测见 §13）。

## 13. 第三轮终审复验（2026-12-25，audit2，board #134）

第三轮终审只写文档；F1–F14 与第三轮 S1–S8 为各域在第二轮复审后新增或明确的修复项（board #119/#120/#125/#128/#131/#132/#133）。下表记录源码落点与审计复核；本机无 Swift/Xcode、无完整 Android Gradle、无 Windows mingw、Actions 未云端运行，凡未运行处明确标注。

### 13.1 F1–F14 与第三轮 S1–S8 落点及证据

| 项 | 落点（file:line） | 实测/复核证据 |
|---|---|---|
| F1 | `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/Engine.kt:204` | `internal fun restoreConnection(trigger: StartupTrigger) = autoStart.background(trigger)`；#120 最小复现 public fun + StartupTrigger 报 `'public' function exposes its 'internal' parameter type 'StartupTrigger'.`，改 internal 后 rc0；临时 JDK17+Kotlin2.4.21 下该项目类编译通过（完整 Android 未编译） |
| F2 | `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/vpn/VpnLifecycleState.kt:67-74`（claimResources takeover/resourceInvalid）、`:76-78` hasStaleResources、`:80-82` hasTun、`:90-96` releaseTun；回归测试 `apps/android/app/src/test/kotlin/io/github/yuuukicreation/po0clash/vpn/VpnLifecycleStateTest.kt:427-442` | 仅同 owner 首次接管或换 owner 且残留 fd 时置 resourcesInvalid；JVM 53 项通过（该类 14 项），完整 Gradle/真机未验证 |
| F3 | `apps/android/app/src/test/kotlin/io/github/yuuukicreation/po0clash/NetworkSwitchTest.kt:76` | 断言 key 由 eth 改 ethernet；该类 17 项 JVM 通过 |
| F4 | `apps/android/app/src/main/kotlin/io/github/yuuukicreation/po0clash/NetworkPath.kt:47` NetworkChangeGate、`:51` pendingGeneration、`:60-83` settle（suspended 时 pendingGeneration=generation）、`:85-94` takePending（`:88` pendingGeneration != generation 返回 false）；测试 `NetworkSwitchTest.kt:159-187`（:160、:174、:190 三例） | JVM 53 项通过；真机 Doze/断网未验证 |
| F5 | `crates/core/src/share_link_preview.rs:292` parse_hysteria2、`:320` split_hysteria2_ports、`:353` hysteria2_ports_valid；`crates/core/src/links.rs:74`、`:127-130`、`:133` hysteria2_hop_link、`:166` go_url_fragment；`crates/core/src/profiles.rs:475-510`；`crates/core/src/lib.rs:1525-1546`、`:1630-1634`；Go 测试 `mihomo/upstream/common/convert/tsubasa_share_fixture_test.go:91,168`；fixture `crates/core/tests/tsubasa_share_links.json`；patch `mihomo/patches/0004-tsubasa-share-link-fixture.patch` | 干净副本 apply 0001–0004 后 Go fixture **29/29 subtests PASS**；crate/testdata/patch 后工作区 testdata 三方 sha256 一致 `d34b6b6297ddf725d4d014a9c124b9549f18142bc63c44a44fcbe685f2a6bb3b`；Go 测试文件 sha256 `6aee62e6c696a101f8aa1f461c503ad7400f23bfc4b791ee96baf2b60700f725`；patch 0004 共 1429 行；Rust `tsubasa_share_links` 1 passed；lib 测试通过（含 hysteria2_hop_ports_follow_mihomo_syntax、splits_hysteria2_hop_ports_like_mihomo） |
| F6 | `crates/core/src/engine/sysproxy.rs:334` restore_field、`:353` protocol_restore_plan、`:368` mac_restore_plan、`:405` mac_restore_service_with、`:414-445` 字段级写入与 readback（MacRestoreMissed→error）、`:676` restore_service；测试 `:1116`、`:1200` mac_restore_retries_after_a_partial_networksetup_failure | `cargo test -p po0-core -p po0-ffi` lib 291 passed/11 ignored，F6 测试通过；macOS/Windows cfg 分支未在目标平台编译，真实 networksetup 未验证 |
| F7 | `crates/core/src/engine/mod.rs:506-525` recover（`:510` 仅 ErrorKind::NotFound 当无记录；`:511-515` cannot read the previous session record；`:517-519` cannot parse the previous session record）；测试 `:654` a_corrupt_or_unreadable_record_is_not_treated_as_absent | lib 291 passed；损坏/不可读记录保留并阻断启动（测试通过）；非本机平台路径未跑 |
| F8 | `crates/core/src/engine/sysdns.rs:35-40` service_missing、`:43-55` restore_with、`:80-93` macOS read 映射、`:105-117` restore；测试 `:157` a_deleted_service_needs_no_restore_but_a_temporary_error_is_kept（:203-204 断言） | lib 291 passed；已删除服务走 read Ok(None)→restore Ok，临时错误保留 Err；测试通过；macOS 实机未验证 |
| F9 | `apps/macos/Sources/Po0System/SystemDNSPlanner.swift:5` serviceID、`:9` restorePending、`:25-31` identityKey（id: 前缀）、`:44/:48` 兼容解码；`apps/macos/Sources/Po0System/PrimarySystemDNSController.swift:20` userControlled、`:87/97/104/124-142` 接管标记、`:119` adoptLegacyTarget、`:177-185` 按 serviceID 解析当前名、`:197-207` 用户接管、`:215-221` restorePending；测试 `PrimarySystemDNSControllerTests.swift:276,300,317,332,360,378,396,413` | 源码行号与测试名核对通过；无 Swift/Xcode，未编译/未跑 XCTest；#132 回报的运行时行为未在本机执行 |
| F10 | `PrimarySystemDNSController.swift:197-207`、`:215-221`；测试 `PrimarySystemDNSControllerTests.swift:360` UserDeletedFallbackThenSwitchingDoesNotReapply、`:378` RestorePendingIsNotMistakenForUserTakeover、`:396` UserTakeoverDuringRestoreBlocksReapply | 源码核对通过；无 Swift，未运行；F9/F10 在“其他稳定 ID 服务有记录且 networksetup 读失败”时保守阻断新目标应用 |
| F11 | `apps/macos/Sources/Po0System/TunEngine.swift:59-64` InstallPathState、`:100-109` isInstalled、`:111-126` ensureInstalled（仅拒绝 .unsafe）、`:146-149` isSafeInstalledFile、`:151` setuid 丢失注释、`:152-157` isReplaceableInstalledFile、`:159-162` installedFileState、`:195-207` installPathState、`:342-397` installCommand、`:399-407` install；测试 `TunEngineTests.swift:100` testInstalledFileStateAcceptsRootOwnedCopyThatLostSetuid、`:265` testInstallScriptReplacesExistingCopyWithoutSetuid | 源码核对通过；无 Swift，未编译/未跑；#132 所述“过期模式副本经校验可重装、不安全仍拒、失败保留旧”与源码一致 |
| F12 | `apps/macos/Sources/Po0System/SettingsSaveDrainer.swift:5-18`；测试 `SettingsSaveDrainerTests.swift:6/33`；`apps/macos/Sources/Po0Clash/AppModel.swift:619-643` saveAppSettings、`:640/:656/:709` updatePrimarySystemDNS、`:719-728` 读 autoSetSystemDns、`:732/:736/:915` 调用 | 源码核对通过；无 Swift，未编译/未跑 |
| F13 | `scripts/verify-macos-native.sh:92-111` check_entitlements（codesign -d --entitlements - --xml --arch）；`:107-110` 对 app、Contents/MacOS/po0-clash、Contents/MacOS/mihomo × arm64/x86_64 逐项校验；自测 `tool/verify_macos_native_test.sh` | **13 cases passed**（本机）；真实 codesign 未运行（测试用 fake codesign）；workflow 未云端 |
| F14 | `.github/workflows/native-release.yaml:239-247`（sed 提取 versionName，`:243-247` 全等 `if [[ "$version_name" != "$VERSION" ]]`，不符 ::error:: 输出实际/期望） | 静态核对；Android 版本自测通过（19 cases 中含 4 个 Android 版本提取/比较用例）；workflow 未云端运行 |
| S1 | `mihomo/tsubasa/cmd/interopserver/main.go:230` startHTTP、`:236` /echo、`:248` / 204；`crates/core/tests/tsubasa_live_interop.rs:89,108,181` set_mode(Global)+select_node+五节点五组载荷；日志 /tmp/audit2-r3-live.log | 本机 `MIHOMO_BIN=/tmp/mihomo-tsubasa-debug cargo test -p po0-core --test tsubasa_live_interop -- --ignored --nocapture`：**1 passed / 0 failed（0.98s）**；Go 1.25.5 环境；interopserver 依赖 reflect/unsafe 访问未导出 noPQ |
| S2 | `apps/macos/Sources/Po0System/SystemDNSAutoSwitch.swift`（每次通知重读引擎选项、丢弃过期 generation、任务计数）；`SystemDNSAutoSwitchTests.swift:75` testAutoDNSEngineOptionsOnOffOnDrivesSystemDNS、`:119` stale；`MacOSWiringTests.swift` 3 个源码断言测试；`AppModel.swift:719-736,915`、`Platform.swift:174-180` | 源码与测试名核对；func test 共 81（AutoSwitch 2、Wiring 3、Primary 21、Planner 7、RecordStore 9、TunEngine 18、NetworkPath 16、PrivatePermissions 3、Drainer 2）；**无 Swift，未编译/未跑**；#132 称“运行时开→关→开”，本机未执行；Wiring 仅是源码断言非运行时端到端 |
| S3 | `.github/workflows/native-release.yaml:320-323` PowerShell 读 ProductVersion.Trim() 调 `node scripts/verify-windows-installer-version.mjs "$actual" "$env:VERSION"`；`scripts/verify-windows-installer-version.mjs` 12 行、exit 0/1/2 | 静态核对；`node --check` exit 0；19 cases 中 4 helper 用例 + 1 静态调用本地通过；无 pwsh，PowerShell 外层/workflow 未运行 |
| S4 | `mihomo/tsubasa/internal/fec/loss_workload_test.go`；命令 `go test ./internal/fec -run '^TestFECLossWorkload$' -count=1 -v` | **PASS**：packets=25000 payload=1200 lost=2500 delivered=25000 reconstructed=2500 peakDecoder=18000 peakEncoder=2092800 elapsed=30.197605ms throughput=7947.7 Mbps；环境 x86_64、32 线程、AMD Ryzen 9 9950X 16-Core；日志 /tmp/audit2-r3-fec.log；仅合成基准 |
| S5 | `.github/workflows/native-release.yaml:56-62`（tag 输入必填 + native-v 正则已在）、`:96-108` checks（hygiene+license）、`:173` macOS verify、publish needs checks | 静态核对；actionlint（/tmp 临时）exit 0；workflow 未云端；旧 04#6“无独立正则”已纠正 |
| S6 | `.gitignore:94-95` 新增 /mihomo/tsubasa/interopserver；`mihomo/tsubasa/interopserver` 当前不存在；`mihomo/upstream` HEAD 3f27ef39f8c96bbfbc8b0b9bb10f5c9ef60149d8，子模块 dirty（本轮未改、gitlink 指针未变） | 本机核对：产物已删除（旧 16,218,697 B 不再存在）；git status 快照见 §7；未 commit |
| S7 | `crates/core/src/profiles.rs:475` ExtractedLinks、`:480` extract_links_with_source、`:502-503` extract_links；`crates/core/src/share_link_preview.rs:61-62` 使用 extract_links_with_source；Android `ShareLinkPreview.kt:121-128` showShareLinkImport、`OverrideScreen.kt:278`、`SubscriptionsScreen.kt:118` 调用；M6 于本轮关闭 | core lib 291 passed（S7 相关测试在 lib 内）；Android 53 项 JVM 通过但 ShareLinkPreview/Override/Subscriptions 未纳入真实编译，helper 仅静态核对；无 tsubasa:// 深链，02#1 仍部分完成 |
| S8 | `SystemDNSPlanner.swift` 仅测试用 reconcileAction 已删除，Planner 与 PrimarySystemDNSController 共用生产入口；测试直接驱动控制器（`PrimarySystemDNSControllerTests.swift` 21 例） | 无 Swift，未编译/未跑；源码核对删改存在；#132 回报仅静态验证 |

### 13.2 受影响原建议的重新判定与第二轮遗留项复核

受影响（第三轮终审再核）：01#1、01#2、01#10、01#17、01#19、01#20、01#46、01#53、02#1、02#2、02#4、02#6、02#14、02#15、02#16、02#19、02#23、03#3、03#4、03#8、04#4、04#6、04#7、04#10、04#11（并含 01#53、03#8 等直接相关项）；归类与实施状态不变，仅验证状态把 02#2、02#4、02#6 从“未验证”升为“部分验证”。逐条：

- **01#1 / 01#2（本次完成 / 未验证）**：F11 复用安装预检与提权脚本处理“已安装 root:wheel 单链接但模式过期（丢 setuid）”的副本，增加重装路径与 `TunEngineTests.swift:100/:265` 测试；仍无 Swift/Xcode，维持未验证。
- **01#10 / 01#46（本次完成 / 未验证）**：第三轮无新源码变化（R10/P15 已在第二轮）；仍无 Swift，维持未验证。
- **01#17（本次完成 / 未验证）**：F9 增加稳定 serviceID，`Platform.swift:200-206` serviceName(forID:) 按当前服务名读取；P16/#62 已把名字来源改为 Setup:/Network/Service/<id>；验收栏含 netstat 回退（R9/S5）；仍无 Swift，维持未验证。
- **01#19（本次完成 / 部分验证）**：F9/F10 稳定 serviceID、更名按当前名、消失不阻塞、用户删除备用 DNS 切网不重加、restorePending 防误判、用户接管停写；F8 已删除服务不误报；S2/S8 自动开关与共用入口；core 测试通过，Swift 未编译/未跑，维持部分验证（升级依据仅为 core 单测）。
- **01#20（本次完成 / 未验证）**：既有测试 `TunEngineTests.swift:316` `testRunToolDrainsLargeStdoutAndStderrConcurrently`（S6 双管道大输出回归；旧 §12 引用的 246-259 实为另一安装脚本测试的尾部，行号已在 §13.3 纠正）；无 Swift，维持未验证。
- **01#53（本次完成 / 已验证）**：F5 增加 Hysteria2 端口语义用例（fixture 总计 29 subtests）、`links.rs` hy2 名称/fragment 对齐与 15 条 name-encoding 样例；干净副本 Go 29/29 PASS、Rust 单测通过；已验证。
- **02#1（部分完成 / 部分验证）**：S7 把 core 预览提取统一到 `profiles::extract_links_with_source`，Android `showShareLinkImport` 成为 OverrideScreen/SubscriptionsScreen 的唯一入口，M6 关闭；无 tsubasa:// 深链，Android 完整构建未验证，维持部分完成/部分验证。
- **02#2（本次完成 / 未验证→部分验证）**：F1 修复 `Engine.kt:204` public 暴露 internal StartupTrigger 的编译错误（#120 最小复现 rc0）；临时 JDK17+Kotlin2.4.21 下 VpnConsent/RestoreReceiver/StartupAutoConnect 等 JVM 53 项通过；完整 Gradle/真机未验证。
- **02#4（本次完成 / 未验证→部分验证）**：F2 修 claimResources 对同 owner 已有 fd 误置 resourcesInvalid 的问题，`VpnLifecycleStateTest.kt:427-442` 回归；VpnLifecycleStateTest 14 项在 JVM 53 项中通过；完整 Android 未编译/真机未验证。
- **02#6（部分完成 / 未验证→部分验证）**：F3 修复测试 key（ethernet）、F4 用 pendingGeneration 避免旧代次覆盖新路径；NetworkSwitchTest 17 项通过；缺 setUnderlyingNetworks，真机 Wi-Fi/蜂窝/无网未验证。
- **02#14（本次完成 / 部分验证）**：**第二轮遗留 S2 的文档 ACL 事实已核对**：`docs/development/native-windows.md:46-48` 已改为“每次启动覆盖继承的同名变量、读回校验，取不到 SID 或设置失败即退出”；M5 清理 controller_acl 单参；纯函数 5 例通过，Windows 目标未编译，维持部分验证。
- **02#15（不适用 / —）**：未受本轮影响。
- **02#16（未实施 / —）**：入口 schema 校验未做；R16/S5 只校验 dispatch tag。
- **02#19（本次完成 / 部分验证）**：第三轮无新 Windows 源码改动（S6 文档补 ACL）；Windows 目标未编译，维持。
- **02#23（本次完成 / 部分验证）**：F6 改字段级恢复计划与 readback 校验（`sysproxy.rs:334-460`、`:676`），`:1200` 覆盖部分失败重试；F7 损坏/不可读会话记录保留并阻断（`mod.rs:506-525`）；core lib 291 passed，macOS/Windows cfg 未编译，维持。
- **03#3（未实施 / —）**：Golden vectors 仍未做，未变。
- **03#4（本次完成 / 已验证）**：S1 新增 /echo，五节点×五载荷逐字节回显；本机 live **1 passed（0.98s）**；Mutual 通过（非本轮）。维持已验证。
- **03#8（本次完成 / 已验证）**：S4 复跑 FEC 基准 **30.197605ms/7947.7 Mbps**（x86_64 32 线程 9950X，仅基准）；维持已验证。
- **04#4（未实施 / —）**：self-hosted runner vars 仍未做。
- **04#6（部分完成 / 未验证）**：S5 确认 `native-release.yaml:62` 已有 native-v 正则，R16 给 dispatch tag 必填+存在/提交/versionName 一致校验；其余 dispatch 输入未校验；workflow 未云端。
- **04#7（本次完成 / 未验证）**：F13 在 `scripts/verify-macos-native.sh:92-111` 增加逐架构 entitlements 校验；自测 13 cases 通过；workflow 未云端。
- **04#10（本次完成 / 未验证）**：F14 提取 versionName 后全等比较；R16/S5 的 tag 必填/正则/一致性与 checks job 接入；workflow 未云端。
- **04#11（本次完成 / 未验证）**：S3 新增 `scripts/verify-windows-installer-version.mjs` 精确比较 ProductVersion；F13 验包；R18 checks 依赖；workflow 未云端。
- **第二轮 R21 复核**：obfs/look/tls 语义拆分已落入 `share_link_preview.rs` 的 `ShareLinkItem{obfs,look}`、`ParsedDetails{details,obfs,look}`、`parse_tsubasa` 归一化（obfs 空串=off、plain/tls/quic/dtls=on；look 空串=off、quic/tls；tls 仅外层 Go streamDialer TLS：transport=tcp 或 auto 的 TCP 回退、sni 非空、look 空；sni 保留原 query；auto+sni+无 look 标 tls=true 仅因 TCP 回退），已在 `docs/features/tsubasa.md:134-139` 记录；跨语言 fixture 29/29 PASS。故本轮维持 03#4/02#1 的 02#1 部分验证口径（Android 未编译），未把 R21 误写为“tls 仅由 look 决定”。
- **备注（未改状态）**：04#3（部分验证，hygiene 6 cases/全仓扫描）；04#5（部分验证，本地 live 1 passed，CI 未运行）；04#16（部分验证，治理文件存在）；04#17（部分验证，法务文件与 hygiene 通过，打包未运行）；02#6 已升级；05#10/05#12 未变（npm 62 通过；无截图）。
- **第二轮 S2 复核**：见 02#14 行（`docs/development/native-windows.md:46-48` ACL 事实已修正，与 `controller_acl.rs` 强制覆盖 + 读回失败退出的代码一致）。

### 13.3 报告/旧文档与源码不一致修正

- **S6 行号**：旧 §12 S6 引 `TunEngineTests.swift:246-259` 为双管道大输出测试；实际 246-259 是 `testInstallScriptExecutesAndInstallsSetuidCopy` 尾部。真正测试为 `:316` `testRunToolDrainsLargeStdoutAndStderrConcurrently`（双管道各写 300 KiB、5s、断言 600 KiB+两标记与 600KiB+20B 总长）。本文件新 §2/§13 已改为 :316。
- **M6 已关闭**：第二轮回报结论“未完成”在第三轮 S7 后过时；`profiles.rs:475-510` 提取与预览共用，`ShareLinkPreview.kt:121-128` `showShareLinkImport` 为唯一确认/导入入口，`OverrideScreen.kt:278`、`SubscriptionsScreen.kt:118` 已改调；02#1 仍无深链。
- **Android 测试计数**：第二轮 #96 的 NetworkSwitchTest 15/VpnLifecycleStateTest 13 已过时；第三轮源码实测 **17/14**，JVM 总数 53（17+13 StartupAutoConnect+4 VpnConsent+14+2 VpnIntent+3 VpnRoutes）；#120 最终回报一致。
- **macOS 测试计数**：第二轮 63 个 func test 已过时；第三轮源码实测 **81**（TunEngine 18、NetworkPath 16、PrimarySystemDNSController 21、SystemDNSPlanner 7、SystemDNSRecordStore 9、SystemDNSAutoSwitch 2、SettingsSaveDrainer 2、MacOSWiring 3、PrivatePermissions 3）；其中 Primary/Planner 与第二轮 #102 的 12/8（当时实测 13/7）不同因后续新增测试，以本轮 grep 为准；PrimarySystemDNSController.swift 位于 `Sources/Po0System`（不在 Po0Clash），#132 与源码一致。
- **S2 的“运行时”措辞**：#132 称 S2 新增生产对象运行时开→关→开测试（真实 PrimarySystemDNSController），但本机无 Swift，所有 XCTest 未编译/未跑；`MacOSWiringTests` 3 例仅为源码锚点断言，`SystemDNSAutoSwitchTests:75` 是源码中存在但未运行的测试。文档按“静态/未运行”记录，不写成已通过。
- **patch 0004 行数**：#128 回报 1399 行；`#133` 在 name-encoding 追加 15 条 hy2 样例后最终为 **1429 行**，干净副本 29/29 PASS；patch 仅改 testdata 段。
- **F8 表述**：#125 摘要“deleted 返回 Ok(None)”不精确；实际 read 将 service_missing 映射为 Ok(None)，`restore_with` 读 Ok(None) 返回 Ok；其他 IO 错误/写失败仍 Err 并保留（测试 :203-204）。
- **工作树清洁**：第二轮末 `mihomo/tsubasa/interopserver` 存在（16,218,697 B）；第三轮 #119 删除并写入 `.gitignore:94-95`，当前 **不存在**。工作树 68 tracked（67 文件 + 1 子模块指针）、75 untracked（-uall；short 119 项）、无 staged、无 commit。
- **构建/测试口径**：core lib 从 284→291 passed（新增 F6/F7/F8 等测试）；Go fixture 26→29 subtests；macOS 63→81 func test；engineering 自测 6/11/10→6/13/19（hygiene 仍 6，verify-macos 11→13，version 10→19）；Windows 前端仍 62 tests、`cargo test -p po0-clash` 仍 14；live 第三轮重跑 1 passed（0.98s；#128 0.52s 为耗时差异）；FEC 新测 30.197605ms/7947.7 Mbps（旧 37.45ms/6409.1 Mbps 未记录 CPU，不可比）。
- **04#6“无独立正则”错误**：`.github/workflows/native-release.yaml:62` 在第二轮前已有 native-v 标签正则；第三轮 S5 已在 04#6/05#2/§5.2 纠正为“已有正则、R16 只补 dispatch tag 必填与一致性校验”。
- **Go 归档命令**：`git archive HEAD mihomo/upstream` 因 submodule gitlink 仅导出空目录；审计用 `git -C mihomo/upstream archive HEAD` 完成干净副本，文档命令已按可行方式记录。
- **01#17/01#20 旧文**：08-results 已恢复 01#17 含 netstat 回退、01#20 含双管道测试；07 §2 相应行同步更新。

### 13.4 131 条计数对账（第三轮历史；发布后计数见 §14.3）

第三轮未新增/删除 131 条；原归类计数保持 **可直接落地 7｜需要适配后落地 57｜需要实验或实机验证 22｜与当前架构冲突 3｜收益不足暂缓 17｜不适用 23｜已有实现 2**（强 30/中 77/弱 24）。实施状态保持 **本次完成 24、部分完成 11、未实施 53、暂缓及不适用 42、已有实现 1**；有代码落地 35 条中验证状态改为 **已验证 7、部分验证 15、未验证 13**（02#2/02#4/02#6 由未验证升部分验证）。明细：

- 本次完成 24：已验证 5、部分验证 8、未验证 11。
- 部分完成 11：已验证 2、部分验证 7、未验证 2。
- 未实施 53、暂缓及不适用 42、已有实现 1 条（02#5）均—。
- 已验证 7：01#53、03#4、03#8、05#5、05#7、05#10、05#12。
- 部分验证 15：01#11、01#19、01#47、02#1、02#2、02#4、02#6、02#14、02#19、02#23、04#3、04#5、04#16、04#17、05#3。
- 未验证 13：01#1、01#2、01#10、01#17、01#20、01#46、04#1、04#2、04#6、04#7、04#9、04#10、04#11。

**第三轮定稿记录**：2026-12-25 audit2（board #134 复验）。只改 `docs/research/yamabiko-slugger/07-implementation.md`、`08-results.md`、`docs/development/release.md`；未改代码、未 commit/push/tag。实测与未验证项见 §7、§8、§9、§13；本机无 Swift/Xcode、无完整 Android Gradle、无 Windows mingw、Actions 未云端运行、无真机/模拟器/GUI 截图。

## 14. 发布后验证更新（2026-12-25，board #144）

native-v8.9.11-tsu 已正式发布并验证；本节覆盖此前「81 XCTest 未编译/未跑」「Windows 未编译/无 PowerShell」「Android 完整 Gradle/APK 未构建」「Actions 未云端」「本机无 Swift/Xcode」等过时验证缺口。仅更新验证事实，不改变 131 条原归类、优先级与实施状态。

### 14.1 发布事实

- Release `native-v8.9.11-tsu`：isDraft=false、isPrerelease=false、Latest，title `po0-clash 8.9.11-tsu`，publishedAt 2026-12-25T10:41:59Z，https://github.com/mowind/po0-clash/releases/tag/native-v8.9.11-tsu；8 个资产（3 APK、Windows setup exe、macos.zip、install.sh、install.ps1、SHA256SUMS.txt）；本地 `sha256sum -c SHA256SUMS.txt` 7 文件全部 OK，publish 日志 7 资产 : OK。
- Workflow run `51766069179`（tag push `native-v8.9.11-tsu`，headSha `dc358f59a49f22337e4aa3d5195c8ab7e08612b5`）：全部 9 个 job success（version/checks/ui/android/android-motion/motion/windows/windows-smoke/macos/publish），完成 2026-12-25T10:38:47Z，https://github.com/mowind/po0-clash/actions/runs/51766069179。
- dc358f59 修复两个 Swift 测试：`PrimarySystemDNSControllerTests` 的 resolver 双 ID 与 USB LAN 恢复断言；`TunEngineTests` 的临时根目录安全断言，使 81 XCTest 在 CI 通过（`docs/native-release-notes.md` 由 coordinator 更新）。

### 14.2 发布验证结果（与 §7 一致）

- macOS：macos-26-intel job 编译并运行 9 suite 共 **81 XCTest，0 failures**（MacOSWiring 3、NetworkPathModel 16、PrimarySystemDNSController 21、PrivatePermissions 3、SettingsSaveDrainer 2、SystemDNSAutoSwitch 2、SystemDNSPlanner 7、SystemDNSRecordStore 9、TunEngine 18）；core lib 291 passed/0 failed/6 ignored；tests/tsubasa_share_links 1 passed；tests/tsubasa_live_interop 0 passed/1 ignored；Verify macOS package 通过；po0-e2e artifact 已上传未启动；native-release macos job 不执行 native-macos.yaml 的 `Test core with the darwin engine`。
- Android：`./gradlew testDebugUnitTest assembleRelease assembleDebug assembleDebugAndroidTest --no-daemon` BUILD SUCCESSFUL in 4m 2s；每个 APK versionName == 8.9.11-tsu、apksigner verify、内嵌 5 个法务 license 与源文件 cmp 一致；android-motion/motion 模拟器 `OK (11 tests)`。
- Windows：原生 Windows 构建成功；安装器 ProductVersion 精确比较 8.9.11-tsu 通过；windows-smoke 安装并运行打包应用 11 项通过（saved nodes visible before connecting、system proxy set while running、direct mode applied without a test proxy、traffic overview includes bounded history/connection counts、system proxy cleared in tun mode、tun adapter po0-clash is up、tun adapter owns an IPv4 default route、saved nodes remain visible after disconnecting、system proxy clear after stop、tun adapter removed、no mihomo.exe left）。
- UI：npm test 62 pass/0 fail；npm run build；Playwright `npm run test:ui` 36 passed。checks job：`tool/check_repo_hygiene.sh` 与 `tool/native_licenses.py --check` 通过。
- 本机补充仍有效：Go fixture 29 项、live interop 1 项、Windows 纯函数单测 14 项、临时 JDK 17 下 Android JVM 53 项。

### 14.3 验证状态升级（12 条）

未验证→部分验证：01#1、01#2、01#10、01#17、01#20、01#46（CI XCTest 通过；真实安装/DNS/路径/SCDynamicStore 未实机）、04#1、04#2、04#6、04#7、04#10、04#11（release workflow 实跑；见 §2 各行）。04#9 仍未验证（`build.yaml:276` 的 rustup-init SHA-256 校验未被 release run 执行）。02#2/02#4/02#6 仍部分验证，但由「仅临时 JDK 53」更新为「完整 Gradle/APK 构建通过、真机未验证」。已验证 7 条不变；部分验证 27 条；未验证 1 条（04#9）。

计数：有代码落地 35 条中 **已验证 7、部分验证 27、未验证 1**；实施状态不变（本次完成 24、部分完成 11、未实施 53、暂缓及不适用 42、已有实现 1）。131 条原归类计数与强/中/弱优先级不变。

### 14.4 仍需保留为未验证

- macOS 真机 GUI、特权安装、DNS 与系统代理切换；Android 真机 TUN/授权/切网；Windows 普通用户桌面休眠与切网；GUI 截图；产品级性能对比。
- release macOS job 不含 `native-macos.yaml` 的 darwin engine 测试；po0-e2e artifact 未运行；`build.yaml` 外部下载 SHA-256 校验未跑（04#9）。
- 2026-12-25 audit 发布后验证更新只改 07/08，未改代码；随后 coordinator 将 07/08 与 `docs/native-release-notes.md` 提交为 `62790549` 并 push `origin/main`（tag/release 未变）。
