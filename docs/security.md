# Security model

ZMD archives are untrusted input. zmd-rs never executes embedded content and
never fetches anything over the network.

## Threat model

An attacker controls the archive bytes (ZIP structure, central directory,
manifest, entry names and entry data) and may also control files that already
exist in an extraction destination.

Out of scope: a compromised host OS, a malicious consumer that interprets media
data, authenticity (ZMD has no signature scheme in the draft - CRC32 and
SHA-256 detect corruption, not forgery), and a concurrent attacker who can
modify the extraction destination *between* the symlink checks and the file
creation. The final rename does not follow a last-component symlink, but a
fully race-free extractor needs directory-relative (`openat`) operations; this
is tracked as a follow-up rather than claimed as solved.

## Controls

### Container structure

`zip_audit::audit` independently walks the EOCD/ZIP64 EOCD, central directory
and local headers and rejects:

- split/multi-volume archives and non-zero disk numbers,
- encrypted entries (ZipCrypto, strong encryption, AES),
- compression methods other than STORE and DEFLATE,
- duplicate names (exact), and optionally NFC / ASCII case-fold collisions,
- local/central name, flags, method, CRC and size disagreement,
- overlapping entry data ranges,
- entry data that overlaps the central directory,
- out-of-bounds and overflowing offsets,
- symlinks and special files (Unix mode),
- unsafe names (absolute, drive, UNC/backslash, NUL, `.`/`..` components, empty components).

The `zip` crate then parses the archive; its errors are propagated.

### Manifest

- Size limit before reading (`max_manifest_bytes`, default 16 MiB).
- UTF-8 required.
- Strict JSON pass rejects duplicate keys and enforces nesting depth
  (`max_json_depth`, default 32) before deserialization.
- Required fields, types, non-empty strings, unique media ids, positive
  `sequence`, `files` containing `entry`, and existing entry references.
- Unsupported specification versions are reported, never guessed.

### Access

- 64-bit offsets and lengths with checked arithmetic.
- Reads are bounded by the entry length (no crossing into neighbours).
- Seeks outside an entry are rejected.
- `read_range` validates the entry type, seekability and offset, and applies
  `Limits::max_read_range_bytes` before allocating. Allocation uses
  `try_reserve_exact` and reports `AllocationFailed` instead of assuming that
  OOM can be fully prevented.
- STORE random access does not verify CRC32; `verify` does. Sequential
  extraction does verify CRC32 and the declared size.
- DEFLATE streams are checked against the declared uncompressed size and
  rejected on over- or under-production; CRC32 is checked by the ZIP layer at
  EOF.
- A manifest mutation does not silently relax conformance: `validate_manifest`
  re-runs reference, directory and STORE checks.

### Extraction

- The immediate destination root (the directory for `extract_all`, the parent
  directory for `extract_entry`) must not be a symlink or a non-directory.
  Ancestors are resolved once by `canonicalize` (they may legitimately be
  symlinks, e.g. `/tmp` on some systems); no symlink below the resolved root is
  followed. `extract_all` and `extract_entry` use the same rule.
- Single-file extraction does not lossily convert a non-UTF-8 OS file name.
- Every parent component is checked with `symlink_metadata`; symlinks and
  non-directories are rejected before writing.
- File/directory hierarchy conflicts and case/NFC collisions are rejected
  before anything is written.
- On Windows, reserved device names, trailing dots/spaces and alternate data
  streams are rejected (compiled but not runtime-tested).
- Final components that are symlinks, directories or special files are
  rejected.
- Data is written to a temporary file in the final directory and renamed, so a
  failure cannot leave a partial media image and a final rename cannot follow a
  symlink in the last component.
- No-overwrite is the default (`persist_noclobber`).
- Case and Unicode normalization collisions are rejected before extraction.
- No archive permissions are applied to extracted files.
- `extract_all` is not transactional: files persisted before a later failure
  remain. Each individual file is all-or-nothing and existing targets are
  preserved on failure.

### C ABI file identity

- The archive handle keeps a descriptor to the exact file that was audited.
- Entry handles are descriptor duplicates read with positioned I/O. Renames,
  atomic path replacement and working-directory changes cannot redirect them.
- In-place modification/truncation after open is detected best-effort at entry
  open (length + mtime) and by short reads. Concurrent in-place writes after
  that are not prevented.
- Entry handles outlive the archive handle and have independent cursors.

### Resource limits

Defaults are implementation policy (the draft leaves values open):

| Limit | Default | Strict profile |
| --- | --- | --- |
| Manifest bytes | 16 MiB | 1 MiB |
| Entry count | 100,000 | 10,000 |
| JSON depth | 32 | 32 |
| Entry name bytes | 4096 | 4096 |
| Total uncompressed | 256 GiB | 8 GiB |
| Single compressed entry | unlimited | 2 GiB |
| Compression ratio | 1000 (+1 MiB slack) | 1000 |

All are configurable through `Limits`. The strict profile is intended for
untrusted uploads.

### Panics and memory

`zmd-core` forbids `unsafe`. The FFI catches unwinding panics at every entry
point that runs fallible Rust logic (open, read, seek, JSON accessors). Simple
accessors and close functions have no fallible logic today. Media is streamed,
never collected into memory.

## Miri

`MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri test -p zmd-ffi --
--test-threads=1` passes 10/10 tests with no UB and no leaks.
An earlier Miri run reported leak errors; the root cause was test code that
assumed `read` always fills the buffer, panicking before the C handles were
closed. The tests now loop on short reads. No implementation leak or ownership
defect was found. See `docs/unsafe-audit.md`.

## Verification status

Negative tests cover duplicate entries, traversal, absolute paths, symlinks,
encryption, unsupported methods, local/central mismatch, overlapping ranges,
entry-count mismatch, CRC corruption, symlink-parent extraction and bounded
seeks. See `crates/zmd-core/tests/security.rs`.

Not covered: unbounded fuzzing (six targets are defined and four 15-minute
libFuzzer runs with 0 crashes are recorded in `docs/fuzzing.md`), and
macOS/Android path semantics at runtime. Windows runtime tests run in CI.

## Dependency advisories

`cargo deny check` (cargo-deny 0.22.3, `deny.toml`) passes: advisories ok, bans
ok, licenses ok, sources ok. The following RustSec advisories affect `zip`
2.6.1 (the latest 2.x release) and are ignored in `deny.toml` with explicit
mitigations:

| Advisory | Affected API | Mitigation in zmd-rs |
| --- | --- | --- |
| RUSTSEC-2026-0367 | `ZipArchive::extract` SUID/SGID preservation | `zip`'s extraction API is not used; zmd-rs extracts itself and applies no archive permissions. |
| RUSTSEC-2026-0368 | `ZipArchive::extract` symlink targets | The audit rejects symlink entries; extraction uses the symlink-confined code in `extract.rs`. |
| RUSTSEC-2026-0369 | Permissions applied through symlinks | No archive permissions are applied at all. |
| RUSTSEC-2026-0429 | Abort on symlink with large declared size during `extract` | Symlink entries are rejected before extraction; `zip`'s extractor is not called. |
| RUSTSEC-2026-0545 | AES HMAC check (needs `aes-crypto`) | The feature is disabled (`default-features = false`, only `deflate`); encrypted entries are rejected. |
| RUSTSEC-2026-0548 | `ZipStreamReader` local-header names | `ZipStreamReader` is not used; the audit compares local and central names and rejects mismatches. |

Upgrading `zip` to a fixed major version is a post-0.1.0 maintenance task; the
advisories do not affect the code paths used here.

## Reporting vulnerabilities

See [`../SECURITY.md`](../SECURITY.md).
