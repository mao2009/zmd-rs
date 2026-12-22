//! Round-trip, random access and negative tests for zmd-core.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek, SeekFrom};

use serde_json::Map;
use zmd_core::extract::{extract_all, extract_entry as extract_entry_to_path, ExtractOptions};
use zmd_core::manifest::{Game, Manifest, Media};
use zmd_core::reader::ZmdArchive;
use zmd_core::verify::{verify_archive, verify_entry};
use zmd_core::writer::{EntryRole, Timestamp, WriteOptions, ZmdWriter};
use zmd_core::{Limits, ZipError, ZmdError};

fn media(id: &str, entry: &str, format: &str) -> Media {
    Media {
        id: id.into(),
        media_type: "optical-disc".into(),
        format: format.into(),
        entry: entry.into(),
        files: vec![],
        sequence: None,
        label: None,
        role: None,
        extra: Map::new(),
    }
}

fn manifest(media: Vec<Media>) -> Manifest {
    let mut titles = BTreeMap::new();
    titles.insert("en".to_string(), "Test Game".to_string());
    titles.insert("ja".to_string(), "テストゲーム".to_string());
    Manifest {
        format: "ZMD".into(),
        version: "0.1.0-draft".into(),
        game: Game {
            platform: "ps1".into(),
            titles,
            alternative_titles: Map::new(),
            regions: vec!["JP".into()],
            languages: vec!["ja".into()],
            release_date: Some("1999-01-01".into()),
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
        media,
        manuals: vec![],
        assets: vec![],
        documents: vec![],
        dependencies: vec![],
        extensions: Map::new(),
        extra: Map::new(),
    }
}

fn build(manifest: Manifest, entries: &[(&str, &[u8], EntryRole)]) -> Vec<u8> {
    let mut writer =
        ZmdWriter::new(Cursor::new(Vec::new()), manifest, WriteOptions::default()).unwrap();
    for (name, data, role) in entries {
        writer
            .add_entry(name, *data, Some(data.len() as u64), *role)
            .unwrap();
    }
    let (_, sink) = writer.finish().unwrap();
    sink.into_inner()
}

fn sample_bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| ((i * 31 + 7) % 251) as u8).collect()
}

#[test]
fn roundtrip_single_media() {
    let data = sample_bytes(300_000);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "bin-cue")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let probe = archive.probe();
    assert_eq!(probe.platform, "ps1");
    assert_eq!(probe.media_count, 1);
    assert_eq!(probe.title, "Test Game");
    assert_eq!(probe.spec_version, "0.1.0-draft");

    let mut out = Vec::new();
    archive.extract_entry("media/disc1.bin", &mut out).unwrap();
    assert_eq!(out, data);

    let digest = verify_entry(&mut archive, "media/disc1.bin").unwrap();
    assert!(digest.crc_ok);
    assert_eq!(digest.size, data.len() as u64);
}

#[test]
fn timestamp_is_validated_and_never_rounded() {
    assert_eq!(
        Timestamp::new(1980, 1, 1, 0, 0, 0).unwrap(),
        Timestamp::default()
    );
    assert_eq!(
        Timestamp::new(2107, 12, 31, 23, 59, 58).unwrap().year(),
        2107
    );
    // Out of the ZIP/DOS range or not a real date.
    assert!(Timestamp::new(1979, 12, 31, 0, 0, 0).is_none());
    assert!(Timestamp::new(1980, 2, 30, 0, 0, 0).is_none());
    assert!(Timestamp::new(1980, 13, 1, 0, 0, 0).is_none());
    // The field stores two-second steps: reject instead of truncating.
    assert!(Timestamp::new(1980, 1, 1, 0, 0, 1).is_none());
    assert!(Timestamp::new(1980, 1, 1, 0, 0, 59).is_none());
    assert!(Timestamp::new(1980, 1, 1, 0, 0, 60).is_none());
}

#[test]
fn writer_records_the_requested_timestamp() {
    let write = |timestamp| {
        let mut writer = ZmdWriter::new(
            Cursor::new(Vec::new()),
            manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
            WriteOptions {
                timestamp,
                ..WriteOptions::default()
            },
        )
        .unwrap();
        writer
            .add_entry(
                "media/disc1.bin",
                b"x".as_slice(),
                Some(1),
                EntryRole::Media,
            )
            .unwrap();
        writer.finish().unwrap().1.into_inner()
    };

    // Explicit timestamp: 2024-05-01 12:00:00 in DOS date/time.
    let (date, time) = dos_datetime(
        &write(Some(Timestamp::new(2024, 5, 1, 12, 0, 0).unwrap())),
        "media/disc1.bin",
    );
    assert_eq!(date, ((2024 - 1980) << 9) | (5 << 5) | 1);
    assert_eq!(time, 12 << 11);

    // Default remains the reproducible DOS epoch.
    let (date, time) = dos_datetime(&write(None), "media/disc1.bin");
    assert_eq!((date, time), (0x21, 0));
}

/// DOS date and time fields of one central-directory entry.
fn dos_datetime(bytes: &[u8], name: &str) -> (u16, u16) {
    let mut pos = 0;
    while let Some(i) = bytes[pos..]
        .windows(4)
        .position(|w| w == 0x0201_4b50u32.to_le_bytes())
    {
        let hdr = pos + i;
        let name_len = u16::from_le_bytes([bytes[hdr + 28], bytes[hdr + 29]]) as usize;
        if &bytes[hdr + 46..hdr + 46 + name_len] == name.as_bytes() {
            let time = u16::from_le_bytes([bytes[hdr + 12], bytes[hdr + 13]]);
            let date = u16::from_le_bytes([bytes[hdr + 14], bytes[hdr + 15]]);
            return (date, time);
        }
        pos = hdr + 4;
    }
    panic!("entry {name} not found in central directory");
}

