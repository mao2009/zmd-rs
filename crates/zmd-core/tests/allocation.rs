//! Allocation regression test: a huge `read_range` length must be rejected
//! before a huge buffer is allocated.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Map;
use zmd_core::manifest::{Game, Manifest, Media};
use zmd_core::writer::{EntryRole, WriteOptions, ZmdWriter};
use zmd_core::{Limits, ZmdArchive, ZmdError};

struct TrackingAllocator;

static MAX_ALLOC: AtomicUsize = AtomicUsize::new(0);

// SAFETY: delegates to the system allocator and only records the layout size.
unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MAX_ALLOC.fetch_max(layout.size(), Ordering::SeqCst);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        MAX_ALLOC.fetch_max(new_size, Ordering::SeqCst);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator;

fn media(id: &str, entry: &str) -> Media {
    Media {
        id: id.into(),
        media_type: "optical-disc".into(),
        format: "iso".into(),
        entry: entry.into(),
        files: vec![],
        sequence: None,
        label: None,
        role: None,
        extra: Map::new(),
    }
}

fn manifest() -> Manifest {
    let mut titles = BTreeMap::new();
    titles.insert("en".to_string(), "Alloc Test".to_string());
    Manifest {
        format: "ZMD".into(),
        version: "0.1.0-draft".into(),
        game: Game {
            platform: "ps1".into(),
            titles,
            alternative_titles: Map::new(),
            regions: vec![],
            languages: vec![],
            release_date: None,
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
        media: vec![media("disc1", "media/disc1.bin")],
        manuals: vec![],
        assets: vec![],
        documents: vec![],
        dependencies: vec![],
        extensions: Map::new(),
        extra: Map::new(),
    }
}

#[test]
fn huge_read_range_is_rejected_without_huge_allocation() {
    let data = vec![0x5au8; 4096];
    let mut writer =
        ZmdWriter::new(Cursor::new(Vec::new()), manifest(), WriteOptions::default()).unwrap();
    writer
        .add_entry(
            "media/disc1.bin",
            data.as_slice(),
            Some(data.len() as u64),
            EntryRole::Media,
        )
        .unwrap();
    let (_, sink) = writer.finish().unwrap();
    let mut archive = ZmdArchive::from_source(
        Cursor::new(sink.into_inner()),
        Limits {
            max_read_range_bytes: 1024,
            ..Limits::default()
        },
    )
    .unwrap();

    MAX_ALLOC.store(0, Ordering::SeqCst);
    let err = archive
        .read_range("media/disc1.bin", 0, usize::MAX)
        .err()
        .unwrap();
    assert!(matches!(err, ZmdError::LimitExceeded { .. }), "{err:?}");
    let largest = MAX_ALLOC.load(Ordering::SeqCst);
    assert!(
        largest < 1024 * 1024,
        "read_range allocated {largest} bytes before rejecting"
    );
}
