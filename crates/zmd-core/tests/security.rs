//! Negative/security tests built from handcrafted ZIP structures.
//!
//! The `zip` crate refuses to write several hostile structures (duplicate
//! names, symlinks with arbitrary modes, overlapping ranges), so these tests
//! assemble raw ZIP bytes. This also serves as an independent check that the
//! audit does not merely trust the writer used elsewhere.

use std::io::Cursor;

use zmd_core::reader::ZmdArchive;
use zmd_core::{Limits, ZmdError};

#[derive(Clone)]
struct MiniEntry {
    name: &'static str,
    data: &'static [u8],
    flags: u16,
    method: u16,
    external_attr: u32,
    /// Override the local header offset recorded in the central directory.
    local_offset_override: Option<u32>,
    /// Override the name written in the local header.
    local_name: Option<&'static str>,
    /// Override the CRC in the central directory.
    crc_override: Option<u32>,
    /// Override compressed size in both headers.
    compressed_override: Option<u32>,
    /// Override uncompressed size in both headers.
    uncompressed_override: Option<u32>,
    /// Emit a ZIP64 extra field declaring this size for both sizes.
    zip64_size: Option<u64>,
}

impl MiniEntry {
    fn file(name: &'static str, data: &'static [u8]) -> Self {
        Self {
            name,
            data,
            flags: 0,
            method: 0,
            external_attr: 0o100644 << 16,
            local_offset_override: None,
            local_name: None,
            crc_override: None,
            compressed_override: None,
            uncompressed_override: None,
            zip64_size: None,
        }
    }

    fn sizes(&self) -> (u32, u32) {
        match self.zip64_size {
            Some(_) => (u32::MAX, u32::MAX),
            None => (
                self.compressed_override.unwrap_or(self.data.len() as u32),
                self.uncompressed_override.unwrap_or(self.data.len() as u32),
            ),
        }
    }

