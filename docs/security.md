# Security model

ZMD archives are untrusted input. zmd-rs never executes embedded content and
never fetches anything over the network.

## Threat model

An attacker controls the archive bytes (ZIP structure, central directory,
manifest, entry names and entry data) and may also control files that already
exist in an extraction destination.

Out of scope: a compromised host OS, a malicious consumer that interprets media
data, and authenticity (ZMD has no signature scheme in the draft - CRC32 and
SHA-256 detect corruption, not forgery).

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
- STORE random access does not verify CRC32; `verify` does. This is documented
  instead of being implied.

### Extraction

- Destination root is canonicalized.
- Every parent component is checked with `symlink_metadata`; symlinks and
  non-directories are rejected before writing.
- Final components that are symlinks, directories or special files are
  rejected.
- Data is written to a temporary file in the final directory and renamed, so a
  failure cannot leave a partial media image and a final rename cannot follow a
  symlink in the last component.
- No-overwrite is the default (`persist_noclobber`).
- Case and Unicode normalization collisions are rejected before extraction.
- No archive permissions are applied to extracted files.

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

## Verification status

Negative tests cover duplicate entries, traversal, absolute paths, symlinks,
encryption, unsupported methods, local/central mismatch, overlapping ranges,
entry-count mismatch, CRC corruption, symlink-parent extraction and bounded
seeks. See `crates/zmd-core/tests/security.rs`.

Not covered by automated tests in this environment: adversarial fuzzing with
libFuzzer (no nightly toolchain), Windows/macOS path semantics at runtime.

## Reporting vulnerabilities

See [`../SECURITY.md`](../SECURITY.md).
