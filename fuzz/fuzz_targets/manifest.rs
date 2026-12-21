#![no_main]
use libfuzzer_sys::fuzz_target;
use zmd_core::manifest::Manifest;
use zmd_core::Limits;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = Manifest::from_json(text, &Limits::strict());
    }
});
