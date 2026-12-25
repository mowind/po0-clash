# Third-Party Notices

This is an inventory of third-party components in po0-clash and of the places where their licence texts are kept. It is not a legal opinion and does not replace the full terms.

The repository contains GNU GPL v3.0 terms in [LICENSE](LICENSE) and PolyForm Noncommercial 1.0.0 terms in [mihomo/tsubasa/LICENSE](mihomo/tsubasa/LICENSE). Whether those terms can be satisfied together for a given distribution requires separate legal review; this file does not conclude that they can.

## tsubasa

- Licence: PolyForm Noncommercial License 1.0.0 — [mihomo/tsubasa/LICENSE](mihomo/tsubasa/LICENSE)
- Required Notice (verbatim): Required Notice: Copyright 2026 AFK-in-RL (https://github.com/AFK-in-RL)
- Notice file: [mihomo/tsubasa/NOTICE](mihomo/tsubasa/NOTICE)
- Upstream: https://github.com/AFK-in-RL/tsubasa

## mihomo upstream

- Licence: GNU GPL v3.0 — [mihomo/upstream/LICENSE](mihomo/upstream/LICENSE)

## Rust crates linked into po0-ffi

[crates/core/licenses.tsv](crates/core/licenses.tsv) is the generated inventory of the crate name, version, licence expression and repository URL for every crate linked into po0-ffi. Regenerate and check it with `tool/native_licenses.py` / `tool/native_licenses.py --check`.

It records the licence expression only; full licence texts for those crates must be collected before a distribution. TODO.

## Plugins

- [plugins/tray/LICENSE](plugins/tray/LICENSE) — MIT
- [plugins/wifi_ssid/LICENSE](plugins/wifi_ssid/LICENSE) — MIT
- [plugins/proxy/LICENSE](plugins/proxy/LICENSE) — TODO: placeholder only, licence unknown
- [plugins/rust_api/LICENSE](plugins/rust_api/LICENSE) — TODO: placeholder only, licence unknown

## Other components

- [assets/images/services/LICENSE.md](assets/images/services/LICENSE.md) — Simple Icons 13.0.0, CC0 1.0 Universal
- Flutter/Dart dependency licences from [pubspec.lock](pubspec.lock): TODO
- JavaScript dependency licences from [apps/windows/package-lock.json](apps/windows/package-lock.json): TODO
- Android Gradle dependency licences: TODO

Before release, distribute [LICENSE](LICENSE), [NOTICE](NOTICE), this file, [mihomo/tsubasa/LICENSE](mihomo/tsubasa/LICENSE) and [mihomo/tsubasa/NOTICE](mihomo/tsubasa/NOTICE) with every binary package.
