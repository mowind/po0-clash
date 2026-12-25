# tsubasa 出站

tsubasa 是 tsubasa 协议（wire v2）的 mihomo 出站。内核使用本地 fork 的 Go 库
`mihomo/tsubasa`（基于 `github.com/AFK-in-RL/tsubasa` v1.310.34 / 310.34，wire protocol v2，与 generation 300/rc.3 不兼容，两端须同步升级，
补充客户端 QUIC/DTLS 混淆前缀与 Android 省电调度），代码在
`mihomo/upstream/adapter/outbound/tsubasa.go`，通过 `mihomo/patches/0002-tsubasa-outbound.patch` 和 `0003-android-power-optimization.patch` 打到上游 mihomo。
原生版和 Flutter 版共用这个内核出站。

## 配置

```yaml
proxies:
  - name: tsubasa
    type: tsubasa
    server: 203.0.113.10
    port: 15300
    password: change-me
    transport: udp
    obfs: tls
```

`server`、`port`、`password` 必填。`obfs`/`look` 和服务端的开关、`fec` 和 `fec-harq` 等都要和
服务端一致；两端都开才生效。没开 obfs/look 且目标不是环回地址时，内核会打一条告警（wire 特征明显）；
fake-TCP 没开 look 或 `obfs-prefix: tls` 时也会告警。

## transport

| 值 | 行为 |
|---|---|
| `udp`（默认） | UDP 承载 relay 协议。服务端开 streams 时，`streams-tcp` 走协议内 stream，`streams-udp` 走协议内 datagram；`look: quic` 时以 QUIC 握手开局。 |
| `tcp` | 用 `tcp-port`（默认同上 `port`）建立 TCP 流承载。`sni` 非空时启用 TLS，`skip-cert-verify` 跳过校验；配 `look: tls` 时 `sni` 是 look 的站点名，不再另套 TLS。 |
| `auto` | 先试 UDP 8 秒，失败后回退 `tcp`。UDP 会话在 `Reset` 后，或协议层通过带 `FlagWant` 的保活/报告探测判定所有路径失联（`Silent()`）时，在 8 秒预算内尝试原地重握手，超时后回退 `tcp` 并重建会话；恢复期间收到应用数据会顺延这 8 秒。等待后台握手名额、`Reset` 的同步重握手和重新解析域名都计入这 8 秒。TCP 回退失败后重新按 `auto` 选择（仍可回到 UDP）。`look` 只能写 `quic`：UDP 走 QUIC，回退的 TCP 流走 TLS look。不要和 tsubasa CLI 的 `-transport auto`（UDP 失败后对比吞吐/RTT 切换到 fake-TCP）混淆。 |
| `faketcp` | 裸套接字 fake-TCP，服务端需 Linux；Linux 客户端需 root，Windows 客户端需管理员和可执行文件旁的 `WinDivert.dll`/`WinDivert64.sys`（本仓库未随包提供）；不能配 `dialer-proxy`、`interface-name`、`routing-mark`，TUN/接口路由生效时会拒绝启动。 |
| `faketcp-auto` | 库的 UDP↔fake-TCP 自动切换（310.29 起通过比较吞吐与 RTT 判断，仅在 fake-TCP 明显更快或 UDP 失联时切换，并定期回探 UDP）；同样不能配 `dialer-proxy`、`interface-name`、`routing-mark`，TUN/接口路由生效时会拒绝启动。 |

