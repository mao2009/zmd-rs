#![no_main]
//! Random-access invariants for STORE entries: bounded reads must match the
//! original media bytes and never cross the entry boundary.

#[path = "fixture.rs"]
mod fixture;

use std::io::{Cursor, Read, Seek, SeekFrom};

use libfuzzer_sys::fuzz_target;
use zmd_core::reader::DirectEntry;
use zmd_core::{Limits, ZmdArchive};

fn u64_at(data: &[u8], pos: usize) -> u64 {
    let mut b = [0u8; 8];
    for (i, slot) in b.iter_mut().enumerate() {
        *slot = data.get(pos + i).copied().unwrap_or(0);
    }
    u64::from_le_bytes(b)
}

fuzz_target!(|data: &[u8]| {
    let media = fixture::media_data();
    let archive_bytes = fixture::build_archive();
    let mut archive =
        ZmdArchive::from_source(Cursor::new(archive_bytes), Limits::default()).unwrap();
    let len = media.len() as u64;

    let mut pos = 0usize;
    while pos + 12 <= data.len() {
        let offset = u64_at(data, pos) % (len + 32);
        let length = (u16::from_le_bytes([data[pos + 8], data[pos + 9]]) as usize) % 4096;
        let action = data[pos + 10] % 4;
        pos += 12;

        match action {
            0 => {
                let mut buf = vec![0u8; length];
                match archive.read_at(fixture::MEDIA_NAME, offset, &mut buf) {
                    Ok(n) => {
                        assert!(offset <= len);
                        let end = usize::min((offset as usize).saturating_add(n), media.len());
                        assert_eq!(&buf[..n], &media[offset as usize..end]);
                    }
                    Err(_) => assert!(offset > len || length == 0),
                }
            }
            1 => match archive.read_range(fixture::MEDIA_NAME, offset, length) {
                Ok(buf) => {
                    assert!(offset <= len);
                    let end = usize::min((offset as usize).saturating_add(buf.len()), media.len());
                    assert_eq!(buf, media[offset as usize..end]);
                }
                Err(_) => {
                    // Only an out-of-range offset or a configured cap may fail.
                    assert!(offset > len || length > archive.limits().max_read_range_bytes as usize)
                }
            },
            2 => {
                if let Ok(mut reader) = archive.open_entry(fixture::MEDIA_NAME) {
                    if offset <= len {
                        reader.seek(SeekFrom::Start(offset)).unwrap();
                        let mut buf = vec![0u8; length];
                        let n = reader.read(&mut buf).unwrap();
                        // A read may legally return fewer bytes.
                        let end = usize::min(offset as usize + n, media.len());
                        assert_eq!(&buf[..n], &media[offset as usize..end]);
                    } else {
                        assert!(reader.seek(SeekFrom::Start(offset)).is_err());
                    }
                }
            }
            _ => {
                let start = offset.min(len);
                let available = len - start;
                let take = (length as u64).min(available);
                let mut direct = DirectEntry::new(Cursor::new(media.clone()), start, take).unwrap();
                let mut buf = vec![0u8; length.min(4096)];
                let n = direct.read(&mut buf).unwrap();
                let end = (start as usize + n).min(media.len());
                assert_eq!(&buf[..n], &media[start as usize..end]);
                assert!(direct.seek(SeekFrom::Start(take + 1)).is_err());
            }
        }
    }
});
