# contributing

heatsync-chat is twitch, kick and youtube chat in one native window, with heatsync emotes. pure rust, drawn on the cpu, small on purpose.

## build and test

needs what the readme's [build it](README.md#build-it) lists: a current stable rust, and on linux `pkg-config` and fontconfig's headers.

```sh
cargo build --release
cargo test --release
cargo fmt
cargo clippy --release --all-targets -- -D warnings
```

`scripts/notify-roundtrip.sh` proves the popup click round trip against a fake notification daemon (linux; needs python-gobject): run it if you touch `src/util/notify*.rs`.

`./target/release/heatsync-chat --bench` draws without a window and prints frame times and memory, and exits 1 if one is over its budget (the numbers, and how they were measured, are at the top of `src/bench.rs`): run it if you touch drawing. it takes about a second. it is not in the test run on purpose: timings on a loaded box are noise.

one test compares the brand tokens with the heatsync site checkout and fails if it can't find one. without the site, run tests with `HSC_PARITY_SKIP_OK=1` (the vendored-copy test still runs).

`git config core.hooksPath .githooks` turns on the checks. every commit: secrets scan, fmt, and clippy when rust files changed (a few seconds to a minute). every push: the full test run, once, and the advisory check when `Cargo.lock` changed. the secrets scan needs `gitleaks`, and the commit is blocked without it.

## house rules

- rustfmt is set in `rustfmt.toml`: just run `cargo fmt`
- colours live in `src/ui/theme.rs` and nowhere else: ansi 0-7 plus a few brand tokens. don't add more
- the biggest source files have a line ceiling in `tests/loc-ceilings.txt`. raise one only with a reason, in the same commit
- a word only draws as someone's heatsync emote if that sender owns it. search and catalog results never feed the chat render path

## commits and pull requests

- conventional commits, lowercase, small and atomic: `fix(pick): esc lets a picked line go`
- one change per pull request. a behaviour change comes with a test
- run the four commands above before you open it

## releases

`CHANGELOG.md` has one section per tag, newest first. a release needs its `## <version> · <date>` section landed first: `packaging/release.sh` refuses without it. it also refuses a lock that holds a crate with a known vulnerability (`sh scripts/audit.sh`).

the slow checks run in `.github/workflows/nightly.yml`, once a night and on demand: the full test on windows, and the advisory check. a push to main runs ubuntu fmt, clippy and test, plus the secrets scan. `packaging/release.sh` refuses to release unless main's CI is green on the release commit and a nightly run on that exact commit is green. start one with `gh workflow run nightly.yml --ref main -f sha=<the full sha>`; the refusal prints that line for you. when a night goes red, its summary names the commits in range, then says whether it was flaky, the world moving, or a real commit (it bisects to find it).

## license

MIT. by contributing you agree your work is released under the repo's [LICENSE](LICENSE).

## security

found a vulnerability? don't open a public issue. see [SECURITY.md](SECURITY.md).