`udp`、`auto`（UDP 阶段）和 `faketcp`/`faketcp-auto` 的包会话都可以协商协议内 stream/datagram；`tcp` 是
TCP 流承载，没有协议内 streams，最终走本地 IP 栈（L3）。`streams-tcp` 默认 true，`streams-udp` 默认 false；
服务端没有开 streams 时自动退回 L3；`auto` 回退 `tcp` 后，已有的 `streams-udp` 连接改为走 L3 继续收发。回退失败后客户端暂时为空或代际变化时不会立即切 L3，新会话能力确定后，支持 datagram 则原连接继续走 datagram，不支持才切 L3。
streams 建议走 UDP 承载效果最好；多 path 只做冗余不做聚合，建议 `paths: 1`。
构造时按实际传输和线层开销校验 stream 载荷：UDP/fake-TCP 的 `max-wire` 扣除传输与 `obfs`/`look` 开销、`window`
上限后再减 stream 头与 report 预留（310.29 在欠报告时额外扣除 41 字节），开启任一 stream 时至少要有 256 字节；不满足会拒绝配置（例如 `max-wire: 340` 配 `obfs: true`，
或 `window: 360-1500` 配默认 `max-wire`）。`tcp` 不加载协议内 streams，不做此校验。

`dialer-proxy`（及 API 指定的 dialer）对 `udp`、`tcp`、`auto` 生效：UDP 线通过本机回环 UDP 桥接到代理
dialer 的 UDP 连接，TCP 流直接走代理 dialer。`udp`/`auto` 的 `server` 为域名时，即使没有配 `dialer-proxy`，
UDP 线也经过同一回环 UDP 桥，以便在 `Reset` 和后台重连时重新解析域名；直连和代理拨号都受下面这些回环端口约束。
多端口服务器上，relay 会学习服务端公告的端口并在握手失败后轮换；轮换到 `127.0.0.1:<端口>` 时，出站按需绑定
该本机端口，再经同一个 dialer 连到服务端同一 IP 的对应端口。主桥优先绑定 `127.0.0.1:<服务端端口>`，该端口
不可用时回退随机端口；只有回退随机端口后，若随机端口恰好等于某个公告端口，它仍被当作主握手并连到配置端口，
无法与公告端口区分。
`server` 是域名时，代理桥在首次成功拨号后固定该次实际远端的 IP，后续端口轮换和重拨都经 dialer 连到同一 IP；
并发首次拨号只固定一个 IP；其他连接若拿到不同 IP，会被关闭并按固定 IP 重拨。
`Reset` 和后台重连会重新解析域名，解析到新地址时保留已学端口表并切换拨号地址。
因此这些本机端口必须可绑定：Linux/macOS 非特权进程不能绑定小于 1024 的端口，已占用的端口也不可用（该端口失败后
relay 会继续尝试下一个公告端口）；全部不可用时无法重连。重置或握手失败时，出站最多同步等待一次握手，保留已学端口
并在后台按退避轮换剩余端口，不会因一次失败丢弃端口表；`auto` 在 UDP 会话上的同步重握手和后台轮换都受上面的 8 秒回退预算约束；同步重握手返回前会再采样一次收包，转后台恢复时沿用该基线，期间收到的最后回包会顺延截止时间。`Close` 不等待后台握手完成，已完成握手的旧会话不会重新激活已关闭的出站。
`faketcp`/`faketcp-auto` 配 `dialer-proxy`（或 API dialer）会直接报错。

`look` 取 `quic`/`tls` 或 `none`（关闭；与留空等价），站点名用 `sni`。非 `none` 时需带 `sni`，且与 `obfs` 不能同时启用
（`obfs: false` 可以），同时启用会报错。`look: quic` 只用于 `udp`/`auto`/`faketcp-auto`，`look: tls` 只用于
`tcp`/`faketcp`；与 `transport` 不匹配会报错。配了 `look` 后 `sni` 只用于伪装握手，`skip-cert-verify` 不再作用于外层 TLS。

## 常用选项

