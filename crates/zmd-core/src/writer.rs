//! ZMD archive writer.
//!
//! Media and companion entries are always STORE-compressed. Non-media entries
//! are STORE by default and may be DEFLATE-compressed on request. The archive
//! is written to a temporary file in the destination directory and renamed
//! only after the whole archive (including a validated manifest) has been
//! written successfully, so a failure never destroys an existing file.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tempfile::TempPath;
use zip::write::{SimpleFileOptions, ZipWriter};
use zip::DateTime;

use crate::error::{Result, ZmdError};
use crate::limits::Limits;
use crate::manifest::{Manifest, MANIFEST_ENTRY};
use crate::path::validate_entry_name;
use crate::reader::Method;
use crate::verify::hex;

/// Role of an entry being written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryRole {
    /// Primary media image.
    Media,
    /// Companion file of a media set (BIN/CUE, CCD/IMG/SUB, ...).
    Companion,
    /// Manual page or PDF.
    Manual,
    /// Image or other asset.
    Asset,
    /// Related document.
    Document,
    /// Anything else.
    Other,
}

impl EntryRole {
    fn requires_store(self) -> bool {
        matches!(self, EntryRole::Media | EntryRole::Companion)
    }
}

/// Timestamp recorded in ZIP headers.
///
/// A ZMD-owned value type, so callers do not depend on the `zip` crate. Like
/// the ZIP/DOS field it represents a local wall-clock time without a timezone,
/// with two-second resolution, in the range 1980-01-01 through 2107-12-31.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
}

impl Timestamp {
    /// The DOS epoch, 1980-01-01 00:00:00, used for reproducible archives.
    pub fn dos_epoch() -> Self {
        Self {
            year: 1980,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        }
    }

    /// Build a timestamp from calendar components.
    ///
    /// Returns `None` for values the ZIP field cannot represent exactly:
    /// out-of-range components, an odd second, or second 59/60. Nothing is
    /// silently rounded.
    pub fn new(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Option<Self> {
        DateTime::from_date_and_time(year, month, day, hour, minute, second).ok()?;
        if second > 58 || !second.is_multiple_of(2) {
            return None;
        }
        Some(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })
    }

    /// Calendar year.
    pub fn year(&self) -> u16 {
        self.year
    }

    /// Month (1-12).
    pub fn month(&self) -> u8 {
        self.month
    }

    /// Day of month.
    pub fn day(&self) -> u8 {
        self.day
    }

    /// Hour (0-23).
    pub fn hour(&self) -> u8 {
        self.hour
    }

    /// Minute (0-59).
    pub fn minute(&self) -> u8 {
        self.minute
    }

    /// Second (even, 0-58).
    pub fn second(&self) -> u8 {
        self.second
    }

    /// Convert to the ZIP layer's type (internal use only).
    pub(crate) fn to_zip(self) -> DateTime {
        DateTime::from_date_and_time(
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
        )
        .expect("Timestamp only holds validated components")
    }
}

impl Default for Timestamp {
    fn default() -> Self {
        Self::dos_epoch()
    }
}

/// Writer options.
#[derive(Debug, Clone, Default)]
pub struct WriteOptions {
    /// DEFLATE non-media entries instead of storing them.
    pub compress_non_media: bool,
    /// Allow replacing an existing destination file.
    pub overwrite: bool,
    /// Limits used for manifest validation.
    pub limits: Limits,
    /// Modification time recorded in the ZIP headers. `None` uses the DOS
    /// epoch (1980-01-01) for reproducible archives.
    pub timestamp: Option<Timestamp>,
    /// Force ZIP64 records even for small entries.
    pub force_zip64: bool,
}

/// Description of an entry that was written.
#[derive(Debug, Clone)]
pub struct WrittenEntry {
    /// Entry name.
    pub name: String,
    /// Uncompressed size.
    pub size: u64,
    /// Compression method.
    pub method: Method,
    /// Role.
    pub role: EntryRole,
}

/// Summary of a completed archive.
#[derive(Debug, Clone)]
pub struct WriteReport {
    /// Entries written, excluding `manifest.json`.
    pub entries: Vec<WrittenEntry>,
    /// Total bytes of entry data written.
    pub bytes_written: u64,
    /// SHA-256 of the serialized manifest.
    pub manifest_sha256: String,
    /// Number of media objects in the manifest.
    pub media_count: usize,
}

/// Generic ZMD writer over any `Write + Seek` sink.
pub struct ZmdWriter<W: Write + Seek> {
    zip: ZipWriter<W>,
    manifest: Manifest,
    options: WriteOptions,
    entries: Vec<WrittenEntry>,
    names: HashSet<String>,
}

impl<W: Write + Seek> ZmdWriter<W> {
    /// Create a writer over `sink`.
    pub fn new(sink: W, manifest: Manifest, options: WriteOptions) -> Result<Self> {
        manifest.validate(&options.limits)?;
        Ok(Self {
            zip: ZipWriter::new(sink),
            manifest,
            options,
            entries: Vec::new(),
            names: HashSet::new(),
        })
    }