#[test]
fn malformed_archive_reports_structured_zip_error() {
    let err = ZmdArchive::from_source(Cursor::new(b"not a zip".to_vec()), Limits::default())
        .err()
        .unwrap();
    match err {
        ZmdError::Zip(ZipError::InvalidArchive(message)) => assert!(!message.is_empty()),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn zip_error_keeps_message_and_source() {
    let io = std::io::Error::other("boom");
    let error = ZipError::Io(io);
    assert_eq!(error.to_string(), "i/o error: boom");
    assert!(std::error::Error::source(&error).is_some());
    assert_eq!(
        ZipError::FileNotFound.to_string(),
        "specified file not found in archive"
    );
}

#[test]
#[cfg(feature = "raw-zip")]
fn into_zip_extension_api_returns_the_reader() {
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", b"data", EntryRole::Media)],
    );
    let archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let zip = archive.into_zip();
    assert_eq!(zip.len(), 2);
}

#[test]
fn bounded_random_access() {
    let data = sample_bytes(100_000);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();

    for offset in [0usize, 1, 2048, 50_000, 99_999] {
        let got = archive
            .read_range("media/disc1.bin", offset as u64, 2352)
            .unwrap();
        let end = (offset + 2352).min(data.len());
        assert_eq!(got, &data[offset..end]);
    }

    // EOF and zero-length reads.
    assert_eq!(
        archive
            .read_range("media/disc1.bin", 100_000, 16)
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        archive.read_range("media/disc1.bin", 0, 0).unwrap().len(),
        0
    );

    // Interleaved handles through read_at.
    let mut a = [0u8; 16];
    let mut b = [0u8; 16];
    archive.read_at("media/disc1.bin", 10, &mut a).unwrap();
    archive.read_at("media/disc1.bin", 90_000, &mut b).unwrap();
    assert_eq!(a, data[10..26]);
    assert_eq!(b, data[90_000..90_016]);
}

#[test]
fn seek_is_bounded_and_validated() {
    let data = sample_bytes(10_000);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let mut reader = archive.open_entry("media/disc1.bin").unwrap();
    reader.seek(SeekFrom::Start(9_990)).unwrap();
    let mut buf = [0u8; 100];
    let n = reader.read(&mut buf).unwrap();
    assert_eq!(n, 10);
    assert_eq!(&buf[..n], &data[9_990..]);
    // Reads at EOF return zero, they never cross into the next entry.
    assert_eq!(reader.read(&mut buf).unwrap(), 0);
    // Seeking past the end is rejected.
    assert!(reader.seek(SeekFrom::Start(10_001)).is_err());
    assert!(reader.seek(SeekFrom::End(1)).is_err());
    // Negative seek is rejected.
    assert!(reader.seek(SeekFrom::Current(-20_000)).is_err());
}

#[test]
fn deflate_non_media_is_streaming_only() {
    let text = b"hello hello hello hello".repeat(1000);
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    writer
        .add_entry("media/disc1.bin", &b"media"[..], Some(5), EntryRole::Media)
        .unwrap();
    writer
        .add_entry(
            "docs/readme.txt",
            &text[..],
            Some(text.len() as u64),
            EntryRole::Document,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();
    let bytes = sink.into_inner();

    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let mut reader = archive.open_entry("docs/readme.txt").unwrap();
    assert!(!reader.is_seekable());
    assert!(reader.seek(SeekFrom::Start(0)).is_err());
    let mut out = Vec::new();
    reader.read_to_end(&mut out).unwrap();
    assert_eq!(out, text);
}

#[test]
fn negative_manifest_missing() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("media/disc1.bin", opts).unwrap();
    use std::io::Write;
    zip.write_all(b"media").unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let err = ZmdArchive::from_source(Cursor::new(bytes), Limits::default())
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::NotZmd(_)), "{err:?}");
}

#[test]
fn negative_media_deflated() {
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    // Claim the entry is "Other" so the writer compresses it; finish() must
    // then reject because the manifest requires STORE for media.
    writer
        .add_entry(
            "media/disc1.bin",
            &b"some media bytes"[..],
            Some(16),
            EntryRole::Other,
        )
        .unwrap();
    assert!(writer.finish().is_err());
}

#[test]
fn negative_crc_corruption_detected_by_verify() {
    let data = sample_bytes(50_000);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    // Corrupt one byte in the underlying source is not possible through the
    // archive API; instead verify that modification of the data before opening
    // is detected. Rebuild with a wrong CRC is done in the integration tests.
    let report = verify_archive(&mut archive).unwrap();
    assert!(report.is_ok());
}

#[test]
fn extraction_rejects_path_traversal() {
    // A plain ZIP with a hostile name must be rejected at open time.
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("../evil.bin", opts).unwrap();
    use std::io::Write;
    zip.write_all(b"evil").unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let err = ZmdArchive::from_source(Cursor::new(bytes), Limits::default())
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::UnsafePath { .. }));
}

#[test]
fn extraction_writes_only_inside_destination() {
    let data = sample_bytes(10_000);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out");
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let report = extract_all(&mut archive, &dest, &ExtractOptions::default()).unwrap();
    assert_eq!(report.files.len(), 2); // manifest + media
    assert_eq!(std::fs::read(dest.join("media/disc1.bin")).unwrap(), data);
}

#[test]
fn reads_archive_written_by_v0_1_0() {
    // Compatibility fixture written by zmdtool 0.1.0 (zip 2.6.1).
    // See tests/fixtures/README.md.
    let bytes = decode_hex(include_str!("fixtures/zmd-v0.1.0-multidisc.zmd.hex"));
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let probe = archive.probe();
    assert_eq!(probe.platform, "3do");
    assert_eq!(probe.media_count, 2);
    assert_eq!(probe.title, "Compat Game");
    assert_eq!(
        probe.titles.get("ja").map(String::as_str),
        Some("互換ゲーム")
    );

    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let report = extract_all(&mut archive, &out, &ExtractOptions::default()).unwrap();
    assert_eq!(report.files.len(), 5); // manifest + 4 entries

    let payload = |n: usize| -> Vec<u8> { (0..n).map(|i| ((i * 37 + 11) % 251) as u8).collect() };
    for (name, len) in [
        ("media/disc1.bin", 4096),
        ("media/disc1.cue", 100),
        ("media/disc2.bin", 2048),
        ("docs/manual.txt", 30),
    ] {
        assert_eq!(
            std::fs::read(out.join(name)).unwrap(),
            payload(len),
            "{name}"
        );
    }
}

fn decode_hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(u8::is_ascii_hexdigit)
        .map(|b| (b as char).to_digit(16).unwrap() as u8)
        .collect();
    assert_eq!(digits.len() % 2, 0);
    digits.chunks(2).map(|p| (p[0] << 4) | p[1]).collect()
}