| 字段 | 默认 | 说明 |
|---|---|---|
| `mtu` | 1380 | 本地 TUN（IP 栈）的 MTU，对应 yamabiko 的 `tun-mtu`；配 `via` 且未显式设置时取 `CarriedSizes(max-wire)` 的 MTU（默认 `max-wire` 1452 → 1343）。 |
| `max-wire` | 1452 | 线上单包上限，对应 yamabiko / CLI 的 `-mtu`。 |
| `window` | 库默认 | 窗口，`auto`/`none`/`0` 或 `LO-HI`（IPv4 total length 范围）。 |
| `policy` | `auto` | 发送策略：`auto`、`padup`/`pad-up`、`pad`、`split`。 |
| `calibrate` | true | 线路校准。`pmtu` 默认 true，控制路径 MTU 发现。 |
| `keepalive` | 15 秒 | 包会话空闲保活间隔。有流量时由协议层通过捎带报告和 `FlagWant` 探测活跃状态；空闲时按 `keepalive`（Android 省电模式下流量门控为 45 秒）发起保活。`handshake-timeout` 默认 15 秒。 |
| `failover` | 5 秒 | 兼容保留字段（必须非负）；310.29 已改用基于统计概率的探测失联判定（`Silent()`），不再使用固定超时钟。 |
| `hop` | 0（关） | 每隔约 `hop` 秒换新会话（±30% 抖动，需会话有流量）；只对 UDP/fake-TCP 包会话生效，TCP 流不换，切换时通过 Careful Resume（`InheritRate`）延续路径速率估计。 |
| `max-rate` | 空 | streams 发送上限，如 `30M`（`k`/`M`/`G` 十进制 bit/s；`0`/`none` 不限）；不限制 packets。其他值解析后必须为正，否则报错。 |
| `stream-window` / `conn-window` | 0（库默认或按内存上限缩放） | 单条流 / 全部流允许对端未读先发的字节数（分享链接支持 `K`/`M`/`G` 后缀，1024 进制）；必须为 0 或 8–536870912（512 MiB）。`conn-window` 未显式设置且设置了 `GOMEMLIMIT` 时，按内存上限的 1/4 自动缩放（下限 256 KiB；如 Android 48 MiB → 12 MiB）。 |
| `stream-send-buffer` | 0（库默认或按内存上限缩放） | 每条流在发送前可持有的写入字节数；未显式设置且设置了 `GOMEMLIMIT` 时，按内存上限的 1/32 自动缩放（下限 64 KiB；如 Android 48 MiB → 1.5 MiB）。 |
| `reorder` | true | 乱序重排；`reorder-depth`（库默认 256，向上取 2 的幂）、`reorder-hold`（毫秒，库默认 40）。 |
| `paths` | 1 | 多路径；>1 只支持 UDP，会为每条 path 建一个 socket。 |
| `fec` | false | Reed-Solomon FEC。`fec-gen` 16、`fec-min` 0（库默认：一条修复，路径长期无损后不发，即 calm；设 1 保持旧行为）、`fec-max` 0（库默认）、`fec-target` 0（库默认 1e-3）、`fec-harq` true。 |
| `cc` / `cc-compete` | false | 拥塞控制（310.29 统一为单路径账本驱动 streams 与 `-cc` 数据报 pacing）；`cc-compete` 仅为兼容旧配置/链接保留，不再产生效果。 |
| `tail-repair` | true | 尾部丢包修复（`tail-repair: false` 对应库的 NoTailRepair）。 |
| `streams-tcp` / `streams-udp` | true / false | 能否用协议内 stream / datagram；需要服务端支持。 |
| `udp` | true | 是否接受 UDP 流量。 |
| `ip` / `ipv6` | `10.9.0.2/24` / 空 | 本地 IP 栈地址（不带掩码时分别按 /32、/128；传入 IPv4 网段前缀如 `10.9.0.0/24` 时按 `tsubasa-tun -multi -link` 约定自动在网段内随机选取高位主机地址）。显式配置时会通过协议层向服务端宣告内网 `/32`/`/128` 地址；未显式配置时不宣告，以兼容仅开流的 `ips = "none"` 服务端。 |
| `ip-stack.mode` | `auto` | `auto`、`mips` 或 `gvisor`（gvisor 需要 `with_gvisor` build tag）。 |
| `remote-dns-resolve` / `dns` | false / 空 | 用指定 DNS 服务器在隧道内解析。 |
| `report` / `autotune` | 0 | 上报间隔 / 自动调参周期（秒，0 = 关）。 |

