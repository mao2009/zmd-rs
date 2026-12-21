//! Container matrix: many media formats, multi-disc sets, assets, manuals and
//! editor round-trips in one archive.
//!
//! All media are synthetic byte streams. zmd-core never interprets CHD, ISO,
//! IMG or CUE contents; this test verifies storage, references and direct
//! access as a container.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};

use serde_json::{json, Map};
use zmd_core::edit::{ArchiveEditor, EditOptions, EntrySource};
use zmd_core::extract::{extract_all, ExtractOptions};
use zmd_core::manifest::{Asset, Document, Game, Manifest, Manual, Media};
use zmd_core::verify::verify_archive;
use zmd_core::writer::{EntryRole, WriteOptions};
use zmd_core::ZmdArchive;

fn media(id: &str, format: &str, entry: &str, files: &[&str], seq: u32) -> Media {
    Media {
        id: id.into(),
        media_type: "optical-disc".into(),
        format: format.into(),
        entry: entry.into(),
        files: files.iter().map(|s| s.to_string()).collect(),
        sequence: Some(seq),
        label: Some(format!("Disc {seq}")),
        role: None,
        extra: Map::new(),
    }
}

fn sample(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

struct Fixture {
    entries: Vec<(String, Vec<u8>, EntryRole)>,
    manifest: Manifest,
}

fn fixture() -> Fixture {
    let cue1 = b"FILE \"disc1-a.bin\" BINARY\n  TRACK 01 MODE2/2352\n  INDEX 01 00:00:00\nFILE \"disc1-b.bin\" BINARY\n  TRACK 02 AUDIO\n  INDEX 01 00:00:00\n".to_vec();
    let bin1a = sample(300_000, 1);
    let bin1b = sample(120_000, 2);
    let bin2 = sample(250_000, 3);
    let chd1 = sample(180_000, 4);
    let chd2 = sample(190_000, 5);
    let iso = sample(200_000, 6);
    let img = sample(90_000, 7);
    let manual1 = sample(20_000, 8);
    let manual2 = sample(21_000, 9);
    let manual_pdf = sample(30_000, 10);
    let cover = sample(15_000, 11);
    let guide = sample(12_000, 12);

    let mut titles = BTreeMap::new();
    titles.insert("en".to_string(), "Matrix Game".to_string());
    titles.insert("ja".to_string(), "マトリクスゲーム".to_string());
    titles.insert("fr".to_string(), "Jeu Matrix".to_string());

    let media_list = vec![
        media(
            "disc1",
            "bin-cue",
            "media/disc1/disc1.cue",
            &[
                "media/disc1/disc1.cue",
                "media/disc1/disc1-a.bin",
                "media/disc1/disc1-b.bin",
            ],
            1,
        ),
        media(
            "disc2",
            "bin-cue",
            "media/disc2.bin",
            &["media/disc2.bin"],
            2,
        ),
        media("disc3", "chd", "media/disc3.chd", &["media/disc3.chd"], 3),
        media("disc4", "chd", "media/disc4.chd", &["media/disc4.chd"], 4),
        media("disc5", "iso", "media/disc5.iso", &["media/disc5.iso"], 5),
        media("disc6", "img", "media/disc6.img", &["media/disc6.img"], 6),
    ];

    let manifest = Manifest {
        format: "ZMD".into(),
        version: "0.1.0-draft".into(),
        game: Game {
            platform: "ps1".into(),
            titles,
            alternative_titles: Map::new(),
            regions: vec!["JP".into(), "US".into()],
            languages: vec!["ja".into(), "en".into()],
            release_date: Some("1999-01-01".into()),
            developers: vec!["Example".into()],
            publishers: vec!["Example".into()],
            genres: vec!["RPG".into()],
            descriptions: Map::new(),
            product_codes: vec!["SLPS-00001".into()],
            players: Some(json!(1)),
            ratings: vec![],
            external_ids: Map::new(),
            extra: Map::new(),
        },
        media: media_list,
        manuals: vec![
            Manual {
                id: "manual-ja".into(),
                language: Some("ja".into()),
                format: "image-sequence".into(),
                pages: vec!["manuals/ja/表紙.png".into(), "manuals/ja/0002.png".into()],
                entry: None,
                reading_direction: Some("rtl".into()),
                label: None,
                provenance: None,
                extra: Map::new(),
            },
            Manual {
                id: "manual-en".into(),
                language: Some("en".into()),
                format: "pdf".into(),
                pages: vec![],
                entry: Some("manuals/en/manual.pdf".into()),
                reading_direction: None,
                label: None,
                provenance: None,
                extra: Map::new(),
            },
        ],
        assets: vec![Asset {
            id: "cover".into(),
            entry: "images/cover-front.png".into(),
            role: Some("cover-front".into()),
            language: None,
            label: None,
            provenance: None,
            extra: Map::new(),
        }],
        documents: vec![Document {
            id: "guide".into(),
            entry: "docs/guide.txt".into(),
            role: Some("guide".into()),
            language: Some("en".into()),
            label: None,
            provenance: None,
            extra: Map::new(),
        }],
        dependencies: vec![json!({"kind": "bios", "name": "example"})],
        extensions: Map::from_iter([(
            "com.example.unknown".to_string(),
            json!({"keep": [1, 2, 3]}),
        )]),
        extra: Map::from_iter([("x-unknown".to_string(), json!({"preserve": true}))]),
    };

    let entries = vec![
        (
            "media/disc1/disc1.cue".to_string(),
            cue1,
            EntryRole::Companion,
        ),
        (
            "media/disc1/disc1-a.bin".to_string(),
            bin1a,
            EntryRole::Companion,
        ),
        (
            "media/disc1/disc1-b.bin".to_string(),
            bin1b,
            EntryRole::Companion,
        ),
        ("media/disc2.bin".to_string(), bin2, EntryRole::Media),
        ("media/disc3.chd".to_string(), chd1, EntryRole::Media),
        ("media/disc4.chd".to_string(), chd2, EntryRole::Media),
        ("media/disc5.iso".to_string(), iso, EntryRole::Media),
        ("media/disc6.img".to_string(), img, EntryRole::Media),
        (
            "manuals/ja/表紙.png".to_string(),
            manual1,
            EntryRole::Manual,
        ),
        (
            "manuals/ja/0002.png".to_string(),
            manual2,
            EntryRole::Manual,
        ),
        (
            "manuals/en/manual.pdf".to_string(),
            manual_pdf,
            EntryRole::Manual,
        ),
        (
            "images/cover-front.png".to_string(),
            cover,
            EntryRole::Asset,
        ),
        ("docs/guide.txt".to_string(), guide, EntryRole::Document),
    ];
    Fixture { entries, manifest }
}

fn write_fixture(path: &std::path::Path, f: &Fixture) {
    let mut writer = zmd_core::writer::ArchiveWriter::create(
        path,
        f.manifest.clone(),
        WriteOptions {
            force_zip64: true,
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    for (name, data, role) in &f.entries {
        writer
            .add_entry(name, data.as_slice(), Some(data.len() as u64), *role)
            .unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn container_matrix_roundtrip_and_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("matrix.zmd");
    let f = fixture();
    write_fixture(&path, &f);

    let mut archive = ZmdArchive::open(&path).unwrap();
    archive.validate_manifest().unwrap();
    assert_eq!(archive.manifest().media.len(), 6);
    assert_eq!(archive.probe().titles.len(), 3);
    let order: Vec<&str> = archive
        .manifest()
        .media
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(
        order,
        ["disc1", "disc2", "disc3", "disc4", "disc5", "disc6"]
    );
    let formats: Vec<&str> = archive
        .manifest()
        .media
        .iter()
        .map(|m| m.format.as_str())
        .collect();
    assert_eq!(formats, ["bin-cue", "bin-cue", "chd", "chd", "iso", "img"]);

    // Direct access to every primary media entry, including a multi-file CUE.
    for (name, data, _) in &f.entries {
        if !name.starts_with("media/") {
            continue;
        }
        let offset = data.len() as u64 / 2;
        let mut buf = [0u8; 2352];
        let n = archive.read_at(name, offset, &mut buf).unwrap();
        let end = (offset as usize + 2352).min(data.len());
        assert_eq!(n, end - offset as usize);
        assert_eq!(&buf[..n], &data[offset as usize..end], "{name}");
    }

    // A persistent handle supports seek + read.
    let mut reader = archive.open_entry("media/disc3.chd").unwrap();
    reader.seek(SeekFrom::Start(1000)).unwrap();
    let mut head = [0u8; 16];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head, &f.entries[4].1[1000..1016]);
    drop(reader);

    let report = verify_archive(&mut archive).unwrap();
    assert!(report.is_ok(), "{:?}", report.failures);
    drop(archive);

    // Extraction restores every byte.
    let out = dir.path().join("out");
    let mut archive = ZmdArchive::open(&path).unwrap();
    extract_all(&mut archive, &out, &ExtractOptions::default()).unwrap();
    for (name, data, _) in &f.entries {
        assert_eq!(&std::fs::read(out.join(name)).unwrap(), data, "{name}");
    }
    drop(archive);

    // Edit: replace one media, add one document, remove another.
    let new_img = sample(91_000, 42);
    let new_doc = b"new document".to_vec();
    std::fs::write(dir.path().join("new.img"), &new_img).unwrap();
    std::fs::write(dir.path().join("new.txt"), &new_doc).unwrap();

    let mut editor = ArchiveEditor::open(&path, EditOptions::default()).unwrap();
    editor
        .replace_entry(
            "media/disc6.img",
            EntrySource::File(dir.path().join("new.img")),
        )
        .unwrap();
    editor
        .add_entry(
            "docs/new.txt",
            EntrySource::File(dir.path().join("new.txt")),
            EntryRole::Document,
        )
        .unwrap();
    editor.manifest_mut().documents.push(Document {
        id: "new".into(),
        entry: "docs/new.txt".into(),
        role: None,
        language: None,
        label: None,
        provenance: None,
        extra: Map::new(),
    });
    editor.remove_entry("docs/guide.txt").unwrap();
    editor.manifest_mut().documents.retain(|d| d.id != "guide");
    editor.commit().unwrap();

    let mut archive = ZmdArchive::open(&path).unwrap();
    archive.validate_manifest().unwrap();
    assert_eq!(
        archive.read_range("media/disc6.img", 0, 10).unwrap(),
        &new_img[..10]
    );
    assert_eq!(archive.read_range("docs/new.txt", 0, 100).unwrap(), new_doc);
    assert_eq!(
        archive.manifest().extensions["com.example.unknown"],
        json!({"keep": [1, 2, 3]})
    );
    assert_eq!(
        archive.manifest().extra["x-unknown"],
        json!({"preserve": true})
    );
    assert!(verify_archive(&mut archive).unwrap().is_ok());
    drop(archive);

    // A failed edit leaves the original file untouched.
    let before = std::fs::read(&path).unwrap();
    let mut editor = ArchiveEditor::open(&path, EditOptions::default()).unwrap();
    editor
        .manifest_mut()
        .media
        .push(media("bad", "pdf", "manuals/en/manual.pdf", &[], 9));
    assert!(editor.commit().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
