# Rust API guide

`zmd-core` is the only library crate; `zmd-cli` and `zmd-ffi` are consumers.
Full rustdoc: `cargo doc -p zmd-core --no-deps --open`.

## Reading

```rust
use zmd_core::ZmdArchive;

fn main() -> zmd_core::Result<()> {
    let mut archive = ZmdArchive::open("game.zmd")?;

    let probe = archive.probe();
    println!("{} / {} / {} media", probe.title, probe.platform, probe.media_count);

    for media in &archive.manifest().media {
        println!("{} {} {}", media.id, media.format, media.entry);
    }

    // Streaming read (works for STORE and DEFLATE).
    let mut out = std::io::sink();
    archive.extract_entry("media/disc1.bin", &mut out)?;

    // Bounded random access (STORE only).
    let sector = archive.read_range("media/disc1.bin", 2048 * 16, 2352)?;
    println!("{} bytes", sector.len());
    Ok(())
}
```

Key types:

| Type | Meaning |
| --- | --- |
| `ZmdArchive<R: Read + Seek>` | Open archive. `ZmdArchive::open(path)` for files, `from_source(reader, limits)` otherwise. |
| `ProbeInfo` | `format`, `spec_version`, `platform`, `titles`, `title`, `media_count`, `media_formats`, `manifest_entry`. |
| `EntryInfo` | Per-entry metadata (`name`, `size`, `compressed_size`, `method`, `crc32`, `is_dir`, `unix_mode`, `is_seekable`). |
| `EntryReader<'_, R>` | One entry handle. `Read`; `Seek` for STORE; `Seek` returns `Unsupported` for DEFLATE. After an unrecoverable error it is poisoned: further reads (including zero-length ones) and seeks return an error instead of data or EOF. `Interrupted`/`WouldBlock` are retryable and do not poison it. |
| `DirectEntry<R>` | Owned bounded `Read + Seek` over a byte range; independent of the archive. |
| `Manifest` and friends | Typed manifest model with `extra` maps for unknown fields. |
| `Limits` | Configurable resource limits (`default()` / `strict()`), including `max_read_range_bytes` and `max_entry_uncompressed`. |
| `ZmdError` | Structured error enum. `ZmdError::Zip` carries the ZMD-owned `ZipError`, not a `zip` type. |

`read_at(name, offset, buf)` and `read_range(name, offset, len)` open a short
lived handle per call. For a hot loop, keep an `EntryReader` and seek it.

`read_range` validates the entry type and offset, then bounds the allocation by
`Limits::max_read_range_bytes` (default 64 MiB, 8 MiB in the strict profile)
before reserving memory. It refuses DEFLATE entries and directory entries, and
returns an empty result exactly at EOF. `read_at` and `DirectEntry` are
unchanged fast paths that use a caller-provided buffer.

Use `open_entry_with_limits(name, limits)` when a caller needs a stricter
decompression profile than the one used to open the archive. Both the archive
limits and the supplied limits apply.

## Writing

```rust
use zmd_core::manifest::Manifest;
use zmd_core::writer::{ArchiveWriter, EntryRole, WriteOptions};

fn package(manifest: Manifest) -> zmd_core::Result<()> {
    let mut writer = ArchiveWriter::create(
        "game.zmd",
        manifest,
        WriteOptions { overwrite: false, ..WriteOptions::default() },
    )?;
    writer.add_file("media/disc1.chd", "disc1.chd", EntryRole::Media)?;
    writer.add_file("media/disc1.cue", "disc1.cue", EntryRole::Companion)?;
    writer.add_file("manuals/manual.pdf", "manual.pdf", EntryRole::Manual)?;
    writer.finish()?;
    Ok(())
}
```

`ZmdWriter<W: Write + Seek>` is the generic layer; `ArchiveWriter` adds atomic
file publication. Media/companion roles force STORE. `WriteOptions` controls
DEFLATE for non-media, overwrite, limits, timestamp (`Option<Timestamp>`) and
forced ZIP64. `Timestamp` is a validated DOS/ZIP wall-clock value with
two-second precision; `Timestamp::default()` is 1980-01-01 00:00:00.
`add_entry_with_method(..., Some(Method::Deflated))` preserves an existing
entry's compression when an editor copies it (media still becomes STORE).

## Backend boundary

The default public API does not name types from the `zip` crate. `Timestamp`
and `ZipError` are ZMD-owned; conversions to and from the ZIP layer happen
inside `zmd-core`.

`ZmdArchive::into_zip()` exposes the raw `zip` reader only with the
non-default `raw-zip` feature. It is an extension API outside the
compatibility guarantees; prefer `open_entry`, `read_at`, `read_range` or
`stored_span`. See `docs/migration-0.2.md`.

## Editing

```rust
use zmd_core::edit::{ArchiveEditor, EditOptions, EntrySource};

fn edit() -> zmd_core::Result<()> {
    let mut editor = ArchiveEditor::open("game.zmd", EditOptions::default())?;
    editor.manifest_mut().game.platform = "ps2".into();
    editor.add_entry("docs/new.txt", EntrySource::File("new.txt".into()),
                     zmd_core::writer::EntryRole::Document)?;
    editor.remove_entry("docs/old.txt")?;
    editor.commit()?;
    Ok(())
}
```

The editor rebuilds the archive and replaces it atomically. A removal or
manifest change that would orphan a reference is always rejected. A manifest change that would turn
an existing DEFLATE entry into media or a companion is also rejected unless the
entry is replaced in the same edit.

`ZmdArchive::manifest_mut` may leave the manifest temporarily invalid; call
`validate_manifest(&mut self)` (the same checks as opening an archive,
including STORE requirements and directory references) before use. Opening an
archive always validates.

## Extraction

```rust
use zmd_core::extract::{extract_all, ExtractOptions};

fn unpack() -> zmd_core::Result<()> {
    let mut archive = zmd_core::ZmdArchive::open("game.zmd")?;
    let report = extract_all(&mut archive, "out", &ExtractOptions::default())?;
    println!("{} files, {} bytes", report.files.len(), report.bytes);
    Ok(())
}
```

## Verification

```rust
use zmd_core::verify::verify_archive;

fn main() -> zmd_core::Result<()> {
    let mut archive = zmd_core::ZmdArchive::open("game.zmd")?;
    let report = verify_archive(&mut archive)?;
    for failure in &report.failures {
        eprintln!("{}: {}", failure.name, failure.reason);
    }
    Ok(())
}
```

Extraction applies `ExtractOptions::limits` to the declared size, compression
ratio and cumulative output *before* writing each chunk, and the archive's own
limits still apply. File extraction goes through a temporary file in the target
directory and is persisted only on success, so an existing target is preserved
on failure. `extract_all` is not transactional: entries already persisted before
a later failure remain (documented partial-success semantics).

`EntryDigest` contains CRC32 (expected/actual) and SHA-256. SHA-256 is not stored
in the manifest because the draft does not define a field for it.

## Error handling

`ZmdError` distinguishes manifest problems, unsafe paths, limits, duplicates,
collisions, integrity failures, unsupported versions/compression, encryption,
split archives, unresolved references, overwrite refusal and I/O. Match on the
variant rather than parsing strings.
