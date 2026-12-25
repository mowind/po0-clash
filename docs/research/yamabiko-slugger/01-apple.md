# yamabiko-slugger Apple 平台调研（01）

> 调研对象：`/home/mowind/repos/yamabiko-slugger`（HEAD `820f6f4`，2026-12-24）。以下 file:line 均相对该仓库。
> po0-clash 语境：macOS 原生版是 SwiftUI 外壳 + WKWebView、内核同进程、虚拟网卡用 setuid mihomo（`docs/development/native-macos.md:9-30,41-46`）；iOS 不做，只作参考。优先级：强＝可直接落地的缺口或可直接复用的做法；中＝有明确落点、需少量改造；弱＝参考。

## 可借鉴点（macOS：特权安装与本地 IPC）

1. **特权 helper 安装前做 lstat / SHA-256 / codesign 预检**
   - 做法：`installHelperService()` 在提权前，对 bundled `YamabikoDaemon` 用 `lstat` 确认是普通文件（拒符号链接，395-397）；算 SHA-256（401）；`codesign -dv` 成功则再 `--verify --strict`（403-408），外层 .app 已签而 helper 未签就拒绝（409-414）；`preflight.ok` 且摘要 64 hex 才继续（419-422）。
   - 证据：`macos/Sources/YamabikoMacApp/MacAppState.swift:391-422`
   - 对 po0-clash 的适用性/落点：直接补 `apps/macos/Sources/Po0System/TunEngine.swift:16-21,41-51` 的缺口：现在只有 uid/setuid 和最终 SHA-256 检查，`installCommand` 无 lstat/symlink 拒收，也无 codesign；把预检放在 `ensureInstalled` 的 `isInstalled` 前，失败就不弹授权。
   - 优先级：强
2. **管理员安装用同目录 stage、二次 SHA-256 校验和原子 mv**
   - 做法：`cp` 到 `.com.yamabiko.daemon.new` → `chown root:wheel` → `chmod 755` → `shasum -a 256` 与预检值比对（不等 exit 11）→ `mv`；plist 同样走一遍（0600 临时文件在 457，`defer` 删除，644 安装）。随后 `launchctl bootout system/<label>`，轮询 `pgrep` 等旧进程退出、`pkill -TERM` 兜底，再 `launchctl bootstrap system`；日志 `chown root:admin`/`chmod 640`。最后 3s 内 15 次 `pingDaemon()` 等就绪（514-524）。
   - 证据：`macos/Sources/YamabikoMacApp/MacAppState.swift:424-496`、`:514-524`
   - 对 po0-clash 的适用性/落点：`TunEngine.installCommand` 的 `cp -fX → chown → chmod 4755 → mv` 缺复制后的重算 hash；在 `mv` 前加 `shasum -a 256` 比对即补上截获/TOCTOU 缺口，不必照抄 launchd 部分。
   - 优先级：中
3. **本地 IPC 的每启动 256-bit Bearer token 和受限文件写法**
   - 做法：`ControlAuthStore` 每启动用 `SecRandomCopyBytes` 生成 32 字节（失败退 `arc4random_buf`）；root 写 `/var/run/yamabiko-daemon.token`，非 root 写 `~/Library/Application Support/Yamabiko/daemon-local.token`（目录 0700）。写文件用 `O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW` 0600 → `fchmod` → `fchown` 到 `/dev/console` 的 console user → `write` → `rename`；LoginWindow 阶段 `refreshConsoleOwnerIfNeeded()` 补改属主；`cleanup()` unlink。校验用 `constantTimeEquals`。
   - 证据：`macos/Sources/YamabikoDaemon/ControlServer.swift:438-578`（随机 448-457；路径 462-470；console owner 486-533；安全写法 535-577）
   - 对 po0-clash 的适用性/落点：po0-clash 现在是 SwiftUI→CoreClient 进程内 FFI，没有本地 HTTP 控制口，用不上 token；如果给 setuid mihomo 或未来 helper 加本地控制口，照这个「每启动随机 + 0600 + O_NOFOLLOW + 属主」模型。
   - 优先级：中
4. **localhost 控制面三道闸：只绑 127.0.0.1、Host 白名单、Origin 检查、全端点 Bearer**
   - 做法：只绑 `127.0.0.1:19301`（`inet_pton` 628，`listen(64)` 635）；Host 仅允许 `127.0.0.1:<port>` / `localhost:<port>`（704-711，挡 DNS rebinding）；请求带 `Origin` 或 `Sec-Fetch-Site` 直接 403（713-717，挡 CSRF）；所有 endpoint 都要求 `Authorization: Bearer` 并 constant-time 比较（719-724）。
   - 证据：`macos/Sources/YamabikoDaemon/ControlServer.swift:628-637,704-724`
   - 对 po0-clash 的适用性/落点：若 po0-clash 的 WKWebView 桥旁边再开任何 localhost HTTP 端口（诊断、helper），这四条原样用；当前 `Bridge` 是 WKWebView message handler，没有 HTTP server。
   - 优先级：中
5. **连接参数进入系统调用前先过严格白名单校验**
   - 做法：`ControlInputValidator` 限定 `isValidIPv4`（≤15 字符、拒前导零）、`isValidTunCIDR`（prefix 8..30、首字节拒 0/127/≥224）、`isValidHost`（≤253、label≤63）；`validateConnectRequest` 还限定 DNS ≤8 个合法 IPv4、端口 0 或 ≥1024、MTU 1200-1500。每个端点先 validate 再动手（connect 65）。
   - 证据：`macos/Sources/YamabikoDaemon/ControlServer.swift:319-436`
   - 对 po0-clash 的适用性/落点：给 WebView→Swift `Wire` 里进入 `CoreClient` / `TunEngine` 的 `tunAddr`、端口、主机字段加同型验证，别把网页传的字符串直接拼进 `ifconfig`/`route` 命令。
   - 优先级：中
6. **手写 HTTP 解析器的硬边界**
   - 做法：`maxHeaderBytes = 16*1024`、`maxBodyBytes = 1*1024*1024`（582-583）；header 总长超限拒（821-822），拒绝任何 `Transfer-Encoding`（851-853），`Content-Length` 严格解析并限 1 MiB（854-868）；`SO_RCVTIMEO/SO_SNDTIMEO` 各 15s（687-689），响应 `Connection: close`（919）。
   - 证据：`macos/Sources/YamabikoDaemon/ControlServer.swift:582-583,687-689,800-895`
   - 对 po0-clash 的适用性/落点：只在自己写 HTTP server 时照抄；po0-clash 目前没有 server。规模固定的小控制面可不引框架，但这几条边界必须完整。
   - 优先级：中
