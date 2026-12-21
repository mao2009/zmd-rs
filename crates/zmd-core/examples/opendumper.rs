//! OpenDumper integration example (synthetic data).
//!
//! OpenDumper produces dumped media (BIN/CUE today, CHD later). This example
//! shows how a dumper can package its output into a ZMD archive without
//! converting media, without loading images into memory, and with a
//! post-write validation + SHA-256 report that can be surfaced to the user.
//!
//! Run with:
//!   cargo run -p zmd-core --example opendumper
//!
//! The files are synthetic; this is not a real-media test.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use zmd_core::manifest::{Game, Manifest, Media};
use zmd_core::verify::{verify_archive, verify_entry, VerifyReport};
use zmd_core::writer::{ArchiveWriter, EntryRole, WriteOptions};
use zmd_core::ZmdArchive;

/// One dumped media set.
pub struct DumpedMedia {
    /// Stable id, e.g. `disc1`.
    pub id: String,
    /// Media format identifier (`bin-cue`, `chd`, `iso`, ...).
    pub format: String,
    /// Primary file (CUE for BIN/CUE, CHD for CHD).
    pub primary: PathBuf,
    /// Companion files referenced by the primary file.
    pub companions: Vec<PathBuf>,
}

/// Package a dump into a ZMD archive.
///
/// Returns the verification report so the caller can show per-entry SHA-256
/// digests. Media bytes are streamed from disk and never buffered whole.
pub fn package_dump(
    output: &Path,
    titles: BTreeMap<String, String>,
    platform: &str,
    media: &[DumpedMedia],
) -> zmd_core::Result<VerifyReport> {
    let mut manifest_media = Vec::new();
    for disc in media {
        let dir = format!("media/{}", disc.id);
        let entry = format!("{dir}/{}", file_name(&disc.primary));
        let mut files = vec![entry.clone()];
        for companion in &disc.companions {
            files.push(format!("{dir}/{}", file_name(companion)));
        }
        manifest_media.push(Media {
            id: disc.id.clone(),
            media_type: "optical-disc".into(),
            format: disc.format.clone(),
            entry,
            files,
            sequence: Some(manifest_media.len() as u32 + 1),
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
            regions: vec![],
            languages: vec![],
            release_date: None,
            developers: vec![],
            publishers: vec![],
            genres: vec![],
            descriptions: Default::default(),
            product_codes: vec![],
            players: None,
            ratings: vec![],
            external_ids: Default::default(),
            extra: Default::default(),
        },
        media: manifest_media,
        manuals: vec![],
        assets: vec![],
        documents: vec![],
        dependencies: vec![],
        extensions: Default::default(),
        extra: Default::default(),
    };

    let mut writer = ArchiveWriter::create(
        output,
        manifest,
        WriteOptions {
            overwrite: false,
            ..WriteOptions::default()
        },
    )?;
    for disc in media {
        let dir = format!("media/{}", disc.id);
        writer.add_file(
            &format!("{dir}/{}", file_name(&disc.primary)),
            &disc.primary,
            EntryRole::Media,
        )?;
        for companion in &disc.companions {
            writer.add_file(
                &format!("{dir}/{}", file_name(companion)),
                companion,
                EntryRole::Companion,
            )?;
        }
    }
    writer.finish()?;

    // Re-open and verify what was just written: a successful write is not the
    // same thing as verified data.
    let mut archive = ZmdArchive::open(output)?;
    archive.validate_manifest()?;
    let report = verify_archive(&mut archive)?;
    if !report.is_ok() {
        return Err(zmd_core::ZmdError::Integrity {
            name: "archive".into(),
            detail: format!("{} entries failed verification", report.failures.len()),
        });
    }
    // Also verify the manifest entry digest explicitly.
    let _manifest_digest = verify_entry(&mut archive, zmd_core::MANIFEST_ENTRY)?;
    Ok(report)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "entry".into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bin = dir.path().join("disc1.bin");
    let cue = dir.path().join("disc1.cue");
    let chd = dir.path().join("disc2.chd");
    std::fs::File::create(&bin)?.write_all(&vec![0x5au8; 512 * 1024])?;
    std::fs::write(&cue, b"FILE \"disc1.bin\" BINARY\n  TRACK 01 MODE2/2352\n")?;
    std::fs::File::create(&chd)?.write_all(&vec![0xa5u8; 256 * 1024])?;

    let mut titles = BTreeMap::new();
    titles.insert("en".to_string(), "Synthetic Demo".to_string());
    titles.insert("ja".to_string(), "合成デモ".to_string());

    let output = dir.path().join("demo.zmd");
    let media = vec![
        DumpedMedia {
            id: "disc1".into(),
            format: "bin-cue".into(),
            primary: cue.clone(),
            companions: vec![bin.clone()],
        },
        DumpedMedia {
            id: "disc2".into(),
            format: "chd".into(),
            primary: chd.clone(),
            companions: vec![],
        },
    ];
    let report = package_dump(&output, titles, "ps1", &media)?;
    for entry in &report.entries {
        println!("{}  {}  {} bytes", entry.sha256, entry.name, entry.size);
    }
    println!("wrote {}", output.display());
    Ok(())
}