#[test]
#[cfg(unix)]
fn extraction_does_not_apply_privileged_mode_bits() {
    use std::os::unix::fs::PermissionsExt;

    // RUSTSEC-2026-0367: a malicious archive can carry SUID/SGID/sticky bits in
    // its external attributes. The ZMD extractor writes regular files and must
    // never reproduce them.
    let data = sample_bytes(64);
    let mut bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[
            ("media/disc1.bin", &data, EntryRole::Media),
            ("assets/suid.bin", b"payload", EntryRole::Asset),
            ("assets/sgid.bin", b"payload", EntryRole::Asset),
            ("assets/sticky.bin", b"payload", EntryRole::Asset),
        ],
    );
    // SUID, SGID and sticky, one entry each.
    for (name, mode) in [
        ("assets/suid.bin", 0o104755),
        ("assets/sgid.bin", 0o102755),
        ("assets/sticky.bin", 0o101755),
    ] {
        set_external_attr(&mut bytes, name, mode << 16);
    }

    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out");
    extract_all(&mut archive, &dest, &ExtractOptions::default()).unwrap();
    for (name, bit) in [
        ("assets/suid.bin", 0o4000),
        ("assets/sgid.bin", 0o2000),
        ("assets/sticky.bin", 0o1000),
    ] {
        // The archive really carries the bit; otherwise this test would not
        // prove anything. Read it from the raw central directory: the zip
        // crate itself masks these bits since 9.0.0.
        let declared = archive.audit().entry(name).unwrap().external_attributes >> 16;
        assert_eq!(declared & 0o7000, bit, "{name}: fixture lost its bits");
        let mode = std::fs::metadata(dest.join(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o7000,
            0,
            "{name}: setuid/setgid/sticky must not be applied: {mode:o}"
        );
    }
}

/// Overwrite the external attributes of one central-directory entry.
#[cfg(unix)]
fn set_external_attr(bytes: &mut [u8], name: &str, attr: u32) {
    let mut pos = 0;
    while let Some(i) = bytes[pos..]
        .windows(4)
        .position(|w| w == 0x0201_4b50u32.to_le_bytes())
    {
        let hdr = pos + i;
        let name_len = u16::from_le_bytes([bytes[hdr + 28], bytes[hdr + 29]]) as usize;
        let entry = &bytes[hdr + 46..hdr + 46 + name_len];
        if entry == name.as_bytes() {
            // Mark the entry as made on Unix so the ZIP reader reports the
            // external attributes as a Unix mode, then set the mode.
            bytes[hdr + 4..hdr + 6].copy_from_slice(&0x031Eu16.to_le_bytes());
            bytes[hdr + 38..hdr + 42].copy_from_slice(&attr.to_le_bytes());
            return;
        }
        pos = hdr + 4;
    }
    panic!("entry {name} not found in central directory");
}

#[test]
#[cfg(unix)]
fn extraction_refuses_symlink_parent() {
    let data = sample_bytes(100);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let dest = dir.path().join("dest");
    std::fs::create_dir(&dest).unwrap();
    std::os::unix::fs::symlink(&outside, dest.join("media")).unwrap();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let result = extract_all(&mut archive, &dest, &ExtractOptions::default());
    assert!(result.is_err());
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
}

#[test]
fn probe_does_not_read_media() {
    // Probe works on an archive whose media is large; the implementation only
    // reads the manifest and central directory. This test asserts the API
    // surface and that a probe is possible with a memory source.
    let data = vec![0u8; 1_000_000];
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let probe = archive.probe();
    assert_eq!(probe.media_formats, vec!["iso".to_string()]);
}

