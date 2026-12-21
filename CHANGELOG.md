# Changelog

All notable changes are documented here. This project follows
[Semantic Versioning](https://semver.org/) for the product; the ZMD
specification has its own version (`0.1.0-draft` at this release).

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
