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

`cargo deny check` (cargo-deny 0.22.3, `deny.toml`) passes with an empty
advisory ignore list: advisories ok, bans ok, licenses ok, sources ok.

`zip` is the only dependency in this line with RustSec advisories. v0.1.1 uses
`zip` 9.7.3, which is above the patched version of every known advisory
(`>= 9.0.5`):

| Advisory | Affected API | Patched | Exposure in zmd-rs |
| --- | --- | --- | --- |
| RUSTSEC-2026-0367 | `ZipArchive::extract` preserves SUID/SGID/sticky bits | >= 9.0.0 | `ZipArchive::extract` is not used. `extract.rs` writes regular files through a temporary file and never applies archive Unix modes (regression test: `extraction_does_not_apply_privileged_mode_bits`). |
| RUSTSEC-2026-0368 | `ZipArchive::extract` creates symlinks with attacker-controlled targets | >= 9.0.0 | Extraction API not used; the audit rejects symlink entries and `extract.rs` refuses symlinked parents and targets. |
| RUSTSEC-2026-0369 | Permissions applied through extracted symlinks | >= 9.0.0 | No archive permissions are applied at all. |
| RUSTSEC-2026-0429 | `extract` aborts on a symlink entry with a huge declared size | >= 9.0.0 | Extraction API not used; symlink entries are rejected by the audit from the central directory before any size-based allocation (regression test: `symlink_with_zip64_huge_declared_size_is_rejected`). |
| RUSTSEC-2026-0545 | AES entries accepted without checking the HMAC | >= 9.0.0 | `aes-crypto` is disabled (`default-features = false`, only `deflate-flate2-zlib-rs`); encrypted entries are rejected by the reader and the audit. |
| RUSTSEC-2026-0548 | `ZipStreamReader` extracts under local-header names | >= 9.0.5 | `ZipStreamReader` is not used; the audit compares local and central names, sizes, flags and methods and rejects mismatches. |

RUSTSEC-2026-0546 (extraction through symlinks), RUSTSEC-2026-0547
(`legacy-zip` preallocation) and RUSTSEC-2025-0168 (extraction path
canonicalization) were already outside their affected ranges for 2.6.1, so
they were never applicable here; `legacy-zip` is not enabled and the
extraction APIs are not used.

Reachability was assessed per advisory across the reader, bounded random
access, extraction, writer/editor, CLI and C ABI. None of the six is reachable
from zmd-rs code: the affected entry points are `zip`'s own extraction and
stream API, AES decryption, or `legacy-zip`, none of which zmd-rs enables or
calls. The upgrade removes the dependency-level finding anyway, so no advisory
is ignored or suppressed.

This statement covers zmd-core's own processing paths. A downstream that takes
the raw ZIP reader from `ZmdArchive::into_zip()` (or otherwise names the `zip`
types exposed by `WriteOptions::timestamp` or `ZmdError::Zip`) and calls
`zip`'s extraction, stream or AES APIs directly is using the `zip` crate on its
own; its exposure is governed by the resolved `zip` version, not by zmd-core's
audit. v0.1.1 resolves 9.7.3, which is patched for every known advisory. From
v0.2.0 the normal public API no longer exposes these types; `into_zip` is an
opt-in `raw-zip` extension feature and `Timestamp`/`ZipError` are ZMD-owned.

Residual risk: `zip` 9.7.3 is not the newest 9.x release (9.10.0 requires Rust
1.89 and the workspace MSRV is 1.88), so later non-security parser fixes are
not included. No known advisory applies to 9.7.3. Moving to the latest 9.x is
an MSRV decision, tracked as follow-up.

Downstream consumers (`RePlay3DO`, `OpenDumper`) inherit the fix by updating
`zmd-core` to 0.1.1 once it is published. ZMD's own API signatures and the C
ABI are unchanged, so no code change is expected for typical consumers; code
that names `zip` types exposed by `WriteOptions::timestamp`, `ZmdError::Zip`
or `ZmdArchive::into_zip` may need a small update for the `zip` major version.
This release does not assume that v0.1.1 is already published.

## Reporting vulnerabilities

See [`../SECURITY.md`](../SECURITY.md).