`obfs` 可以写 `true` 或字符串 `tls`/`quic`/`dtls`/`plain`；`obfs-prefix` 取 `none`、`tls`、`quic` 或 `dtls`。
`obfs: tls`/`quic`/`dtls` 与同值的 `obfs-prefix` 等价，`obfs: plain` 或 `true` 使用 `obfs-prefix`（默认 `none`）；
字符串模式与不同的 `obfs-prefix`（包括 `none`）冲突会报错。`obfs-prefix` 只决定本端发出包的伪装头
（`tls`：TLS 记录头；`quic`：RFC 9000 1-RTT 短头 + 4 字节伪 DCID；`dtls`：DTLS 1.2 记录头），
接收端按固定 17 字节开销解包，不区分前缀模式，因此不必与对端一致；`obfs` 开关仍需两端都开。

## 中继链（via）

`via` 把会话放到 relay 链末端：`server`/`port` 是链的第一个 relay，`via` 是链的 password（按原文使用，前后空白也是
密码的一部分），节点自己的 `password` 是与末端 exit 的会话密钥（exit 需开 `-carry-listen`）。只支持数据报传输（`udp`、`faketcp`、
`faketcp-auto`），配 `tcp`/`auto` 会报错。第一跳沿用节点的 `obfs`/`look`、`fec`、`paths`、`reorder`、`calibrate` 等
线上选项，`Reset` 或后台重试也保留第一跳的已学端口并轮换，`server` 为域名的 `faketcp`/`faketcp-auto` 同样保留；
末端会话使用节点 `password`，其
`max-wire` 按链的余量由 `CarriedSizes` 收窄（默认 1452 → 1378）。第一跳通过 `ExternalFailover` 由出站根据 `Silent()` 执行恢复；
末端 carried 会话保持 `ExternalFailover: false`，在末端失联或重启时由 310.29 协议库自身在 carried 会话内重握手，第一跳连接和已学端口保持不变，不再依赖反射读取私有字段。
构造时会校验收窄后的包长；streams 开启时还要求收窄后的 `max-wire` 至少 332（流载荷 256 字节，含 41 字节 report 预留，对应第一跳
`max-wire` 至少 406），否则报错；`streams-tcp: false` 且 `streams-udp: false` 可关闭 streams 只走 L3，此时仍须满足库的最小包长。

## 分享链接

