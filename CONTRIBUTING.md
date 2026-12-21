# Contributing

Thanks for helping with zmd-rs.

## Before you start

- Read [`docs/architecture.md`](docs/architecture.md) and
  [`docs/specification-baseline.md`](docs/specification-baseline.md).
- Specification questions belong in the
  [zmd-spec repository](https://github.com/mao2009/zmd-spec), not here. See
  [`docs/spec-feedback.md`](docs/spec-feedback.md).
- This is a reference implementation: do not add game-specific behaviour,
  emulation, media conversion or network access to `zmd-core`.

## Development

Requires Rust 1.88 or newer.

```sh
cargo fmt --all
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test --workspace --doc
cargo doc --workspace --no-deps
cargo build --workspace --release
```

Interoperability:

```sh
tests/interop/run.sh
scripts/test-c-abi.sh <archive.zmd> <entry-name>
```

Large (>4 GiB) test (writes gigabytes to a temp directory):

```sh
cargo test --release -p zmd-core --test core large_zip64 -- --ignored
```

## Rules

- `zmd-core` forbids `unsafe`. FFI `unsafe` must be local, documented with a
  `SAFETY` comment and panic-safe.
- Never report an unverified feature as verified. Synthetic-data results must
  say so.
- No dummy success: unimplemented operations return an error.
- Keep media opaque and streaming; do not read a whole disc into memory.
- Add tests for behaviour changes, including a negative test for security
  checks.
- Preserve existing documentation and Owner changes; do not rewrite unrelated
  files.
- Do not commit copyrighted game data, BIOS files, manuals or other
  non-redistributable content. Use synthetic fixtures.

## Commit and PR style

- One topic per PR; reference the issue (`Refs #123`).
- Describe what was verified and what was not, with commands and results.
- Draft PRs are welcome; do not merge your own PR.
- Independent review is required before merge.

## License

Contributions are licensed under the MIT license (see `LICENSE`).
