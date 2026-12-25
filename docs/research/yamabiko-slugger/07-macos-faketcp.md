# macOS Fake-TCP 可行性研究

> 2026-12-25。评估 `01-apple.md` #21–25，结论以 `06-review.md` 的纠正为准。本文件只做可行性研究，不改实现。

## 结论

**本轮不做，建议登记为「独立立项后再评估」。** mihomo 的 tsubasa faketcp 没有 Darwin 后端；按现有架构补齐它需要新增一套 root 级 raw socket、BPF 和 pf 权限面，并与 TUN 路由互斥。它不满足「保持现有架构、不新增第二套代理引擎」的约束，不能作为顺手的借鉴项落地。

## 为什么现在没有落点

- **Darwin 后端不存在。** `mihomo/tsubasa/internal/faketcp/raw_other.go:3-20` 的构建约束是 `//go:build !linux && !windows`，`Dial` 和 `ListenPorts` 都直接返回 `ErrUnsupported`；`raw_linux.go` 用 `AF_INET/SOCK_RAW/IPPROTO_TCP` + `IP_HDRINCL`，`raw_windows.go` 用 WinDivert，没有 macOS 版本。`docs/features/tsubasa.md:33-34` 也写明 `faketcp` 服务端仅支持 Linux、Linux 客户端需 root、Windows 客户端需管理员和 WinDivert，且不能配 `dialer-proxy`、`interface-name`、`routing-mark`，TUN/接口路由生效时会拒绝启动。
- **TUN 和系统代理两条路都走不通。** `mihomo/patches/0002-tsubasa-outbound.patch:1858-1863` 的 `tsubasaFakeTCPRoutingConflict()` 在 `dialer.DefaultInterface` 非空、`DefaultRoutingMark` 非零或 `DefaultInterfaceFinder` 非空时返回错误 `tsubasa: fake-TCP cannot run while interface routing or TUN is active because relay opens raw sockets without socket control`。macOS 的 `AppModel.applyRoute`（`apps/macos/Sources/Po0Clash/AppModel.swift:274-283`）只有 TUN（走 setuid mihomo）和系统代理（包内 mihomo 普通进程）两种，没有可用的出站 socket 入口。
- **没有合法的提权宿主。** 当前唯一的 macOS 提权面是 `apps/macos/Sources/Po0System/TunEngine.swift` 安装的 setuid mihomo；它只负责按已校验路径安装/更新那个可执行文件，不是可承载 raw socket 的代理进程。加常驻 root daemon、新特权后端或第二套代理引擎都违反本轮硬约束，改 mihomo/tsubasa 上游也违反「不升级上游」的约束。

## yamabiko 方案需要什么

- 只在 `geteuid() == 0` 时启用 `makeDialerIfRoot()`，非 root 的 `TsubasaEngine` 透明回退普通 TCP/TLS（`macos/Sources/YamabikoDaemon/FakeTCPTransport.swift:49-68`）。这要求整个调用方以 root 身份运行，po0-clash 没有这种进程。
- 发包用 `SOCK_RAW` + `IP_HDRINCL` 手写 IPv4 头（`FakeTCPTransport.swift:556-581`）。XNU 要求 `ip_len`（第 2–3 字节）和 `ip_off`（第 6–7 字节）是 host byte order，不是网络序；写错时包发不出去且不报错。
- 收包用 `/dev/bpf0` 到 `/dev/bpf255` 抢空闲设备（`BIOCSBLEN` 131072 失败退 32768，`BIOCSETIF`、`BIOCIMMEDIATE=1`、`BIOCSSEESENT=0`、`BIOCGDLT`），再用手写 `bpf_insn` 只匹配本连接 IPv4/TCP 4-tuple（`FakeTCPTransport.swift:589-834`）。
- 用 pf 的 `block drop out ... flags R/R` 压住内核的 RST（`FakeTCPTransport.swift:838-898`），并用 `pfctl -E` 的 token 引用计数；改主规则集前先看 `anchor "com.apple/*"`，有就嵌套，绝不 `pfctl -F all`。出站源地址用 UDP connect 的 `getsockname()` + `getifaddrs()` 查（953-1003）。
- **这条「每连接 anchor lease」在源实现里不成立。** `installPFRSTDrop` 的所有连接共用同一个固定 anchor 名（`com.apple/yamabiko.faketcp` 或 `com.yamabiko.faketcp`，`FakeTCPTransport.swift:844-861`），`releasePFLease` 对这一个 anchor 执行 `-F rules`（880-887）；任何一条连接释放都会清掉同 anchor 下其他连接的规则。`PFLease` 的 token 只是 `pfctl -E` 的引用计数，不隔离规则。若独立立项要重新设计成唯一 anchor 名，并处理残留规则和崩溃回收。

## 如果独立立项，前置条件

1. 先定架构：唯一可行方向是 mihomo/tsubasa 自己实现 Darwin 后端（Go 侧 raw socket/BPF/pf），或另批一套独立代理项目；不能在本仓 Swift 侧加第二套引擎。
2. 安全评审：root 的 raw 包解析面、BPF filter 边界、pf 规则恢复、崩溃后的 anchor 清理；默认非 root 一律透明回退。
3. 解决 TUN 冲突：`tsubasaFakeTCPRoutingConflict()` 当前会在 TUN/接口路由生效时拒绝启动，需要产品侧明确只在系统代理模式试用。
4. 测试：IP 头字节序、BPF 指令的纯逻辑单测只能覆盖构造；必须另建 macOS root 集成测试（raw socket 权限、BPF、pf 规则安装/撤销、并发连接、异常退出清理），并接受 macOS CI 才有验证环境。

## 本轮处置

未改任何系统防火墙、路由或特权后端；未新增代码。相关结论回帖给 coordinator。
