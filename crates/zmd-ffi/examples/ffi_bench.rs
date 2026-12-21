//! Micro-benchmark for the C ABI entry path (positioned I/O).
//!
//! Run with:
//!   cargo run --release -p zmd-ffi --example ffi_bench

use std::ffi::CString;
use std::io::{Read, Seek, SeekFrom};
use std::time::Instant;

use zmd_core::manifest::{Game, Manifest, Media};
use zmd_core::writer::{ArchiveWriter, EntryRole, WriteOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let media_path = dir.path().join("disc.bin");
    let data: Vec<u8> = (0..64 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    std::fs::write(&media_path, &data)?;

    let mut titles = std::collections::BTreeMap::new();
    titles.insert("en".to_string(), "Bench".to_string());
    let manifest = Manifest {
        format: "ZMD".into(),
        version: "0.1.0-draft".into(),
        game: Game {
            platform: "ps1".into(),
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
        media: vec![Media {
            id: "disc1".into(),
            media_type: "optical-disc".into(),
            format: "bin-cue".into(),
            entry: "media/disc1.bin".into(),
            files: vec![],
            sequence: Some(1),
            label: None,
            role: None,
            extra: Default::default(),
        }],
        manuals: vec![],
        assets: vec![],
        documents: vec![],
        dependencies: vec![],
        extensions: Default::default(),
        extra: Default::default(),
    };
    let archive_path = dir.path().join("bench.zmd");
    let mut writer = ArchiveWriter::create(&archive_path, manifest, WriteOptions::default())?;
    writer.add_file("media/disc1.bin", &media_path, EntryRole::Media)?;
    writer.finish()?;

    let c_path = CString::new(archive_path.to_str().unwrap())?;
    let c_name = CString::new("media/disc1.bin")?;
    let mut archive = std::ptr::null_mut();
    let status = unsafe { zmd::zmd_archive_open(c_path.as_ptr(), &mut archive) };
    assert_eq!(status, zmd::ZmdStatus::Ok);
    let mut entry = std::ptr::null_mut();
    let status = unsafe { zmd::zmd_entry_open(archive, c_name.as_ptr(), &mut entry) };
    assert_eq!(status, zmd::ZmdStatus::Ok);

    let count = 100_000usize;
    let size = 2352usize;
    let mut buf = vec![0u8; size];
    let mut state = 0x1234_5678_9abc_def0u64;
    let mut offsets = Vec::with_capacity(count);
    for _ in 0..count {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        offsets.push(state % (data.len() as u64 - size as u64));
    }

    // C ABI path: logical seek + read (positioned I/O under the hood).
    let start = Instant::now();
    for off in &offsets {
        unsafe { zmd::zmd_entry_seek(entry, *off as i64, libc::SEEK_SET) };
        let n = unsafe {
            zmd::zmd_entry_read(entry, buf.as_mut_ptr() as *mut std::os::raw::c_void, size)
        };
        assert_eq!(n, size as isize);
    }
    let ffi = start.elapsed();

    // Baseline: seek + read on a plain file descriptor.
    let mut file = std::fs::File::open(&media_path)?;
    let start = Instant::now();
    for off in &offsets {
        file.seek(SeekFrom::Start(*off))?;
        file.read_exact(&mut buf)?;
    }
    let baseline = start.elapsed();

    println!(
        "{count} x {size} B random reads: C ABI {:?}, direct seek+read {:?} ({:.1}%)",
        ffi,
        baseline,
        baseline.as_secs_f64() / ffi.as_secs_f64() * 100.0
    );

    unsafe {
        zmd::zmd_entry_close(entry);
        zmd::zmd_archive_close(archive);
    }
    Ok(())
}
