//! Integrity verification.
//!
//! ZIP CRC32 is the container's built-in integrity check. SHA-256 is computed
//! on demand for manifests, round-trip tests and release checks. The ZMD draft
//! does not define a manifest field for SHA-256 digests, so this crate never
//! invents one: digests are reported to the caller and can be stored in a
//! consumer-specific way.

use std::io::{Read, Seek};

use sha2::{Digest, Sha256};

use crate::error::{Result, ZmdError};
use crate::manifest::MANIFEST_ENTRY;
use crate::reader::{EntryInfo, ZmdArchive};

/// Digest and size information for one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryDigest {
    /// Entry name.
    pub name: String,
    /// Number of bytes read.
    pub size: u64,
    /// CRC32 recorded in the central directory.
    pub crc32_expected: u32,
    /// CRC32 computed from entry data.
    pub crc32_actual: u32,
    /// Lowercase hexadecimal SHA-256.
    pub sha256: String,
    /// CRC matched.
    pub crc_ok: bool,
}

/// One verification failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyFailure {
    /// Entry name.
    pub name: String,
    /// Human readable reason.
    pub reason: String,
}

/// Result of verifying a whole archive.
#[derive(Debug, Clone, Default)]
pub struct VerifyReport {
    /// Per-entry digests for entries that could be read.
    pub entries: Vec<EntryDigest>,
    /// Failures (CRC mismatch, unsafe structure, read error, ...).
    pub failures: Vec<VerifyFailure>,
}

impl VerifyReport {
    /// Whether everything verified.
    pub fn is_ok(&self) -> bool {
        self.failures.is_empty()
    }

    /// Look up a digest.
    pub fn digest(&self, name: &str) -> Option<&EntryDigest> {
        self.entries.iter().find(|e| e.name == name)
    }
}

/// Encode bytes as lowercase hex without an extra dependency.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

/// Verify one entry: read it fully, compute CRC32 and SHA-256.
pub fn verify_entry<R: Read + Seek>(
    archive: &mut ZmdArchive<R>,
    name: &str,
) -> Result<EntryDigest> {
    let info: EntryInfo = archive
        .entry_info(name)
        .cloned()
        .ok_or_else(|| ZmdError::EntryNotFound(name.to_string()))?;
    let mut reader = archive.open_entry(name)?;
    let mut crc = crc32fast::Hasher::new();
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        crc.update(&buf[..n]);
        sha.update(&buf[..n]);
    }
    if size != info.size {
        return Err(ZmdError::Integrity {
            name: name.to_string(),
            detail: format!("read {size} bytes, central directory says {}", info.size),
        });
    }
    let crc_actual = crc.finalize();
    Ok(EntryDigest {
        name: info.name,
        size,
        crc32_expected: info.crc32,
        crc32_actual: crc_actual,
        sha256: hex(&sha.finalize()),
        crc_ok: crc_actual == info.crc32,
    })
}

/// Verify every entry of the archive.
///
/// Errors are collected per entry so a single corrupt member does not hide the
/// state of the others. The manifest is verified first because a broken
/// manifest makes the archive unusable even if the media bytes are intact.
pub fn verify_archive<R: Read + Seek>(archive: &mut ZmdArchive<R>) -> Result<VerifyReport> {
    let mut report = VerifyReport::default();

    match verify_entry(archive, MANIFEST_ENTRY) {
        Ok(digest) => {
            if !digest.crc_ok {
                report.failures.push(VerifyFailure {
                    name: MANIFEST_ENTRY.to_string(),
                    reason: "manifest CRC32 mismatch".into(),
                });
            }
            report.entries.push(digest);
        }
        Err(e) => report.failures.push(VerifyFailure {
            name: MANIFEST_ENTRY.to_string(),
            reason: e.to_string(),
        }),
    }

    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| !e.is_dir && e.name != MANIFEST_ENTRY)
        .map(|e| e.name.clone())
        .collect();
    for name in names {
        match verify_entry(archive, &name) {
            Ok(digest) => {
                if !digest.crc_ok {
                    report.failures.push(VerifyFailure {
                        name: digest.name.clone(),
                        reason: "CRC32 mismatch".into(),
                    });
                }
                report.entries.push(digest);
            }
            Err(e) => report.failures.push(VerifyFailure {
                name,
                reason: e.to_string(),
            }),
        }
    }
    Ok(report)
}

/// Compute the SHA-256 of a file without loading it into memory.
pub fn sha256_file(path: impl AsRef<std::path::Path>) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    Ok(hex(&sha.finalize()))
}