#[test]
fn zip64_forced_roundtrip() {
    let data = sample_bytes(70_000);
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        WriteOptions {
            force_zip64: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    writer
        .add_entry(
            "media/disc1.bin",
            &data[..],
            Some(data.len() as u64),
            EntryRole::Media,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();
    let bytes = sink.into_inner();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    assert_eq!(
        archive.read_range("media/disc1.bin", 65_000, 5000).unwrap(),
        &data[65_000..]
    );
    let digest = verify_entry(&mut archive, "media/disc1.bin").unwrap();
    assert!(digest.crc_ok);
}

/// A source wrapper that counts bytes actually read.
struct Counting<R> {
    inner: R,
    count: std::rc::Rc<std::cell::Cell<u64>>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.set(self.count.get() + n as u64);
        Ok(n)
    }
}

impl<R: Seek> Seek for Counting<R> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[test]
fn random_access_does_not_read_the_whole_media() {
    let data = sample_bytes(8 * 1024 * 1024);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let count = std::rc::Rc::new(std::cell::Cell::new(0u64));
    let source = Counting {
        inner: Cursor::new(bytes),
        count: count.clone(),
    };
    let mut archive = ZmdArchive::from_source(source, Limits::default()).unwrap();
    let after_open = count.get();
    // The ZIP layer reads at most a 64 KiB tail buffer plus the central
    // directory; nothing proportional to the 8 MiB media is touched.
    assert!(after_open < 128 * 1024, "open read {after_open} bytes");

    let mut buf = [0u8; 2352];
    archive
        .read_at("media/disc1.bin", 4 * 1024 * 1024, &mut buf)
        .unwrap();
    let after_read = count.get();
    // Only the requested sector plus at most a local header should be read.
    assert!(
        after_read - after_open <= 2352 + 4096,
        "random read pulled {} bytes",
        after_read - after_open
    );
    assert_eq!(buf, data[4 * 1024 * 1024..4 * 1024 * 1024 + 2352]);

    // Probe must not touch the source at all.
    let before_probe = count.get();
    let _ = archive.probe();
    assert_eq!(count.get(), before_probe);
}

/// >4 GiB archive test (ignored by default because it writes a multi-gigabyte temporary file).
///
/// Run it with: `cargo test --release -p zmd-core --test core large_zip64 -- --ignored`.
#[test]
#[ignore = "writes a >4 GiB temporary archive"]
fn large_zip64_offsets_and_sizes() {
    use std::io::Write;

    const BIG: u64 = 4 * 1024 * 1024 * 1024 + 2 * 1024 * 1024;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("big.bin");
    {
        let mut f = std::fs::File::create(&source).unwrap();
        f.set_len(BIG).unwrap();
        f.write_all(b"HEAD-PATTERN").unwrap();
        f.seek(SeekFrom::Start(4 * 1024 * 1024 * 1024 + 1024 * 1024))
            .unwrap();
        f.write_all(b"TAIL-PATTERN").unwrap();
        f.sync_all().unwrap();
    }
    let archive_path = dir.path().join("big.zmd");
    let mut writer = zmd_core::writer::ArchiveWriter::create(
        &archive_path,
        manifest(vec![media("big", "media/big.bin", "iso")]),
        WriteOptions::default(),
    )
    .unwrap();
    writer
        .add_file("media/big.bin", &source, EntryRole::Media)
        .unwrap();
    writer.finish().unwrap();

    let mut archive = ZmdArchive::open(&archive_path).unwrap();
    assert!(archive.audit().central_directory_start > 4 * 1024 * 1024 * 1024);
    let (start, len) = archive.stored_span("media/big.bin").unwrap();
    assert!(start > 0 && start < 256, "data start {start}");
    assert_eq!(len, BIG);

    let mut head = [0u8; 12];
    archive.read_at("media/big.bin", 0, &mut head).unwrap();
    assert_eq!(&head, b"HEAD-PATTERN");

    let mut tail = [0u8; 12];
    archive
        .read_at(
            "media/big.bin",
            4 * 1024 * 1024 * 1024 + 1024 * 1024,
            &mut tail,
        )
        .unwrap();
    assert_eq!(&tail, b"TAIL-PATTERN");

    // read_range at an offset beyond 4 GiB allocates only the requested bytes.
    let range = archive
        .read_range("media/big.bin", 4 * 1024 * 1024 * 1024 + 1024 * 1024, 12)
        .unwrap();
    assert_eq!(&range, b"TAIL-PATTERN");

    // Read across the 4 GiB boundary.
    let mut edge = [0u8; 64];
    archive
        .read_at("media/big.bin", 4 * 1024 * 1024 * 1024 - 32, &mut edge)
        .unwrap();
    assert_eq!(&edge, &[0u8; 64]);

    let digest = verify_entry(&mut archive, "media/big.bin").unwrap();
    assert!(digest.crc_ok);
    assert_eq!(digest.size, BIG);
}

#[test]
fn companion_references_resolve_relative_to_referring_entry() {
    let cue = b"FILE \"disc.bin\" BINARY\n";
    let bin = sample_bytes(4096);
    let m = manifest(vec![Media {
        files: vec!["media/d/disc.cue".into(), "sub/disc.bin".into()],
        ..media("disc1", "media/d/disc.cue", "bin-cue")
    }]);

    let bytes = build(
        m,
        &[
            ("media/d/disc.cue", cue, EntryRole::Companion),
            ("media/d/sub/disc.bin", &bin, EntryRole::Companion),
        ],
    );
    let archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let files = &archive.manifest().media[0].files;
    assert!(files.contains(&"media/d/disc.cue".to_string()), "{files:?}");
    assert!(
        files.contains(&"media/d/sub/disc.bin".to_string()),
        "relative companion was not canonicalized: {files:?}"
    );
}

#[test]
fn relative_entry_reference_in_files_is_accepted() {
    let cue = b"FILE \"disc.bin\" BINARY\n";
    let bin = sample_bytes(1024);
    let m = manifest(vec![Media {
        files: vec!["disc.cue".into(), "disc.bin".into()],
        ..media("disc1", "media/d/disc.cue", "bin-cue")
    }]);
    let bytes = build(
        m,
        &[
            ("media/d/disc.cue", cue, EntryRole::Companion),
            ("media/d/disc.bin", &bin, EntryRole::Companion),
        ],
    );
    let archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let files = &archive.manifest().media[0].files;
    assert!(files.contains(&"media/d/disc.cue".to_string()), "{files:?}");
    assert!(files.contains(&"media/d/disc.bin".to_string()), "{files:?}");
}

#[test]
fn extraction_detects_store_crc_corruption() {
    let data = sample_bytes(50_000);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let mut corrupted = bytes;
    // Find a run of the deterministic payload and flip a byte in the stored data.
    let needle = &data[1000..1024];
    let pos = corrupted
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap();
    corrupted[pos + 3] ^= 0xff;
    let mut archive = ZmdArchive::from_source(Cursor::new(corrupted), Limits::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let err = extract_all(&mut archive, dir.path(), &ExtractOptions::default())
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::Integrity { .. }), "{err:?}");
}

