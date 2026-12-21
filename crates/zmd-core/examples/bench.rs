//! Small benchmark harness for ZMD access patterns.
//!
//! Usage:
//!   cargo run --release -p zmd-core --example bench -- [media_mb] [discs]
//!
//! It measures archive open/probe, sequential and random STORE reads against a
//! direct-file baseline, and reports process RSS on Linux. Results are meant to
//! be recorded in docs/performance.md together with the machine and OS cache
//! state; they are not a formal benchmark suite.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::time::{Duration, Instant};

use zmd_core::manifest::{Game, Manifest, Media};
use zmd_core::writer::{ArchiveWriter, EntryRole, WriteOptions};
use zmd_core::ZmdArchive;

fn rss_kb() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    let mut current = None;
    let mut peak = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("VmRSS:") {
            current = v.split_whitespace().next().and_then(|n| n.parse().ok());
        } else if let Some(v) = line.strip_prefix("VmHWM:") {
            peak = v.split_whitespace().next().and_then(|n| n.parse().ok());
        }
    }
    Some((current?, peak?))
}

fn synthetic(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut state = seed | 1;
    for _ in 0..len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push(state as u8);
    }
    out
}

fn make_media(id: &str, entry: &str) -> Media {
    Media {
        id: id.into(),
        media_type: "optical-disc".into(),
        format: "bin-cue".into(),
        entry: entry.into(),
        files: vec![],
        sequence: None,
        label: None,
        role: None,
        extra: Default::default(),
    }
}

fn summarize(mut runs: Vec<Duration>) -> (Duration, Duration, Duration, Duration) {
    runs.sort_unstable();
    let min = runs[0];
    let max = runs[runs.len() - 1];
    let median = runs[runs.len() / 2];
    let mean = runs.iter().sum::<Duration>() / runs.len() as u32;
    (min, median, max, mean)
}

