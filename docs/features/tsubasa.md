# tsubasa 出站

tsubasa 是 tsubasa 协议（wire v1）的 mihomo 出站。内核使用本地 fork 的 Go 库
`mihomo/tsubasa`（基于 `github.com/AFK-in-RL/tsubasa` v1.300.7 / 300.07，与 rc.3、300.04、300.05 同属 generation 300，
补充客户端 QUIC/DTLS 混淆前缀），代码在
`mihomo/upstream/adapter/outbound/tsubasa.go`，通过 `mihomo/patches/0002-tsubasa-outbound.patch` 打到上游 mihomo。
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
| `auto` | 先试 UDP 8 秒，失败后回退 `tcp`。UDP 会话在 `Reset` 后，或持续发包却超过 `failover` 秒（未设时为 5 秒）没有回包时，从最后一次收到数据（`Reset` 时为调用时刻）起 8 秒内无法恢复就回退 `tcp` 并重建会话；恢复期间重新收到数据会顺延这 8 秒。空闲时会话在最后一次收到数据后，若超过 `failover` 与 `keepalive` 中较大者再加一次标称主动探测间隔（`keepalive` 与 `failover/4` 中较小者，不低于 250 毫秒）仍没有保活应答，也进入恢复；空闲恢复的 8 秒预算从判定时起算，先尝试原地重握手保留会话，超时才回退 `tcp`。等待后台握手名额、`Reset` 的同步重握手和重新解析域名都计入这 8 秒。TCP 回退失败后重新按 `auto` 选择（仍可回到 UDP）。`look` 只能写 `quic`：UDP 走 QUIC，回退的 TCP 流走 TLS look。不要和 tsubasa CLI 的 `-transport auto`（UDP 失败回退 fake-TCP）混淆。 |
| `faketcp` | 裸套接字 fake-TCP，服务端需 Linux；Linux 客户端需 root，Windows 客户端需管理员和可执行文件旁的 `WinDivert.dll`/`WinDivert64.sys`（本仓库未随包提供）；不能配 `dialer-proxy`、`interface-name`、`routing-mark`，TUN/接口路由生效时会拒绝启动。 |
| `faketcp-auto` | 库的 UDP→fake-TCP 自动回退；同样不能配 `dialer-proxy`、`interface-name`、`routing-mark`，TUN/接口路由生效时会拒绝启动。 |