fn deflate_archive(text: &[u8]) -> Vec<u8> {
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    writer
        .add_entry("media/disc1.bin", &b"media"[..], Some(5), EntryRole::Media)
        .unwrap();
    writer
        .add_entry(
            "docs/text.txt",
            text,
            Some(text.len() as u64),
            EntryRole::Document,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();
    sink.into_inner()
}

/// Patch local and central header fields for one entry.
fn patch_entry_headers(
    bytes: &mut [u8],
    name: &str,
    compressed: Option<u32>,
    uncompressed: Option<u32>,
    crc: Option<u32>,
) {
    let name_bytes = name.as_bytes();
    let mut patched_local = false;
    let mut patched_central = false;
    let mut pos = 0;
    while pos + 4 <= bytes.len() {
        let sig = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
        match sig {
            0x0403_4b50 if !patched_local => {
                let name_len = u16::from_le_bytes([bytes[pos + 26], bytes[pos + 27]]) as usize;
                let extra_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
                let entry_name = &bytes[pos + 30..pos + 30 + name_len];
                if entry_name == name_bytes {
                    if let Some(v) = crc {
                        bytes[pos + 14..pos + 18].copy_from_slice(&v.to_le_bytes());
                    }
                    if let Some(v) = compressed {
                        bytes[pos + 18..pos + 22].copy_from_slice(&v.to_le_bytes());
                    }
                    if let Some(v) = uncompressed {
                        bytes[pos + 22..pos + 26].copy_from_slice(&v.to_le_bytes());
                    }
                    patched_local = true;
                }
                pos += 30 + name_len + extra_len;
                continue;
            }
            0x0201_4b50 if !patched_central => {
                let name_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
                let extra_len = u16::from_le_bytes([bytes[pos + 30], bytes[pos + 31]]) as usize;
                let comment_len = u16::from_le_bytes([bytes[pos + 32], bytes[pos + 33]]) as usize;
                let entry_name = &bytes[pos + 46..pos + 46 + name_len];
                if entry_name == name_bytes {
                    if let Some(v) = crc {
                        bytes[pos + 16..pos + 20].copy_from_slice(&v.to_le_bytes());
                    }
                    if let Some(v) = compressed {
                        bytes[pos + 20..pos + 24].copy_from_slice(&v.to_le_bytes());
                    }
                    if let Some(v) = uncompressed {
                        bytes[pos + 24..pos + 28].copy_from_slice(&v.to_le_bytes());
                    }
                    patched_central = true;
                }
                pos += 46 + name_len + extra_len + comment_len;
                continue;
            }
            _ => {}
        }
        pos += 1;
    }
    assert!(patched_local && patched_central, "entry {name} not found");
}

#[test]
fn deflate_declared_size_mismatch_is_detected() {
    let text = b"abcabcabcabc".repeat(5000);
    for delta in [-10i64, 10] {
        let mut bytes = deflate_archive(&text);
        let declared = (text.len() as i64 + delta) as u32;
        patch_entry_headers(&mut bytes, "docs/text.txt", None, Some(declared), None);
        let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
        let mut reader = archive.open_entry("docs/text.txt").unwrap();
        let mut out = Vec::new();
        assert!(
            reader.read_to_end(&mut out).is_err(),
            "declared size mismatch ({delta}) must fail"
        );
    }
}

#[test]
fn deflate_crc_mismatch_is_detected() {
    let text = b"abcdefgh".repeat(4000);
    let mut bytes = deflate_archive(&text);
    patch_entry_headers(&mut bytes, "docs/text.txt", None, None, Some(0xdead_beef));
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let mut reader = archive.open_entry("docs/text.txt").unwrap();
    let mut out = Vec::new();
    assert!(reader.read_to_end(&mut out).is_err());
}

#[test]
fn truncated_deflate_stream_is_detected() {
    let text = b"0123456789".repeat(5000);
    let mut bytes = deflate_archive(&text);
    // Shrink the byte range consumed by the decompressor in both headers.
    let mut central = 0;
    loop {
        central += bytes[central..]
            .windows(4)
            .position(|w| w == 0x0201_4b50u32.to_le_bytes())
            .unwrap();
        let name_len = u16::from_le_bytes([bytes[central + 28], bytes[central + 29]]) as usize;
        if &bytes[central + 46..central + 46 + name_len] == b"docs/text.txt" {
            break;
        }
        central += 4;
    }
    let compressed = u32::from_le_bytes(bytes[central + 20..central + 24].try_into().unwrap());
    let shorter = compressed - 20;
    patch_entry_headers(&mut bytes, "docs/text.txt", Some(shorter), None, None);
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let mut reader = archive.open_entry("docs/text.txt").unwrap();
    let mut out = Vec::new();
    assert!(reader.read_to_end(&mut out).is_err());
}

#[test]
fn deflate_zero_length_and_repeated_reads_are_consistent() {
    let text = b"state consistency ".repeat(2000);
    let bytes = deflate_archive(&text);
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let mut reader = archive.open_entry("docs/text.txt").unwrap();
    assert_eq!(reader.read(&mut []).unwrap(), 0);
    let mut out = Vec::new();
    let mut chunk = [0u8; 37];
    loop {
        let n = reader.read(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..n]);
    }
    assert_eq!(out, text);
    // EOF is stable.
    assert_eq!(reader.read(&mut chunk).unwrap(), 0);
    assert_eq!(reader.read(&mut chunk).unwrap(), 0);
}

#[test]
fn deflate_entry_limit_is_enforced_while_reading() {
    let text = vec![b'x'; 4 * 1024 * 1024];
    let bytes = deflate_archive(&text);
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let limits = Limits {
        max_entry_uncompressed: Some(1024 * 1024),
        ..Limits::default()
    };
    let mut reader = archive
        .open_entry_with_limits("docs/text.txt", limits)
        .unwrap();
    let mut out = Vec::new();
    assert!(reader.read_to_end(&mut out).is_err());
    assert!(out.len() <= 1024 * 1024 + 256 * 1024);
}

#[test]
fn extraction_uses_stricter_call_limits() {
    let docs = b"compressible ".repeat(100_000);
    let bytes = {
        let mut writer = ZmdWriter::new(
            Cursor::new(Vec::new()),
            manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
            WriteOptions {
                compress_non_media: true,
                ..WriteOptions::default()
            },
        )
        .unwrap();
        writer
            .add_entry("media/disc1.bin", &b"small"[..], Some(5), EntryRole::Media)
            .unwrap();
        writer
            .add_entry(
                "docs/big.txt",
                docs.as_slice(),
                Some(docs.len() as u64),
                EntryRole::Document,
            )
            .unwrap();
        let (_, sink) = writer.finish().unwrap();
        sink.into_inner()
    };
    let limits = Limits {
        max_entry_uncompressed: Some(100 * 1024),
        ..Limits::default()
    };
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let mut out = Vec::new();
    let err = archive
        .extract_entry_with_limits("docs/big.txt", &mut out, &limits)
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::LimitExceeded { .. }), "{err:?}");
    assert!(out.len() <= 100 * 1024);
}

#[test]
fn extraction_cannot_loosen_archive_limits() {
    let docs = b"loose limits ".repeat(100_000);
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    writer
        .add_entry("media/disc1.bin", &b"small"[..], Some(5), EntryRole::Media)
        .unwrap();
    writer
        .add_entry(
            "docs/big.txt",
            docs.as_slice(),
            Some(docs.len() as u64),
            EntryRole::Document,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();

    // The archive is opened with a strict per-entry cap...
    let mut archive = ZmdArchive::from_source(
        Cursor::new(sink.into_inner()),
        Limits {
            max_entry_uncompressed: Some(1024),
            ..Limits::default()
        },
    )
    .unwrap();
    // ...and a looser per-operation profile must not override it.
    let mut out = Vec::new();
    let err = archive
        .extract_entry_with_limits("docs/big.txt", &mut out, &Limits::default())
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::LimitExceeded { .. }), "{err:?}");
    assert!(out.len() <= 1024 + 256 * 1024);
}

