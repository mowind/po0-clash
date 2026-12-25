# yamabiko-slugger 核心引擎调研（03）

> 调研对象：`/home/mowind/repos/yamabiko-slugger`（HEAD `820f6f4`，2026-12-24，545 个文件）。范围：`packages/TsubasaCore`（Swift，38 文件 25,110 行）、`android/tsubasa-core`（Kotlin，36 文件 21,650 行）、`windows/crates/tsubasa-core`（Rust，36 文件 31,194 行），以及 `third_party/tsubasa` 的文档与 `tools/interopserver`。以下 file:line 均相对该仓库。
> 许可：PolyForm Noncommercial 1.0.0（`CONTRIBUTING.md:10-22`），只借工程做法，不抄代码。
> 优先级：强＝可直接落到 po0-clash 的共享 Rust 内核或三端承接层；中＝有明确落点、需少量改造；弱＝参考。

## 基线（差异速查）

- 三端是各自独立的手写实现，不是一套代码编译三次：`README.md:14` 称 derivative ports of AFK-in-RL/tsubasa。共用的是 `third_party/tsubasa/PROTOCOL.md` 的规范、黄金向量和一份 Go interopserver。
- 目录几乎镜像：Swift 10 个模块（Crypto/FEC/FakeTCP/Link/Mimic/Obfs/Routing/Stream/Transport/Wire），Kotlin 9 个（同名小写，无 faketcp），Rust 11 个（多 faketcp/、node/）。Swift 另有 C99 target `Sources/CTsubasaGF`（`Package.swift:17-36` 的四个 target 全是本地 target，零 SPM 外部依赖）。
- 差异是明说的：`README.md:39-42` 平台矩阵按平台写能力（iOS Swift+C99、macOS Swift、Android pure Kotlin/JVM zero NDK/CGO、Windows pure Rust）；Rust 的 `node/mod.rs:70-214` 有 NodeConfig 等应用配置/评分模型，Swift 的 `TsubasaEngine.swift:7-12` 有 FakeTCPWireBackend，Kotlin 没有 faketcp。不要把它当“三端完全同构”。
- 测试面：Swift `TsubasaVerify` 4 段加 XCTest 24 个；Kotlin 4 个测试文件共 58 个 `@Test`；Rust `src` 39 个 `#[test]` 加 `tests/verify_interop.rs` 的 5 个集成 test。`CHANGELOG.md:16-20` 说 3.2.0 三端核心零新依赖。

## 可借鉴点

1. **Wire Protocol v2 有独立可裁决的规范文本，代码用章节号回指，文档与代码不一致按 bug 处理**
   - 做法：`third_party/tsubasa/PROTOCOL.md` 只写“两端必须发什么”，自述 enough to write another implementation，并按层组织（`5.5 错误纠正` :362、`5.10 地址 TLV` :474、`6 PQ` :486、`8 QUIC look` :569、`10` :734）；`docs/how-it-works.md` 另写机制选择与实测，不混进规范。代码注释直接引 `PROTOCOL.md §5.10`（`windows/crates/tsubasa-core/src/link/mod.rs:2209`）。
   - 证据：`third_party/tsubasa/PROTOCOL.md:1-12`、`third_party/tsubasa/docs/how-it-works.md:1-17`、`third_party/tsubasa/PROTOCOL.md:362,474,486,569,734`、`windows/crates/tsubasa-core/src/link/mod.rs:2209`。
   - 对 po0-clash 的适用性/落点：`docs/features/tsubasa.md:3-7` 只有上游出站说明，没有 wire 规范。把一条规范放在 `docs/development/` 并让 `crates/core` 的模块注释回指（可先链到 third_party 的 PROTOCOL.md），选择理由与兼容性说明另放。
   - 优先级：中