    /// Current manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Mutable manifest; it is re-validated when the archive is finished.
    pub fn manifest_mut(&mut self) -> &mut Manifest {
        &mut self.manifest
    }

    /// Entries written so far.
    pub fn entries(&self) -> &[WrittenEntry] {
        &self.entries
    }

    fn file_options(
        &self,
        role: EntryRole,
        size_hint: Option<u64>,
        preferred: Option<Method>,
    ) -> (SimpleFileOptions, Method) {
        let (zip_method, method) = if role.requires_store() {
            (zip::CompressionMethod::Stored, Method::Stored)
        } else {
            match preferred {
                Some(Method::Stored) => (zip::CompressionMethod::Stored, Method::Stored),
                Some(Method::Deflated) => (zip::CompressionMethod::Deflated, Method::Deflated),
                None if self.options.compress_non_media => {
                    (zip::CompressionMethod::Deflated, Method::Deflated)
                }
                None => (zip::CompressionMethod::Stored, Method::Stored),
            }
        };
        let large = self.options.force_zip64
            || match size_hint {
                Some(size) => size >= u32::MAX as u64 - 1024,
                None => true,
            };
        let timestamp = self.options.timestamp.unwrap_or_default().to_zip();
        (
            SimpleFileOptions::default()
                .compression_method(zip_method)
                .large_file(large)
                .unix_permissions(0o644)
                .last_modified_time(timestamp),
            method,
        )
    }

    /// Add an entry from a reader.
    ///
    /// `size_hint` is used to decide ZIP64 headers and to detect an input that
    /// changed while it was being read. When it is `None`, ZIP64 headers are
    /// emitted defensively.
    pub fn add_entry<R: Read>(
        &mut self,
        name: &str,
        reader: R,
        size_hint: Option<u64>,
        role: EntryRole,
    ) -> Result<u64> {
        self.add_entry_with_method(name, reader, size_hint, role, None)
    }

    /// Add an entry, preserving a preferred compression method for non-media
    /// entries. Media and companions are always STORE.
    pub fn add_entry_with_method<R: Read>(
        &mut self,
        name: &str,
        mut reader: R,
        size_hint: Option<u64>,
        role: EntryRole,
        preferred: Option<Method>,
    ) -> Result<u64> {
        validate_entry_name(name, &self.options.limits)?;
        if name == MANIFEST_ENTRY {
            return Err(ZmdError::EntryUnusable {
                name: name.to_string(),
                reason: "manifest.json is written by the writer itself".into(),
            });
        }
        if !self.names.insert(name.to_string()) {
            return Err(ZmdError::DuplicateEntry(name.to_string()));
        }
        let (options, actual_method) = self.file_options(role, size_hint, preferred);
        self.zip
            .start_file(name, options)
            .map_err(ZmdError::from_zip)?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut written = 0u64;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            self.zip.write_all(&buf[..n])?;
            written += n as u64;
        }
        if let Some(expected) = size_hint {
            if written != expected {
                return Err(ZmdError::Integrity {
                    name: name.to_string(),
                    detail: format!(
                        "input changed while writing: expected {expected} bytes, read {written}"
                    ),
                });
            }
        }
        self.entries.push(WrittenEntry {
            name: name.to_string(),
            size: written,
            method: actual_method,
            role,
        });
        Ok(written)
    }

    /// Add a file from the filesystem, checking that it does not change while
    /// it is being read.
    pub fn add_file(&mut self, name: &str, path: impl AsRef<Path>, role: EntryRole) -> Result<u64> {
        let path = path.as_ref();
        let before = std::fs::metadata(path)?;
        if !before.is_file() {
            return Err(ZmdError::EntryUnusable {
                name: name.to_string(),
                reason: format!("{} is not a regular file", path.display()),
            });
        }
        let file = File::open(path)?;
        let written = self.add_entry(name, file, Some(before.len()), role)?;
        let after = std::fs::metadata(path)?;
        if after.len() != before.len() || after.modified().ok() != before.modified().ok() {
            return Err(ZmdError::Integrity {
                name: name.to_string(),
                detail: "source file changed while it was being archived".into(),
            });
        }
        Ok(written)
    }

    /// Finish the archive: validate the manifest against the written entries,
    /// append `manifest.json`, and close the ZIP.
    pub fn finish(mut self) -> Result<(WriteReport, W)> {
        self.manifest.validate(&self.options.limits)?;
        let names: Vec<&str> = self.entries.iter().map(|e| e.name.as_str()).collect();
        self.manifest
            .canonicalize_references(names.iter().copied())?;
        self.manifest.validate_references(names.iter().copied())?;

        for stored in self.manifest.stored_entries() {
            let entry = self
                .entries
                .iter()
                .find(|e| e.name == stored)
                .ok_or_else(|| ZmdError::EntryNotFound(stored.to_string()))?;
            if entry.method != Method::Stored {
                return Err(ZmdError::EntryUnusable {
                    name: stored.to_string(),
                    reason: "media entries and companions must use STORE".into(),
                });
            }
        }

        let manifest_text = self.manifest.to_json_pretty()?;
        let manifest_sha256 = hex(&Sha256::digest(manifest_text.as_bytes()));
        let (options, _) =
            self.file_options(EntryRole::Other, Some(manifest_text.len() as u64), None);
        self.zip
            .start_file(MANIFEST_ENTRY, options)
            .map_err(ZmdError::from_zip)?;
        self.zip.write_all(manifest_text.as_bytes())?;

        let media_count = self.manifest.media.len();
        let bytes_written = self.entries.iter().map(|e| e.size).sum();
        let entries = std::mem::take(&mut self.entries);
        let sink = self.zip.finish().map_err(ZmdError::from_zip)?;
        Ok((
            WriteReport {
                entries,
                bytes_written,
                manifest_sha256,
                media_count,
            },
            sink,
        ))
    }
}

