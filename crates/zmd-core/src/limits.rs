//! Configurable resource limits.
//!
//! The ZMD specification requires *configurable* limits but leaves the values
//! open (section 8). The defaults below are an implementation policy of
//! zmd-rs 0.1.0, not specification requirements. They are chosen so that a
//! normal multi-disc game archive is comfortably accepted while a hostile
//! archive cannot exhaust memory or disk silently.

/// Resource limits applied while reading or extracting an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Maximum size of `manifest.json` in bytes.
    pub max_manifest_bytes: u64,
    /// Maximum number of ZIP entries.
    pub max_entries: u64,
    /// Maximum JSON nesting depth (objects and arrays).
    pub max_json_depth: usize,
    /// Maximum entry name length in bytes.
    pub max_name_bytes: usize,
    /// Maximum total uncompressed bytes produced while extracting.
    /// `None` disables the check.
    pub max_total_uncompressed: Option<u64>,
    /// Maximum uncompressed bytes for a single compressed entry.
    /// `None` disables the check.
    pub max_entry_uncompressed: Option<u64>,
    /// Maximum compression ratio (uncompressed / compressed) for DEFLATE
    /// entries. One mebibyte of slack is always granted so tiny entries are
    /// not rejected. `None` disables the check.
    pub max_compression_ratio: Option<u64>,
    /// Reject archives whose entry names collide after NFC normalization.
    pub reject_normalization_collisions: bool,
    /// Reject archives whose entry names collide after ASCII case folding.
    pub reject_case_collisions: bool,
    /// Maximum bytes a single `read_range` call may allocate.
    ///
    /// This is an implementation policy (the ZMD draft does not define it).
    /// `read_at` and `DirectEntry` are not affected because the caller
    /// supplies the buffer.
    pub max_read_range_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_manifest_bytes: 16 * 1024 * 1024,
            max_entries: 100_000,
            max_json_depth: 32,
            max_name_bytes: 4096,
            max_total_uncompressed: Some(256 * 1024 * 1024 * 1024),
            max_entry_uncompressed: None,
            max_compression_ratio: Some(1000),
            reject_normalization_collisions: false,
            reject_case_collisions: false,
            max_read_range_bytes: 64 * 1024 * 1024,
        }
    }
}

impl Limits {
    /// Minimal limits for untrusted uploads.
    pub fn strict() -> Self {
        Self {
            max_manifest_bytes: 1024 * 1024,
            max_entries: 10_000,
            max_total_uncompressed: Some(8 * 1024 * 1024 * 1024),
            max_entry_uncompressed: Some(2 * 1024 * 1024 * 1024),
            reject_normalization_collisions: true,
            reject_case_collisions: true,
            max_read_range_bytes: 8 * 1024 * 1024,
            ..Self::default()
        }
    }

    /// Check a count against `max_entries`.
    pub fn check_entries(&self, count: u64) -> crate::Result<()> {
        if count > self.max_entries {
            return Err(crate::ZmdError::LimitExceeded {
                what: "entry count",
                limit: self.max_entries,
            });
        }
        Ok(())
    }

    /// Check the accumulated uncompressed size of an extraction.
    pub fn check_total(&self, total: u64) -> crate::Result<()> {
        if let Some(limit) = self.max_total_uncompressed {
            if total > limit {
                return Err(crate::ZmdError::LimitExceeded {
                    what: "total uncompressed bytes",
                    limit,
                });
            }
        }
        Ok(())
    }

    /// Tighten these limits with another set: the stricter value wins for
    /// every cap, and collision rejection is enabled if either set enables it.
    ///
    /// Used when a caller supplies per-operation limits so that they can never
    /// loosen the limits the archive was opened with.
    pub fn tighten(&mut self, other: &Limits) {
        fn min_opt(a: Option<u64>, b: Option<u64>) -> Option<u64> {
            match (a, b) {
                (Some(x), Some(y)) => Some(x.min(y)),
                (Some(x), None) | (None, Some(x)) => Some(x),
                (None, None) => None,
            }
        }
        self.max_manifest_bytes = self.max_manifest_bytes.min(other.max_manifest_bytes);
        self.max_entries = self.max_entries.min(other.max_entries);
        self.max_json_depth = self.max_json_depth.min(other.max_json_depth);
        self.max_name_bytes = self.max_name_bytes.min(other.max_name_bytes);
        self.max_total_uncompressed =
            min_opt(self.max_total_uncompressed, other.max_total_uncompressed);
        self.max_entry_uncompressed =
            min_opt(self.max_entry_uncompressed, other.max_entry_uncompressed);
        self.max_compression_ratio =
            min_opt(self.max_compression_ratio, other.max_compression_ratio);
        self.max_read_range_bytes = self.max_read_range_bytes.min(other.max_read_range_bytes);
        self.reject_normalization_collisions |= other.reject_normalization_collisions;
        self.reject_case_collisions |= other.reject_case_collisions;
    }

    /// Check a declared size before reading: entry cap and compression ratio.
    pub fn check_declared(&self, compressed: u64, declared: u64) -> crate::Result<()> {
        self.check_ratio(compressed, declared)
    }

    /// Check `current + additional` against the total limit with overflow safety.
    pub fn check_total_add(&self, current: u64, additional: u64) -> crate::Result<u64> {
        let next = current
            .checked_add(additional)
            .ok_or(crate::ZmdError::LimitExceeded {
                what: "total uncompressed bytes",
                limit: self.max_total_uncompressed.unwrap_or(u64::MAX),
            })?;
        self.check_total(next)?;
        Ok(next)
    }

    /// Check the uncompressed size produced by a single compressed entry.
    pub fn check_ratio(&self, compressed: u64, produced: u64) -> crate::Result<()> {
        if let Some(limit) = self.max_entry_uncompressed {
            if produced > limit {
                return Err(crate::ZmdError::LimitExceeded {
                    what: "entry uncompressed bytes",
                    limit,
                });
            }
        }
        if let Some(ratio) = self.max_compression_ratio {
            // One MiB of slack keeps small, highly compressible entries legal.
            let allowed = compressed.saturating_mul(ratio).saturating_add(1024 * 1024);
            if produced > allowed {
                return Err(crate::ZmdError::LimitExceeded {
                    what: "compression ratio",
                    limit: ratio,
                });
            }
        }
        Ok(())
    }
}