2. **三端照同一张模块地图排目录，文件与类型用同一术语，换语言只换大小写**
   - 做法：10 个层名三端同名（Swift 用 PascalCase 目录、Kotlin/Rust 小写，语义不变）；同名文件如 `FEC/FECCodec.swift`、`fec/FECCodec.kt`、`fec/mod.rs`；跨端注释写 1:1 parity（`SplitRules.kt:39`、`routing/mod.rs:90`）和 bit-for-bit 的 Go 源位置（`FECCodec.swift:7`、`FECCodec.kt:57`、`fec/mod.rs:12`）。`CONTRIBUTING.md:85` 把“改共享路由/URI 解析/DNS/Wire v2 必须同时改 Swift、Kotlin、Rust（或明确挂 follow-up）”写成规则。
   - 证据：`README.md:117-125`；`packages/TsubasaCore/Sources/TsubasaCore/FEC/FECCodec.swift:7`、`android/tsubasa-core/src/main/kotlin/com/theslugger/tsubasa/fec/FECCodec.kt:57`、`windows/crates/tsubasa-core/src/fec/mod.rs:12`；`android/tsubasa-core/src/main/kotlin/com/theslugger/tsubasa/routing/SplitRules.kt:39`、`windows/crates/tsubasa-core/src/routing/mod.rs:90`；`CONTRIBUTING.md:85`。
   - 对 po0-clash 的适用性/落点：`crates/core/src` 按 `crypto/fec/stream/transport/wire` 分层命名，文档里放一张“三端→Rust 对应”表；任何跨端行为改动用同一条 parity 规则。三端当前只是壳，核心路径统一走 `crates/core`，不要另开第二套名字。
   - 优先级：中

3. **Golden vectors 是跨语言的唯一裁判：从 Go 生成、三端原样入库，测试名点名比较基准**
   - 做法：三端每种算法都跑 Go 生成或 Go 1.27.4 FIPS 140-3 CAST 的向量：X25519 RFC7748、`Argon2id`、HKDF/Obfs/FEC、Keccak/SHA3/SHAKE、ML-KEM-768、RFC 9001 Appendix A。测试名直接写 MatchGoAndSwift / MatchGo1274Fips1403CastVector；`TsubasaVerify` 第一段全部是 golden vectors + NEON（:53、:509-548）。
   - 证据：`packages/TsubasaCore/Tests/TsubasaCoreTests/TsubasaCoreTests.swift:7,757,872`；`android/tsubasa-core/src/test/kotlin/com/theslugger/tsubasa/TsubasaCoreTest.kt:36,53,65`；`TsubasaV320Test.kt:70,119,334,407`；`windows/crates/tsubasa-core/tests/verify_interop.rs:35-36`；`packages/TsubasaCore/Tests/TsubasaVerify/main.swift:53,509-548`；`CHANGELOG.md:20`。
   - 对 po0-clash 的适用性/落点：`crates/core/src/tests.rs` 现有 66 个 `#[test]` 全是本地单测，无跨语言 oracle。新增 `crates/core/tests/tsubasa_golden.rs` + 版本化 JSON 向量表，向量从 mihomo 的 Go tsubasa 出站导出；同时让 Go 侧跑同一表，谁改坏立刻报。
   - 优先级：强

4. **一份 Go `interopserver` 同时服务三端 live 互操作：localhost、首行 JSON 报端口、一份开关覆盖多种故障场景**
   - 做法：`third_party/tsubasa/tools/interopserver/main.go:1-26` 自述是 Swift、Kotlin、Rust 三端 live interop 共用的 localhost-only 测试伺服器。参数 `-password`、`-sni interop.test.local`、`-drop-every 7`、`-bidir`（:427-431）；启动后 stdout 第一行 JSON 给出 udp_port、lossy_port、lossy14_bidir_port、lossy30_port、no_stream_port、v1_reject_port、tls_port、no_pq_port、look_quic_port、look_quic_lossy_port、look_quic_v1_reject_port、look_tls_port、protocol_version、min_protocol_version（:592-609）。三端测试都 spawn `go run ./tools/interopserver`，读首行 JSON，再跑全覆盖：Swift `TsubasaVerify/main.swift:1072-1115`（:1091 go run）、Kotlin `TsubasaV320Test.kt:617`（:626 ProcessBuilder）、Rust `verify_interop.rs:728-770`（:744 Command::new("go")）。找不到对端就 [SKIP] return。
   - 证据：`third_party/tsubasa/tools/interopserver/main.go:1-26,427-431,592-609`；`packages/TsubasaCore/Tests/TsubasaVerify/main.swift:1072-1115`；`android/tsubasa-core/src/test/kotlin/com/theslugger/tsubasa/TsubasaV320Test.kt:617-680`；`windows/crates/tsubasa-core/tests/verify_interop.rs:728-770`。
   - 对 po0-clash 的适用性/落点：po0-clash 已有 `MIHOMO_BIN` 集成门（`docs/development/native-rewrite.md:86-88`），且 `docs/features/tsubasa.md:3-7` 说 mihomo/tsubasa 的 Go 出站就在共享内核里，可直接当 oracle。照这个形状做 `crates/core/tests/tsubasa_live_interop.rs`：helper 起 Go 对端、解析 JSON 端口、缺依赖 skip；先覆盖 echo/loss/no_pq 三种即可。
   - 优先级：强