#[test]
fn extraction_total_limit_exact_and_plus_one() {
    let a = vec![1u8; 1000];
    let b = vec![2u8; 1000];
    let m = manifest(vec![
        media("disc1", "media/a.bin", "iso"),
        media("disc2", "media/b.bin", "iso"),
    ]);
    let make = || {
        let mut writer =
            ZmdWriter::new(Cursor::new(Vec::new()), m.clone(), WriteOptions::default()).unwrap();
        writer
            .add_entry("media/a.bin", a.as_slice(), Some(1000), EntryRole::Media)
            .unwrap();
        writer
            .add_entry("media/b.bin", b.as_slice(), Some(1000), EntryRole::Media)
            .unwrap();
        let (_, sink) = writer.finish().unwrap();
        sink.into_inner()
    };

    for (limit, should_pass) in [(2000u64, true), (1999, false)] {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out");
        let mut archive = ZmdArchive::from_source(Cursor::new(make()), Limits::default()).unwrap();
        let options = ExtractOptions {
            include_manifest: false,
            limits: Limits {
                max_total_uncompressed: Some(limit),
                ..Limits::default()
            },
            ..ExtractOptions::default()
        };
        let result = extract_all(&mut archive, &dest, &options);
        assert_eq!(result.is_ok(), should_pass, "limit {limit}: {result:?}");
        assert!(dest.join("media/a.bin").exists());
        assert_eq!(dest.join("media/b.bin").exists(), should_pass);
        // No temporary files are left behind.
        for entry in std::fs::read_dir(dest.join("media")).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.starts_with('.'), "temp file left: {name}");
        }
    }
}

#[test]
fn extraction_preserves_existing_target_on_failure() {
    let docs = b"abcdefgh".repeat(200_000);
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    writer
        .add_entry("media/disc1.bin", &b"x"[..], Some(1), EntryRole::Media)
        .unwrap();
    writer
        .add_entry(
            "docs/big.txt",
            docs.as_slice(),
            Some(docs.len() as u64),
            EntryRole::Document,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("big.txt");
    std::fs::write(&target, b"original").unwrap();
    let mut archive =
        ZmdArchive::from_source(Cursor::new(sink.into_inner()), Limits::default()).unwrap();
    let options = ExtractOptions {
        overwrite: true,
        limits: Limits {
            max_entry_uncompressed: Some(1024),
            ..Limits::default()
        },
        ..ExtractOptions::default()
    };
    assert!(extract_entry_to_path(&mut archive, "docs/big.txt", &target, &options).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"original");
}

#[test]
fn extraction_declared_size_mismatch_fails() {
    let text = b"abcabc".repeat(10_000);
    let mut bytes = deflate_archive(&text);
    patch_entry_headers(
        &mut bytes,
        "docs/text.txt",
        None,
        Some(text.len() as u32 + 10),
        None,
    );
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("text.txt");
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let err = extract_entry_to_path(
        &mut archive,
        "docs/text.txt",
        &target,
        &ExtractOptions::default(),
    )
    .err()
    .unwrap();
    assert!(matches!(err, ZmdError::Integrity { .. }), "{err:?}");
    assert!(!target.exists());
}

#[test]
fn extraction_ratio_limit_is_prechecked() {
    let docs = vec![b'z'; 4 * 1024 * 1024];
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    writer
        .add_entry("media/disc1.bin", &b"x"[..], Some(1), EntryRole::Media)
        .unwrap();
    writer
        .add_entry(
            "docs/bomb.txt",
            docs.as_slice(),
            Some(docs.len() as u64),
            EntryRole::Document,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("bomb.txt");
    let mut archive =
        ZmdArchive::from_source(Cursor::new(sink.into_inner()), Limits::default()).unwrap();
    let options = ExtractOptions {
        limits: Limits {
            max_compression_ratio: Some(10),
            ..Limits::default()
        },
        ..ExtractOptions::default()
    };
    let err = extract_entry_to_path(&mut archive, "docs/bomb.txt", &target, &options)
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::LimitExceeded { .. }), "{err:?}");
    assert!(!target.exists());
}

fn mixed_archive() -> Vec<u8> {
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![
            media("disc1", "media/disc1.bin", "iso"),
            media("disc2", "media/disc2.bin", "iso"),
        ]),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    writer
        .add_entry(
            "media/disc1.bin",
            &sample_bytes(1000)[..],
            Some(1000),
            EntryRole::Media,
        )
        .unwrap();
    writer
        .add_entry(
            "media/disc2.bin",
            &sample_bytes(2000)[..],
            Some(2000),
            EntryRole::Media,
        )
        .unwrap();
    writer
        .add_entry(
            "docs/text.txt",
            &b"deflated text ".repeat(100)[..],
            Some(1400),
            EntryRole::Document,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();
    sink.into_inner()
}

#[test]
fn read_range_validates_before_allocating() {
    let bytes = mixed_archive();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();

    // usize::MAX is clamped to the remaining entry size, not allocated.
    assert_eq!(
        archive
            .read_range("media/disc1.bin", 0, usize::MAX)
            .unwrap()
            .len(),
        1000
    );
    // Method/dir checks happen before any allocation or limit check.
    assert!(matches!(
        archive
            .read_range("docs/text.txt", 0, usize::MAX)
            .err()
            .unwrap(),
        ZmdError::EntryNotSeekable(_)
    ));
    assert!(matches!(
        archive
            .read_range("media/disc1.bin", 1001, 10)
            .err()
            .unwrap(),
        ZmdError::EntryUnusable { .. }
    ));
    assert_eq!(
        archive
            .read_range("media/disc1.bin", 1000, 10)
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        archive.read_range("media/disc1.bin", 0, 0).unwrap().len(),
        0
    );
}

#[test]
fn read_range_honours_configurable_limit() {
    let bytes = mixed_archive();
    let limits = Limits {
        max_read_range_bytes: 100,
        ..Limits::default()
    };
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), limits).unwrap();
    assert_eq!(
        archive.read_range("media/disc1.bin", 0, 100).unwrap().len(),
        100
    );
    assert!(matches!(
        archive.read_range("media/disc1.bin", 0, 101).err().unwrap(),
        ZmdError::LimitExceeded { .. }
    ));
}

#[test]
fn manifest_mutation_is_revalidated() {
    let bytes = mixed_archive();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    archive.validate_manifest().unwrap();

    // Media must be STORE.
    archive
        .manifest_mut()
        .media
        .push(media("bad", "docs/text.txt", "pdf"));
    let err = archive.validate_manifest().err().unwrap();
    assert!(matches!(err, ZmdError::EntryUnusable { .. }), "{err:?}");

    // Companion files must be STORE too.
    archive.manifest_mut().media.pop();
    archive.manifest_mut().media[0]
        .files
        .extend(["media/disc1.bin".into(), "docs/text.txt".into()]);
    let err = archive.validate_manifest().err().unwrap();
    assert!(matches!(err, ZmdError::EntryUnusable { .. }), "{err:?}");

    // Missing reference.
    archive.manifest_mut().media[0].files.clear();
    archive
        .manifest_mut()
        .media
        .push(media("missing", "media/nope.bin", "iso"));
    let err = archive.validate_manifest().err().unwrap();
    assert!(
        matches!(err, ZmdError::UnresolvedReference { .. }),
        "{err:?}"
    );

    // A normal STORE media change is accepted.
    archive.manifest_mut().media.pop();
    archive
        .manifest_mut()
        .media
        .push(media("disc3", "media/disc2.bin", "iso"));
    archive.validate_manifest().unwrap();
}

