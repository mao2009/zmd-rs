//! Shared deterministic fixtures for the fuzz targets.
//!
//! The fixtures are built with zmd-core itself, so a target always starts from
//! a valid archive and fuzz input drives the *operations*, not just the parser.

use std::collections::BTreeMap;
use std::io::Cursor;

use serde_json::Map;
use zmd_core::manifest::{Game, Manifest, Media};
use zmd_core::writer::{EntryRole, WriteOptions, ZmdWriter};

pub const MEDIA_NAME: &str = "media/disc1.bin";
pub const DOC_NAME: &str = "docs/text.txt";

pub fn media_data() -> Vec<u8> {
    (0..64 * 1024).map(|i| (i % 251) as u8).collect()
}

pub fn document_data() -> Vec<u8> {
    b"the quick brown fox jumps over the lazy dog\n".repeat(4096)
}

fn manifest() -> Manifest {
    let mut titles = BTreeMap::new();
    titles.insert("en".to_string(), "Fuzz".to_string());
    Manifest {
        format: "ZMD".into(),
        version: "0.1.0-draft".into(),
        game: Game {
            platform: "ps1".into(),
            titles,
            alternative_titles: Map::new(),
            regions: vec![],
            languages: vec![],
            release_date: None,
            developers: vec![],
            publishers: vec![],
            genres: vec![],
            descriptions: Map::new(),
            product_codes: vec![],
            players: None,
            ratings: vec![],
            external_ids: Map::new(),
            extra: Map::new(),
        },
        media: vec![Media {
            id: "disc1".into(),
            media_type: "optical-disc".into(),
            format: "bin-cue".into(),
            entry: MEDIA_NAME.into(),
            files: vec![],
            sequence: Some(1),
            label: None,
            role: None,
            extra: Map::new(),
        }],
        manuals: vec![],
        assets: vec![],
        documents: vec![],
        dependencies: vec![],
        extensions: Map::new(),
        extra: Map::new(),
    }
}

pub fn build_archive() -> Vec<u8> {
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    let media = media_data();
    let doc = document_data();
    writer
        .add_entry(MEDIA_NAME, media.as_slice(), Some(media.len() as u64), EntryRole::Media)
        .unwrap();
    writer
        .add_entry(DOC_NAME, doc.as_slice(), Some(doc.len() as u64), EntryRole::Document)
        .unwrap();
    let (_, sink) = writer.finish().unwrap();
    sink.into_inner()
}