5. **把验收编成固定次序的 `TsubasaVerify` 四级梯子：向量→流状态机→live→吞吐/数据面**
   - 做法：一个 Swift 可执行文件，`main.swift:2224-2236` 依次调用四个顶层函数：`runGoldenVectorsAndNEON`（:53）、`runSwiftStripeStreamsAndZeroHzChecks`（:691）、`runLiveGoInterop`（:1072）、`runHighThroughputAndDataplaneChecks`（:1999）。Rust 的 `verify_interop.rs` 有同名的五段（:35、:305、:363、:729、:1923），Kotlin 的四个测试文件也是同层铺开（58 个 @Test），Swift 另留 24 个 XCTest。每层的命名就是验收清单。
   - 证据：`packages/TsubasaCore/Tests/TsubasaVerify/main.swift:53,691,1072,1999,2224-2236`；`windows/crates/tsubasa-core/tests/verify_interop.rs:35,305,363,729,1923`；`packages/TsubasaCore/Tests/TsubasaCoreTests/TsubasaCoreTests.swift:7`（24 个 `func test`）。
   - 对 po0-clash 的适用性/落点：`crates/core/examples/control_plane_bench.rs:1-2` 已有 bench 入口。可加一个 `crates/core/examples/tsubasa_verify.rs` 依次跑上述四层并打出 PASS/metrics；比散落的集成测试更容易看到缺哪层。`crates/core/src/tests.rs:8-20` 已有 temp_dir/unused_port helper 可复用。
   - 优先级：中

6. **核心密码算法选纯语言实现 + 极小的 C 辅助，以零新增外部依赖和明确的内存约束为设计条件**
   - 做法：3.2.0 的 ML-KEM-768/Keccak 三个语言各自手写：Swift 的 `CTsubasaGF` 是 C99 constant-time FIPS 203 + `memset_s` 清零；Kotlin 是 pure JVM、无 NDK/CGO、无新 Gradle 依赖；Rust 是 pure Rust、`heap-boxed`（Windows 1 MiB 栈安全）、Drop 时 volatile-zeroize、无新 Cargo crate；都用 Go 1.27.4 FIPS 140-3 CAST 向量验证。注释逐条写明为什么：`mlkem768.c:1-3` “Clean-room constant-time FIPS 203 (final)”、`keccak.c:7-19`、`mlkem768.rs:3-10,374`、`MLKEM768.kt:9-17`、`X25519.kt:8`。
   - 证据：`CHANGELOG.md:16-20`；`packages/TsubasaCore/Package.swift:17-36`（只有本地 target）；`android/tsubasa-core/build.gradle.kts:15-19`（只有 serialization、junit）；`windows/crates/tsubasa-core/Cargo.toml:9-29`；`packages/TsubasaCore/Sources/CTsubasaGF/mlkem768.c:1-3`、`keccak.c:7-19`；`windows/crates/tsubasa-core/src/crypto/mlkem768.rs:3-10,374`。
   - 对 po0-clash 的适用性/落点：`crates/core` 若承接 tsubasa 的 wire codec，坚持 small pure-Rust primitives、无 FFI 的路线；新 crate 每个都写用途。纯靠 mihomo Go 出站时不要把 crypto 再搬一份。
   - 优先级：中

7. **FEC 把 GF(256) 数学、编码器状态与 SIMD kernel 分三层：运行时探测 kernel，先有 scalar 回退**
   - 做法：`FECCodec.swift:7-16` 的注释把设计写死：GF256 随机线性 FEC、iOS 50 MiB Jetsam ceiling、200+ Mbps 目标、NEON `vqtbl1q_u8` 16-byte nibble lookup、missing-only m×m echelon Gauss-Jordan、FECBlock、maxBytes cap。Swift 把 GF 数学单独放 `GF256.swift:6`；Kotlin 用 64 KiB flat `mulTable`（`GF256.kt:7`）；Rust `fec/mod.rs:70-83` 的 `gf_kernel_name` 运行时选 avx2/ssse3/neon/table，:144+ 是 avx2、:380+ simd_neon、:441 `vqtbl1q_u8`。
   - 证据：`packages/TsubasaCore/Sources/TsubasaCore/FEC/FECCodec.swift:7-16`、`GF256.swift:6`；`windows/crates/tsubasa-core/src/fec/mod.rs:12,70-83,144,380,441`；`android/tsubasa-core/src/main/kotlin/com/theslugger/tsubasa/fec/GF256.kt:7`。
   - 对 po0-clash 的适用性/落点：`crates/core` 的 hotspot 若加到 FEC/加解密，照这个三层切（纯数学、状态机、kernel）并保留 scalar fallback 与同值断言，别让 SIMD 成为唯一正确实现。
   - 优先级：中

