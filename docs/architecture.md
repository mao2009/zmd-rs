# Architecture

## Goals

zmd-rs is a library-first, specification-driven reference implementation of
ZMD. It packages media and metadata into a standard ZIP/ZIP64 container, keeps
media bytes opaque, and provides bounded random access without extraction. It
does not emulate hardware, interpret media filesystems, render manuals or
manage disc swapping.

## Workspace

```
zmd-rs/
├── crates/
│   ├── zmd-core/     # library: all ZMD logic
│   ├── zmd-cli/      # zmdtool binary
│   └── zmd-ffi/      # experimental C ABI (libzmd)
├── docs/
├── examples/         # (examples live in crates/zmd-core/examples)
├── tests/interop/    # external-tool interoperability script
├── fuzz/             # fuzz targets (see fuzz/README.md)
└── .github/workflows/
```

The split follows the real dependency direction: `zmd-cli` and `zmd-ffi`
depend on `zmd-core`; `zmd-core` depends on neither. There are three crates
because the CLI and the C ABI have different consumers and different build
artifacts; no further splitting is justified at this size.

## zmd-core modules

| Module | Responsibility |
| --- | --- |
| `manifest` | Typed manifest model, required-field validation, reference validation, unknown-field preservation. |
| `json` | Strict JSON pass: duplicate keys and nesting depth. |
| `path` | Entry-name safety, collision detection, reference resolution. |
| `limits` | Configurable resource limits. |
| `zip_audit` | Structural ZIP audit independent of the `zip` crate's convenience API. |
| `reader` | `ZmdArchive`, entry metadata, streaming handles, bounded random access, `DirectEntry`. |
| `writer` | STORE/DEFLATE writing, ZIP64, atomic publication. |
| `edit` | Rebuild-based editing (add / replace / remove / manifest update). |
| `extract` | Secure extraction to a destination directory. |
| `verify` | CRC32 and SHA-256 verification. |
| `error` | Structured error type. |

## Data flow

### Reading

```
File / Read+Seek
  └─ zip_audit::audit        structural checks, central directory, local headers
       └─ zip::ZipArchive   parsing and decompression
            └─ ZmdArchive   manifest + entry index (small, in memory)
                 ├─ probe / info / list
                 ├─ EntryReader (STORE: bounded Read+Seek; DEFLATE: streaming Read)
                 └─ DirectEntry (owns a source, can outlive the archive)
```

Only the central directory and the manifest are retained. Media bytes are
never buffered as a whole.

### Writing

```
Manifest + input files
  └─ ZmdWriter (zip::ZipWriter)
       └─ ArchiveWriter  temp file in destination directory
            └─ PendingArchive  atomic rename after full success
```

Media and companions are STORE; non-media entries are STORE by default and
DEFLATE when requested. `manifest.json` is written last, after the manifest has
been validated against the actual entry set.

## Key decisions

1. **Reuse ZIP.** The `zip` crate handles ZIP/ZIP64 parsing, CRC32 and
   decompression. zmd-rs adds only what ZMD needs: the manifest, STORE
   enforcement, bounded access and a security audit.
2. **Opaque media.** Media files are copied byte for byte. No CHD, ISO or
   BIN/CUE interpretation happens in `zmd-core`.
3. **Random access without extraction.** STORE entries are exposed through the
   ZIP layer's bounded seekable view. `EntryReader` validates seek targets
   against the real entry length instead of relying on clamping.
4. **Owned direct access.** `DirectEntry` owns its source (`Read + Seek`) and a
   byte range, so several handles can be used independently and a C ABI handle
   does not need a self-referential borrow.
5. **Defence in depth.** The audit re-reads the central directory and local
   headers rather than trusting that the writer or the high-level parser
   produced something sane.
6. **No silent success.** Unimplemented operations return
   `ZmdError::NotImplemented`; the CLI never reports a dummy success.
7. **Atomic replacement.** Creation and editing write to a temporary file in
   the destination directory and rename only after success. An existing archive
   is never destroyed by a failed operation.
8. **One validation path.** Archive opening and `ZmdArchive::validate_manifest`
   call the same function, so reference resolution, existing references,
   directory rejection and the media/companion STORE requirement cannot drift
   after `manifest_mut`.
9. **Limits before and during I/O.** Extraction pre-checks the declared size,
   compression ratio and remaining total, then re-checks the actual produced
   bytes before each chunk is written. `read_range` validates the entry type
   and offset and applies `max_read_range_bytes` before reserving memory.
10. **Identity, not paths, in the C ABI.** The FFI keeps a descriptor to the
    file it audited. Entry handles are `try_clone` duplicates read with
    positioned I/O (`pread`/`seek_read`), so they survive renames, path
    replacement and archive close, and have independent logical cursors.
11. **Declared size is enforced while reading.** The `zip` crate verifies CRC32
    at EOF but does not enforce the central-directory uncompressed size; the
    `EntryReader` rejects over- and under-production and reports EOF mismatch.

## Memory model

- Manifest: bounded by `Limits::max_manifest_bytes` (default 16 MiB).
- Entry index: one small record per entry, bounded by `Limits::max_entries`.
- I/O buffers: 256 KiB per active stream.
- `read_range`: at most `Limits::max_read_range_bytes` (default 64 MiB).
- No decompressed entry is buffered whole; extraction streams through a
  256 KiB buffer and a temporary file.
- Media: never resident; page cache is the OS's business.
- Compression: `zip`/`flate2` streaming state only.

`DirectEntry` and `EntryReader` add constant-size state per handle.

## Concurrency

`ZmdArchive` exposes `&mut self` for entry access, so Rust guarantees one
active entry handle per archive. Independent archives or `DirectEntry` values
can be used in parallel. The C ABI documents the same rule: one handle per
thread at a time, different handles may be concurrent. There is no global
state except the thread-local last-error slot in the FFI.

## Unsafe code

`zmd-core` has `#![forbid(unsafe_code)]`. `zmd-ffi` uses `unsafe` only at the C
boundary (raw pointers from the caller, `Box::into_raw`/`from_raw`, and
`CString` ownership). Every block has a `SAFETY` comment stating the caller
contract, and all entry points catch panics.

## Error model

`ZmdError` is a `thiserror` enum with variants for I/O, ZIP, JSON, manifest,
path safety, duplicates, collisions, limits, missing entries, unusable entries,
unsupported compression, encryption, split archives, integrity, unresolved
references, overwrite refusal, unsafe destinations and unimplemented
operations. The CLI maps variants to documented exit codes; the FFI maps them
to `zmd_status`.

## Deliberately out of scope

CHD decoding, ISO filesystem parsing, BIN/CUE to CHD conversion, emulation,
disc swapping, PDF/image rendering, network metadata, GUI and game-specific
logic. See the ZMD specification section 1.