7. **阻塞 socket 用独立的 256KB pthread，不占 libdispatch 的 64-thread 池**
   - 做法：`DetachedThread.swift` 的 `spawnDetachedThread(stackSize:)` 用 `pthread_create` detached 线程；`ControlHTTPServer` 每 accept 一个连接调用（657），BPF 读循环也这样起（`FakeTCPTransport.swift:583-587`）。注释说明 libdispatch 全局池在 root 下只有 64 线程，阻塞 socket I/O 会饿死 GCD。
   - 证据：`macos/Sources/YamabikoDaemon/DetachedThread.swift:13-30`、`ControlServer.swift:657`
   - 对 po0-clash 的适用性/落点：Swift 侧若要做 accept/长阻塞 read 的本地服务，用 pthread detached（默认栈 256KB）；或者异步化。po0-clash 现有 CoreClient 用串行 queue，别让阻塞 FFI 占住协作线程。
   - 优先级：中
8. **本机控制请求的 URLSession 必须关掉系统代理**
   - 做法：`URLSessionConfiguration.ephemeral`，timeout 25/30 秒，`cfg.connectionProxyDictionary = [:]`，注释写着 “NEVER route localhost control API through proxy!”。
   - 证据：`macos/Sources/YamabikoMacApp/MacAppState.swift:149-153`
   - 对 po0-clash 的适用性/落点：po0-clash 自己会把系统代理设成 127.0.0.1；任何访问本机端口的 URLSession 若用默认配置会被自己的系统代理接走，形成回环。凡本地控制/健康请求用 ephemeral + 空 proxy dictionary。
   - 优先级：强
9. **状态轮询要容忍连续失败，401 时重读 token 重试一次**
   - 做法：`startPolling()` 每 1s `GET /status`；`consecutivePollFailures` 满 3 次才置 daemonOnline=false 并清连接态（831-856）。`performDaemonRequest` 遇 401 强制 `loadDaemonToken(forceReload: true)`，token 变了才重试一次（948-956）。`loadDaemonToken` 先 `rootDaemonTokenPath` 再本地文件（924-940），`pingDaemon` 2s 超时（960-968）。
   - 证据：`macos/Sources/YamabikoMacApp/MacAppState.swift:831-856,924-968`
   - 对 po0-clash 的适用性/落点：如果 po0-clash 要轮询 helper，把「单次瞬断不翻状态」和 401 刷新都加上，不然会在 helper 重启瞬间闪断/卡死；可直接套这几个阈值。
   - 优先级：中
10. **路径变化用「状态 + 物理接口类型」签名，只在 .satisfied 变化时通知**
   - 做法：`startPathMonitorLocked()` 的 `NWPathMonitor` 签名取自 `path.status` 加过滤后的物理接口（只留 wifi/wiredEthernet/cellular，拼接 name:type，194-198）；只有 prev 非空、签名变化且 `path.status == .satisfied` 才在 opQueue 上 `refreshPhysicalGatewayIfNeeded` + `engine.handleNetworkPathChange()`（199-211）。
   - 证据：`macos/Sources/YamabikoDaemon/ControlServer.swift:182-215`
   - 对 po0-clash 的适用性/落点：po0-clash 的 `apps/macos/Sources/Po0Clash/Platform.swift:56-87` 已有 NWPathMonitor+1s 去抖；在签名里补 `isExpensive`/接口类型、只在 satisfied 变化时触发，并对网关刷新复用其思路。
   - 优先级：中
11. **系统代理：带 12 条 bypass 域、记住旧服务、用 SCDynamicStore 选主服务**
   - 做法：`defaultProxyBypassDomains` 12 条：127.0.0.1、localhost、*.local、::1、fe80::/10、10.0.0.0/8、172.16.0.0/12、192.168.0.0/16、169.254.0.0/16、100.64.0.0/10、198.18.0.0/15、captive.apple.com（551-564）。设置时先 `-setproxybypassdomains`，再 setwebproxy/setsecurewebproxy/setsocksfirewallproxy + 各自 state on（605-611）；记住 `lastProxiedService`，切服务时先关旧的。`primaryNetworkServiceOffMain` 用 SCDynamicStore 的 ServiceOrder + `/IPv4` 状态并过滤 utun 等虚拟接口（641-670）。
   - 证据：`macos/Sources/YamabikoMacApp/MacAppState.swift:551-564,593-633,641-670`
   - 对 po0-clash 的适用性/落点：给 po0-clash 的 macOS 系统代理补全 bypass（尤其 127.0.0.1、::1、192.168/16、100.64/10、captive.apple.com）及「换网先关旧服务」；选当前服务用 SCDynamicStore 而不是 netstat。
   - 优先级：中

## 可借鉴点（macOS：utun、路由与 DNS）

12. **用 PF_SYSTEM 的 utun 控制 socket 直接建虚拟网卡，零 Network Extension**
   - 做法：`socket(PF_SYSTEM, SOCK_DGRAM, sysprotoControl=2)` → `ioctl(CTLIOCGINFO=0xC0644E03)` 填 `ctl_info.ctl_name = "com.apple.net.utun_control"` → `sockaddr_ctl.sc_unit = 0` 让内核自动分配 utunN → `getsockopt(UTUN_OPT_IFNAME)` 得 ifname → `if_nametoindex` → `O_NONBLOCK` + `DispatchSourceRead`。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:63-119`
   - 对 po0-clash 的适用性/落点：po0-clash 的 macOS 虚拟网卡由 setuid mihomo 自己创建（`docs/development/native-macos.md:43-46`），这一套只是参考；若 Swift 自建数据面或写健康诊断，可用这 30 行原生 utun 建立法。
   - 优先级：中
13. **Proxy Mode 的 -ifscope 默认路由：只有 IP_BOUND_IF 的 socket 走 utun**
   - 做法：`ifconfig <utun> inet <tunIP> <peerIP> netmask <mask> mtu <1200..1500> up`，`route add net <net>/<prefix> -interface <ifname>`，再 `route add -net default -interface <ifName> -ifscope <ifName>`（138-139）。注释 7-14 说明这个 scoped default route 只对显式 `IP_BOUND_IF` 的 socket 生效；gateway peer IP 取网络地址 |1（冲突 |2）。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:7-14,127-139`
   - 对 po0-clash 的适用性/落点：po0-clash 若走「同进程 + 本地代理」结构，这是让 ProxyServer 的出站 socket 走 utun 而普通进程不走的最佳模型（`ProxyServer.swift:438-459` 配套）；mihomo 的 no-route 方案可对照。
   - 优先级：中