8. **FEC 压力测试同时卡吞吐、重建率与峰值内存，内存上限带 64 KiB 缓冲，时间阈值写死**
   - 做法：`TsubasaVerify/main.swift:1999-2050` 与 `verify_interop.rs:305-360` 用同一组参数：25,000 包 × 1,200 B、10% 丢包、`maxDecBytes = 4 MiB`、encoder retention `256/2 MiB/800 ms`、decoder `256/400 ms/4 MiB`，每 `pending >= 16` 就 `seal(repairs: 3)`。断言 `delivered == total`、`reconstructed == total/10`、`peakHeldBytes <= maxDecBytes + 65536`；Rust 另 `elapsed < 3.0s`，并打印 Mbps（Swift :2049-2052）。
   - 证据：`packages/TsubasaCore/Tests/TsubasaVerify/main.swift:1999-2050`；`windows/crates/tsubasa-core/tests/verify_interop.rs:305-360`；`FECCodec.swift:7-16` 的 50 MiB 注释。
   - 对 po0-clash 的适用性/落点：照抄这个「数值预算式」测试模板到 `crates/core/tests` 或 `control_plane_bench`，阈值参考 iOS Jetsam/Android 低内存；先有上限再谈优化，别只报快。
   - 优先级：强

9. **StreamConn 不拥有 socket：`StreamConfig` 用闭包注入 send/sendBatch/path/reporting，整个流层可在内存里测**
   - 做法：`StreamConn.swift:65-130` 的 `StreamConfig` 把 `send: @Sendable (Data, Bool) -> Bool`、可选 `sendBatch`、`overhead`、`path: () -> PathEstimator`、`reporting`、`maxPacket`、`resume: CCResume?`、`streamWindow`/`connWindow` 都作为回调，默认 `protocolInitialStreamWindow 8<<20`、`protocolInitialConnWindow 32<<20`（:67-68）。Kotlin `StreamConn.kt:52`、Rust `conn.rs:121,127,156` 的 `SendPacketFn` 同构；因此 BBR/stripe/tally 测试不用真网络。
   - 证据：`packages/TsubasaCore/Sources/TsubasaCore/Stream/StreamConn.swift:65-130`；`android/tsubasa-core/src/main/kotlin/com/theslugger/tsubasa/stream/StreamConn.kt:52`；`windows/crates/tsubasa-core/src/stream/conn.rs:121,127,156`。
   - 对 po0-clash 的适用性/落点：`crates/core` 的传输层同样用回调 trait（send/send_batch/clock）而不是绑定 `tokio::net`；单测用内存队列 + 假时钟，生产再接 TUN。`crates/core/src/tests.rs:8-20` 的 unused_port 说明现有测试还在真端口，可逐步换。
   - 优先级：强

10. **错误类型按层一一对应，三端 message 文案逐字一致（Swift LocalizedError / Kotlin sealed exception / Rust thiserror）**
   - 做法：Swift 每层一个 enum：`TsubasaCryptoError` `TsubasaCrypto.swift:6`、`FrameError` `Frame.swift:19`、`StreamError` `StreamConn.swift:8`、`TsubasaLinkError` `TsubasaLink.swift:5`、`TsubasaEngineError` `TsubasaConfig.swift:452`，另有 MimicError/MLKEMError/SizingError/FakeTCPError/ObfsError；Kotlin 是对应 sealed class（`TsubasaCryptoException` `TsubasaCrypto.kt:15`、`StreamException` `StreamConn.kt:19` 等）；Rust 用 `thiserror`（`crypto/mod.rs:67`、`wire/mod.rs:95`、`stream/conn.rs:25`、`transport/config.rs:392` 等）。`"stream: connection closed"` 等 `errorDescription`/`#[error(...)]` 三端逐字同文（`StreamConn.swift:8-27`、`StreamConn.kt:19-27`、`conn.rs:25-37`）。
   - 证据：上述行；`TsubasaCrypto.swift:6`、`Frame.swift:19`、`StreamConn.swift:8-27`、`StreamConn.kt:19-27`、`conn.rs:25-37`。
   - 对 po0-clash 的适用性/落点：`crates/core` 建一个按层分组的 error enum + 稳定 code；FFI 只用 code，不把显示文案当契约；跨端文案若要对齐，写一张 message 表并由测试锁住。
   - 优先级：中

