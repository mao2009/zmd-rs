#![no_main]
use std::io::Cursor;

use libfuzzer_sys::fuzz_target;
use zmd_core::{Limits, ZmdArchive};

fuzz_target!(|data: &[u8]| {
    // The reader must never panic on arbitrary bytes. Errors are expected.
    if let Ok(mut archive) = ZmdArchive::from_source(Cursor::new(data.to_vec()), Limits::strict()) {
        let _ = archive.probe();
        let names: Vec<String> = archive.entries().iter().map(|e| e.name.clone()).collect();
        for name in names {
            let _ = archive.read_range(&name, 0, 64);
        }
    }
});
