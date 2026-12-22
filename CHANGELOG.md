# Changelog

All notable changes are documented here. This project follows
[Semantic Versioning](https://semver.org/) for the product; the ZMD
specification has its own version (`0.1.0-draft` at this release).

## [0.2.0] - unreleased

API separation release: the normal `zmd-core` Rust API no longer names types
from the `zip` crate. It builds on the 0.1.1 security release.

### Changed

- `WriteOptions::timestamp` is `Option<zmd_core::Timestamp>` instead of
  `Option<zip::DateTime>`. `Timestamp` is a ZMD-owned, validated DOS/ZIP
  timestamp (local wall-clock, two-second precision, 1980..=2107); conversion
  to the ZIP type happens inside zmd-core.
- `ZmdError::Zip` now carries `zmd_core::ZipError` instead of
  `zip::result::ZipError`. `ZipError` keeps the structured classification
  (I/O, invalid archive, unsupported archive, file not found, invalid
  password, unsupported method, size limit) and the same message text.
- `impl From<zip::result::ZipError> for ZmdError` was removed.
- `ZmdArchive::into_zip()` is behind the non-default `raw-zip` feature and is
  documented as an extension API outside the compatibility guarantees.

### Compatibility

- ZMD archive format and C ABI unchanged.
- Migration guide: `docs/migration-0.2.md`.

## [0.1.1] - unreleased

Security release: the `zip` dependency is upgraded from 2.6.1 to 9.7.3 so that
every known RustSec advisory against the crate is resolved at the dependency
level, and the `deny.toml` advisory ignores are removed.

### Dependency changes

- `zip` 2.6.1 -> 9.7.3. 9.7.3 is the newest 9.x release that keeps the
  workspace MSRV of Rust 1.88 (9.8.0 and later require 1.89).
  `default-features = false` is unchanged and the DEFLATE feature is narrowed
  from `deflate` to `deflate-flate2-zlib-rs` (drops the unused zopfli
  compressor). AES, bzip2, lzma, zstd, xz, ppmd and deflate64 remain disabled.
- `deny.toml` no longer ignores any `zip` advisory; `cargo deny check` passes
  with an empty ignore list.
- Documentation records the advisory analysis, reachability and residual risk
  (`docs/security.md`, `docs/dependencies.md`).

### Fixed

- RUSTSEC-2026-0367, RUSTSEC-2026-0368, RUSTSEC-2026-0369,
  RUSTSEC-2026-0429, RUSTSEC-2026-0545 and RUSTSEC-2026-0548 no longer apply to
  the resolved `zip`. (RUSTSEC-2026-0546, RUSTSEC-2026-0547 and
  RUSTSEC-2025-0168 were already outside their affected ranges for 2.6.1.)
- Regression tests: extraction never applies SUID/SGID/sticky bits from an
  archive, and a symlink entry with a ZIP64 huge declared size is rejected
  before any size-based allocation.

### Compatibility notes

- ZMD archive format unchanged. Archives written by 0.1.0 are read by 0.1.1
  (automated fixture test) and archives written by 0.1.1 are read by 0.1.0
  (manual check with a 0.1.0 binary, for a multi-disc archive with companions,
  documents and metadata).
- ZMD's own Rust API signatures and the C ABI are unchanged; the only source
  change was adapting to `ZipFile::name()` returning a `Result` in `zip` 9.
  `zip` types are still exposed through `WriteOptions::timestamp`,
  `ZmdError::Zip` and `ZmdArchive::into_zip`, so code that names those types
  may need a small update for the `zip` major version. Full separation of the
  public API from `zip` types is planned for v0.2.0.

## [0.1.0] - unreleased

First reference implementation of the ZMD `0.1.0-draft` specification.

### Added

- `zmd-core` library:
  - Typed manifest model with required-field validation, unknown-field
    preservation and companion-reference canonicalization.
  - Strict JSON parsing (duplicate keys, nesting depth).
  - ZMD reader over any `Read + Seek` source with probe, manifest, media and
    entry enumeration.
  - Bounded `Read + Seek` access to STORE entries (`EntryReader`,
    `DirectEntry`); streaming access to DEFLATE entries.
  - Structural ZIP audit: duplicates, local/central consistency, overlapping
    ranges, encryption, split archives, special files, unsafe paths.
  - ZMD writer with STORE media, optional DEFLATE for other entries, ZIP64 and
    atomic publication.
  - Rebuild-based editor (`add`, `replace`, `remove`, manifest updates).
  - Secure extraction with symlink and collision protection.
  - CRC32 and SHA-256 verification.
  - Configurable resource limits (`Limits::default`, `Limits::strict`),
    including a per-call `read_range` allocation cap.
  - Extraction enforces declared size, compression ratio and per-entry
    cumulative output before writing each chunk, verifies CRC32 and the
    declared size,
    and keeps existing targets intact on failure.
  - `ZmdArchive::validate_manifest(&mut self)` re-runs the same conformance
    checks as opening an archive (references, directory references, STORE
    requirement) after `manifest_mut`. This is a source-breaking signature
    change from `&self`.
  - `ZmdArchive::open_entry_with_limits` and
    `ZmdArchive::extract_entry_with_limits`; supplied limits can only tighten
    the archive limits.
  - `ZmdWriter::add_entry_with_method` (and the `ArchiveWriter` wrapper) to
    preserve a non-media entry's compression when rebuilding.
  - `Limits::max_read_range_bytes` and `Limits::tighten`. Per-operation
    limits can only tighten the archive limits, including the cumulative
    extraction total.
  - `EditOptions::allow_orphan_references` was removed: orphaned references
    are always rejected (the writer already rejected them).
  - The C ABI derives entry handles from the audited file descriptor with
    positioned I/O, so they survive renames, path replacement, cwd changes and
    archive close, while keeping independent cursors.
  - DEFLATE reads reject streams that produce more or fewer bytes than the
    central directory declares.
- `zmd-cli` (`zmdtool`): `create`, `probe`, `info`, `list`, `extract`,
  `validate`, `verify`, `add`, `remove`, `update`, `--json`, documented exit
  codes.
- `zmd-ffi` (`libzmd`): experimental C ABI for open/close, probe/manifest/media
  enumeration and bounded entry access, with a C header, C test and docs.
- Documentation: README (EN/JA), architecture, specification baseline,
  conformance matrix, security model, performance measurements, API/CLI/FFI
  guides, platform matrix, known limitations, OpenDumper integration guide and
  specification feedback.
- Tests: unit, integration, round-trip, bounded random access, ZIP64 (forced
  and >4 GiB), security negatives, property tests, external interoperability
  (Python `zipfile`, Info-ZIP `unzip`), C ABI.

### Notes

- This release targets the ZMD draft `0.1.0-draft`
  (zmd-spec `ed669be41c0a029be0ad73a1d1be49ab763722c1`). It is not a claim of
  conformance to a ratified ZMD 1.0.
- Android/Windows/macOS runtime behaviour was not verified; only cross-target
  `cargo check`.
