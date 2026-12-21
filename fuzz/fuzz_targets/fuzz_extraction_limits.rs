#![no_main]
//! Extraction limits: a hostile limit profile must never allow more bytes to
//! be written than the effective limit.

#[path = "fixture.rs"]
mod fixture;

use std::io::{Cursor, Write};

use libfuzzer_sys::fuzz_target;
use zmd_core::{Limits, ZmdArchive};

#[derive(Default)]
struct CountingWriter {
    bytes: u64,
    attempted: u64,
    hard_cap: u64,
}

impl Write for CountingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let next = self.bytes + buf.len() as u64;
        // Record the attempt even when the hard cap rejects it, so an
        // over-limit write cannot hide behind the error return.
        self.attempted = self.attempted.saturating_add(buf.len() as u64);
        if next > self.hard_cap {
            return Err(std::io::Error::other("hard cap"));
        }
        self.bytes = next;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn u16_at(data: &[u8], pos: usize) -> u16 {
    u16::from_le_bytes([
        data.get(pos).copied().unwrap_or(0),
        data.get(pos + 1).copied().unwrap_or(0),
    ])
}

fuzz_target!(|data: &[u8]| {
    let archive_bytes = fixture::build_archive();
    let mut archive =
        ZmdArchive::from_source(Cursor::new(archive_bytes), Limits::default()).unwrap();

    let max_entry = if data.first().copied().unwrap_or(0) & 1 == 1 {
        Some(u64::from(u16_at(data, 1)) % (1024 * 1024))
    } else {
        None
    };
    let ratio = if data.get(3).copied().unwrap_or(0) & 1 == 1 {
        Some(1 + u64::from(data.get(4).copied().unwrap_or(0)) % 100)
    } else {
        None
    };
    let total = if data.get(5).copied().unwrap_or(0) & 1 == 1 {
        Some(u64::from(u16_at(data, 6)) % (1024 * 1024))
    } else {
        None
    };
    let read_cap = 1 + u64::from(u16_at(data, 8)) % 8192;

    let limits = Limits {
        max_entry_uncompressed: max_entry,
        max_compression_ratio: ratio,
        max_total_uncompressed: total,
        max_read_range_bytes: read_cap,
        ..Limits::default()
    };

    let hard_cap = total
        .or(max_entry)
        .map(|v| v.saturating_add(256 * 1024))
        .unwrap_or(8 * 1024 * 1024);
    let mut writer = CountingWriter {
        bytes: 0,
        attempted: 0,
        hard_cap,
    };
    let result = archive.extract_entry_with_limits(fixture::DOC_NAME, &mut writer, &limits);
    if let Some(limit) = max_entry {
        assert!(writer.attempted <= limit, "{} > entry limit {limit}", writer.attempted);
    }
    if let Some(limit) = total {
        assert!(writer.attempted <= limit, "{} > total limit {limit}", writer.attempted);
    }
    let _ = result;

    let offset = u64::from(u16_at(data, 10)) % 1024;
    let length = u16_at(data, 12) as usize;
    // `read_range` uses the limits of the archive it was opened with.
    let mut limited = ZmdArchive::from_source(
        Cursor::new(fixture::build_archive()),
        Limits {
            max_read_range_bytes: read_cap,
            ..Limits::default()
        },
    )
    .unwrap();
    if let Ok(buf) = limited.read_range(fixture::MEDIA_NAME, offset, length) {
        assert!(buf.len() as u64 <= read_cap);
    }
});