11. **平台差异不靠 fork：`#if os(iOS)` 只改缓冲/并发默认参数，特权能力用 protocol 由宿主注入**
   - 做法：Swift 有 11 处 `#if os(iOS)`，全是调参不是换算法：`StreamConn.swift:139-146` sendBuffer 1 MiB vs 8 MiB、keepalive 25 vs 20；`TCPTLSStream.swift:22-26` maxInFlight 1 vs 4 MiB；`UDPMultiPath.swift:79-85` bufLadder；`TsubasaEngine.swift:7-12` 的 `FakeTCPWireBackend: AnyObject, Sendable` 和 `:15-29` 的 `FakeTCPDialer` 闭包让 macOS root daemon（XNU SOCK_RAW + /dev/bpf* + pfctl）注入，非 root/macOS 与沙盒 iOS 自动退回 TCP/TLS（`:38-39`）；另有 `WireShaper` protocol（`Mimic/WireShaper.swift:8`）。
   - 证据：`StreamConn.swift:139-146`、`TCPTLSStream.swift:22-26`、`UDPMultiPath.swift:79-85`、`TsubasaEngine.swift:7-12,15-29,38-39`、`Mimic/WireShaper.swift:8`。
   - 对 po0-clash 的适用性/落点：`crates/core` 不要散落 `cfg(target_os = ...)`；把平台能力做成 trait（raw socket、TUN、DNS），默认实现回退，三端壳用 UniFFI 注入；默认参数集中常量，便于审阅。
   - 优先级：强

12. **把系统生命周期做成一等 API：`handleNetworkPathChange()`、`handleSleep()`、`handleWake()`**
   - 做法：`TsubasaEngine.swift:40` 的特性清单明确写出 Apple NE lifecycle hooks；方法在 `:678`、`:697`、`:718`。配套常量集中在 `:47-62`（streamConnMaxIdleSeconds 110、keepaliveJitterSpread .30、idleQuietSeconds 5.5、udpRecoveryIntervalSeconds 120、udpRecoveryActiveWindowSeconds 30）。即平台系统事件走公开方法，不让引擎轮询时间碰运气。
   - 证据：`packages/TsubasaCore/Sources/TsubasaCore/Transport/TsubasaEngine.swift:40,47-62,678,697,718`。
   - 对 po0-clash 的适用性/落点：`crates/core` 暴露 `on_network_change/on_sleep/on_wake`（经 FFI 到 Swift 的 NWPathMonitor、Android 的 VpnService/ConnectivityManager、Windows 的 power events）；macOS 睡眠恢复最容易丢会话，这个 API 直接可用。
   - 优先级：中

13. **空闲耗电是明文不变量：0 Hz 自适应定时器有完整断言，不只看状态还要看 timerTurns == 0**
   - 做法：`TsubasaVerify` 的 `runSwiftStripeStreamsAndZeroHzChecks`（`main.swift:691`）标题就是 30% bidir loss、unified PathEstimator、8s 0 Hz idle；`:890,910-911` 断言无流时 `maxPacket() == 0` 且 `isTimerDisarmed` 且 `timerTurns == 0`，`:1581-1605` 全栈静默 7 秒后仍 0 Hz。Kotlin 有同名 8 秒窗口测试 `TsubasaCoreTest.kt:1230`；`CHANGELOG.md:146` 把它列成特点。
   - 证据：`TsubasaVerify/main.swift:691,890,910-911,1581-1605`；`TsubasaCoreTest.kt:1230`；`CHANGELOG.md:146`。
   - 对 po0-clash 的适用性/落点：`crates/core` 的定时器要有可计数的 turns/wake counter；后台常驻的 macOS/Android 服务上电量是验收项，照此写一条“静默 8 秒 0 turn”的回归测试。
   - 优先级：中

14. **每端 `engineVersion` 带语言后缀的版本串，互操作日志和测试可断言**
   - 做法：Swift `"3.2.0-swift"`（`TsubasaEngine.swift:43`）、Kotlin `"3.2.0-kotlin"`（`TsubasaEngine.kt:59`）、Rust `"3.2.0-rust"`（`engine.rs:260`），并有 `engineVersionIs320Kotlin` 等测试（`TsubasaCoreTest.kt:1662`）和 Rust 的 assertion（`verify_interop.rs:37-39`）。协议版本另有 `protocol_version/min_protocol_version == 2`。
   - 证据：`TsubasaEngine.swift:43`、`TsubasaEngine.kt:59`、`windows/crates/tsubasa-core/src/transport/engine.rs:260`、`TsubasaCoreTest.kt:1662`、`verify_interop.rs:37-39`。
   - 对 po0-clash 的适用性/落点：`crates/core` 的 `EngineInfo` 同时报 `version`+`build`+`protocol_min/max`；启动日志和 `engineVersion` 诊断容易定位“哪个版本在说话”。低成本。
   - 优先级：弱

