# yamabiko-slugger 可借鉴点总览

> 调研对象：`/home/mowind/repos/yamabiko-slugger`（theslugger/yamabiko-slugger v3.2.0，HEAD `820f6f4`，2026-12-24，545 个文件）。
> 许可：PolyForm Noncommercial 1.0.0（只借做法，不抄代码）。调研日期：2026-12-25。
> 五份分领域笔记中的 file:line 均相对 yamabiko-slugger；po0-clash 的落点写仓内路径。

## 结论

yamabiko-slugger 是 tsubasa Wire Protocol v2 的三端原生客户端：macOS/iOS 用 Swift + SwiftUI，Android 用 Kotlin + Compose，Windows 用 Rust + GPUI，没有 Go runtime、Electron 或 WebView。三端核心各自手写，共用一份 `PROTOCOL.md`、golden vectors 和 Go interopserver。对 po0-clash 的价值主要在平台缺口的具体实现、控制面与安装的边界检查、跨语言测试与可测的流层接口、以及以遥测为中心的反馈呈现，不在界面复制。

五份笔记共 **131 条**：强 30、中 77、弱 24。优先级沿用笔记的定义：强＝可直接落地；中＝有明确落点、需少量改造；弱＝参考。

| 笔记 | 覆盖 | 条数 | 强/中/弱 | 首看 |
|---|---|---:|---:|---|
| [01-apple.md](01-apple.md) | macOS（含 iOS 参考） | 54 | 10 / 30 / 14 | macOS Fake-TCP 套件；helper 安装预检；IPv6 sink；IP_BOUND_IF；URLSession 关代理 |
| [02-android-windows.md](02-android-windows.md) | Android、Windows | 27 | 6 / 15 / 6 | excludeRoute 路由拆分；setUnderlyingNetworks；深链确认；Windows 控制面边界；wintun 信任链 |
| [03-core.md](03-core.md) | 三端 tsubasa-core、协议工程 | 16 | 5 / 10 / 1 | Go interopserver；golden vectors；StreamConfig 闭包注入；FEC 压测；平台抽象 |
| [04-engineering.md](04-engineering.md) | 构建、CI、发布 | 21 | 6 / 13 / 2 | license 门禁；构建后断言；release 流水线；周更 PR bot；法务三件套 |
| [05-ux.md](05-ux.md) | 四端 UI、遥测、信息架构 | 13 | 3 / 9 / 1 | 抗丢包 Scorecard；多路径健康轨道；TelemetrySnapshot；吞吐图规格；设置分组 |

## 跨报告精选