`tsubasa://password@host:port?transport=udp&obfs=tls&sni=example.com#name`。密码里的冒号会保留。
支持的参数：`transport`、`tcp-port`、`paths`、`window`、`stream-window`、`conn-window`、`policy`、`failover`、`sni`、`insecure`、`look`、`via`；
`obfs`、`obfs-prefix`、`fec`、`fec-gen`、`fec-min`、`fec-max`、`fec-target`、`fec-harq`、`cc`、`cc-compete`、
`tail-repair`、`streams-tcp`、`streams-udp`、`udp`、`mtu`、`max-wire`、`keepalive`、`handshake-timeout`、
`reorder`、`reorder-depth`、`reorder-hold`、`report`、`autotune`、`calibrate`、`pmtu`、`ip`、`ipv6`、
`remote-dns-resolve`、`dns`（可重复或用逗号分隔）。bool 参数接受 `1`/`true`/`0`/`false`，其他值会跳过该链接。
`look` 取 `quic`/`tls` 或 `none`（关闭）；非 `none` 时需带 `sni`、与 `transport` 匹配且不能与 `obfs` 同时启用；`via`
不能配 `transport=tcp`/`auto`，按原文保留空白；不符合会跳过该链接。显式 `fec-min=0` 会保留为 0；`fec-max=0`
合法，表示默认上限。
`obfs` 取 `true`/`1`/`plain`（启用，`obfs-prefix` 缺省为 `none`）、`tls`/`quic`/`dtls`（启用并指定模式）或关闭值；
模式与不同的 `obfs-prefix` 组合（包括 `none`）会跳过该链接，脚本生成链接里的 `hop` 端口范围参数会被忽略。
`stream-window`/`conn-window` 会按 YAML 相同规则校验（0 或 8–536870912，支持 `K`/`M`/`G` 1024 进制后缀），非整数、负数、1–7 或超上限会跳过整条链接。`hop` 和
`max-rate` 不在分享链接中，需要在 YAML 里配置。
查询串按严格规则解析：非法百分号转义或未转义的分号等会让整个链接被跳过，而不是静默丢掉该参数；显式空值
（如 `?stream-window=`、`?conn-window=%20`、`?fec=`，以及重复参数中的任意一个空值或纯空白值，如
`?dns=1.1.1.1&dns=`）也会跳过整条链接，不会静默回退到默认值；`dns` 逗号分隔出的空段（如
`dns=1.1.1.1,,8.8.8.8`）同样跳过整条链接；`dns` 的重复非空值全部保留，`via` 只拒绝真正
空串，纯空白仍是密码。`ip` 兼容 `tsubasa-tun -link` 生成的格式：支持单个 IPv4/IPv6、逗号分隔的双栈 `ip=10.9.0.5/24,fd00:9::5/64`（自动拆分到 `ip`/`ipv6`）及 `-multi` 网段前缀 `ip=10.9.0.0/24`；含空段、非法地址、重复族或与 `ipv6` 冲突时跳过整条链接。
`links::names` 与 mihomo 的 `ConvertsV2Ray` 用同一套规则判定链接是否有效及显示名：无效链接返回 `None`，不占用重名编号；
显示名取 `#` 片段的百分号解码结果（空则 `host:port`），重名依次加 `-01`、`-02`。`links::ignored_parameters`
返回 mihomo 不识别（不生效）的查询参数名（只返回名称，不含值），如 `faketcp`、`hop`、`pq`。

宿主的分享链接预览（`crates/core/src/share_link_preview.rs`）按真实出站与 mihomo 的解析结果展示，不显示凭据：

- `obfs` 归一为 `plain`/`tls`/`quic`/`dtls`，只表示混淆层；`obfs=true`/`plain` 取 `obfs-prefix`（缺省或 `none` 时取 `plain`），
  `obfs=tls`/`quic`/`dtls` 取模式本身。
- `look` 归一为 `quic`/`tls`（空或 `none` 为空），只表示伪装握手；有 `look` 时 `sni` 只用于伪装，`insecure` 不影响外层 TLS。
- `tls` 只表示外层 TLS：`transport=tcp` 以及 `auto` 的 TCP 回退路径在 `sni` 非空且 `look` 为空时为 true；
  UDP、fake-TCP 路径即使带 `sni`、`obfs` 或 `look` 也为 false。
- 有效项风险：外层 TLS 关闭记 `NO_TLS`；外层 TLS 且 `insecure` 记 `SKIPPED_CERT_CHECK`；通用 `NO_SNI` 用于外层 TLS 但无 `sni` 的协议，
  tsubasa 外层 TLS 以 `sni` 非空为前提，因此 tsubasa 链接不会出现 `NO_SNI`。无效项记 `UNPARSED`，不填传输字段。

`Hysteria2`/`hy2` 分享链接按 mihomo 的 `splitHysteria2Ports` 拆分第一跳：`443-445`、`443,5000-6000` 等端口范围/列表保留在出站的 `ports`，
预览的 `host`/`port` 取首端口（链接未写端口时取 `443`），端口表达式按 `NewUnsignedRanges[uint16]` 校验；无范围的 `0` 端口、
多连字符、尾/首连字符、`*` 与列表并列会判为无效；host:ports 段含 `]` 时不做拆分（如 `hy2://pw@[::1]:443-445` 因此无效）。

## 测试与基准

