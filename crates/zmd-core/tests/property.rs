//! Property-based tests for bounded access and path validation.

use std::io::{Cursor, Read, Seek, SeekFrom};

use proptest::prelude::*;
use zmd_core::path::validate_entry_name;
use zmd_core::reader::DirectEntry;
use zmd_core::Limits;

fn data_strategy() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..4096)
}

proptest! {
    /// Reads through a bounded view always equal the corresponding slice of
    /// the source, and never cross the end of the range.
    #[test]
    fn direct_entry_reads_are_bounded(
        source in data_strategy(),
        start in 0usize..2048,
        len in 0usize..2048,
        reads in prop::collection::vec((0usize..4096, 0usize..512), 0..32),
    ) {
        let start = start.min(source.len());
        let len = len.min(source.len() - start);
        let cursor = Cursor::new(source.clone());
        let mut entry = DirectEntry::new(cursor, start as u64, len as u64).unwrap();
        prop_assert_eq!(entry.len(), len as u64);
        for (off, size) in reads {
            let target = off as u64;
            if target > len as u64 {
                prop_assert!(entry.seek(SeekFrom::Start(target)).is_err());
                continue;
            }
            entry.seek(SeekFrom::Start(target)).unwrap();
            let mut buf = vec![0u8; size];
            let n = entry.read(&mut buf).unwrap();
            let expected_end = (target as usize + size).min(len);
            prop_assert_eq!(n, expected_end - target as usize);
            prop_assert_eq!(
                &buf[..n],
                &source[start + target as usize..start + expected_end]
            );
        }
    }

    /// Any name accepted by the validator has safe components.
    #[test]
    fn accepted_names_are_safe(name in ".*") {
        if validate_entry_name(&name, &Limits::default()).is_ok() {
            prop_assert!(!name.contains('\\'));
            prop_assert!(!name.contains('\0'));
            prop_assert!(!name.starts_with('/'));
            for component in name.trim_end_matches('/').split('/') {
                prop_assert!(!component.is_empty());
                prop_assert!(component != ".");
                prop_assert!(component != "..");
            }
        }
    }

    /// Names with a parent component are always rejected.
    #[test]
    fn parent_components_are_rejected(prefix in "[a-z]{0,8}", suffix in "[a-z]{0,8}") {
        let name = format!("{prefix}/../{suffix}");
        prop_assert!(validate_entry_name(&name, &Limits::default()).is_err());
    }
}