`udp`、`auto`（UDP 阶段）和 `faketcp`/`faketcp-auto` 的包会话都可以协商协议内 stream/datagram；`tcp` 是
TCP 流承载，没有协议内 streams，最终走本地 IP 栈（L3）。`streams-tcp` 默认 true，`streams-udp` 默认 false；
服务端没有开 streams 时自动退回 L3；`auto` 回退 `tcp` 后，已有的 `streams-udp` 连接改为走 L3 继续收发。回退失败后客户端暂时为空或代际变化时不会立即切 L3，新会话能力确定后，支持 datagram 则原连接继续走 datagram，不支持才切 L3。
streams 建议走 UDP 承载效果最好；多 path 只做冗余不做聚合，建议 `paths: 1`。
构造时按实际传输和线层开销校验 stream 载荷：UDP/fake-TCP 的 `max-wire` 扣除传输与 `obfs`/`look` 开销、`window`
上限后再减 stream 头，开启任一 stream 时至少要有 256 字节；不满足会拒绝配置（例如 `max-wire: 300` 配 `obfs: true`，
或 `window: 300-1500` 配默认 `max-wire`）。`tcp` 不加载协议内 streams，不做此校验。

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
| `keepalive` | 15 秒 | 包会话保活间隔。标称发送间隔取 `keepalive` 与 `failover/4` 的较小值（不低于 250 毫秒），在故障窗口内主动探测回包；库给该间隔加 ±30% 抖动，250 毫秒下限时相邻保活可短至约 175 毫秒。空闲失联判定以配置的 `keepalive` 与 `failover` 较大者为宽限再加一次标称主动探测间隔，需服务端（rc.3 及以上）回答保活；调大可减少丢包链路误重连，调小可更快发现失联。`handshake-timeout` 默认 15 秒。 |
| `failover` | 5 秒 | 持续发包超过该秒数没有回包时开始重握手；出站通过上述主动保活探测保持健康单向 UDP 会话。空闲时会话丢失保活应答也会重连同服务器，不切换服务器、沿用已学端口并保留现有会话；`tcp` 不检测。 |
| `hop` | 0（关） | 每隔约 `hop` 秒换新会话（±30% 抖动，需会话有流量）；只对 UDP/fake-TCP 包会话生效，TCP 流不换。 |
| `max-rate` | 空 | streams 发送上限，如 `30M`（`k`/`M`/`G` 十进制 bit/s；`0`/`none` 不限）；不限制 packets。其他值解析后必须为正，否则报错。 |
| `stream-window` / `conn-window` | 0（库默认 8 MB / 32 MB） | 单条流 / 全部流允许对端未读先发的字节数；必须为 0 或 8–536870912（512 MiB），负数、1–7 与超上限会报错（库按窗口/8 计算更新阈值，过小会变成 0；上限防止 `2*conn-window + 4 MiB` 在 32 位接收路径溢出）。 |
| `stream-send-buffer` | 0（库默认 8 MB） | 每条流在发送前可持有的写入字节数。 |
| `reorder` | true | 乱序重排；`reorder-depth`（库默认 256）、`reorder-hold`（毫秒，库默认 40）。 |
| `paths` | 1 | 多路径；>1 只支持 UDP，会为每条 path 建一个 socket。 |
| `fec` | false | Reed-Solomon FEC。`fec-gen` 16、`fec-min` 0（库默认：一条修复，路径长期无损后不发，即 calm；设 1 保持旧行为）、`fec-max` 0（库默认）、`fec-target` 0（库默认 1e-3）、`fec-harq` true。 |
| `cc` / `cc-compete` | false | 拥塞控制及其竞争模式（`cc-compete` 需要同时开 `cc`）。 |
| `tail-repair` | true | 尾部丢包修复（`tail-repair: false` 对应库的 NoTailRepair）。 |
| `streams-tcp` / `streams-udp` | true / false | 能否用协议内 stream / datagram；需要服务端支持。 |
| `udp` | true | 是否接受 UDP 流量。 |
| `ip` / `ipv6` | `10.9.0.2/24` / 空 | 本地 IP 栈地址（不带掩码时分别按 /32、/128）。 |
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
`max-wire` 按链的余量由 `CarriedSizes` 收窄（默认 1452 → 1378）。第一跳仍由出站按 `failover` 检测并走恢复流程，
保活使用与普通会话相同的标称主动探测间隔；末端会话继承节点的 `failover` 窗口和 `keepalive`：
有应用流量且 `failover` 内没有末端回包时，出站按同一标称探测间隔替 carried 会话发送保活，避免健康单向流量在短
`failover` 下误重握手；空闲时末端 carried 会话仍按 `failover` 与 `keepalive` 中较大者等待保活应答，失联或末端重启时
在 carried 会话内自行重握手，第一跳连接和已学端口保持不变。
构造时会校验收窄后的包长；streams 开启时还要求收窄后的 `max-wire` 至少 291（流载荷 256 字节，对应第一跳
`max-wire` 至少 365），否则报错；`streams-tcp: false` 且 `streams-udp: false` 可关闭 streams 只走 L3，此时仍须满足库的最小包长。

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
`stream-window`/`conn-window` 会按 YAML 相同规则校验（0 或 8–536870912），非整数、负数、1–7 或超上限会跳过整条链接。`hop` 和
`max-rate` 不在分享链接中，需要在 YAML 里配置。
查询串按严格规则解析：非法百分号转义或未转义的分号等会让整个链接被跳过，而不是静默丢掉该参数；显式空值
（如 `?stream-window=`、`?conn-window=%20`、`?fec=`，以及重复参数中的任意一个空值或纯空白值，如
`?dns=1.1.1.1&dns=`）也会跳过整条链接，不会静默回退到默认值；`dns` 逗号分隔出的空段（如
`dns=1.1.1.1,,8.8.8.8`）同样跳过整条链接；`dns` 的重复非空值全部保留，`via` 只拒绝真正
空串，纯空白仍是密码。

## 限制