14. **Global 模式的 0.0.0.0/1 + 128.0.0.0/1 split-default 与防环路 host route**
   - 做法：`setGlobalTUN` 把 `0.0.0.0/1` 与 `128.0.0.0/1` 两条路由挂 utun（290-291）；`serverHost` 的 IPv4 加 `route add -host <ip> <gw>` 走物理网关（277-279）；`globalBypassSubnets` 加 10/8、172.16/12、192.168/16、169.254/16、100.64/10、198.18/15、224/4（217-225）；ruleMode 的 `SplitRules.bypassCIDRs(maxPrefixLen:32)` 才批量加（283-287）。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:217-225,270-296`
   - 对 po0-clash 的适用性/落点：给 po0-clash macOS 的 TUN 路由/排除表做对照：split-default 避免改 default gateway（与系统 VPN 共存），server host 必须先豁免防 TCP 自环；bypass 段可照抄其数值。
   - 优先级：中
15. **PF_ROUTE 原始 socket 批量加路由，避免 fork /sbin/route 几千次**
   - 做法：`applyBulkRoutesViaPFRoute()` 建 `socket(PF_ROUTE, SOCK_RAW, AF_INET)`，`SO_USELOOPBACK=0`，手写 `rt_msghdr` + `sockaddr_in(dst/gw/mask)` 逐条 `Darwin.write`；注释说 /sbin/route 要 fork 4000+ 次，这个毫秒级完成。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:380-433`
   - 对 po0-clash 的适用性/落点：po0-clash 的分流 CIDR 有上千条；若走 Swift 层加路由（而不是 mihomo），直接复用这个批量写法；否则列入性能参考。
   - 优先级：中