1. **macOS Fake-TCP 套件（01 #21–25）** — mihomo 的 Go faketcp 只支持 Linux/Windows（`docs/features/tsubasa.md:33`），po0 的 macOS helper 是短板；yamabiko 的 euid 门控、每连接 pf anchor RST lease、XNU IP_HDRINCL 字节序和 BPF 过滤是唯一现成参考。
2. **macOS helper 安装预检（01 #1–2）** — `apps/macos/Sources/Po0System/TunEngine.swift:16-21,41-51` 现在只有 uid/setuid 与最终 SHA-256，没有 lstat/symlink 拒收与 codesign 预检；yamabiko 在提权前做 lstat、SHA-256、codesign，stage 后再验 hash。
3. **IPv6 sink 与 IP_BOUND_IF（01 #16、#28）** — `::/1` + `8000::/1` 拉进 utun，用 Refuser6 回 TCP RST，避免 Happy Eyeballs 等 IPv6 超时；Proxy Mode 的 socket 要 `IP_BOUND_IF` + `bind(utunIP)` 才走 ifscope 默认路由。
4. **Android API 33+ excludeRoute 路由拆分（02 #5）** — `addRoute(0/0)` + `excludeRoute` + prefix 上限可替代上千条 `addRoute`；旧 API 保留补集。落点 `apps/android/.../vpn/VpnRoutes.kt:3-47`、`Po0VpnService.kt:221`。
5. **Android setUnderlyingNetworks + path change（02 #6）** — po0 全仓没有 `setUnderlyingNetworks`；建立 TUN 后设置选中的物理 Network，并在切换时通知 core，能修 Wi-Fi↔蜂窝后的回环/黑洞。
6. **Windows 控制面边界清单（02 #14–16）** — 注意 Yamabiko 没有命名管道 IPC：它是 127.0.0.1 loopback HTTP + 每次启动 256-bit Bearer token（`control.rs:573-601`）。可借的是 token 恒时比较、Host/Origin/Sec-Fetch/CL 上限和入口严格 schema 校验。
7. **Windows 路径与 wintun 信任链（02 #17–19）** — ProgramFiles 路径守卫、staged wintun 再验、同目录加载 + 固定 SHA-256、`0/1` + `128/1` 路由和 1.5s 网关变化重装。
8. **Go interopserver + golden vectors（03 #3–4）** — 一份 localhost Go 程序用首行 JSON 报端口，三端共用；po0 可直接拿 mihomo 的 Go tsubasa 出站当 oracle（`docs/development/native-rewrite.md:86-88` 的 `MIHOMO_BIN`）。
9. **StreamConfig 闭包注入 + FEC 压测（03 #8–9）** — 流层不拥有 socket（send/sendBatch/path 回调），内存里就能测 BBR/stripe；FEC 压测同时卡 25k 包、10% 丢包、4 MiB 峰值内存和 3s。
10. **TelemetrySnapshot + 抗丢包 Scorecard（05 #1–3）** — 先把 `crates/core/src/model.rs:52-68` 的 Status/Traffic 扩成 1 Hz 小 DTO（RTT/loss/paths/pqSecured），再做三口径 Scorecard；日志按需拉。
11. **CI 的 license 门禁与构建后断言（04 #3、#7、#17）** — 一次补上 NOTICE/THIRD_PARTY_NOTICES 文件门禁与禁用数据集 grep；每个 macOS 产物验 version/codesign/entitlement。
12. **本机请求关系统代理（01 #8）** — `URLSessionConfiguration.ephemeral` 的 `connectionProxyDictionary = [:]`；po0 自己把系统代理设成 127.0.0.1 后，默认配置会把本机请求截走形成回环。

其余强项：Android 深链先确认与 SNI 告警（02 #1）、Android consent 续接（02 #2）、Android 分应用三层模型（02 #7–8）、Windows `/1` 路由编排（02 #19）、macOS utun 路由与 DNS（01 #12–20）、CI release 流水线（04 #10–16）。各篇末尾的 Top 5 可直接当阅读入口。

## 不要照搬

- yamabiko 的三端核心是各自手写的独立实现；po0-clash 有共享 `crates/core`，规范、golden vector 和测试只做一套，不要复制三份算法。
- yamabiko 的 macOS 是独立 root LaunchDaemon + 127.0.0.1 HTTP 控制 + 自研 Swift Tsubasa 引擎；po0-clash 的 macOS 是 SwiftUI 与 setuid mihomo 同进程、`CoreClient` 串行 FFI。不要为此新建 daemon 或第二套引擎。
- 它的 SwiftPM 用 `.macOS(.v14)` / `.iOS(.v17)`，po0-clash macOS 最低 13：`@Observable`、`Window` 等要先做 availability 分支；iOS 的 NEPacketTunnelProvider 只作参考（po0-clash 不做 iOS）。
- 它的 GitHub Actions 全矩阵不适用于 po0-clash：Android/Windows 在构建机，Actions 只负责 macOS；只取 macOS 与通用机制（04-engineering.md 的「不要照搬」）。
- 许可为 PolyForm Noncommercial 1.0.0（与 po0-clash 的 GPL-3.0 不同）：只借组织方式与做法，不抄代码和条款。

## 文件

- [01-apple.md](01-apple.md) — Apple 平台 54 条：macOS 特权安装与本地 IPC、utun 路由与 DNS、Fake-TCP、本地代理、SwiftUI、iOS 参考、测试。
- [02-android-windows.md](02-android-windows.md) — Android 与 Windows 27 条。
- [03-core.md](03-core.md) — 三端核心引擎与协议工程 16 条。
- [04-engineering.md](04-engineering.md) — 构建、CI、发布与文档工程 21 条。
- [05-ux.md](05-ux.md) — 界面、遥测与信息架构 13 条。

每条的格式是「做法 → 证据（file:line）→ 对 po0-clash 的适用性/落点 → 优先级」。