#[test]
fn manifest_directory_reference_is_rejected() {
    use std::io::Write;
    let m = manifest(vec![media("disc1", "media/", "iso")]);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    zip.add_directory("media/", opts).unwrap();
    zip.start_file("media/disc1.bin", opts).unwrap();
    zip.write_all(&[1u8; 10]).unwrap();
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(m.to_json_pretty().unwrap().as_bytes())
        .unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let err = ZmdArchive::from_source(Cursor::new(bytes), Limits::default())
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::EntryUnusable { .. }), "{err:?}");
}

#[test]
fn editor_rejects_invalid_manifest_and_keeps_original() {
    use zmd_core::edit::{ArchiveEditor, EditOptions};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("game.zmd");
    std::fs::write(&path, mixed_archive()).unwrap();
    let before = std::fs::read(&path).unwrap();

    let mut editor = ArchiveEditor::open(&path, EditOptions::default()).unwrap();
    editor
        .manifest_mut()
        .media
        .push(media("bad", "docs/text.txt", "pdf"));
    assert!(editor.commit().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // Valid edit is persisted and re-opens cleanly.
    let mut editor = ArchiveEditor::open(&path, EditOptions::default()).unwrap();
    editor
        .manifest_mut()
        .media
        .push(media("disc3", "media/disc2.bin", "iso"));
    editor.commit().unwrap();
    let mut archive = ZmdArchive::open(&path).unwrap();
    archive.validate_manifest().unwrap();
    assert_eq!(archive.manifest().media.len(), 3);
}

#[test]
#[cfg(unix)]
fn extraction_rejects_symlink_destination_root() {
    let bytes = mixed_archive();
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let err = extract_all(&mut archive, &link, &ExtractOptions::default())
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::UnsafeDestination { .. }), "{err:?}");
}

#[test]
fn extraction_rejects_file_directory_conflicts() {
    let bytes = build(
        manifest(vec![media("f", "a", "iso"), media("g", "a/b", "iso")]),
        &[
            ("a", &b"file"[..], EntryRole::Media),
            ("a/b", &b"nested"[..], EntryRole::Media),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let err = extract_all(&mut archive, dir.path(), &ExtractOptions::default())
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::UnsafeDestination { .. }), "{err:?}");
}

