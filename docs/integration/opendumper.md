# OpenDumper integration guide

OpenDumper (<https://github.com/mao2009/OpenDumper>) is the first intended
producer of ZMD archives. This document describes the integration without
modifying OpenDumper's code.

## Current OpenDumper state (as observed)

At OpenDumper commit `e998c13` (v0.1.0 MVP):

- `dump` writes `bin-toc` and `bin-cue` output (cdrdao based).
- `inspect --input`, `doctor`, `drives` are implemented.
- CHD output is not implemented (tracked upstream, see OpenDumper issue #38).
- The workspace is Rust 2024, MSRV 1.88, `unsafe_code = "deny"`.

zmd-rs is Rust 2021 with the same MSRV and also forbids unsafe in its core, so
it can be added as a normal path/git dependency.

## What OpenDumper can do today

Package a dumped BIN/CUE set (and any already-existing CHD/ISO files) without
converting media:

```rust
use std::collections::BTreeMap;
use zmd_core::manifest::{Game, Manifest, Media};
use zmd_core::writer::{ArchiveWriter, EntryRole, WriteOptions};
use zmd_core::verify::verify_archive;
use zmd_core::ZmdArchive;

fn package(
    output: &std::path::Path,
    titles: BTreeMap<String, String>,
    platform: &str,
    discs: &[(String, String, std::path::PathBuf, Vec<std::path::PathBuf>)],
) -> zmd_core::Result<()> {
    let mut media = Vec::new();
    for (i, (id, format, primary, companions)) in discs.iter().enumerate() {
        let dir = format!("media/{id}");
        let entry = format!("{dir}/{}", primary.file_name().unwrap().to_string_lossy());
        let mut files = vec![entry.clone()];
        for c in companions {
            files.push(format!("{dir}/{}", c.file_name().unwrap().to_string_lossy()));
        }
        media.push(Media {
            id: id.clone(),
            media_type: "optical-disc".into(),
            format: format.clone(),
            entry,
            files,
            sequence: Some(i as u32 + 1),
            label: None,
            role: None,
            extra: Default::default(),
        });
    }
    let manifest = Manifest {
        format: "ZMD".into(),
        version: "0.1.0-draft".into(),
        game: Game {
            platform: platform.into(),
            titles,
            alternative_titles: Default::default(),
            regions: vec![], languages: vec![], release_date: None,
            developers: vec![], publishers: vec![], genres: vec![],
            descriptions: Default::default(), product_codes: vec![],
            players: None, ratings: vec![], external_ids: Default::default(),
            extra: Default::default(),
        },
        media,
        manuals: vec![], assets: vec![], documents: vec![],
        dependencies: vec![], extensions: Default::default(), extra: Default::default(),
    };

    let mut writer = ArchiveWriter::create(
        output, manifest,
        WriteOptions { overwrite: false, ..WriteOptions::default() },
    )?;
    for (id, _format, primary, companions) in discs {
        let dir = format!("media/{id}");
        writer.add_file(
            &format!("{dir}/{}", primary.file_name().unwrap().to_string_lossy()),
            primary, EntryRole::Media)?;
        for c in companions {
            writer.add_file(
                &format!("{dir}/{}", c.file_name().unwrap().to_string_lossy()),
                c, EntryRole::Companion)?;
        }
    }
    writer.finish()?;

    // A successful write is not verified data.
    let mut archive = ZmdArchive::open(output)?;
    archive.validate_manifest()?;
    let report = verify_archive(&mut archive)?;
    if !report.is_ok() {
        return Err(zmd_core::ZmdError::Integrity {
            name: "archive".into(),
            detail: format!("{} entries failed", report.failures.len()),
        });
    }
    Ok(())
}
```

A runnable synthetic version is
`crates/zmd-core/examples/opendumper.rs`:

```sh
cargo run -p zmd-core --example opendumper
```

It packages a CUE+BIN pair and a CHD file, prints per-entry SHA-256, and does
not read any media image into memory. `add_file` streams from disk.

## Suggested OpenDumper API shape

- `opendumper-core`: a `zmd` module exposing `package_dump(...)` with typed
  dump metadata, returning per-entry digests and a validation report.
- `opendumper-cli`: `convert --format zmd` (or `archive`) with `--json`.
  CHD input can be packaged as an opaque file as soon as the dumper can produce
  or import one; ZMD does not require conversion.
- Errors map `ZmdError` variants to OpenDumper's error model, never to a silent
  success.
- Progress reporting comes from a counting reader passed to
  `ZmdWriter::add_entry`; zmd-core does no UI.

## OpenDumper-side work

Tracked in OpenDumper issue
[#59](https://github.com/mao2009/OpenDumper/issues/59), not here:

- Add `zmd-core` dependency and a ZMD packaging module.
- Wire CLI output selection and JSON output.
- Extend `inspect` to recognize `.zmd` (via `ZmdArchive::probe`, not the
  extension).
- Add acceptance tests with synthetic BIN/CUE and CHD files.

zmd-rs does not modify OpenDumper. The integration issue is filed in the
OpenDumper repository.