fn throughput(bytes: u64, elapsed: Duration) -> f64 {
    bytes as f64 / elapsed.as_secs_f64() / (1024.0 * 1024.0)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let media_mb: u64 = args.next().map(|s| s.parse()).transpose()?.unwrap_or(64);
    let discs: usize = args.next().map(|s| s.parse()).transpose()?.unwrap_or(1);
    let media_len = (media_mb * 1024 * 1024) as usize;

    let dir = tempfile::tempdir()?;
    let archive_path = dir.path().join("bench.zmd");
    let mut titles = std::collections::BTreeMap::new();
    titles.insert("en".to_string(), "Bench".to_string());
    let mut media = Vec::new();
    let mut paths = Vec::new();
    for i in 0..discs {
        let name = format!("media/disc{}.bin", i + 1);
        let path = dir.path().join(format!("disc{}.bin", i + 1));
        let mut file = File::create(&path)?;
        let chunk = synthetic(1024 * 1024, i as u64 + 1);
        for _ in 0..media_mb {
            file.write_all(&chunk)?;
        }
        file.sync_all()?;
        media.push(make_media(&format!("disc{}", i + 1), &name));
        paths.push((name, path));
    }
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
        media,
        manuals: vec![],
        assets: vec![],
        documents: vec![],
        dependencies: vec![],
        extensions: Default::default(),
        extra: Default::default(),
    };

    let create_start = Instant::now();
    let mut writer = ArchiveWriter::create(
        &archive_path,
        manifest,
        WriteOptions {
            overwrite: true,
            ..WriteOptions::default()
        },
    )?;
    for (name, path) in &paths {
        writer.add_file(name, path, EntryRole::Media)?;
    }
    let report = writer.finish()?;
    let create_elapsed = create_start.elapsed();

    let (rss_before, peak_before) = rss_kb().unwrap_or((0, 0));
    let open_start = Instant::now();
    let mut archive = ZmdArchive::open(&archive_path)?;
    let open_elapsed = open_start.elapsed();
    let probe_start = Instant::now();
    let probe = archive.probe();
    let probe_elapsed = probe_start.elapsed();
    let manifest_start = Instant::now();
    let _ = std::hint::black_box(&archive.manifest().media);
    let manifest_elapsed = manifest_start.elapsed();
    let (rss_open, peak_open) = rss_kb().unwrap_or((0, 0));

    println!("machine: {}", std::env::consts::ARCH);
    println!("media: {} MiB x {} disc(s)", media_mb, discs);
    println!("archive: {} bytes", std::fs::metadata(&archive_path)?.len());
    println!("create: {:?}", create_elapsed);
    println!("open: {:?}", open_elapsed);
    println!(
        "probe: {:?} ({} media, platform {})",
        probe_elapsed, probe.media_count, probe.platform
    );
    println!("manifest access: {:?}", manifest_elapsed);

    // Sequential baseline and ZMD read, 5 repetitions (page cache warm).
    let mut buf = vec![0u8; 256 * 1024];
    let direct_path = paths[0].1.clone();
    let entry_name = &paths[0].0;
    let mut direct_runs = Vec::new();
    let mut zmd_runs = Vec::new();
    let mut total = 0u64;
    for _ in 0..5 {
        let mut direct = BufReader::new(File::open(&direct_path)?);
        let start = Instant::now();
        let mut n_total = 0u64;
        loop {
            let n = direct.read(&mut buf)?;
            if n == 0 {
                break;
            }
            n_total += n as u64;
        }
        direct_runs.push(start.elapsed());
        total = n_total;

        let start = Instant::now();
        let mut reader = archive.open_entry(entry_name)?;
        let mut z_total = 0u64;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            z_total += n as u64;
        }
        drop(reader);
        zmd_runs.push(start.elapsed());
        assert_eq!(z_total, total);
    }
    let (dmin, dmed, dmax, _) = summarize(direct_runs);
    let (zmin, zmed, zmax, _) = summarize(zmd_runs);
    println!(
        "sequential {} MiB x5: direct median {:?} (min {:?}, max {:?}), zmd median {:?} (min {:?}, max {:?}), {:.1}% of direct",
        total / (1024 * 1024),
        dmed, dmin, dmax, zmed, zmin, zmax,
        throughput(total, zmed) / throughput(total, dmed) * 100.0
    );

    // Random reads of common emulator sizes, 5 repetitions each.
    let sizes = [2048usize, 2352, 4096, 64 * 1024, 1024 * 1024];
    let len = media_len as u64;
    let mut state = 0x1234_5678_9abc_def0u64;
    for size in sizes {
        let count = if size >= 1024 * 1024 { 64 } else { 2048 };
        let mut offsets = Vec::with_capacity(count);
        for _ in 0..count {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            offsets.push(if len > size as u64 {
                state % (len - size as u64)
            } else {
                0
            });
        }
        let mut buf = vec![0u8; size];
        let mut direct_runs = Vec::new();
        let mut read_at_runs = Vec::new();
        let mut handle_runs = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            let mut direct = File::open(&direct_path)?;
            for off in &offsets {
                direct.seek(SeekFrom::Start(*off))?;
                direct.read_exact(&mut buf)?;
            }
            direct_runs.push(start.elapsed());

            let start = Instant::now();
            for off in &offsets {
                archive.read_at(entry_name, *off, &mut buf)?;
            }
            read_at_runs.push(start.elapsed());

            let start = Instant::now();
            let mut handle = archive.open_entry(entry_name)?;
            for off in &offsets {
                handle.seek(SeekFrom::Start(*off))?;
                handle.read_exact(&mut buf)?;
            }
            drop(handle);
            handle_runs.push(start.elapsed());
        }
        let (dmin, dmed, dmax, _) = summarize(direct_runs);
        let (amin, amed, amax, _) = summarize(read_at_runs);
        let (hmin, hmed, hmax, _) = summarize(handle_runs);
        println!(
            "random {:>7} B x {:4} x5: direct {:?} [{:?}..{:?}], read_at {:?} [{:?}..{:?}] ({:.1}%), persistent {:?} [{:?}..{:?}] ({:.1}%)",
            size, count, dmed, dmin, dmax, amed, amin, amax,
            dmed.as_secs_f64() / amed.as_secs_f64() * 100.0,
            hmed, hmin, hmax,
            dmed.as_secs_f64() / hmed.as_secs_f64() * 100.0
        );
    }

    let (rss_after, peak_after) = rss_kb().unwrap_or((0, 0));
    println!(
        "RSS KiB: before {} (peak {}), after open {} (peak {}), after reads {} (peak {})",
        rss_before, peak_before, rss_open, peak_open, rss_after, peak_after
    );
    println!("entries written: {}", report.entries.len());
    Ok(())
}