16. **IPv6 不转发：把 ::/1 与 8000::/1 拉进 utun，用 Refuser6 立即回 RST 逼 Happy Eyeballs 回 IPv4**
   - 做法：建 IPv6 地址 `fd00:10:9::2/64` 并加 `::/1`、`8000::/1` 两条路由（294-296）；read loop 读到的 AF_INET6 包交给 `Refuser6.refuse()` 立即回 TCPv6 RST / ICMPv6（167-183），让 Happy Eyeballs 在 <1ms 内回退 IPv4。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:167-183,292-296`
   - 对 po0-clash 的适用性/落点：po0-clash macOS 只做 IPv4 TUN 时最容易踩的「卡几秒等 IPv6 超时」；这个 sink 式处理简单可靠，可列为一个明确落点。
   - 优先级：强
17. **SCDynamicStore 读主网络服务与物理网关，避开 utun 默认路由**
   - 做法：`queryPhysicalNetworkViaSCDynamicStore()` 读 `Setup:/Network/Global/IPv4` 的 ServiceOrder 和 `State:/Network/Service/*/IPv4` 的 InterfaceName/Router/UserDefinedName；过滤 utun/lo/gif/stf/awdl/llw/anpi/ipsec/ppp/bridge 等虚拟接口（isPhysicalInterface），不受 VPN 默认路由影响；fallback 才用 netstat -rn / route -n get default。`refreshPhysicalGatewayIfNeeded` 在每次 path 变化后刷新 gateway。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:320-326,449-486`
   - 对 po0-clash 的适用性/落点：po0-clash 的 NetworkWatcher 已有网关读取（`Apps/macos/.../Platform.swift`）但没有 SCDynamicStore 版：当前主服务/物理网关被 utun 覆盖时选不对，可照这个函数替换。
   - 优先级：中
18. **utun 读循环的批次与 4 字节地址族头**
   - 做法：read loop 每次事件最多 64 次 read；先读 4 字节头（前 3 字节 0，第 4 字节 AF_INET/AF_INET6），AF_INET 包批量交 `onIPv4Packet`，AF_INET6 交 Refuser6；写回时用 `writev` 加 4 字节 AF_INET 头 + payload（198-215）。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:149-190,198-215`
   - 对 po0-clash 的适用性/落点：任何 Swift 写 utun 的基本模板；注意短读、部分写与 64 批上限。
   - 优先级：中
19. **Tunnel DNS 设置前记录旧值，teardown 精确恢复**
   - 做法：`applyTunnelDNS` 先记录 previous DNS，再 `networksetup -setdnsservers`；teardown `restoreDNS` 恢复原值（547-571）。ruleMode 用 virtual DNS，global 用 remote DNS 的取值分支也在这段。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:547-571`
   - 对 po0-clash 的适用性/落点：po0-clash 的 macOS helper 会改系统 DNS/代理；同样要保存并恢复原 DNS，否则断线后留在 10.9.0.254。
   - 优先级：中
20. **读子进程输出要两个 Pipe 并发读，防 64KB 管道死锁**
   - 做法：`runCmd` 用 `Process`：stdout/stderr 两个 `Pipe` 必须并行 async 读，再 `waitUntilExit`；注释记录 netstat 有 4,500 条 CN 路由时单线程读会塞满 64KB pipe 死锁（635-645）。
   - 证据：`macos/Sources/YamabikoDaemon/UTUNDevice.swift:622-651`
   - 对 po0-clash 的适用性/落点：po0-clash 在 macOS 调 networksetup/netstat/route 时同样是子进程 pipe，直接用这套读法避免大路由表卡死。
   - 优先级：中

## 可借鉴点（macOS：Fake-TCP）

21. **Fake-TCP 只在 geteuid()==0 时启用，非 root 自动回落普通 TCP/TLS**
   - 做法：`FakeTCPTransport.makeDialerIfRoot()` 先 `geteuid() == 0`，不满足返回 nil，`TsubasaEngine(fakeTCPDialer:)` 便自动走 TCP/TLS fallback；`cleanupAllActive()` 在 disconnect 时清全部 registry（`ControlServer.swift:178`）。头注释说明 macOS 的后端是 SOCK_RAW + IP_HDRINCL TX、kernel-filtered /dev/bpf* RX、ref-counted pfctl anchor RST drop。
   - 证据：`macos/Sources/YamabikoDaemon/FakeTCPTransport.swift:6-10,49-68,72-86`
   - 对 po0-clash 的适用性/落点：po0-clash 的 mihomo `tsubasa/faketcp` 只有 Linux/Windows 构建（`docs/features/tsubasa.md:33`；`mihomo/tsubasa/internal/faketcp/raw_other.go:3-16` 返回 ErrUnsupported），macOS 上正是缺口。要补只能照 Swift 这一套：先按 euid 门控、失败透明回落，别让无权限时整条连接失败。
   - 优先级：强
22. **每连接 localPort 的 4-tuple pf anchor 规则 + 引用计数的 pfctl -E token**
   - 做法：每个 Fake-TCP 连接取 `localPort = 0x8000 | random(15bit)`（225），规则精确到 `(localPort, remoteIP, remotePort)` 的 `block drop out ... flags R/R`；`pfctl -E` 的 token 由 `PFLease` 按 anchor 引用计数共享（36-46），release 时只 `-a anchor -F rules` 再 `-X token`，绝不 flush 主 ruleset。
   - 证据：`macos/Sources/YamabikoDaemon/FakeTCPTransport.swift:35-46,225-246,838-886`
   - 对 po0-clash 的适用性/落点：macOS 上 fake-TCP 要压住内核自己回 RST 才有窗口；这条「每连接端口规则的 lease + ref-counted token」是最难写对的一段，可作为 po0-clash 的实现蓝本。
   - 优先级：强
23. **私有 pf anchor：先看 com.apple/* 是否在用，宁可嵌套也绝不 flush 主规则集**
   - 做法：`installPFRSTDrop` 先 `pfctl -sr` 判断是否已有 `anchor "com.apple/*"`：用了就嵌套 `com.apple/yamabiko.faketcp`，否则用 `com.yamabiko.faketcp` 并 `pfctl -R -f -` 原样回写已有 rules 后 append anchor reference（855-861）；再用 `pfctl -a anchor -f -` 载入；token 解析 `Token :`（888-898）。
   - 证据：`macos/Sources/YamabikoDaemon/FakeTCPTransport.swift:838-898`
   - 对 po0-clash 的适用性/落点： po0-clash 的 helper 动 pf 时同样不能 `pfctl -F all`（会清掉 macOS 自带 Anchor 防火墙规则）；先探测再 append 的做法直接照抄。
   - 优先级：强
24. **XNU IP_HDRINCL 的宿主字节序坑：ip_len 和 ip_off 不是网络序**
   - 做法：`sendRawIPv4` 用 `SOCK_RAW` + `IP_HDRINCL` 发 IPv4 包；注释 559-560 写明 XNU 要求 `ip_len`（2..3 字节）和 `ip_off`（6..7 字节）用 **host byte order**，不是网络序，否则包发不出去还不给报错。整段 556-581。
   - 证据：`macos/Sources/YamabikoDaemon/FakeTCPTransport.swift:556-581`
   - 对 po0-clash 的适用性/落点：任何在 macOS 手写 IP 头（fake-TCP、ICMP、探测）的 Swift 代码都会踩；po0-clash 若复用这套代码必须保持这两行的注释。
   - 优先级：强
25. **BPF 抓包：/dev/bpf0..255 抢空闲、手工 BPF 指令只收本连接的 4-tuple**
   - 做法：`openAndConfigureBPF` 从 `/dev/bpf0` 循环到 255，EBUSY 就下一个；`BIOCSBLEN` 131072 失败退 32768，`BIOCSETIF`、`BIOCIMMEDIATE=1`、`BIOCSSEESENT=0`，`BIOCGDLT` 判 DLT_EN10MB（l2=14）或 DLT_NULL/LOOP（l2=4）。`buildBPFFilter` 手写 `bpf_insn` 精确匹配 IPv4+TCP 的 src/dst IP 与 port，命中 accept 65535 否则 drop 0。读循环 poll bpfFD+WakePipe 500ms，按 `bpf_hdr.bh_caplen/bh_hdrlen` 步进。
   - 证据：`macos/Sources/YamabikoDaemon/FakeTCPTransport.swift:589-696,700-770,772-834`
   - 对 po0-clash 的适用性/落点：macOS 不装驱动抓「被内核 RST 前」的 SYN-ACK 只能 BPF；BPF 指令参数和 BIOC 设置值可照搬。
   - 优先级：强
26. **出站网卡/源地址发现：UDP connect 的 getsockname + getifaddrs**
   - 做法：`discoverLocalEgressIPv4` 对目标做一次 UDP connect 再 `getsockname()` 取本机路由选择的源 IP（953-983）；`discoverInterfaceName` 用 `getifaddrs` 按地址反查接口名（985-1003）。
   - 证据：`macos/Sources/YamabikoDaemon/FakeTCPTransport.swift:953-1003`
   - 对 po0-clash 的适用性/落点：po0-clash helper 构造 raw socket 与 IP_BOUND_IF 前都要先知道「去 server 走哪个网卡」，可复用；比 SCDynamicStore 更轻。
   - 优先级：中

## 可借鉴点（macOS：本地代理与 DNS 分流）

27. **TargetBinding：把 ifIndex、bindIP、DNS、模式所有出站决策集中传给 proxy**
   - 做法：`struct TargetBinding { ifIndex; bindIP; dnsServers; ruleMode; strictPrivacyDNS; streamsAvailable; openStream }`（10-18）由 `ControlServer` 的 `proxy.start(ports:[socks,http], TargetBinding(...))` 传入（107-123）；所有出站分支共用这一份绑定，不各自读全局状态。
   - 证据：`macos/Sources/YamabikoDaemon/ProxyServer.swift:10-18`、`ControlServer.swift:107-123`
   - 对 po0-clash 的适用性/落点：po0-clash 的本地代理与 mihomo 设置也要一份单点的出站配置快照，避免连接过程中切 mode 读到半新半旧的值。
   - 优先级：中
28. **IP_BOUND_IF + bind(utunIP) 使普通 socket 只走 utun 的 ifscope 默认路由**
   - 做法：`dialTCP` 对非阻塞 socket 设 `IPPROTO_IP, IP_BOUND_IF = binding.ifIndex`（440）并 `bind(local.sin_addr = binding.bindIP)`（445-459），再非阻塞 connect 轮询 10s（462-494）；`dialDirectIPv6TCP` 同法 500-546。
   - 证据：`macos/Sources/YamabikoDaemon/ProxyServer.swift:425-460,500-546`
   - 对 po0-clash 的适用性/落点：这是 Proxy Mode 的唯一入口约束：没有这些 setsockopt，socket 会绕过 `-ifscope` 默认路由直接出公网。po0-clash 若自写本地 proxy 必抄。
   - 优先级：强
29. **0-RTT remote DNS：streams 可用时域名直接交给服务器 openStream，本地零解析**
   - 做法：`dialOutbound`（386-423）在 `streamsAvailable` 时先 `tryResolveDirectForStream`：localhost/字面 IP/.local/直连域名才本地直连，其余返回 nil 直接 `openStream(host:port)` 由服务器侧解析（0-RTT）；仅在 streams 不可用或 direct 命中时才 `resolveWithPolicy` → `dialTCP`。
   - 证据：`macos/Sources/YamabikoDaemon/ProxyServer.swift:386-423`、`DNSResolver.swift:35-101`
   - 对 po0-clash 的适用性/落点：po0-clash 的 tsubasa stream 也有服务端 DNS 能力：规则直连/代理域先分流，能省掉本地 DNS 泄露和 300ms 等待；这是「直连判定先于 DNS」的参考。
   - 优先级：中
30. **Rule Mode 的 Smart-DNS 与 strictPrivacyDNS 开关**
   - 做法：`DNSResolver`：Global 直接 `return nil` 走远程 DNS（54-55）；Rule Mode 已知 direct 域走国内 DNS（68-82），未知域先 300ms domestic probe 且只在 `isDirectPublicIPv4` 才直连（90-100）；`strictPrivacyDNS` 时未知域直接远程（84-88）。结果缓存 15–300s 限 1024 条（103-109）。
   - 证据：`macos/Sources/YamabikoDaemon/DNSResolver.swift:38-101,111-189`
   - 对 po0-clash 的适用性/落点：po0-clash 的 mihomo DNS 已有类似策略；若做严格隐私模式或直连域列表，可把这几个阈值/guard 当设计参考。
   - 优先级：弱
31. **纯 Swift 的混合 SOCKS5 + HTTP CONNECT 代理：只绑 127.0.0.1、并发 1024**
   - 做法：`LocalProxyServer` 是不引三方库的混合代理（头注释 6-8）；`maxConcurrentConnections = 1024`（34），`listenLoopback` 只绑 127.0.0.1（118），accept 后每连接两条 splice 线程：down `stream.read(65536, timeout:2.0)`，up poll+recv 65536（550-630）。
   - 证据：`macos/Sources/YamabikoDaemon/ProxyServer.swift:6-8,34,118-180,550-630`
   - 对 po0-clash 的适用性/落点：po0-clash 的 mihomo 自带 listener，无需自写；设计参考是「每连接 2 线程 + 1024 上限」和 loopback 硬编码。
   - 优先级：弱

## 可借鉴点（macOS：SwiftUI 结构与共享层）

32. **菜单栏是完整控制面：状态文本、连接/断开、模式与策略 Picker、节点菜单、打开主窗口、⌘Q**
   - 做法：`MenuBarExtra` label 用 `tram.fill`/`tram`（YamabikoMacApp.swift:43-53）的 `MacMenuBarContent`（209-275）：状态文字、连接/断开会话、运行模式 Picker、分流策略 Picker、带 checkmark 的节点 `Menu`（子菜单）、`openWindow(id:"main")`、退出快捷键。
   - 证据：`macos/Sources/YamabikoMacApp/YamabikoMacApp.swift:43-53,209-275`
   - 对 po0-clash 的适用性/落点：po0-clash 的 `MenuView.swift:5-36` 是 `.menuBarExtraStyle(.window)` 的自绘弹窗；Yamabiko 是系统菜单项式。若想从自绘窗改回 NSMenu 语义，可直接照它的动作集合与分组。
   - 优先级：中
33. **单主窗口用 Window(id:"main") + openWindow，不要 WindowGroup**
   - 做法：`Window("Yamabiko", id: "main")` 默认 960x740、最小 840x620（35-41）；菜单的「打开主窗口」调用 `@Environment(\.openWindow)` 的 `openWindow(id: "main")` 再 `NSApp.activate(ignoringOtherApps: true)`（45-46），避免 WindowGroup 产生多个相同主窗。
   - 证据：`macos/Sources/YamabikoMacApp/YamabikoMacApp.swift:35-46`
   - 对 po0-clash 的适用性/落点：po0-clash `MainWindow.swift` 当前是自建窗口；改 SwiftUI 窗口管理时用这个 scene 写法即可单实例。
   - 优先级：中
34. **整个 app 一个 @MainActor @Observable store，视图直接读**
   - 做法：`@MainActor @Observable final class MacAppState`（MacAppState.swift:87-89）在 `@main` 里 `@State private var appState = MacAppState()`（YamabikoMacApp.swift:31），所有视图（Dashboard/Nodes/Settings/MenuBar）共享同一个实例；没有环境对象或 per-view ViewModel。
   - 证据：`macos/Sources/YamabikoMacApp/MacAppState.swift:87-89`、`YamabikoMacApp.swift:31`
   - 对 po0-clash 的适用性/落点：po0-clash 已有 `AppModel.swift` 大 store；用 @Observable（macOS 14+）可去掉 ObservableObject/@Published；注意 po0-clash 最低 macOS 13，需 Availability 分支。
   - 优先级：中
35. **NavigationSplitView 侧栏三节 + 底部状态 footer**
   - 做法：`MacSection { dashboard(运行), nodes(节点), settings(设置) }` 枚举（5-27），`NavigationSplitView` 侧栏按 section 选择（73-100）并在底部放连接状态 footer；顶部 toolbar 放明暗切换，root 上有 toast overlay（56-207）。各屏文件很小：MacDashboardView 457 行、MacNodesView 384 行、MacSettingsView 224 行。
   - 证据：`macos/Sources/YamabikoMacApp/YamabikoMacApp.swift:5-27,56-207`、`MacDashboardView.swift:6`
   - 对 po0-clash 的适用性/落点：po0-clash 的 macOS 壳是 WKWebView，不一定搬布局；侧栏三节和 footer 状态的最小 IA 可当参考。
   - 优先级：弱
36. **按职责拆独立 SwiftPM package：Daemon 只依赖 TsubasaCore，App 再加 YamabikoShared**
   - 做法：macos/Package.swift swift-tools 5.10、.macOS(.v14)（1-7）：产品 `YamabikoDaemon`（只依赖 TsubasaCore，10-24）与 `Yamabiko`（TsubasaCore + YamabikoShared，25-32）；本地 path 依赖 `../packages/TsubasaCore`、`../packages/YamabikoShared`。TsubasaCore 另带 `TsubasaVerify` 可执行与 `TsubasaCoreTests`（TsubasaCore/Package.swift:18-36）。
   - 证据：`macos/Package.swift:1-34`、`packages/TsubasaCore/Package.swift:18-36`
   - 对 po0-clash 的适用性/落点：po0-clash 的 apps/macos 是单一 SwiftPM target；可把 tun/helper 与 UI 拆开，至少保持 daemon 不依赖 UI 包，这样 verify 可单独跑。
   - 优先级：中
37. **共享层 NodeConfig 的容错解码：全字段 decodeIfPresent + 默认值**
   - 做法：`NodeConfig`（5-32）27 个字段，`init(from:)` 全用 `decodeIfPresent` + 默认（146-173），旧配置缺字段也能读；`toTunnelConfig` 371 等转换在共享包；`CustomStringConvertible.description`（417-425）把密码打码（421：<empty>/<redacted>），避免打印泄漏。
   - 证据：`packages/YamabikoShared/Sources/YamabikoShared/NodeConfig.swift:5-32,146-173,417-425`
   - 对 po0-clash 的适用性/落点：po0-clash 的 `Wire.swift` 解析 JSON 若出现字段增删，照它逐字段带默认、description 打码的做法提升前向/后向兼容。
   - 优先级：中
38. **每设备随机 tun 地址防多设备冲突；Scorecard 汇总放在共享层**
   - 做法：`AppConfig.generateDeviceTunAddr` 随机 10.9.0.16–250/24（529-532）；`ScorecardSummary.compute`（562-656）和 `ThroughputPoint` 是纯共享代码，供 macOS/iOS 同一套算分/吞吐展示。
   - 证据：`packages/YamabikoShared/Sources/YamabikoShared/NodeConfig.swift:529-532,562-656`
   - 对 po0-clash 的适用性/落点：po0-clash 若有多设备/多端配置同步，随机 /24 末位比固定 10.9.0.42 好；Scorecard 统计可参考。
   - 优先级：弱
39. **打包脚本：同一目录放 App 与 Daemon，Info.plist 带 NSAllowsLocalNetworking，ad-hoc 深签后 hdiutil 打 DMG**
   - 做法：`macos/build.sh`：swift build -c release 两产品 → 组装 Yamabiko.app/Contents/MacOS（Yamabiko + YamabikoDaemon）；Info.plist `CFBundleIdentifier com.theslugger.yamabiko.mac`、`LSMinimumSystemVersion 14.0`、`NSAllowsLocalNetworking true`；复制 LICENSE/NOTICE/THIRD_PARTY_NOTICES；`codesign --force --deep --sign -` 后 `--verify --deep --strict`；`hdiutil UDZO` 出 `Yamabiko-macOS-v3.2.0-<arch>.dmg`。
   - 证据：`macos/build.sh:1-128`、`macos/Sources/YamabikoMacApp/Info.plist`
   - 对 po0-clash 的适用性/落点：po0-clash 的 mac build 也可参照：helper 和主 binary 必须同 bundle 才能 codesign --deep --strict 验过；本地 HTTP 需要 NSAllowsLocalNetworking（po0 WKWebView 用 po0:// 则不需要）。
   - 优先级：弱

## 可借鉴点（iOS：NEPacketTunnelProvider、内存与签名——po0-clash 不做，仅参考）

40. **PacketTunnelProvider 直接由 TsubasaCore 驱动：零 Go runtime，6–10 MiB 稳态 RSS 对 50 MiB Jetsam 上限**
   - 做法：`class PacketTunnelProvider: NEPacketTunnelProvider`（11）直接持有 `TsubasaEngine`；头注释 8-10 写明纯 Swift、无 Go runtime/CGO，稳态 RSS ~6–10 MiB（在 iOS 50 MiB extension 限制下留 40+ MiB）。
   - 证据：`ios/Extension/PacketTunnelProvider.swift:8-13`
   - 对 po0-clash 的适用性/落点：po0-clash 不做 iOS，仅作「多端共用 Rust 内核」的内存预算参照：macOS 同进程引擎 + SwiftUI 也让内核不在 app 额外复制一份。
   - 优先级：弱
41. **不配 App Group：运行时从 Bundle ID 推出 .tunnel，配置走 providerConfiguration，IPC 走 sendProviderMessage**
   - 做法：`Bundle.main.bundleIdentifier` 去掉 `.tunnel` 后缀得到 main bundle id（15-23，VPNManager 19-24 同）；配置不落共享容器，而塞进 `NETunnelProviderProtocol.providerConfiguration["config"]`（JSON）、["rules_b64"]、["rules_ver"]（VPNManager 215-219）；状态/日志用 `NETunnelProviderSession.sendProviderMessage`（614-624），无硬编码 App Group。
   - 证据：`ios/Extension/PacketTunnelProvider.swift:15-23,43-60,157-182`、`ios/App/Services/VPNManager.swift:19-24,215-219,614-624`
   - 对 po0-clash 的适用性/落点：可借的是「运行时派生 bundle id + 不靠共享文件系统做 IPC」的思路；po0-clash 的 macOS 是单进程所以不需要，但多进程 helper 时别引 App Group 这类苹果专属依赖。
   - 优先级：弱
42. **iOS 签名只靠 Network Extensions 的 packet-tunnel-provider entitlement，无 App Group entitlement**
   - 做法：`ios/App/Yamabiko.entitlements` 与 `ios/Extension/PacketTunnel.entitlements` 第 5-8 行只含 `com.apple.developer.networking.networkextension = [packet-tunnel-provider]`，没有 group 项；`ios/project.yml` 给 app 和 PacketTunnel app-extension 各自 CODE_SIGN_ENTITLEMENTS（50/79）、`APPLICATION_EXTENSION_API_ONLY YES`（81）、`SKIP_INSTALL YES`（82）；README 96-99：付费证书需给 main + PlugIns/PacketTunnel.appex 同签，免费 Apple ID 不能签 NEPacketTunnelProvider。
   - 证据：`ios/project.yml:4-5,50-82`、`ios/App/Yamabiko.entitlements:5-8`、`ios/Extension/PacketTunnel.entitlements:5-8`、`README.md:96-99`
   - 对 po0-clash 的适用性/落点：仅参考：说明 App Group 不是 Network Extension 的必要条件，真正必须的是扩展 entitlement；po0-clash macOS 不用 Network Extension。
   - 优先级：弱
43. **startTunnel 的启动顺序：设完 tunnel settings 才起 engine；rules 先 applyPackedBase64**
   - 做法：`startTunnel`（39-117）读 `NETunnelProviderProtocol.providerConfiguration` 的 config JSON → `TunnelConfig`（43-49），先 `SplitRules.shared.applyPackedBase64(rules_b64, rules_ver)`（57-60）→ `buildNetworkSettings` → `setTunnelNetworkSettings` 回调后才 `tunnelQueue.async` 建 `PacketDNSInterceptor`、`engine.start(config)` 回调 `writePacketsToFlow` → startObservingDefaultPath/startReadingPackets → completionHandler(nil)（84-110）；任何 throw → `makeError(code:1002)`（112-116）。
   - 证据：`ios/Extension/PacketTunnelProvider.swift:39-117`
   - 对 po0-clash 的适用性/落点：如果 po0-clash 要走 NEPacketTunnel（它不做），这是起隧道最少必要的顺序；macOS 的 mihomo 启动可对照「先设网络配置，再启引擎」。
   - 优先级：弱
44. **buildNetworkSettings 的 CIDR subtract 与路由预算：1,102 条 / 98.16% 覆盖，仍低于 Jetsam 与 XPC 上限**
   - 做法：`buildNetworkSettings`（297-367）从 includedRoutes（default + tunNet）中用 `subtractCIDR` 抠掉 127/8、10/8、169.254/16、172.16/12、192.168/16（315-318）和 serverHost /32，防 NEIPv4Settings included/excluded 重叠并防劫持 virtual DNS 10.9.0.254；ruleMode 时 `SplitRules.shared.bypassCIDRs(maxPrefixLen:18)` 得 ~1,106 条/98.2% 覆盖（336-343 注释），README 168 说 iOS ≤18 1,102/4,111 CIDR (26.8%)、279,871,488 IP (98.16%)。IPv6 配置 `fd00:10:9::2/64`、excluded ::1/128、fe80::/10、fc00::/7（351-358）；DNS 用 NEDNSSettings servers + matchDomains [""]（360-365）。
   - 证据：`ios/Extension/PacketTunnelProvider.swift:297-367`、`README.md:168`
   - 对 po0-clash 的适用性/落点：仅参考：它说明 iOS 的 route table/XPC 对大量 CIDR 很敏感；若 po0-clash macOS 要做「大路由表逐条加」可借它的前缀压缩和 subtract。
   - 优先级：弱
45. **包流循环：AF_INET6 立即 Refuser6，AF_INET 批 32 条写回，autoreleasepool 压内存**
   - 做法：`startReadingPackets`（186-220）递归 `packetFlow.readPackets`；AF_INET6 交 `refuser6.refuse` 并 `writePackets(ipv6Rejects, withProtocols: AF_INET6)`（200-209），IPv4 经 `interceptOutbound` → `engine.pushPackets`；每轮包在 `autoreleasepool` 里；`writePacketsToFlow` 每批 ≤32 并用缓存的 protocol 数组（222-248）。`maxWriteBatch=32`、`cachedIPv4Protocols`（12-13）。
   - 证据：`ios/Extension/PacketTunnelProvider.swift:12-13,186-248`
   - 对 po0-clash 的适用性/落点：仅参考：同款读完立刻 autoreleasepool、固定小批次是 iOS 50 MiB 下防溢出最直接的两招；macOS 端同样适用。
   - 优先级：弱
46. **双路路径监控：NWPathMonitor 签名 + KVO defaultPath 兜底，含 isExpensive/isConstrained**
   - 做法：`startObservingDefaultPath`（252-293）：NWPathMonitor 的签名是 `path.status|path.isExpensive|ifaces(name:type)`（过滤 .other/.loopback），变了 `engine.handleNetworkPathChange()`（269 注释 make-before-break reconnect）；另对 `defaultPath` 做 KVO，签名 `status.rawValue|isExpensive|isConstrained` 兜底（281-292）；sleep/wake 转 `engine.handleSleep/handleWake`（144-155）。
   - 证据：`ios/Extension/PacketTunnelProvider.swift:144-155,252-293`
   - 对 po0-clash 的适用性/落点：可反向补 po0-clash macOS 的 `Platform.swift:56-87` NetworkWatcher：增加 isExpensive 和 KVO defaultPath 兜底（当前只有 NWPathMonitor）；po0-clash macOS 已无 sleep/wake 处理。
   - 优先级：中
47. **轻量 IPC：TelemetrySnapshot 约 400B 走 provider message，日志按需另发，后台停 1Hz 轮询**
   - 做法：`handleAppMessage`（157-182）：cmd == "logs" 返回 LogsSnapshot，其它返回 TelemetrySnapshot（~400B）；`VPNManager.pollTelemetryOnce` 每秒 `sendProviderMessage`（433-449），`handleScenePhase` 后台取消 telemetryTask（124-133），`refreshLogs` 按需（417-431）。
   - 证据：`ios/Extension/PacketTunnelProvider.swift:157-182`、`ios/App/Services/VPNManager.swift:124-133,417-449`
   - 对 po0-clash 的适用性/落点：若 po0-clash 的 helper 也要轮询状态，把「心跳只回 400B 小对象、大日志按需」的方式学来，避免每次跨进程都传全量。
   - 优先级：中
48. **VPNManager 缓存 NETunnelProviderManager 并订阅 .NEVPNStatusDidChange；切节点先停旧隧道再启（最多等 3s）**
   - 做法：顶部注释 8-15：缓存 manager 避免反复 loadAllFromPreferences，`.NEVPNStatusDidChange` 0ms 状态更新，后台暂停 1Hz telemetry；`observeVPNStatus` 517-545，`surfaceLastDisconnectErrorIfAny` 589-600；`connect(node)` 已连时先 `stopVPNTunnel`，60ms 轮询最多 3s，再 `saveToPreferences/loadFromPreferences/startVPNTunnel`（202-210）。
   - 证据：`ios/App/Services/VPNManager.swift:8-15,202-210,517-545`
   - 对 po0-clash 的适用性/落点：仅参考：po0-clash macOS 的 yamabiko 式 helper 进程状态也可用缓存对象+通知代替频繁重拉；切节点要等旧会话结束再起新的。
   - 优先级：弱
49. **PSK 派生（Argon2id，64 MiB）放在 Task.detached，绝不在 50 MiB 扩展进程里做**
   - 做法：VPNManager.connect 的 `pskHex = try Argon2id.derivePSKHex(...)` 在 `Task.detached(priority: .userInitiated)` 执行（175-184），注释 'Derive 64 MiB Argon2id PSK safely off the MainActor (never inside 50 MiB extension!)'；配置写 `Application Support/Yamabiko/config.json` 用 `.completeFileProtectionUntilFirstUserAuthentication`（666）。
   - 证据：`ios/App/Services/VPNManager.swift:175-184,666`
   - 对 po0-clash 的适用性/落点：仅参考：iOS 扩展 50 MiB 装不下 64 MiB Argon2 工作区，必须在宿主 app 算完再传；macOS 无此限制但「贵计算不占主线程」同样成立。
   - 优先级：弱
50. **iOS 上无水 raw socket，Fake-TCP 自动回落普通 TCP/TLS；并发上限 512（macOS 1024）**
   - 做法：README 189：iOS sandbox 不能开 raw socket，FakeTCP 自动回落 UDP/TCP-TLS；README 173：iOS 512 并发，macOS 1,024；`makeDialerIfRoot` 的 euid gate 也保证非 root 拿不到 raw socket（FakeTCPTransport.swift:49-68）。
   - 证据：`README.md:173,189`、`macos/Sources/YamabikoDaemon/FakeTCPTransport.swift:49-68`
   - 对 po0-clash 的适用性/落点：仅参考：确认 po0-clash 若做 iOS 的 tsubasa 只能普通传输；macOS 的上限可用 1024 并参考它的连接池门限。
   - 优先级：弱

## 可借鉴点（测试）

51. **测试分两层：TsubasaCoreTests 的 24 个 XCTest 覆盖协议/算法，TsubasaVerify 是可独立跑的验证可执行**
   - 做法：`packages/TsubasaCore/Tests/TsubasaCoreTests/TsubasaCoreTests.swift` 1055 行、24 个 `func test...`：Argon2id Go 黄金向量（7）、HKDF/obfuscator（18）、WireV2 handshake（37）、FEC（124）、ReorderBuffer（159）、Refuser6（180）、SizeWindowCalibrator（230）、StreamOutlivesDealloc（279）、PathEstimator（386）、TCPTLSStreamExtractFrames（431）、NEONGF256（470）、LocalTCPBridge（597）、SplitRulesPrivacyDNS（730）、KeccakAndMLKEM768（754）、RFC9001ChromeTemplates（872）、FakeTCPWire（984）等。
   - 证据：`packages/TsubasaCore/Tests/TsubasaCoreTests/TsubasaCoreTests.swift:7-1055`
   - 对 po0-clash 的适用性/落点：po0-clash 的 Swift core 若自写，可照这种「每算法一测 + 边界向量」逐项建；也可把现有 `TsubasaCoreTests` 的向量拿来做验收。
   - 优先级：强
52. **TsubasaVerify：零依赖 standalone 验证套件，四套 suite + 全局 failure 计数 exit(1)**
   - 做法：`packages/TsubasaCore/Tests/TsubasaVerify/main.swift` 2,236 行，第 15 行自称 Standalone zero-dependency Swift 3.1.0-swift (Wire v2) + Live Go v310.29-yamabiko verification suite；四个 suite：runGoldenVectorsAndNEON 53、runSwiftStripeStreamsAndZeroHzChecks 691、runLiveGoInterop 1072、runHighThroughputAndDataplaneChecks 1999；main 2223-2236 全跑，failure 非零 exit(1)。
   - 证据：`packages/TsubasaCore/Tests/TsubasaVerify/main.swift:15,53,691,1072,1999,2223-2236`
   - 对 po0-clash 的适用性/落点：可以照搬成 po0-clash 的 `swift run TsubasaVerify` 跨语言对拍入口：真实 Go 版本当 oracle，不需要 XCTest/CI 也能本地跑。
   - 优先级：中
53. **用真实 Go 参考实现做 live oracle，并做 16-bit NEON 全长度穷举**
   - 做法：`runLiveGoInterop`（1072）跑 Go v310.29-yamabiko 的实现互通；`runGoldenVectorsAndNEON`（53）有 NEON GF256 的 256×256 全长度 0..2048 对比；测试名 `testArgon2idGoldenVectorsMatchGoDerivePSK`（7）`testNEONGF256`（470）`testRFC9001ChromeTemplates`（872）。
   - 证据：`packages/TsubasaCore/Tests/TsubasaVerify/main.swift:53-690,1072-1998`、`TsubasaCoreTests.swift:7,470,872`
   - 对 po0-clash 的适用性/落点：po0-clash 的 Rust core 已有 mihomo tsubasa；跨语言数值算法的 parity 直接互跑最可信，值得搬这个 harness 结构（Golden 向量必须命名 go 实现版本）。
   - 优先级：中
54. **测试代码与产品包同仓同 target：不必启动 app 即可 `swift test`**
   - 做法：`packages/TsubasaCore/Package.swift:27-36` 把 `TsubasaVerify` executable 与 `TsubasaCoreTests` testTarget 同列；tests 不依赖 AppKit/iOS，纯 Swift。macos/Package.swift 的 `Yamabiko` 也依赖本地 packages，因此 core 改动一次测试两端可复用。
   - 证据：`packages/TsubasaCore/Package.swift:18-36`、`macos/Package.swift:10-32`
   - 对 po0-clash 的适用性/落点：po0-clash 可把 Swift 测试放在 apps/macos 的 Package 同一 test target 下，不拉 UI/UI环境即可测；这份拆包直接可借。
   - 优先级：中

## 不要照搬（架构差异）

- `yamabiko-slugger` 的 macOS 是独立 root LaunchDaemon（`com.yamabiko.daemon`，`127.0.0.1:19301` HTTP 控制）+ 独立 app 的跨进程结构；po0-clash 是 SwiftUI 与 setuid mihomo 同进程、走 `CoreClient` 串行 FFI（`apps/macos/Sources/Po0Clash/CoreClient.swift:4-5`）。因此它的 `ControlAuthStore`/`ControlHTTPServer`/`LaunchDaemon` 全套不能原样搬，只做参考；不要给 po0-clash 为此新建 daemon 进程。
- `yamabiko-slugger` 有自己的 Tsubasa Wire v2 Swift 引擎/协议和 `YamabikoShared` 模型；po0-clash 用原版 mihomo + tsubasa 出站，不需要也不应该复刻其 Swift 内核（`macos/Sources/YamabikoDaemon/ControlServer.swift:1-40` 的 engine 结构）。
- 平台门槛不同：yamabiko 的 SwiftPM 用 `.macOS(.v14)` / `.iOS(.v17)`（`macos/Package.swift:6-7`），po0-clash macOS 最低支持 macOS 13（`docs/development/native-macos.md:3-32`）。`@Observable`、`Window` 等用前要做 availability fallback；iOS 部分（NEPacketTunnelProvider/App Group/签名）在 po0-clash 不做，仅作设计参考。

## Top 5

1. **第 21–25 条 — macOS Fake-TCP 套件**：mihomo 的 Go faketcp 只有 Linux/Windows 构建（`docs/features/tsubasa.md:33`），这是 po0-clash macOS 最大的协议缺口；`makeDialerIfRoot` 权限门控、每连接 pf RST lease、IP_HDRINCL 字节序和 BPF 过滤这一串是唯一现成参考。
2. **第 1 条 — helper 安装前 lstat/SHA-256/codesign 预检**：直接补 `TunEngine.swift:16-21,41-51` 目前没有的 symlink/签名检查。
3. **第 16 条 — IPv6 sink（::/1、8000::/1 + Refuser6）**：最小成本避免 Happy Eyeballs 等 IPv6 超时的体验坑。
4. **第 28 条 — IP_BOUND_IF + bind(utunIP)**：若走同进程本地代理（Proxy Mode），这是让 socket 只走 utun `-ifscope` 默认路由的关键两行。
5. **第 8 条 — 本机控制请求的 URLSession connectionProxyDictionary=[:]**：po0-clash 自己设系统代理，访问 127.0.0.1 的请求会被自己的代理截走；一行修回环。
