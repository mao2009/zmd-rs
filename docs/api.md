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
| `EntryReader<'_, R>` | One entry handle. `Read`; `Seek` for STORE; `Seek` returns `Unsupported` for DEFLATE. |
| `DirectEntry<R>` | Owned bounded `Read + Seek` over a byte range; independent of the archive. |
| `Manifest` and friends | Typed manifest model with `extra` maps for unknown fields. |
| `Limits` | Configurable resource limits (`default()` / `strict()`). |
| `ZmdError` | Structured error enum. |

`read_at(name, offset, buf)` and `read_range(name, offset, len)` open a short
lived handle per call. For a hot loop, keep an `EntryReader` and seek it.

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
DEFLATE for non-media, overwrite, limits, timestamp and forced ZIP64.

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
manifest change that would orphan a reference is rejected unless
`EditOptions::allow_orphan_references` is set.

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

`EntryDigest` contains CRC32 (expected/actual) and SHA-256. SHA-256 is not stored
in the manifest because the draft does not define a field for it.

## Error handling

`ZmdError` distinguishes manifest problems, unsafe paths, limits, duplicates,
collisions, integrity failures, unsupported versions/compression, encryption,
split archives, unresolved references, overwrite refusal and I/O. Match on the
variant rather than parsing strings.