15. **威胁模型不只列威胁：每条给机制、状态和对应测试，末尾列“安全相关代码的测试覆盖”**
   - 做法：`THREAT-MODEL.md` 开篇写清 defended 与 ✗ not defended 的诚实缺口（`:1-10`），主体表逐条给 mechanism+✓+test；`:152-160` 列 `crypto`（handshake replay/stale/auth rejection、FuzzAccept）、`relay` `TestServerSilentToProbes`、`internal/mimic` RFC 9001 向量和 `fuzz harness over every parser`、`internal/obfs,frame,approute,nat,streamconn,subscribe` fuzz harness。
   - 证据：`third_party/tsubasa/THREAT-MODEL.md:1-10,152-160`。
   - 对 po0-clash 的适用性/落点：给 `crates/core` 的 tsubasa 相关 threat 写同样格式，安全测试能逐条“回链”；`docs/features/tsubasa.md` 可补链接。先补 parser fuzz 的入口。
   - 优先级：中

16. **how-it-works 把“选择、选项、实测”写在一起：数字来源分 50–100 ms 和 >200 ms 两条真实链路，外加 netem**
   - 做法：`how-it-works.md:1-17` 自述是 README 长版，每机制——选项、怎么选、测到什么；数字来自两条真实国际链路（round trip 50–100 ms / >200 ms）和 Linux network namespace 的 netem，并逐条说是哪个。目录从 `Packet sizes a path drops`(:31)、`Error correction`(:111)、`Streams`(:860) 排到 `Code layout`(:1261)、`Limitations`(:1294)。
   - 证据：`third_party/tsubasa/docs/how-it-works.md:1-17,31,111,860,1261,1294`。
   - 对 po0-clash 的适用性/落点：`docs/development/native-rewrite.md` 的「选型」段可拆一篇同型文档：每项决定写 来源/规模/测量方式。无测量就标未验证，不写断言。
   - 优先级：中

## 不要照搬的

- 不要抄任何代码：许可 PolyForm Noncommercial 1.0.0（`CONTRIBUTING.md:10-22`），只借结构、命名和测试设计。要引用原文时只写文件名和短描述。
- 不要照搬“三份手写实现”的成本。yamabiko-slugger 是三个独立客户端共享不了代码才这么做；po0-clash 有共享 `crates/core`，应把规范/向量/测试做成一套 repo 级契约，而不是复制两份算法。
- 不要照搬把 Go 源行号写进注释（`FECCodec.kt:57` 的 "fec.go:873 (rc.3)"）：上游一改就腐；po0-clash 用 `PROTOCOL.md` 的章节号 + golden 向量当锚更稳。
- 不要照搬 `routing/mod.rs:90` 的 61 个域名白名单“100% parity”这种手工复制：需要时用生成脚本或测试对比，让它能机器校验。
- 它的 Swift `#if os(iOS)` 分支说明同一套源码跨 Apple 平台可调参——这是它没有共享核心的不得已；po0-clash 的平台差异应落在 `crates/core` 的 trait，不要在三端壳里重复。

## Top 5

1. **#4 单一 Go interopserver** — 一个 localhost 程序用 JSON 报端口，同时驱动 Swift/Kotlin/Rust 三端 live 对拍；po0-clash 可拿手头 mihomo 的 Go tsubasa 出站当同一个 oracle。
2. **#3 跨语言 golden vectors** — 把“wire 语义”变成可提交、可重跑的断言，比口头“和 Go 一致”可靠。
3. **#9 StreamConfig 闭包注入** — 流层不拥有 socket，内存里就能测 BBR/stripe/零丢包，是 `crates/core` 最值钱的架构接口。
4. **#8 FEC 性能与内存上限断言** — 同时卡吞吐、重建率、峰值内存和超时，避免“优化把内存吃爆”。
5. **#11 平台差异只改参数 + protocol 注入** — `#if os(iOS)` 调参 + `FakeTCPWireBackend` 宿主注入，给三端壳一条清晰边界。