    /// ZIP64 extended-information extra field (uncompressed, compressed).
    fn extra(&self) -> Vec<u8> {
        match self.zip64_size {
            Some(size) => {
                let mut v = Vec::new();
                v.extend_from_slice(&0x0001u16.to_le_bytes());
                v.extend_from_slice(&16u16.to_le_bytes());
                v.extend_from_slice(&size.to_le_bytes());
                v.extend_from_slice(&size.to_le_bytes());
                v
            }
            None => Vec::new(),
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(data);
    h.finalize()
}

fn mini_zip(entries: &[MiniEntry], eocd_entries_override: Option<u16>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut offsets = Vec::new();
    for e in entries {
        offsets.push(out.len() as u32);
        let crc = e.crc_override.unwrap_or_else(|| crc32(e.data));
        let local_name = e.local_name.unwrap_or(e.name).as_bytes();
        let (compressed, uncompressed) = e.sizes();
        let extra = e.extra();
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&e.flags.to_le_bytes());
        out.extend_from_slice(&e.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed.to_le_bytes());
        out.extend_from_slice(&uncompressed.to_le_bytes());
        out.extend_from_slice(&(local_name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        out.extend_from_slice(local_name);
        out.extend_from_slice(&extra);
        out.extend_from_slice(e.data);
    }
    let cd_start = out.len() as u32;
    for (i, e) in entries.iter().enumerate() {
        let crc = e.crc_override.unwrap_or_else(|| crc32(e.data));
        let name = e.name.as_bytes();
        let (compressed, uncompressed) = e.sizes();
        let extra = e.extra();
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&0x031Eu16.to_le_bytes()); // made by unix
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&e.flags.to_le_bytes());
        out.extend_from_slice(&e.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x21u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed.to_le_bytes());
        out.extend_from_slice(&uncompressed.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment
        out.extend_from_slice(&0u16.to_le_bytes()); // disk
        out.extend_from_slice(&0u16.to_le_bytes()); // internal
        out.extend_from_slice(&e.external_attr.to_le_bytes());
        out.extend_from_slice(&e.local_offset_override.unwrap_or(offsets[i]).to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&extra);
    }
    let cd_size = out.len() as u32 - cd_start;
    let count = eocd_entries_override.unwrap_or(entries.len() as u16);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn open(bytes: Vec<u8>) -> Result<ZmdArchive<Cursor<Vec<u8>>>, ZmdError> {
    ZmdArchive::from_source(Cursor::new(bytes), Limits::default())
}

#[test]
fn handcrafted_zip_is_accepted_by_audit() {
    // No manifest: rejected as NotZmd, but only after the ZIP audit succeeded.
    let bytes = mini_zip(&[MiniEntry::file("a.bin", b"hello")], None);
    let err = open(bytes).err().unwrap();
    assert!(matches!(err, ZmdError::NotZmd(_)), "{err:?}");
}

#[test]
fn duplicate_entries_rejected() {
    let bytes = mini_zip(
        &[
            MiniEntry::file("a.bin", b"one"),
            MiniEntry::file("a.bin", b"two"),
        ],
        None,
    );
    let err = open(bytes).err().unwrap();
    assert!(matches!(err, ZmdError::DuplicateEntry(_)), "{err:?}");
}

#[test]
fn parent_path_rejected() {
    let bytes = mini_zip(&[MiniEntry::file("../evil", b"x")], None);
    let err = open(bytes).err().unwrap();
    assert!(matches!(err, ZmdError::UnsafePath { .. }), "{err:?}");
}

#[test]
fn absolute_path_rejected() {
    let bytes = mini_zip(&[MiniEntry::file("/etc/passwd", b"x")], None);
    assert!(matches!(
        open(bytes).err().unwrap(),
        ZmdError::UnsafePath { .. }
    ));
}

#[test]
fn symlink_entry_rejected() {
    let mut e = MiniEntry::file("link", b"/etc/passwd");
    e.external_attr = 0o120777 << 16;
    let bytes = mini_zip(&[e], None);
    let err = open(bytes).err().unwrap();
    assert!(matches!(err, ZmdError::UnsafePath { .. }), "{err:?}");
}

#[test]
fn symlink_with_zip64_huge_declared_size_is_rejected() {
    // RUSTSEC-2026-0429: zip's extract() preallocated a symlink-target buffer
    // from the attacker-controlled declared size. zmd-rs never calls that API,
    // and the audit rejects the symlink from the central directory before any
    // size-based allocation happens.
    let mut e = MiniEntry::file("link", b"");
    e.external_attr = 0o120777 << 16;
    e.zip64_size = Some(1 << 62);
    let bytes = mini_zip(&[e], None);
    let err = open(bytes).err().unwrap();
    assert!(matches!(err, ZmdError::UnsafePath { .. }), "{err:?}");
}

#[test]
fn encrypted_entry_rejected() {
    let mut e = MiniEntry::file("a.bin", b"x");
    e.flags = 1;
    let bytes = mini_zip(&[e], None);
    assert!(matches!(open(bytes).err().unwrap(), ZmdError::Encrypted(_)));
}

#[test]
fn unsupported_method_rejected() {
    let mut e = MiniEntry::file("a.bin", b"x");
    e.method = 12;
    let bytes = mini_zip(&[e], None);
    assert!(matches!(
        open(bytes).err().unwrap(),
        ZmdError::UnsupportedCompression { .. }
    ));
}

#[test]
fn local_central_name_mismatch_rejected() {
    let mut e = MiniEntry::file("a.bin", b"x");
    e.local_name = Some("b.bin");
    let bytes = mini_zip(&[e], None);
    let err = open(bytes).err().unwrap();
    assert!(matches!(err, ZmdError::Zip(_)), "{err:?}");
}

#[test]
fn overlapping_entries_rejected() {
    let mut second = MiniEntry::file("b.bin", b"second");
    second.local_offset_override = Some(0); // points at first local header
    let bytes = mini_zip(&[MiniEntry::file("a.bin", b"first-data"), second], None);
    let err = open(bytes).err().unwrap();
    assert!(matches!(err, ZmdError::Zip(_)), "{err:?}");
}

#[test]
fn entry_count_mismatch_rejected() {
    // EOCD claims 2 entries but only one central directory record exists.
    let bytes = mini_zip(&[MiniEntry::file("a.bin", b"x")], Some(2));
    assert!(open(bytes).is_err());
}

#[test]
fn store_size_mismatch_rejected() {
    // A STORE entry whose compressed and uncompressed sizes differ is
    // malformed and could break bounded reads if trusted.
    let mut e = MiniEntry::file("a.bin", b"data");
    e.compressed_override = Some(4);
    e.uncompressed_override = Some(4096);
    let bytes = mini_zip(&[e], None);
    let err = open(bytes).err().unwrap();
    assert!(matches!(err, ZmdError::Zip(_)), "{err:?}");
}

#[test]
fn central_crc_mismatch_is_detected_by_verify() {
    // Build a real ZMD archive, then flip a media data byte.
    use serde_json::Map;
    use zmd_core::manifest::{Game, Manifest, Media};
    use zmd_core::verify::verify_archive;
    use zmd_core::writer::{EntryRole, WriteOptions, ZmdWriter};

    let media = Media {
        id: "d1".into(),
        media_type: "optical-disc".into(),
        format: "iso".into(),
        entry: "media.bin".into(),
        files: vec![],
        sequence: None,
        label: None,
        role: None,
        extra: Map::new(),
    };
    let manifest = Manifest {
        format: "ZMD".into(),
        version: "0.1.0-draft".into(),
        game: Game {
            platform: "ps1".into(),
            titles: [("en".to_string(), "T".to_string())].into_iter().collect(),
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
        media: vec![media],
        manuals: vec![],
        assets: vec![],
        documents: vec![],
        dependencies: vec![],
        extensions: Map::new(),
        extra: Map::new(),
    };
    let data = vec![7u8; 4096];
    let mut writer =
        ZmdWriter::new(Cursor::new(Vec::new()), manifest, WriteOptions::default()).unwrap();
    writer
        .add_entry(
            "media.bin",
            data.as_slice(),
            Some(data.len() as u64),
            EntryRole::Media,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();
    let mut bytes = sink.into_inner();
    // Corrupt the middle of the stored media data.
    let pos = bytes.windows(16).position(|w| w == &[7u8; 16][..]).unwrap();
    bytes[pos + 5] ^= 0xff;
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let report = verify_archive(&mut archive).unwrap();
    assert!(!report.is_ok());
    assert!(report.failures.iter().any(|f| f.name == "media.bin"));
}