/// Archive writer that commits atomically to a destination path.
pub struct ArchiveWriter {
    target: PathBuf,
    overwrite: bool,
    temp: TempPath,
    inner: ZmdWriter<File>,
}

impl ArchiveWriter {
    /// Create a new archive at `target`.
    ///
    /// Nothing is visible at `target` until [`Self::finish`] succeeds.
    pub fn create(
        target: impl AsRef<Path>,
        manifest: Manifest,
        options: WriteOptions,
    ) -> Result<Self> {
        let target = target.as_ref().to_path_buf();
        if target.exists() && !options.overwrite {
            return Err(ZmdError::WouldOverwrite(target.display().to_string()));
        }
        let dir = target.parent().filter(|p| !p.as_os_str().is_empty());
        let temp = match dir {
            Some(dir) => tempfile::NamedTempFile::new_in(dir)?,
            None => tempfile::NamedTempFile::new()?,
        };
        let (file, temp) = temp.into_parts();
        let inner = ZmdWriter::new(file, manifest, options.clone())?;
        Ok(Self {
            target,
            overwrite: options.overwrite,
            temp,
            inner,
        })
    }

    /// Access the underlying writer.
    pub fn writer_mut(&mut self) -> &mut ZmdWriter<File> {
        &mut self.inner
    }

    /// Current manifest.
    pub fn manifest(&self) -> &Manifest {
        self.inner.manifest()
    }

    /// Mutable manifest.
    pub fn manifest_mut(&mut self) -> &mut Manifest {
        self.inner.manifest_mut()
    }

    /// Add a file.
    pub fn add_file(&mut self, name: &str, path: impl AsRef<Path>, role: EntryRole) -> Result<u64> {
        self.inner.add_file(name, path, role)
    }

    /// Add an entry from a reader.
    pub fn add_entry<R: Read>(
        &mut self,
        name: &str,
        reader: R,
        size_hint: Option<u64>,
        role: EntryRole,
    ) -> Result<u64> {
        self.inner.add_entry(name, reader, size_hint, role)
    }

    /// Add an entry preserving a preferred compression method (non-media).
    pub fn add_entry_with_method<R: Read>(
        &mut self,
        name: &str,
        reader: R,
        size_hint: Option<u64>,
        role: EntryRole,
        preferred: Option<Method>,
    ) -> Result<u64> {
        self.inner
            .add_entry_with_method(name, reader, size_hint, role, preferred)
    }

    /// Finish and sync the archive, but keep it in a temporary file.
    ///
    /// This lets an editor release its source archive before replacing it,
    /// which matters on platforms that cannot rename over an open file.
    pub fn finish_pending(self) -> Result<(WriteReport, PendingArchive)> {
        let (report, file) = self.inner.finish()?;
        file.sync_all()?;
        drop(file);
        Ok((
            report,
            PendingArchive {
                target: self.target,
                overwrite: self.overwrite,
                temp: self.temp,
            },
        ))
    }

    /// Finish, sync and atomically publish the archive.
    pub fn finish(self) -> Result<WriteReport> {
        let (report, pending) = self.finish_pending()?;
        pending.commit()?;
        Ok(report)
    }
}

/// A finished archive waiting to be published to its destination.
pub struct PendingArchive {
    target: PathBuf,
    overwrite: bool,
    temp: TempPath,
}

impl PendingArchive {
    /// Destination path.
    pub fn target(&self) -> &Path {
        &self.target
    }

    /// Atomically publish the archive.
    pub fn commit(self) -> Result<()> {
        let result = if self.overwrite {
            self.temp.persist(&self.target)
        } else {
            self.temp.persist_noclobber(&self.target)
        };
        result.map_err(|e| ZmdError::Io(e.error))?;
        Ok(())
    }

    /// Discard the pending archive.
    pub fn abort(self) {
        drop(self.temp);
    }
}
