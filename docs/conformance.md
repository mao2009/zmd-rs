# Conformance matrix

Baseline: ZMD `0.1.0-draft`, zmd-spec commit
`ed669be41c0a029be0ad73a1d1be49ab763722c1` (English text authoritative).

Status values:

- **IMPLEMENTED** - implemented and covered by tests or an interop check.
- **PARTIAL** - implemented in part, or only for some platforms/inputs.
- **NOT_APPLICABLE** - not a responsibility of this library.
- **SPEC_UNDEFINED** - the draft leaves the detail open; zmd-rs policy is documented instead.
- **DEFERRED** - planned but not in v0.1.0.
- **BLOCKED** - cannot be completed in the available environment.

## Summary

| Class | Tracked | Implemented | Partial | Spec undefined | Deferred / blocked |
| --- | ---: | ---: | ---: | ---: | ---: |
| MUST / MUST NOT | 30 | 30 | 0 | 0 | 0 |
| SHOULD | 7 | 5 | 1 | 0 | 1 (N/A) |
| MAY | 6 | 4 | 1 | 0 | 1 (N/A) |

The MUST rows are implemented. The draft itself is experimental and several
areas are explicitly open; see the `SPEC_UNDEFINED` rows. This is not a claim
of conformance to a ratified ZMD 1.0.

## MUST / MUST NOT

