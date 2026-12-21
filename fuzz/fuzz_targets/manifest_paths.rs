#![no_main]
use libfuzzer_sys::fuzz_target;
use zmd_core::path::{find_collisions, resolve_reference, validate_entry_name};
use zmd_core::Limits;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let limits = Limits::strict();
        let _ = validate_entry_name(text, &limits);
        let _ = resolve_reference(text, text);
        let _ = resolve_reference("media/disc/disc.cue", text);
        let _ = find_collisions([text, text], &limits);
    }
});
