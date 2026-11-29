# Contributing to Grace

Grace is a minimal, vendor-neutral ReAct agent core. Contributions that shrink the core or fix a real bug are welcome. Contributions that add surface area need a concrete use case.

## Build

```bash
cargo build --release
```

If your home or repo partition has quota limits, point the target dir at any writable scratch path:

```bash
CARGO_TARGET_DIR=/path/to/scratch cargo build --release
```

## Test

```bash
cargo test
```

The suite is hermetic; no network or services are required, and the full suite must pass before a PR is considered. `tests/live_endpoint.rs` exercises a real provider and is ignored unless `GRACE_LIVE_BASE_URL`, `GRACE_LIVE_API_KEY`, and `GRACE_LIVE_MODEL` are set.

## Lint

```bash
cargo clippy --all-targets --release -- -D warnings
```

Clippy must be clean with `-D warnings`. No `#[allow]` without a comment explaining why the lint is wrong there; see `src/transport/copilot.rs` for the pattern.

## Code conventions

- `#![forbid(unsafe_code)]` stays in every crate root.
- Use official crates rather than reimplementing standard functionality. Every new dependency needs a justification in the PR description.
- The core (`src/core/`) stays provider-agnostic. Vendor-specific code lives in its own `transport/*.rs` module and never leaks into the agent loop.
- Match the existing style. No drive-by reformatting in a functional PR.

## Release process

1. Update `CHANGELOG.md`.
2. Bump `version` in `Cargo.toml`.
3. Make the verify loop green: `cargo test`, `cargo clippy --all-targets --release -- -D warnings`, `cargo test --release`, `cargo build --release`.
4. Commit `Cargo.toml`, `Cargo.lock`, and `CHANGELOG.md` as one `chore: release vX.Y.Z` commit.
5. Tag and push: `git tag -a vX.Y.Z && git push origin vX.Y.Z`.

CI builds the four targets (x86_64 and aarch64 Linux musl, x86_64 and aarch64 macOS) and publishes the GitHub release from the tag. The tag and `Cargo.toml` must agree; the release workflow refuses to build otherwise.

## Reporting issues

Open a GitHub issue with the grace version (`grace --help` header), OS and arch, the exact command that failed, and the full stderr output.