| ID | § | Requirement | Status | Evidence |
| --- | --- | --- | --- | --- |
| M01 | 3 | Archive is a valid single-volume ZIP or ZIP64 archive. | IMPLEMENTED | `zip_audit::audit`; interop tests with Python `zipfile` and `unzip`. |
| M02 | 3 | Readers support ZIP64. | IMPLEMENTED | ZIP64 EOCD/extra parsing; forced-ZIP64 tests (CI); the >4 GiB entry/offset test is `#[ignore]` and must be run explicitly. |
| M03 | 3 | Media entries, including companion files, use STORE. | IMPLEMENTED | Reader rejects DEFLATE media; writer forces STORE; `negative_media_deflated`. |
| M04 | 3 | Encryption and split archives are prohibited. | IMPLEMENTED | Audit rejects encrypted flags, multi-disk EOCD, ZIP64 disk numbers. |
| M05 | 3 | Ordinary ZIP tools can recover original entry bytes. | IMPLEMENTED | `tests/interop/run.sh`: Python `zipfile` and Info-ZIP `unzip -t`; SHA/byte comparisons. |
| M06 | 3 | The root contains exactly one `manifest.json`. | IMPLEMENTED | Reader counts root manifest entries; missing/duplicate tests. |
| M07 | 3 | Identification requires valid ZIP + manifest format ZMD + supported version, not the extension. | IMPLEMENTED | `ZmdArchive::from_source`; `NotZmd` / `UnsupportedVersion` errors. |
| M08 | 3 | Names are UTF-8, relative, slash-separated, unique, without empty/dot/parent components, backslashes, NUL, absolute or drive paths. | IMPLEMENTED | `path::validate_entry_name` on every entry; audit duplicate detection; negative tests. |
| M09 | 3 | Symlinks and special files are prohibited. | IMPLEMENTED | Audit checks Unix file type from external attributes; `symlink_entry_rejected`. |
| M10 | 4 | Manifest is a UTF-8 JSON object without duplicate keys. | IMPLEMENTED | Strict JSON pass (`json::validate_strict`); UTF-8 check in reader. |
| M11 | 4 | Manifest has the required fields (`format`, `version`, `game`, `media`). | IMPLEMENTED | `Manifest::from_json` / `Manifest::validate`. |
| M12 | 4 | `format` is exactly `ZMD`. | IMPLEMENTED | `Manifest::validate`. |
| M13 | 4 | `version` is a supported version string. | IMPLEMENTED | `SUPPORTED_SPEC_VERSION`; `UnsupportedVersion`. |
| M14 | 4 | `game` contains a non-empty `platform` and a non-empty `titles` language-to-title object. | IMPLEMENTED | `Manifest::validate`; empty values rejected. |
| M15 | 4 | `media` is a non-empty array. | IMPLEMENTED | `Manifest::validate`; `rejects_empty_media`. |
| M16 | 4 | Each media object has unique `id`, `type`, `format` and `entry` strings. | IMPLEMENTED | `Manifest::validate`; duplicate id test. |
| M17 | 4 | `entry` names an existing stored file. | IMPLEMENTED | Reference validation + STORE check in reader/writer. |
| M18 | 4 | When `files` is present it includes `entry` and all required internal companion files. | IMPLEMENTED | `Manifest::validate`; all listed companion files must exist. |
| M19 | 5 | Multiple discs remain separate logical media and are not implicitly concatenated. | IMPLEMENTED | Each media is a separate manifest object and archive entry; no concatenating API. |
| M20 | 5 | Companion references resolve within the archive relative to the referring file, without escaping. | IMPLEMENTED | `resolve_reference` + `canonicalize_references`; exact root-relative name wins, otherwise the referring-file-relative form is used; `..` escape rejected. |
| M21 | 6 | All declared entry references exist. | IMPLEMENTED | `Manifest::validate_references` in reader, writer and editor. |
| M22 | 7 | Reader exposes metadata and media enumeration without reading entire media. | IMPLEMENTED | `probe`, `manifest`, `entries`; `random_access_does_not_read_the_whole_media`. |
| M23 | 7 | Reader exposes bounded random access to STORE entries. | IMPLEMENTED | `EntryReader` / `DirectEntry` (`Read + Seek`); seek bounds and `read_range` allocation cap tested. |
| M24 | 7 | Offsets and lengths use overflow-safe arithmetic. | IMPLEMENTED | `checked_add`/`checked_add_signed` in audit, reader, `DirectEntry`. |
| M25 | 7 | Reads do not cross entry boundaries. | IMPLEMENTED | `SeekableTake` plus explicit bounds; `seek_is_bounded_and_validated`. |
| M26 | 7 | Normal access does not require full extraction or loading all media into RAM. | IMPLEMENTED | Streaming handles; RSS measurements in `docs/performance.md`. |
| M27 | 8 | Extraction prevents writes outside the destination, including via existing symlinks. | IMPLEMENTED | Root/parent symlink checks, hierarchy and collision pre-scan, temp file + rename; tests for symlink parent/root and conflicts. A concurrent-mutation TOCTOU remains out of the documented threat model (#4). |
| M28 | 10 | Unsupported versions are reported explicitly. | IMPLEMENTED | `ZmdError::UnsupportedVersion`. |
| M29 | 8 | Reject malformed/ambiguous ZIP structures, out-of-bounds offsets and unsafe paths. | IMPLEMENTED | Audit + `zip` parser; negative tests in `tests/security.rs`. |
| M30 | 8 | Enforce configurable limits on manifest size, entry count and decompression. | IMPLEMENTED | `Limits` (manifest, entries, JSON depth, total, entry, ratio, read_range); pre-checked and enforced while streaming; configurable via API. |

## SHOULD

| ID | § | Requirement | Status | Evidence / note |
| --- | --- | --- | --- | --- |
| S01 | 3 | Portable writers avoid case-folding and Unicode normalization collisions. | PARTIAL | Detected (NFC and ASCII case fold); extraction always rejects; archive open/write only rejects when `Limits` enables it. Full Unicode case folding is not implemented. |
| S02 | 7 | Probe exposes platform, media types and version. | IMPLEMENTED | `ProbeInfo`. |
| S03 | 8 | Full validation verifies CRC32. | IMPLEMENTED | `zmdtool verify`, `verify_archive` (CRC32 + SHA-256). |
| S04 | 9 | Writers preserve original media bytes and unknown optional metadata. | IMPLEMENTED | Media bytes are copied verbatim; manifest `extra` maps round-trip. Editor copies entry bytes through the writer. |
| S05 | 9 | Safe replacement is preferred to in-place modification. | IMPLEMENTED | `ArchiveWriter` / editor use temp file + atomic rename. |
| S06 | 9 | Saves, save states, settings and overlays remain external. | NOT_APPLICABLE | zmd-core does not manage saves or emulator state. |
| S07 | 10 | Unknown optional fields are ignored by readers and preserved by editors. | IMPLEMENTED | `#[serde(flatten)] extra` on manifest objects; `preserves_unknown_fields`. |

## MAY

| ID | § | Option | Status | Note |
| --- | --- | --- | --- | --- |
| Y01 | 3 | Other entries use STORE or DEFLATE. | IMPLEMENTED | `WriteOptions::compress_non_media`; reader accepts both. |
| Y02 | 4 | `sequence`, `label`, `role` are optional. | IMPLEMENTED | Typed optional fields; non-positive sequence rejected. |
| Y03 | 7 | A seekable source may be used. | IMPLEMENTED | Generic `Read + Seek` source. |
| Y04 | 7 | Non-seekable sources are outside the direct-access guarantee. | NOT_APPLICABLE | Explicitly not accepted by the direct-access reader (documented). |
| Y05 | 9 | Optional dependencies may describe BIOS/peripherals without bundling. | PARTIAL | `dependencies` is preserved as opaque JSON; no consumer semantics are defined by the draft. |
| Y06 | 6/10 | Optional metadata and namespaced extensions. | IMPLEMENTED | Typed common fields + `extensions`/`extra` preservation. |

## SPEC_UNDEFINED (implementation policy documented instead of invented spec)

| Area | Draft status | zmd-rs policy |
| --- | --- | --- |
| Detailed ZIP header consistency / normalization rules (§3) | open | Audit enforces local/central agreement, no overlaps, UTF-8, no special files. NFC and ASCII case-fold collisions are detected; no full Unicode case folding. |
| Optional metadata / asset schemas (§6) | provisional | Common fields typed; unknown fields preserved. No schema is claimed as official. |
| SHA-256 entry digest storage (§8) | planned | Digests are computed and reported by the API/CLI; nothing is added to the manifest. |
| Extension negotiation (§10) | unresolved | Unknown extensions are preserved; no required-extension semantics are invented. |
| Conformance profiles and JSON Schema (§11) | pending | Internal validation only; no profile is claimed. |
| Media/platform/format registries (§4) | provisional | Identifiers are treated as open strings; no consumer support is implied. |
| Performance targets (§7) | to be set after benchmarks | v0.1.0 targets are documented in `docs/performance.md` as implementation goals only. |

## Not verified

- Real PS1 media with PCSX ReARMed / RetroArch on Linux and Android.
- Android device/emulator runtime; Windows and macOS runtime.
- Unbounded fuzzing. Six libFuzzer targets are defined; four were re-run for 15 minutes each with
  0 crashes (`docs/fuzzing.md`). Bounded runs are not proof of absence.
