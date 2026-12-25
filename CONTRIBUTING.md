# Contributing

Read [AGENTS.md](AGENTS.md), [.agents/rules.md](.agents/rules.md), and [.agents/commands.md](.agents/commands.md) first. This
file covers contribution licensing and the review gates; the rest of the repository guidance still applies.

## Licence and upstream attribution

Contributions to this repository are accepted under the GNU General Public License v3.0 (`LICENSE`). By opening a pull
request you agree that your contribution is distributed under that licence. This does not change the licence of any
third-party component; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and the notices under `mihomo/tsubasa/`.
Questions about whether the repository's GPL-3.0 terms and tsubasa's PolyForm Noncommercial terms can be satisfied
together require separate legal advice; do not state a conclusion in a change.

Keep upstream attribution intact: FlClash and other upstreams remain credited in `README.md` and source headers. Do not
copy code, assets, or licence text from a third-party project that prohibits commercial use. Study its design and tests,
then write original code with an independent history.

## Development workflow

1. Open an issue for a bug or proposed change first, unless the maintainer asked for the change directly. Do not use a
   public issue for a security report; see [SECURITY.md](SECURITY.md).
2. Branch from `main` as `feat/<short-name>` or `fix/<short-name>`.
3. Keep the change scoped to its purpose and preserve unrelated user changes. Do not edit generated files by hand.
4. Run the checks for the area you touched. Write down the exact command and its real result; if a check was not run,
   say "未验证" instead of implying it passed.
5. Open a pull request with the summary, affected areas, and verification. A maintainer merges after review.

## Local verification

At minimum, read the commands in [.agents/commands.md](.agents/commands.md) for the area you changed. Common gates:

- Repository hygiene and licence files: `bash tool/check_repo_hygiene.sh` (self-test: `bash tool/check_repo_hygiene_test.sh`).
- Flutter changes: `flutter pub get`, `flutter analyze --no-fatal-infos`, `flutter test --reporter expanded`.
- Shared Rust core: `cargo test -p po0-core`; tests that need mihomo use `MIHOMO_BIN=<mihomo> cargo test -p po0-core -- --ignored engine`.
- Windows UI: `cd apps/windows && npm test && npm run build`; native macOS/Windows/Android commands are in
  `docs/development/native-macos.md`, `docs/development/native-windows.md`, and `docs/development/build.md`.
- Workflow edits: validate with `actionlint` where it is installed. Workflow-level checks still run in CI.

Add automated coverage for every behaviour change; a bug fix needs a regression test. Keep comments only where the code
cannot explain itself (see `.agents/rules.md`).

## Pull request checklist

- [ ] The problem, change, and any follow-up are stated, with affected areas checked.
- [ ] Tests were added or updated and the exact commands and results are listed; anything not run is marked "未验证".
- [ ] `git diff --check` is clean and no generated file was edited by hand.
- [ ] No secrets, tokens, subscription links, or personal data are included.
- [ ] Licence changes, new notices, and third-party attribution were reviewed with `tool/check_repo_hygiene.sh`.
- [ ] Commits use Conventional Commits and contain no `Co-authored-by` trailer.