分享链接的名称、有效性与预览的 TLS/obfs 语义由 `crates/core/src/links.rs` 与 `crates/core/src/share_link_preview.rs` 决定，
并与 mihomo `ConvertsV2Ray` 共用 `crates/core/tests/tsubasa_share_links.json` 的 23 个名称样例、3 个预览样例与 2 组 Hysteria2 端口样例。Rust 的共享 fixture 单测是
`links::tests::shared_fixture_matches_mihomo_names` 与 `share_link_preview::tests::shared_fixture_matches_go_tls_and_obfs_semantics`（`--lib` 单元测试，不在 `--test tsubasa_share_links` 集成测试里）；
Go 侧由 `mihomo/upstream/common/convert/tsubasa_share_fixture_test.go` 校验，其 `testdata/tsubasa_share_links.json`
副本随 `mihomo/patches/0004-tsubasa-share-link-fixture.patch` 交付（与 `crates/core/tests/tsubasa_share_links.json`
逐字节相同）：

    cargo test -p po0-core --lib links::tests::shared_fixture_matches_mihomo_names -- --exact
    cargo test -p po0-core --lib share_link_preview::tests::shared_fixture_matches_go_tls_and_obfs_semantics -- --exact
    cargo test -p po0-core --test tsubasa_share_links
    cd mihomo/upstream && go test ./common/convert -run '^TestTsubasaShareLinkFixture$' -count=1 -v

`crates/core/tests/tsubasa_live_interop.rs` 用 `MIHOMO_BIN` 指定的真实 mihomo 跑本地 Go interopserver
（`mihomo/tsubasa/cmd/interopserver`，动态端口，stdout 首行 JSON 公告端口），覆盖 UDP、FEC、丢包、服务端不公告 PQ 时客户端回退和 `transport=tcp`；
五个节点逐个切换后经 mixed 代理向 `/echo` 发送 0、1、文本、4 KiB、16 KiB 载荷并逐字节校验回显：

    cd mihomo/tsubasa && go run ./cmd/interopserver
    MIHOMO_BIN=<mihomo> cargo test -p po0-core --test tsubasa_live_interop -- --ignored --nocapture

FEC 固定负载基准：25,000 个 1,200 B 源包、10% 丢包、每 16 源包 3 个修复；`TestFECLossWorkload` 断言
3 秒内完成、解码峰值 ≤ 4 MiB+64 KiB、编码保留 ≤ 2 MiB 并打印吞吐量，`BenchmarkFECLossWorkload` 给出吞吐与分配：

    cd mihomo/tsubasa && go test ./internal/fec -run '^TestFECLossWorkload$' -v -count=1
    cd mihomo/tsubasa && go test ./internal/fec -run '^$' -bench '^BenchmarkFECLossWorkload$' -benchtime=1x -count=1 -benchmem

## 限制

- streams 需要服务端允许（如 tsubasa-tun 的 `-streams` 或 yamabiko 的 streams 开关）且两端都是 310.x（wire v2）；旧版（300.x/rc.3，wire v1）握手时会直接返回版本不匹配错误（`*crypto.VersionError`）而不会建立会话。
- `faketcp` 服务端仅 Linux，客户端 Linux 需要 root；`faketcp` / `faketcp-auto` 不能配 `dialer-proxy`、`interface-name`、`routing-mark`。
  库的 fake-TCP 直接开裸套接字，不经过 mihomo 的 socket control；检测到 TUN/接口路由生效时会拒绝启动，
  否则可能绕过物理网卡形成自环。TUN 场景请用 `udp` 或 `tcp`。
