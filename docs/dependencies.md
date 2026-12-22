# Dependencies and OSS selection

`Cargo.lock` is authoritative for exact versions. This document records why
each direct dependency was chosen and what was verified.

## Direct dependencies

| Crate | Version | License | Used by | Purpose |
| --- | --- | --- | --- | --- |
| `zip` | 9.7.3 | MIT | zmd-core | ZIP/ZIP64 parsing, CRC32, STORE/DEFLATE, seekable STORE view |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | all | Manifest model derive |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | all | Manifest JSON, JSON CLI output |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | zmd-core | Structured error enum |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | zmd-core | SHA-256 digests |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0 | zmd-core | Independent CRC32 in tests/verification |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | zmd-core | Atomic temp files for writer/editor/extraction |
| `unicode-normalization` | 0.1.26 | MIT OR Apache-2.0 | zmd-core | NFC collision detection |
| `clap` | 4.6.10 | MIT OR Apache-2.0 | zmd-cli | CLI parsing/help/version |
| `libc` | 0.2.192 | MIT OR Apache-2.0 | zmd-ffi | `SEEK_*` constants |
| `proptest` | 1.12.0 (dev) | MIT OR Apache-2.0 | zmd-core | Property-based tests |

All 101 packages in the resolved graph use permissive licenses
(MIT/Apache-2.0/Zlib/BSD/Unicode-3.0 style). No copyleft-only dependency is
present. `cargo deny check` (cargo-deny 0.22.3, `deny.toml`) passes with an
empty advisory ignore list: advisories ok, bans ok, licenses ok, sources ok.
Every known `zip` advisory is patched at `>= 9.0.5`; see `docs/security.md`
for the per-advisory reachability analysis.

## zip crate evaluation

Configuration: `default-features = false, features = ["deflate-flate2-zlib-rs"]`.
This avoids unused crypto/extra codecs and the zopfli compressor, and reduces
attack surface. The trade-off is that
only STORE and DEFLATE are readable, which is exactly what ZMD allows.

| Capability | Finding | How zmd-rs handles it |
| --- | --- | --- |
| STORE data start | The central directory plus local header give the absolute data offset; `ZipArchive::by_index_seek` returns a `ZipFileSeek` with a `SeekableTake`. | `zip_audit` records `AuditEntry::data_start`; bounded random access uses the `by_index_seek` handle. |
| ZIP64 | Read and write supported (EOCD64, ZIP64 extra fields, forced ZIP64). | Verified with forced ZIP64 and a >4 GiB entry/archive. |
| >4 GiB offsets | 64-bit offsets throughout. | >4 GiB test reads across the 4 GiB boundary. |
| Entry boundaries | `SeekableTake` caps reads at the entry length; seeks clamp. | `EntryReader` validates seek targets itself instead of relying on clamping. |
| CRC32 | Verified when a `ZipFile` stream reaches EOF; raw seek view does not verify. | `verify` and extraction compute CRC32. |
| Declared uncompressed size | Enforced by `zip` 9.7.3: `Crc32Reader` has a size limit and errors when a read exceeds the central-directory size. | `EntryReader` also rejects over-production, under-production at EOF, and reports the mismatch. Tested by patching local/central sizes. |
| Incomplete DEFLATE stream | The flate2 decompressor returns an error when the stream ends prematurely. | Error propagated; tested by shrinking the compressed size. |
| Duplicate entries | The central directory is stored in an `IndexMap` and duplicates are silently replaced. | Independent `zip_audit` rejects duplicates before the `zip` parse. |
| Local vs central consistency | Both are parsed, but not every field is compared. | `zip_audit` compares name, flags, method, CRC and sizes (ZIP64 aware). |
| Malformed ZIP resistance | Errors are returned for most malformed structures. | Audit adds range/overlap/offset checks; hostile structures are tested. |
| Encrypted entries | Exposed via `ZipFile::encrypted()` and flags. | Reader and audit reject them. |
| Data descriptor | Supported (flag bit 3). | Audit allows it and uses central sizes; the writer does not emit one. |
| STORE random access | `by_index_seek` explicitly supports `CompressionMethod::Stored` only. | Used; DEFLATE handles are streaming. |
| UTF-8 names | `ZipFile::name()` returns `Result<Cow<str>, ZipError>` in `zip` 9; the writer writes UTF-8 names. | The error is propagated; the audit additionally requires the raw name bytes to be valid UTF-8. |

Version choice: 9.7.3 is the newest 9.x release that supports the workspace
MSRV of Rust 1.88; 9.8.0 and later require Rust 1.89. It contains every known
security fix.

The requirement is `~9.7.3`, not `9.7.3` or `*`, on purpose. With the default
resolver 2 (for example an edition-2021 downstream project on Rust 1.88) Cargo
does not consider `rust-version` when selecting versions: a fresh downstream
without a lock file resolved `zip` 9.10.0 and failed with "requires rustc
1.89". Resolver 3 is MSRV-aware and selects 9.7.3 by itself, but a library
cannot control a downstream's resolver. `~9.7.3` is the minimal upper bound
that keeps Rust 1.88 working; it still allows 9.7.x patch releases, including
future security fixes in that line. A security fix released only in 9.8+
requires a deliberate MSRV decision (Rust 1.89).

From v0.2.0 the normal `zmd-core` API does not name `zip` types: timestamps use
`zmd_core::Timestamp`, errors use `zmd_core::ZipError`, and `into_zip` is the
opt-in `raw-zip` extension feature (see `docs/migration-0.2.md`).

Why not implement ZIP ourselves: reimplementing ZIP/ZIP64 would violate the
OSS-reuse principle and add risk; the audit only validates structures, it does
not duplicate decompression.

## Alternatives considered

- **`zip` vs manual ZIP reader/writer**: `zip` chosen; see above.
- **`serde_json` vs another JSON parser**: `serde_json` is the ecosystem
  default; its duplicate-key behaviour is handled by the strict pre-pass.
- **`clap` vs hand-written CLI**: `clap` provides help/version/subcommand
  handling and consistent errors.
- **`criterion`**: considered for benchmarks; the v0.1.0 harness is a small
  deterministic example (`examples/bench.rs`) that also reports RSS, which
  criterion does not. Criterion remains an option for later work.
- **`cargo-fuzz`**: adopted for the six targets in `fuzz/`; 15-minute runs
  are recorded in `docs/fuzzing.md`.
- **`jsonschema`**: no official ZMD schema exists to validate against, so the
  crate was not adopted. Internal typed validation is used instead.
- **`cbindgen`**: the C header is small and hand-maintained to keep the
  experimental ABI explicit; cbindgen can be added if the ABI grows.
