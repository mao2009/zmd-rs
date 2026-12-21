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
  - Configurable resource limits (`Limits::default`, `Limits::strict`).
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