- Windows 上 `faketcp` 需要管理员权限，且 `WinDivert.dll`、`WinDivert64.sys` 放在可执行文件同目录。
- QUIC look 需要路径能承载 1250 字节的数据报；它只模仿连接开局的握手，不模仿浏览器后续行为。
- 版本要求：wire protocol v2（310.34 / `v1.310.34`，与任意 310.x 互通）要求客户端与服务端同步升级到 310 及以上；`failover` 和 `cc-compete` 仅为兼容旧配置/分享链接保留，不再生效。
- 构建需 Go 1.27.3 及以上：本地 tsubasa 库声明 `go 1.27.3`，补丁相应把 `mihomo/upstream/go.mod` 的 `go` 指令从 1.20 升到 1.27.3，并修正了 Go 1.27 `vet` 报出的非恒定格式串调用。
- 协议库使用 PolyForm-Noncommercial-1.0.0 许可；商用需要单独授权。分发时须保留 `mihomo/tsubasa/LICENSE` 与
  `mihomo/tsubasa/NOTICE` 中的 Required Notice。

## 代码位置

| 位置 | 内容 |
|---|---|
| `mihomo/tsubasa` | 本地 tsubasa 库 fork（310.34 / wire v2）：`internal/obfs` 增加 QUIC/DTLS 前缀，`relay`/`internal/calib` 补充前缀映射与 Android 省电调度 |
| `mihomo/upstream/adapter/outbound/tsubasa.go` | 出站实现：选项、传输选择、IP 栈、packet gate、streams/datagram、后台恢复与 via 客户端 |
| `mihomo/upstream/adapter/outbound/tsubasa_udp_proxy.go` | UDP dialer 代理桥：主 listener 与按服务端公告端口按需绑定的 listener、域名地址刷新 |
| `mihomo/upstream/adapter/outbound/tsubasa_test.go` | 回环隧道、streams/datagram、重连、多端口代理恢复、packet gate 与边界测试 |
| `mihomo/upstream/adapter/outbound/tsubasa_power_test.go` | Android 省电回归测试（惰性 watchLink、空闲回收、单包长静默恢复） |
| `mihomo/upstream/common/convert/converter.go` | `tsubasa://` 分享链接解析（严格 query 解析、重复参数空值检查） |
| `mihomo/upstream/common/convert/tsubasa.go` | 出站与分享链接共用的 `transport`/`look`（含 `sni`、`obfs` 互斥）/`via`/stream 窗口校验 |
| `mihomo/upstream/common/convert/tsubasa_share_fixture_test.go` | 读取共享 fixture 校验 `ConvertsV2Ray` 的分享链接名称、预览语义与 Hysteria2 端口样例 |
| `mihomo/upstream/common/convert/testdata/tsubasa_share_links.json` | 0004 patch 内的共享 fixture 副本，与 crates/core/tests 逐字节相同 |
| `mihomo/patches/0004-tsubasa-share-link-fixture.patch` | 给 mihomo 上游补上 Go fixture 测试与 fixture 的仓内补丁 |
| `crates/core/src/share_link_preview.rs` | 分享链接预览：解析、脱敏、外层 TLS/obfs/look、Hysteria2 端口与风险判定 |
| `crates/core/tests/tsubasa_share_links.json` | Rust 与 mihomo 共用的 23 个名称样例、3 个预览样例与 2 组 Hysteria2 端口样例 |
| `mihomo/tsubasa/cmd/interopserver/main.go` | 本地互操作服务器：动态端口、stdout 首行 JSON 公告（含 `no_pq_port`）与 `/echo` 原样回显 |
| `crates/core/tests/tsubasa_live_interop.rs` | 真实 mihomo 的 UDP/FEC/丢包/无 PQ 回退/`transport=tcp` 端到端测试及回显载荷校验（需 `MIHOMO_BIN`） |
| `mihomo/tsubasa/internal/fec/loss_workload_test.go` | FEC 固定丢包负载测试与基准 |
| `mihomo/upstream/adapter/tsubasa_test.go` | `ParseProxy` 窗口边界（0 或 8–上限）的回归测试 |
| `mihomo/patches/0002-tsubasa-outbound.patch` | 对上游 mihomo 的 tsubasa 出站补丁 |
| `mihomo/patches/0003-android-power-optimization.patch` | 对上游 mihomo 的 Android 省电与挂起补丁 |
