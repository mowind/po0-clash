# tsubasa 出站

tsubasa 是 tsubasa 协议（wire v1）的 mihomo 出站。内核使用官方 Go 库
`github.com/AFK-in-RL/tsubasa`（当前 v1.0.0-rc.2.5）实现协议，代码在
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

`server`、`port`、`password` 必填。`obfs` 和服务端的 obfs 开关、`fec` 和 `fec-harq` 等都要和
服务端一致；两端都开才生效。没开 obfs 且目标不是环回地址时，内核会打一条告警（wire 特征明显）。

## transport

| 值 | 行为 |
|---|---|
| `udp`（默认） | UDP 承载 relay 协议。服务端开 streams 时，`streams-tcp` 走协议内 stream，`streams-udp` 走协议内 datagram。 |
| `tcp` | 用 `tcp-port`（默认同上 `port`）建立 TCP 流承载。`sni` 非空时启用 TLS，`skip-cert-verify` 跳过校验。 |
| `auto` | 先试 UDP 8 秒，失败后回退 `tcp`。不要和 tsubasa CLI 的 `-transport auto`（UDP 失败回退 fake-TCP）混淆。 |
| `faketcp` | 裸套接字 fake-TCP，需要 Linux + root；不能配 `dialer-proxy`、`interface-name`、`routing-mark`，TUN/接口路由生效时会拒绝启动。 |
| `faketcp-auto` | 库的 UDP→fake-TCP 自动回退；同样不能配 `dialer-proxy`、`interface-name`、`routing-mark`，TUN/接口路由生效时会拒绝启动。 |

只有 UDP 传输的 relay 客户端才有协议内 stream/datagram；`tcp`/`faketcp` 的流最终走本地 IP 栈（L3）。
`streams-tcp` 默认 true，`streams-udp` 默认 false；服务端没有开 streams 时自动退回 L3。streams 默认走
UDP 路径效果最好；多 path 只做冗余不做聚合，建议 `paths: 1`。

`dialer-proxy`（及 API 指定的 dialer）对 `udp`、`tcp`、`auto` 生效：UDP 线通过本机回环 UDP 桥接到代理
dialer 的 UDP 连接，TCP 流直接走代理 dialer。`faketcp`/`faketcp-auto` 会直接报错。

## 常用选项

| 字段 | 默认 | 说明 |
|---|---|---|
| `mtu` | 1380 | 本地 TUN（IP 栈）的 MTU，对应 yamabiko 的 `tun-mtu`。 |
| `max-wire` | 1452 | 线上单包上限，对应 yamabiko / CLI 的 `-mtu`。 |
| `window` | 库默认 | 窗口，`auto`/`none`/`0` 或 `LO-HI`（IPv4 total length 范围）。 |
| `policy` | `auto` | 发送策略：`auto`、`padup`/`pad-up`、`pad`、`split`。 |
| `calibrate` | true | 线路校准。`pmtu` 默认 true，控制路径 MTU 发现。 |
| `keepalive` | 15 秒 | UDP 传输的保活间隔。`handshake-timeout` 默认 15 秒。 |
| `failover` | 库默认 | 出口切换等待秒数。 |
| `reorder` | true | 乱序重排；`reorder-depth`（库默认 256）、`reorder-hold`（毫秒，库默认 40）。 |
| `paths` | 1 | 多路径；>1 只支持 UDP，会为每条 path 建一个 socket。 |
| `fec` | false | Reed-Solomon FEC。`fec-gen` 16、`fec-min` 1、`fec-max` 0（库默认）、`fec-target` 0（库默认 1e-3）、`fec-harq` true。 |
| `cc` / `cc-compete` | false | 拥塞控制及其竞争模式（`cc-compete` 需要同时开 `cc`）。 |
| `tail-repair` | true | 尾部丢包修复（`tail-repair: false` 对应库的 NoTailRepair）。 |
| `streams-tcp` / `streams-udp` | true / false | 能否用协议内 stream / datagram；需要服务端支持。 |
| `udp` | true | 是否接受 UDP 流量。 |
| `ip` / `ipv6` | `10.9.0.2/24` / 空 | 本地 IP 栈地址（不带掩码时分别按 /32、/128）。 |
| `ip-stack.mode` | `auto` | `auto`、`mips` 或 `gvisor`（gvisor 需要 `with_gvisor` build tag）。 |
| `remote-dns-resolve` / `dns` | false / 空 | 用指定 DNS 服务器在隧道内解析。 |
| `report` / `autotune` | 0 | 上报间隔 / 自动调参周期（秒，0 = 关）。 |

`obfs` 可以写 `true` 或字符串 `tls`/`plain`；`obfs-prefix` 取 `none` 或 `tls`。`obfs: tls` 与
`obfs-prefix: tls` 等价，`obfs: plain` 默认 `obfs-prefix: none`；两者冲突会报错。

## 分享链接

`tsubasa://password@host:port?transport=udp&obfs=tls&sni=example.com#name`。密码里的冒号会保留。
支持的参数：`transport`、`tcp-port`、`paths`、`window`、`policy`、`failover`、`sni`、`insecure`；
`obfs`、`obfs-prefix`、`fec`、`fec-gen`、`fec-min`、`fec-max`、`fec-target`、`fec-harq`、`cc`、`cc-compete`、
`tail-repair`、`streams-tcp`、`streams-udp`、`udp`、`mtu`、`max-wire`、`keepalive`、`handshake-timeout`、
`reorder`、`reorder-depth`、`reorder-hold`、`report`、`autotune`、`calibrate`、`pmtu`、`ip`、`ipv6`、
`remote-dns-resolve`、`dns`（可重复或用逗号分隔）。bool 参数接受 `1`/`true`/`0`/`false`，其他值会跳过该链接。

## 限制

- streams 需要服务端允许（如 tsubasa-tun 的 `-streams` 或 yamabiko 的 streams 开关）；否则 TCP 走 L3，
  UDP 走 packets。
- `faketcp` 需要 Linux + root；`faketcp` / `faketcp-auto` 不能配 `dialer-proxy`、`interface-name`、`routing-mark`。
  库的 fake-TCP 直接开裸套接字，不经过 mihomo 的 socket control；检测到 TUN/接口路由生效时会拒绝启动，
  否则可能绕过物理网卡形成自环。TUN 场景请用 `udp` 或 `tcp`。
- 服务端和客户端都升级到 rc.2.5 才能拿到 stream 重连起始速率等修复。
- 协议库使用 PolyForm-Noncommercial-1.0.0 许可；商用需要单独授权。

## 代码位置

| 位置 | 内容 |
|---|---|
| `mihomo/upstream/adapter/outbound/tsubasa.go` | 出站实现：选项、传输选择、IP 栈、packet gate、streams/datagram |
| `mihomo/upstream/adapter/outbound/tsubasa_test.go` | 回环隧道、streams/datagram、重连与边界测试 |
| `mihomo/upstream/common/convert/converter.go` | `tsubasa://` 分享链接解析 |
| `mihomo/patches/0002-tsubasa-outbound.patch` | 对上游 mihomo 的补丁 |
