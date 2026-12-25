# Security Policy

## Reporting a vulnerability

Use [GitHub private vulnerability reporting](https://github.com/yuuuki-creation/po0-clash/security/advisories/new) to report a
security issue. Do not open a public issue, discussion, or pull request with exploit details.

Include the affected version or commit, platform, reproduction steps, and impact. Do not include real subscription URLs,
node passwords, tokens, or private keys; use a redacted reproduction.

Maintainers aim to acknowledge a report within 72 hours and give an initial assessment within 7 days. Please leave time
for a fix before publishing details. Reports are handled privately in the advisory until coordinated disclosure.

## Supported versions

Security fixes target the latest published GitHub Release and the current `main`. Older releases and snapshots are not
supported; please reproduce on the latest release first.

## In scope

- Vulnerabilities in code maintained here: the shared Rust core (`crates/core`), the macOS, Windows, and Android apps
  (`apps/`), service and helper components, and release or update tooling in this repository.
- Signature, update-channel, privilege-boundary, command-injection, and local configuration confidentiality problems.

## Out of scope

- Vulnerabilities in `mihomo/upstream` or another third-party dependency: report them to its upstream maintainer. If the
  issue depends on how po0-clash integrates it, a report here is still welcome.
- Behavior that requires administrator or root access, physical access, or the user explicitly changing a setting or
  running an untrusted binary.
- Known limitations documented in the repository, including the Windows self-signed certificate warning
  (`docs/development/windows-signing.md`) and the macOS unsigned distribution limitation (`docs/install.md`), are not
  vulnerabilities by themselves.
- Style, documentation, or feature requests without a security impact.
