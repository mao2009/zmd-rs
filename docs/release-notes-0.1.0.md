# zmd-rs v0.1.0

**ZMD (ZIP Multi Disc) reference implementation - One Game, One File.**

- Product version: **0.1.0**
- Specification baseline: **ZMD 0.1.0-draft**
- zmd-spec commit: `ed669be41c0a029be0ad73a1d1be49ab763722c1`
- License: MIT

This is a reference implementation of an experimental draft. It is **not** a
claim of conformance to a ratified ZMD 1.0.

## Highlights

- `zmd-core`: manifest, reader with bounded STORE random access, writer,
  editor, secure extraction, verification and configurable limits.
- `zmdtool`: create, probe, info, list, extract, validate, verify, add, remove,
  update - with `--json` and documented exit codes.
- `libzmd`: experimental C ABI with opaque handles, independent entry handles,
  panic containment and a C test.
- ZIP64 read/write, including a verified >4 GiB archive/entry.
- External interoperability with Python `zipfile` and Info-ZIP `unzip`.
- Security audit for duplicate entries, header mismatch, overlapping ranges,
  encryption, split archives, symlinks/special files and unsafe paths.

## Artifacts (Linux x86_64)

Built with `scripts/build-release.sh`:

| Artifact | Description |
| --- | --- |
| `zmdtool` | CLI binary |
| `libzmd.so` | C ABI shared library |
| `libzmd.a` | C ABI static library |
| `zmd.h` | C header |
| `SHA256SUMS` | Checksums |
| `Cargo.lock.txt` | Exact dependency resolution |
| `LICENSE`, `CHANGELOG.md` | License and changelog |

Checksums from the local v0.1.0 build (regenerate with the script; a rebuild may
produce different bytes):

```
f2b7c69430fe0b23f3efcdbd255489e88bf4d913dca3be9e47c5e2d633331c2e  zmdtool
08153ea07c3ad25290932daa9acd319ccc42961597ead9f8439f253202fd598b  libzmd.so
28770d6995daa27722cf30ea42c79a858fbb65bb58cbbf99b14fb292d8b73a4e  libzmd.a
6c1a052a4d31f7ace1f03e45dfd0c1f96ae3e6abcd1e76850cedd5dff8390fd7  zmd.h
c3082b5370117badfcdf32dd917a3b0db6d8883aee0f672ebd26de1125abcbc2  LICENSE
d1bdd523178605169f238b080932ed440a51796874e94b98019c3eb7ab48476b  CHANGELOG.md
7437e3f8bc668156545cf99421b9e1e19198c8857ad5e6d0db999f05404e2b80  Cargo.lock.txt
```

Platform assets for Windows, macOS and Android are **not** provided: only
cross-target `cargo check` was possible in this environment, with no link or
runtime verification.

## Verification summary

| Area | Result |
| --- | --- |
| Unit/integration/security/property tests | pass (`cargo test --workspace`) |
| Doc tests | pass |
| Clippy `-D warnings` | pass |
| `cargo fmt --check`, `cargo check`, `cargo doc`, release build | pass |
| External ZIP interoperability | pass (Python `zipfile`, `unzip`) |
| C ABI test | pass (`cc` + `libzmd.a`) |
| >4 GiB ZIP64 test | pass (ignored by default; run explicitly) |
| Cross-target check (Windows/macOS/Android arm64) | pass (check only) |
| MSRV 1.88 check | pass (`cargo +1.88 check --workspace --all-targets`) |
| Formal fuzzing | not run (no nightly/cargo-fuzz) |
| Android/Windows/macOS runtime | not run |
| Real PS1 media / CHD | not run (synthetic data only) |

## v0.1.0 acceptance

1. Draft MUST requirements implemented - **yes** (see `docs/conformance.md`)
2. ZIP and ZIP64 read/write - **yes**
3. CHD and BIN/CUE stored without conversion - **yes** (synthetic files)
4. Multiple and mixed media - **yes** (synthetic)
5. Manifest read/write - **yes**
6. Metadata and manuals - **yes** (model, validation, preservation)
7. Bounded random access to STORE - **yes**
8. Normal access needs no full extraction - **yes**
9. No memory proportional to media - **yes** (measured)
10. Byte-exact source recovery - **yes** for media bytes (manifest is reserialized)
11. External ZIP interoperability - **yes**
12. CLI - **yes**
13. Minimal C ABI - **yes** (experimental)
14. OpenDumper usage example - **yes** (`crates/zmd-core/examples/opendumper.rs`, guide)
15. Negative tests for hostile archives - **yes**
16. Required quality gates - **yes** (with environment substitutions documented)
17. Independent review - **pending / see PR**
18. MERGE_BLOCKER count 0 - **pending / see PR**
19. Unapproved MAJOR count 0 - **pending / see PR**
20. Specification feedback filed - **yes** (zmd-spec #1-#8)
21. Unverified items explicit - **yes** (`docs/known-limitations.md`)
22. Release preparation - **yes** (artifacts built; publication not done)

## Known issues

See `docs/known-limitations.md`. The most important:

- JSON Schema, registries, digest storage and extension negotiation are not
  defined by the draft.
- Non-seekable input is not supported for direct access.
- Windows/macOS/Android behaviour is unverified.
- The C ABI is experimental.
- Formal fuzzing was not run.

## Installation

```sh
cargo install --path crates/zmd-cli   # local
# crates.io publication is pending Owner approval
```

## License

MIT.