- streams 需要服务端允许（如 tsubasa-tun 的 `-streams` 或 yamabiko 的 streams 开关）且两端都是 rc.3 或 300.04 及以上；否则 TCP 走 L3，
  UDP 走 packets。rc.3 连 rc.2–rc.2.5 服务端时数据报仍互通，但不会建 stream，TCP 走 packets（日志会提示对端版本）。
- `faketcp` 服务端仅 Linux，客户端 Linux 需要 root；`faketcp` / `faketcp-auto` 不能配 `dialer-proxy`、`interface-name`、`routing-mark`。
  库的 fake-TCP 直接开裸套接字，不经过 mihomo 的 socket control；检测到 TUN/接口路由生效时会拒绝启动，
  否则可能绕过物理网卡形成自环。TUN 场景请用 `udp` 或 `tcp`。
- Windows 上 `faketcp` 需要管理员权限，且 `WinDivert.dll`、`WinDivert64.sys` 放在可执行文件同目录。
- QUIC look 需要路径能承载 1250 字节的数据报；它只模仿连接开局的握手，不模仿浏览器后续行为。
- 版本要求：服务端保活应答需服务端 rc.3 及以上；空闲会话重建（首跳由出站完成，via 末端由 300.04 协议库在 carried 会话内完成）需客户端 300.04 及以上且服务端支持保活应答；300.04 客户端在 via 有流量时按标称主动探测间隔探测 carried 会话，空闲判定仍使用 `failover`/`keepalive` 中较大者。rc.2.x 服务端开启 streams 时会公告旧 caps，客户端可识别其不应答保活，空闲时不会据此重建会话；未开启 streams 的 rc.2.x 服务端与 rc.3+/300.04 的未开 streams 服务端都只公告 CapPQ，无法仅凭握手区分，rc.2.x 多路径的 PathProbes 也是 EventKeepalive，可能被当作保活应答，但服务端存活时这些探测持续刷新回包、失联后仍会触发重建，属兼容边界。同一内网地址多会话修复需服务端 300.04。streams 分条传输、`hop` 无损切换、多端口择优需两端 rc.3 或 300.04 及以上；300.04/300.05/300.07 与 rc.3 同属 generation 300，和 rc.2.x 的数据报互通。
- 构建需 Go 1.27.3 及以上：本地 tsubasa 库声明 `go 1.27.3`，补丁相应把 `mihomo/upstream/go.mod` 的 `go` 指令从 1.20 升到 1.27.3，并修正了 Go 1.27 `vet` 报出的非恒定格式串调用。
- 协议库使用 PolyForm-Noncommercial-1.0.0 许可；商用需要单独授权。分发时须保留 `mihomo/tsubasa/LICENSE` 与
  `mihomo/tsubasa/NOTICE` 中的 Required Notice。

## 代码位置

| 位置 | 内容 |
|---|---|
| `mihomo/tsubasa` | 本地 tsubasa 库 fork：`internal/obfs` 增加 QUIC/DTLS 前缀，`relay` 校验并映射前缀模式 |
| `mihomo/upstream/adapter/outbound/tsubasa.go` | 出站实现：选项、传输选择、IP 栈、packet gate、streams/datagram、后台恢复与 via 客户端 |
| `mihomo/upstream/adapter/outbound/tsubasa_udp_proxy.go` | UDP dialer 代理桥：主 listener 与按服务端公告端口按需绑定的 listener、域名地址刷新 |
| `mihomo/upstream/adapter/outbound/tsubasa_test.go` | 回环隧道、streams/datagram、重连、多端口代理恢复与边界测试 |
| `mihomo/upstream/common/convert/converter.go` | `tsubasa://` 分享链接解析（严格 query 解析、重复参数空值检查） |
| `mihomo/upstream/common/convert/tsubasa.go` | 出站与分享链接共用的 `transport`/`look`（含 `sni`、`obfs` 互斥）/`via`/stream 窗口校验 |
| `mihomo/upstream/adapter/tsubasa_test.go` | `ParseProxy` 窗口边界（0 或 8–上限）的回归测试 |
| `mihomo/patches/0002-tsubasa-outbound.patch` | 对上游 mihomo 的补丁 |