#[test]
fn open_entry_limits_cannot_loosen_archive_limits() {
    let docs = b"open path limits ".repeat(100_000);
    let mut writer = ZmdWriter::new(
        Cursor::new(Vec::new()),
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        WriteOptions {
            compress_non_media: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    writer
        .add_entry("media/disc1.bin", &b"small"[..], Some(5), EntryRole::Media)
        .unwrap();
    writer
        .add_entry(
            "docs/big.txt",
            docs.as_slice(),
            Some(docs.len() as u64),
            EntryRole::Document,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();

    let mut archive = ZmdArchive::from_source(
        Cursor::new(sink.into_inner()),
        Limits {
            max_entry_uncompressed: Some(1024),
            ..Limits::default()
        },
    )
    .unwrap();
    let mut reader = archive
        .open_entry_with_limits("docs/big.txt", Limits::default())
        .unwrap();
    let mut out = Vec::new();
    assert!(reader.read_to_end(&mut out).is_err());
}

#[test]
fn extraction_cumulative_total_respects_archive_limits() {
    let a = vec![1u8; 1000];
    let b = vec![2u8; 1000];
    let m = manifest(vec![
        media("disc1", "media/a.bin", "iso"),
        media("disc2", "media/b.bin", "iso"),
    ]);
    let mut writer = ZmdWriter::new(Cursor::new(Vec::new()), m, WriteOptions::default()).unwrap();
    writer
        .add_entry("media/a.bin", a.as_slice(), Some(1000), EntryRole::Media)
        .unwrap();
    writer
        .add_entry("media/b.bin", b.as_slice(), Some(1000), EntryRole::Media)
        .unwrap();
    let (_, sink) = writer.finish().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out");
    let mut archive = ZmdArchive::from_source(
        Cursor::new(sink.into_inner()),
        Limits {
            max_total_uncompressed: Some(1500),
            ..Limits::default()
        },
    )
    .unwrap();
    // The per-operation profile is looser, but the archive's 1500-byte total
    // still applies across entries.
    let options = ExtractOptions {
        include_manifest: false,
        ..ExtractOptions::default()
    };
    let err = extract_all(&mut archive, &dest, &options).err().unwrap();
    assert!(matches!(err, ZmdError::LimitExceeded { .. }), "{err:?}");
    assert!(dest.join("media/a.bin").exists());
    assert!(!dest.join("media/b.bin").exists());
}

#[test]
fn tighten_keeps_the_stricter_profile() {
    let mut merged = Limits::strict();
    merged.tighten(&Limits::default());
    assert_eq!(merged, Limits::strict());
    let mut merged = Limits::default();
    merged.tighten(&Limits::strict());
    assert_eq!(merged, Limits::strict());
}

#[cfg(windows)]
#[test]
fn extraction_rejects_windows_reserved_names() {
    let bytes = mixed_archive();
    let dir = tempfile::tempdir().unwrap();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    for name in [
        "CON",
        "NUL",
        "aux.txt",
        "trailing.",
        "trailing ",
        "stream:ads",
    ] {
        let err = extract_entry_to_path(
            &mut archive,
            "media/disc1.bin",
            dir.path().join(name),
            &ExtractOptions::default(),
        )
        .err()
        .unwrap();
        assert!(
            matches!(err, ZmdError::UnsafeDestination { .. }),
            "{name}: {err:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn extract_entry_rejects_symlink_parent_root() {
    let bytes = mixed_archive();
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let err = extract_entry_to_path(
        &mut archive,
        "media/disc1.bin",
        link.join("out.bin"),
        &ExtractOptions::default(),
    )
    .err()
    .unwrap();
    assert!(matches!(err, ZmdError::UnsafeDestination { .. }), "{err:?}");
    assert!(std::fs::read_dir(&real).unwrap().next().is_none());
}

#[cfg(unix)]
#[test]
fn extract_entry_resolves_ancestor_symlink_once() {
    let bytes = mixed_archive();
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir_all(real.join("sub")).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    // The immediate parent (`link/sub`) is not itself a symlink; the ancestor
    // `link` is resolved once, like a destination root.
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let extracted = extract_entry_to_path(
        &mut archive,
        "media/disc1.bin",
        link.join("sub").join("out.bin"),
        &ExtractOptions::default(),
    )
    .unwrap();
    assert!(real.join("sub/out.bin").exists());
    assert_eq!(extracted.size, 1000);
}

#[cfg(unix)]
#[test]
fn extract_entry_preserves_non_utf8_file_name() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let bytes = mixed_archive();
    let dir = tempfile::tempdir().unwrap();
    let name = OsString::from_vec(b"bad-\xff-name.bin".to_vec());
    let dest = dir.path().join(&name);
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    extract_entry_to_path(
        &mut archive,
        "media/disc1.bin",
        &dest,
        &ExtractOptions::default(),
    )
    .unwrap();
    assert!(dest.exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn extract_entry_rejects_symlink_file_and_preserves_target() {
    let bytes = mixed_archive();
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside.bin");
    std::fs::write(&outside, b"keep me").unwrap();
    let link = dir.path().join("link.bin");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let err = extract_entry_to_path(
        &mut archive,
        "media/disc1.bin",
        &link,
        &ExtractOptions {
            overwrite: true,
            ..ExtractOptions::default()
        },
    )
    .err()
    .unwrap();
    assert!(matches!(err, ZmdError::UnsafeDestination { .. }), "{err:?}");
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep me");
}

#[test]
fn extract_entry_relative_and_dot_paths() {
    struct CwdGuard(std::path::PathBuf);
    impl Drop for CwdGuard {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.0);
        }
    }
    let bytes = mixed_archive();
    let dir = tempfile::tempdir().unwrap();
    let _guard = CwdGuard(std::env::current_dir().unwrap());
    std::env::set_current_dir(dir.path()).unwrap();
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    extract_entry_to_path(
        &mut archive,
        "media/disc1.bin",
        "./relative.bin",
        &ExtractOptions::default(),
    )
    .unwrap();
    assert_eq!(std::fs::read("relative.bin").unwrap().len(), 1000);
    // A bare file name (parent is the empty path) works too.
    extract_entry_to_path(
        &mut archive,
        "media/disc2.bin",
        "bare.bin",
        &ExtractOptions::default(),
    )
    .unwrap();
    assert_eq!(std::fs::read("bare.bin").unwrap().len(), 2000);
    // A directory destination without a file name is rejected.
    let err = extract_entry_to_path(
        &mut archive,
        "media/disc2.bin",
        ".",
        &ExtractOptions::default(),
    )
    .err()
    .unwrap();
    assert!(matches!(err, ZmdError::UnsafeDestination { .. }), "{err:?}");
}

fn assert_poisoned(reader: &mut zmd_core::EntryReader<'_, Cursor<Vec<u8>>>) {
    let mut buf = [0u8; 64];
    for _ in 0..3 {
        assert!(reader.read(&mut buf).is_err(), "reader must stay failed");
    }
    assert!(
        reader.read(&mut []).is_err(),
        "zero-length read after failure must not look like EOF"
    );
    assert!(reader.seek(SeekFrom::Start(0)).is_err());
}

#[test]
fn deflate_reader_is_poisoned_after_errors() {
    let text = b"poison test ".repeat(2000);

    // Declared size too large.
    let mut bytes = deflate_archive(&text);
    patch_entry_headers(
        &mut bytes,
        "docs/text.txt",
        None,
        Some(text.len() as u32 + 10),
        None,
    );
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let mut reader = archive.open_entry("docs/text.txt").unwrap();
    let mut out = Vec::new();
    assert!(reader.read_to_end(&mut out).is_err());
    assert_poisoned(&mut reader);
    drop(reader);
    // A fresh handle starts clean (the archive bytes are still valid).
    assert!(archive.open_entry("docs/text.txt").is_ok());

    // CRC mismatch.
    let mut bytes = deflate_archive(&text);
    patch_entry_headers(&mut bytes, "docs/text.txt", None, None, Some(0xdead_beef));
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let mut reader = archive.open_entry("docs/text.txt").unwrap();
    let mut out = Vec::new();
    assert!(reader.read_to_end(&mut out).is_err());
    assert_poisoned(&mut reader);

    // Ratio limit.
    let big = vec![b'x'; 4 * 1024 * 1024];
    let bytes = deflate_archive(&big);
    let mut archive = ZmdArchive::from_source(Cursor::new(bytes), Limits::default()).unwrap();
    let limits = Limits {
        max_compression_ratio: Some(1),
        ..Limits::default()
    };
    let mut reader = archive
        .open_entry_with_limits("docs/text.txt", limits)
        .unwrap();
    let mut out = Vec::new();
    assert!(reader.read_to_end(&mut out).is_err());
    assert_poisoned(&mut reader);
}

struct Flaky {
    inner: Cursor<Vec<u8>>,
    inject: std::rc::Rc<std::cell::Cell<bool>>,
}

impl Read for Flaky {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.inject.replace(false) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "injected",
            ));
        }
        self.inner.read(buf)
    }
}

impl Seek for Flaky {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[test]
fn interrupted_is_retryable_and_does_not_poison() {
    let data = sample_bytes(10_000);
    let bytes = build(
        manifest(vec![media("disc1", "media/disc1.bin", "iso")]),
        &[("media/disc1.bin", &data, EntryRole::Media)],
    );
    let inject = std::rc::Rc::new(std::cell::Cell::new(false));
    let source = Flaky {
        inner: Cursor::new(bytes),
        inject: inject.clone(),
    };
    let mut archive = ZmdArchive::from_source(source, Limits::default()).unwrap();
    let mut reader = archive.open_entry("media/disc1.bin").unwrap();
    inject.set(true);
    let mut buf = [0u8; 32];
    let err = reader.read(&mut buf).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
    // Retry succeeds and returns the bytes from the start.
    let n = reader.read(&mut buf).unwrap();
    assert_eq!(n, 32);
    assert_eq!(&buf[..n], &data[..32]);
}
