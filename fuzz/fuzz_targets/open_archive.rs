#![no_main]
use std::io::{Cursor, Read, Seek, SeekFrom};

use libfuzzer_sys::fuzz_target;
use zmd_core::{Limits, ZmdArchive};

fuzz_target!(|data: &[u8]| {
    // The reader must never panic on arbitrary bytes. Errors are expected.
    if let Ok(mut archive) = ZmdArchive::from_source(Cursor::new(data.to_vec()), Limits::strict()) {
        let _ = archive.probe();
        let _ = archive.manifest().to_json_pretty();
        let _ = archive.validate_manifest();
        let names: Vec<String> = archive.entries().iter().map(|e| e.name.clone()).collect();
        for name in names {
            let _ = archive.read_range(&name, 0, 4096);
            let _ = archive.read_at(&name, 0, &mut [0u8; 2352]);
            if let Ok(mut reader) = archive.open_entry(&name) {
                let mut buf = [0u8; 4096];
                for _ in 0..4 {
                    if reader.read(&mut buf).unwrap_or(0) == 0 {
                        break;
                    }
                }
                let _ = reader.seek(SeekFrom::Start(0));
            }
            let mut sink = std::io::sink();
            let _ = archive.extract_entry(&name, &mut sink);
        }
    }
});
