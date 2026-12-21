# Known limitations and unverified items

Items marked **unverified** are not reported as passed. They are environment
limits or open specification questions, not hidden failures.

## Specification still open (not implementation bugs)

- No official JSON Schema for the manifest exists. zmd-rs validates the fields
  the draft defines and preserves unknown optional data. The internal rules are
  not an official schema.
- Media type, media format and platform identifiers are provisional open
  strings. zmd-rs does not claim consumer support for any of them.
- SHA-256 digest storage in the manifest is not defined. zmd-rs computes and
  reports digests but does not add a field to the manifest.
- Required-extension negotiation is unresolved. Unknown extensions are
  preserved and ignored.
- Formal conformance profiles are pending. zmd-rs distinguishes Archive,
  Reader, Writer, Validator and Media Consumer responsibilities in
  `docs/conformance.md` but claims no formal profile.
- ZIP header consistency and path normalization rules are explicitly left open.
  zmd-rs enforces its own audit (local/central agreement, no overlap, UTF-8,
  no special files) and detects NFC / ASCII case-fold collisions. Full Unicode
  case folding is not implemented.
- Performance targets are not specified. The numbers in `docs/performance.md`
  are engineering measurements, not a standard.

## Implementation limits

- **Non-seekable input** is not accepted by the direct-access reader. The draft
  places it outside the direct-access guarantee. A streaming-only extract mode
  is not implemented.
- **No in-place editing.** `add`/`remove`/`update` rebuild the archive. This is
  allowed by the draft and is the safe default, but it needs temporary space
  equal to the new archive and re-reads kept entries.
- **DEFLATE entries are streaming only.** Seeking a compressed entry returns
  `Unsupported`.
- **STORE random access does not verify CRC32.** `verify` does. This is
  documented in the API and not implied.
- **Manifest formatting is not preserved.** Editors preserve unknown fields
  and values but re-serialize the JSON (key order for typed fields and
  whitespace may change).
- **Extraction rejects case/NFC collisions** even though the draft only says
  writers SHOULD avoid them. This is a safety policy for case-insensitive
  filesystems.
- **Directory entries** in a ZIP are tolerated by the audit, but they are not
  usable as manifest references and extraction creates them as directories.
- **C ABI is experimental** and has no options struct; it uses default limits.
- **MCP server** is not part of v0.1.0.
- **Extraction TOCTOU.** Parent directories are checked for symlinks before
  writing, but a concurrent attacker who can modify the destination between the
  check and the file creation is outside the documented threat model. The final
  rename does not follow a last-component symlink. A future version could use
  `openat`-style directory handles (tracked as #4).
- **Extraction is not transactional.** `extract_all` persists each file as it
  completes; on a later error, earlier files remain. Existing targets are never
  replaced on failure, and each file is all-or-nothing.
- **`read_range` has a configurable ceiling.** `Limits::max_read_range_bytes`
  (default 64 MiB) bounds one allocation. `read_at`/`DirectEntry` with a
  caller-provided buffer are the unbounded fast paths.
- **Windows reserved names.** `CON`, `NUL`, `AUX`, trailing dots/spaces and
  alternate data stream syntax are rejected by extraction code compiled for
  Windows. Windows runtime tests run in CI; macOS/Android runtime is unverified.

## Unverified / blocked by environment

- **Android runtime** (NDK link, device, emulator): only
  `aarch64-linux-android` `cargo check` was performed. See
  [`platforms.md`](platforms.md).
- **Windows and macOS runtime**: Windows has CI runtime tests on
  `windows-latest`; macOS has only cross-target `cargo check`. Case-insensitive
  filesystem behaviour and emulator/GUI integration are unverified.
- **Real PS1 media / CHD with PCSX ReARMed or RetroArch**: no real media,
  BIOS or emulator environment was available. All media tests use synthetic
  data and are labelled as such.
- **Fuzzing**: six libFuzzer targets are defined and four were run for 15 minutes each
  with 0 crashes (see [`fuzzing.md`](fuzzing.md)). This is bounded evidence, not proof
  of absence; longer runs remain useful.
- **Analyzer coverage**: the analyzer-rs gates run (see
  [`analyzers.md`](analyzers.md)), but architecture analysis is incomplete for
  macro-generated and cfg-gated code (AA-RS-008), and there is no runtime gate
  for Windows/macOS/Android.
- **Exhaustive third-party ZIP tool matrix**: interoperability was checked with
  Python `zipfile`, Info-ZIP `unzip`/`zipinfo` and 7-Zip was not exercised.

## Deliberately out of scope

CHD decoding, ISO filesystem parsing, media conversion, emulation, disc
swapping, PDF/image rendering, network metadata, GUI and game-specific logic.
