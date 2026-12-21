#![no_main]
//! Drive one entry handle through varied read/seek/error sequences.

#[path = "fixture.rs"]
mod fixture;

use std::io::{Read, Seek, SeekFrom};

use libfuzzer_sys::fuzz_target;
use zmd_core::{Limits, ZmdArchive};

fuzz_target!(|data: &[u8]| {
    let archive_bytes = fixture::build_archive();
    let mut archive =
        ZmdArchive::from_source(std::io::Cursor::new(archive_bytes), Limits::default()).unwrap();
    let name = if data.first().copied().unwrap_or(0) & 1 == 0 {
        fixture::MEDIA_NAME
    } else {
        fixture::DOC_NAME
    };
    let mut reader = match archive.open_entry(name) {
        Ok(reader) => reader,
        Err(_) => return,
    };

    let mut pos = 1usize;
    let mut failed = false;
    while pos < data.len() {
        let op = data[pos] % 6;
        pos += 1;
        match op {
            0 | 1 => {
                let size = (data.get(pos).copied().unwrap_or(0) as usize % 256) + 1;
                pos += 1;
                let mut buf = vec![0u8; size];
                match reader.read(&mut buf) {
                    Ok(0) => {
                        // Normal EOF is stable, but a failed reader must not
                        // report EOF.
                        assert!(!failed);
                        break;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        if e.kind() != std::io::ErrorKind::Interrupted {
                            failed = true;
                        }
                    }
                }
            }
            2 => {
                // Zero-length read: no-op on a healthy reader, error on a
                // failed one.
                let mut empty = [];
                let result = reader.read(&mut empty);
                if failed {
                    assert!(result.is_err());
                }
            }
            3 => {
                let offset = u64::from(data.get(pos).copied().unwrap_or(0));
                pos += 1;
                let _ = reader.seek(SeekFrom::Start(offset));
            }
            4 => {
                let _ = reader.seek(SeekFrom::End(-1));
            }
            5 => {
                let _ = reader.seek(SeekFrom::Current(-1));
            }
            _ => unreachable!(),
        }
        if failed {
            // Once failed, the reader must never return data or EOF again.
            let mut buf = [0u8; 16];
            assert!(reader.read(&mut buf).is_err());
        }
    }
});
