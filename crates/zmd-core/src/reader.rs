//! ZMD archive reader.
//!
//! The reader keeps only the central directory and the manifest in memory.
//! Media data is never loaded as a whole: STORE entries are exposed as bounded
//! `Read + Seek` handles and compressed entries as streaming readers.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use zip::read::{ZipArchive, ZipFile, ZipFileSeek};
use zip::CompressionMethod;

use crate::error::{Result, ZmdError};
use crate::limits::Limits;
use crate::manifest::{Manifest, MANIFEST_ENTRY};
use crate::path::is_directory_name;
use crate::zip_audit::{audit, ZipAudit};

/// Compression method of an entry, restricted to what ZMD allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// No compression (required for media).
    Stored,
    /// DEFLATE.
    Deflated,
}

#[allow(deprecated)]
fn zip_method_id(method: CompressionMethod) -> u16 {
    match method {
        CompressionMethod::Stored => 0,
        CompressionMethod::Deflated => 8,
        CompressionMethod::Unsupported(id) => id,
        _ => u16::MAX,
    }
}

impl Method {
    fn from_zip(method: CompressionMethod, name: &str) -> Result<Self> {
        match method {
            CompressionMethod::Stored => Ok(Method::Stored),
            CompressionMethod::Deflated => Ok(Method::Deflated),
            other => Err(ZmdError::UnsupportedCompression {
                name: name.to_string(),
                method: zip_method_id(other),
            }),
        }
    }

    /// Human readable name.
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Stored => "stored",
            Method::Deflated => "deflated",
        }
    }
}

/// Metadata for one archive entry.
#[derive(Debug, Clone)]
pub struct EntryInfo {
    /// Index in the ZIP central directory.
    pub index: usize,
    /// Entry name.
    pub name: String,
    /// Uncompressed size.
    pub size: u64,
    /// Compressed size.
    pub compressed_size: u64,
    /// Compression method.
    pub method: Method,
    /// CRC32 from the central directory.
    pub crc32: u32,
    /// Directory entry.
    pub is_dir: bool,
    /// Unix mode from external attributes, if any.
    pub unix_mode: Option<u32>,
}

impl EntryInfo {
    /// Whether the entry supports random access.
    pub fn is_seekable(&self) -> bool {
        self.method == Method::Stored && !self.is_dir
    }
}

/// Lightweight identification information.
#[derive(Debug, Clone)]
pub struct ProbeInfo {
    /// Format marker (`ZMD`).
    pub format: String,
    /// Specification version from the manifest.
    pub spec_version: String,
    /// Platform identifier.
    pub platform: String,
    /// All localized titles.
    pub titles: BTreeMap<String, String>,
    /// Preferred title (English when present, otherwise the first).
    pub title: String,
    /// Number of media objects.
    pub media_count: usize,
    /// Media formats in manifest order.
    pub media_formats: Vec<String>,
    /// Entry that identified the archive.
    pub manifest_entry: String,
}

/// A ZMD archive opened on a seekable source.
pub struct ZmdArchive<R: Read + Seek> {
    zip: ZipArchive<R>,
    manifest: Manifest,
    entries: Vec<EntryInfo>,
    index: HashMap<String, usize>,
    audit: ZipAudit,
    limits: Limits,
}

impl ZmdArchive<File> {
    /// Open a ZMD archive from a filesystem path.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_limits(path, Limits::default())
    }

    /// Open a ZMD archive from a filesystem path with custom limits.
    pub fn open_with_limits(path: impl AsRef<Path>, limits: Limits) -> Result<Self> {
        let file = File::open(path)?;
        Self::from_source(file, limits)
    }
}

impl<R: Read + Seek> ZmdArchive<R> {
    /// Open a ZMD archive from any seekable source.
    ///
    /// Non-seekable sources are outside the direct-access guarantee of the
    /// specification and are not accepted by this reader.
    pub fn from_source(mut source: R, limits: Limits) -> Result<Self> {
        let audit = audit(&mut source, &limits)?;
        source.seek(SeekFrom::Start(0))?;
        let mut zip = ZipArchive::new(source).map_err(ZmdError::from_zip)?;
        limits.check_entries(zip.len() as u64)?;
        if zip.len() as u64 != audit.entry_count {
            return Err(ZmdError::DuplicateEntry(
                "central directory contains duplicate names".into(),
            ));
        }

        let mut entries = Vec::with_capacity(zip.len());
        let mut index = HashMap::with_capacity(zip.len());
        for i in 0..zip.len() {
            let file = zip.by_index(i).map_err(ZmdError::from_zip)?;
            let name = file.name().map_err(ZmdError::from_zip)?.to_string();
            if file.encrypted() {
                return Err(ZmdError::Encrypted(name));
            }
            let method = Method::from_zip(file.compression(), &name)?;
            let info = EntryInfo {
                index: i,
                size: file.size(),
                compressed_size: file.compressed_size(),
                method,
                crc32: file.crc32(),
                is_dir: file.is_dir() || is_directory_name(&name),
                unix_mode: file.unix_mode(),
                name: name.clone(),
            };
            if index.insert(name.clone(), entries.len()).is_some() {
                return Err(ZmdError::DuplicateEntry(name));
            }
            entries.push(info);
        }

        // Exactly one root manifest.
        let manifests: Vec<&EntryInfo> = entries
            .iter()
            .filter(|e| e.name == MANIFEST_ENTRY && !e.is_dir)
            .collect();
        if manifests.len() != 1 {
            return Err(ZmdError::NotZmd(format!(
                "expected exactly one root {MANIFEST_ENTRY}, found {}",
                manifests.len()
            )));
        }
        let manifest_info = manifests[0].clone();
        if manifest_info.size > limits.max_manifest_bytes {
            return Err(ZmdError::LimitExceeded {
                what: "manifest bytes",
                limit: limits.max_manifest_bytes,
            });
        }

        let manifest_text = {
            let mut file = zip.by_name(MANIFEST_ENTRY).map_err(ZmdError::from_zip)?;
            let mut buf = Vec::with_capacity(manifest_info.size.min(64 * 1024) as usize);
            file.by_ref()
                .take(limits.max_manifest_bytes + 1)
                .read_to_end(&mut buf)?;
            if buf.len() as u64 > limits.max_manifest_bytes {
                return Err(ZmdError::LimitExceeded {
                    what: "manifest bytes",
                    limit: limits.max_manifest_bytes,
                });
            }
            String::from_utf8(buf)
                .map_err(|_| ZmdError::Manifest("manifest is not valid UTF-8".into()))?
        };
        if manifest_text.len() as u64 != manifest_info.size {
            return Err(ZmdError::Integrity {
                name: MANIFEST_ENTRY.to_string(),
                detail: "manifest size differs from central directory".into(),
            });
        }
        let mut manifest = Manifest::from_json(&manifest_text, &limits)?;
        validate_manifest_against_entries(&mut manifest, &entries, &index, &limits)?;

        Ok(Self {
            zip,
            manifest,
            entries,
            index,
            audit,
            limits,
        })
    }

    /// Parsed manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Mutable manifest.
    ///
    /// The manifest may be temporarily invalid after mutation. Call
    /// [`Self::validate_manifest`] before using or persisting the archive; the
    /// editor and writer re-validate on commit, and opening an archive always
    /// validates.
    pub fn manifest_mut(&mut self) -> &mut Manifest {
        &mut self.manifest
    }

    /// Entry metadata in central directory order.
    pub fn entries(&self) -> &[EntryInfo] {
        &self.entries
    }

    /// Structural audit data.
    pub fn audit(&self) -> &ZipAudit {
        &self.audit
    }

    /// Active limits.
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the archive has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Metadata for one entry.
    pub fn entry_info(&self, name: &str) -> Option<&EntryInfo> {
        self.index.get(name).map(|i| &self.entries[*i])
    }

    /// Whether an entry exists.
    pub fn contains(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    /// Lightweight probe information. Media data is not read.
    pub fn probe(&self) -> ProbeInfo {
        let title = self
            .manifest
            .game
            .titles
            .get("en")
            .cloned()
            .or_else(|| self.manifest.game.titles.values().next().cloned())
            .unwrap_or_default();
        ProbeInfo {
            format: self.manifest.format.clone(),
            spec_version: self.manifest.version.clone(),
            platform: self.manifest.game.platform.clone(),
            titles: self.manifest.game.titles.clone(),
            title,
            media_count: self.manifest.media.len(),
            media_formats: self
                .manifest
                .media
                .iter()
                .map(|m| m.format.clone())
                .collect(),
            manifest_entry: MANIFEST_ENTRY.to_string(),
        }
    }

    /// Re-check the manifest against the current entry set.
    ///
    /// Performs the same checks as opening an archive: structural validation,
    /// reference canonicalization and existence, directory-reference
    /// rejection, and the STORE requirement for media and companions.
    pub fn validate_manifest(&mut self) -> Result<()> {
        validate_manifest_against_entries(
            &mut self.manifest,
            &self.entries,
            &self.index,
            &self.limits,
        )
    }

    /// Open an entry for streaming or (STORE only) random access.
    ///
    /// Only one entry handle can be active per archive at a time; the Rust
    /// borrow checker enforces this. Use [`Self::read_at`] for interleaved
    /// random reads.
    pub fn open_entry(&mut self, name: &str) -> Result<EntryReader<'_, R>> {
        let limits = self.limits.clone();
        self.open_entry_with_limits(name, limits)
    }

    /// Open an entry using explicit limits for decompression checks.
    ///
    /// The archive's own limits still apply to the container; the supplied
    /// limits additionally bound the bytes produced while reading.
    pub fn open_entry_with_limits(
        &mut self,
        name: &str,
        limits: Limits,
    ) -> Result<EntryReader<'_, R>> {
        let info = self
            .entry_info(name)
            .cloned()
            .ok_or_else(|| ZmdError::EntryNotFound(name.to_string()))?;
        if info.is_dir {
            return Err(ZmdError::EntryUnusable {
                name: name.to_string(),
                reason: "directory entry".into(),
            });
        }
        // Caller limits may only tighten the archive limits.
        let mut effective = self.limits.clone();
        effective.tighten(&limits);
        let inner = match info.method {
            Method::Stored => EntryReaderInner::Stored(StoredEntry {
                inner: self
                    .zip
                    .by_index_seek(info.index)
                    .map_err(ZmdError::from_zip)?,
            }),
            Method::Deflated => EntryReaderInner::Deflated(
                self.zip.by_index(info.index).map_err(ZmdError::from_zip)?,
            ),
        };
        Ok(EntryReader {
            name: info.name,
            len: info.size,
            compressed: info.compressed_size,
            method: info.method,
            limits: effective,
            produced: 0,
            failed: None,
            inner,
        })
    }

    /// Read the whole entry into `out`, returning the number of bytes written.
    ///
    /// CRC32 is computed while copying and compared with the central
    /// directory. A mismatch is an [`ZmdError::Integrity`] error, so extraction
    /// never silently writes corrupted STORE data (the ZIP layer already
    /// checks DEFLATE entries).
    pub fn extract_entry(&mut self, name: &str, out: &mut impl Write) -> Result<u64> {
        let limits = self.limits.clone();
        self.extract_entry_with_limits(name, out, &limits)
    }

    /// Extract an entry while applying `limits` to declared size, compression
    /// ratio and cumulative output *during* the copy.
    ///
    /// No byte that would exceed a limit is written to `out`. On error the
    /// caller's output may already contain earlier bytes (for a file
    /// destination, extraction uses a temporary file and discards it), and
    /// nothing beyond the limit is emitted.
    pub fn extract_entry_with_limits(
        &mut self,
        name: &str,
        out: &mut impl Write,
        limits: &Limits,
    ) -> Result<u64> {
        let info = self
            .entry_info(name)
            .cloned()
            .ok_or_else(|| ZmdError::EntryNotFound(name.to_string()))?;
        if info.is_dir {
            return Err(ZmdError::EntryUnusable {
                name: name.to_string(),
                reason: "directory entry".into(),
            });
        }
        let mut effective = self.limits.clone();
        effective.tighten(limits);
        effective.check_declared(info.compressed_size, info.size)?;
        let expected_crc = info.crc32;
        let mut reader = self.open_entry_with_limits(name, effective.clone())?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut total = 0u64;
        let mut crc = crc32fast::Hasher::new();
        loop {
            let n = reader.read(&mut buf).map_err(io_to_zmd)?;
            if n == 0 {
                break;
            }
            // Check before writing: the chunk stays in memory on failure.
            total = effective.check_total_add(total, n as u64)?;
            crc.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        if total != info.size {
            return Err(ZmdError::Integrity {
                name: name.to_string(),
                detail: format!("size mismatch: declared {}, extracted {total}", info.size),
            });
        }
        let actual = crc.finalize();
        if actual != expected_crc {
            return Err(ZmdError::Integrity {
                name: name.to_string(),
                detail: format!("CRC32 mismatch: expected {expected_crc:08x}, got {actual:08x}"),
            });
        }
        Ok(total)
    }

    /// Read at an absolute offset inside an entry without keeping a handle.
    ///
    /// Only STORE entries can be read at arbitrary offsets. Reads are bounded
    /// by the entry and never cross into a neighbouring entry.
    pub fn read_at(&mut self, name: &str, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let mut reader = self.open_entry(name)?;
        if !reader.is_seekable() {
            return Err(ZmdError::EntryNotSeekable(name.to_string()));
        }
        reader.seek(SeekFrom::Start(offset)).map_err(io_to_zmd)?;
        let n = reader.read(buf).map_err(io_to_zmd)?;
        Ok(n)
    }

    /// Read the entry at `offset` into a freshly allocated buffer of at most
    /// `length` bytes (clamped at the end of the entry).
    ///
    /// The allocation is clamped to the remaining entry size before it
    /// happens, and the clamped size is checked against
    /// [`Limits::max_read_range_bytes`]. A huge `length` near EOF therefore
    /// returns the remaining bytes instead of failing.
    pub fn read_range(&mut self, name: &str, offset: u64, length: usize) -> Result<Vec<u8>> {
        let info = self
            .entry_info(name)
            .cloned()
            .ok_or_else(|| ZmdError::EntryNotFound(name.to_string()))?;
        // Validate everything that can be checked cheaply before allocating.
        if info.is_dir {
            return Err(ZmdError::EntryUnusable {
                name: name.to_string(),
                reason: "directory entry".into(),
            });
        }
        if info.method != Method::Stored {
            return Err(ZmdError::EntryNotSeekable(name.to_string()));
        }
        if offset > info.size {
            return Err(ZmdError::EntryUnusable {
                name: name.to_string(),
                reason: format!("offset {offset} is beyond the entry size {}", info.size),
            });
        }
        let available = info.size - offset;
        let max = usize::try_from(self.limits.max_read_range_bytes).unwrap_or(usize::MAX);
        let want = length.min(usize::try_from(available).unwrap_or(usize::MAX));
        if want > max {
            return Err(ZmdError::LimitExceeded {
                what: "read_range bytes",
                limit: self.limits.max_read_range_bytes,
            });
        }
        let mut buf = Vec::new();
        buf.try_reserve_exact(want)
            .map_err(|_| ZmdError::AllocationFailed {
                requested: want as u64,
            })?;
        buf.resize(want, 0);
        let n = self.read_at(name, offset, &mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }

    /// Absolute byte span of a STORE entry in the underlying source.
    ///
    /// The offset and length come from the audited central directory and local
    /// header, so they never overlap another entry. Useful for handing a
    /// bounded region to an external consumer (for example an emulator VFS)
    /// without keeping the archive open.
    pub fn stored_span(&self, name: &str) -> Result<(u64, u64)> {
        let info = self
            .entry_info(name)
            .ok_or_else(|| ZmdError::EntryNotFound(name.to_string()))?;
        if info.method != Method::Stored || info.is_dir {
            return Err(ZmdError::EntryNotSeekable(name.to_string()));
        }
        let audited = self
            .audit
            .entry(name)
            .ok_or_else(|| ZmdError::EntryNotFound(name.to_string()))?;
        Ok((audited.data_start, info.size))
    }

    /// Consume the archive and return the underlying ZIP reader.
    ///
    /// Extension API behind the non-default `raw-zip` feature. It exposes a
    /// `zip` type and is deliberately outside the compatibility guarantees;
    /// prefer [`Self::open_entry`], [`Self::read_at`] or [`Self::stored_span`].
    #[cfg(feature = "raw-zip")]
    pub fn into_zip(self) -> ZipArchive<R> {
        self.zip
    }
}

fn io_to_zmd(err: io::Error) -> ZmdError {
    ZmdError::Io(err)
}

/// Bounded random-access handle for a STORE entry.
///
/// The `SeekableTake` inside the zip crate caps reads at the entry length.
/// `EntryReader` validates seek targets against the real length before
/// delegating here.
struct StoredEntry<'a, R: Read + Seek> {
    inner: ZipFileSeek<'a, R>,
}

impl<R: Read + Seek> StoredEntry<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }

    fn seek_start(&mut self, target: u64) -> io::Result<()> {
        self.inner.seek(SeekFrom::Start(target))?;
        Ok(())
    }
}

/// Validate a manifest against the entries of an archive.
///
/// Shared by archive opening and [`ZmdArchive::validate_manifest`] so the two
/// paths cannot drift.
fn validate_manifest_against_entries(
    manifest: &mut Manifest,
    entries: &[EntryInfo],
    index: &HashMap<String, usize>,
    limits: &Limits,
) -> Result<()> {
    manifest.validate(limits)?;
    let file_entries: Vec<&str> = entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| e.name.as_str())
        .collect();
    manifest.canonicalize_references(file_entries.iter().copied())?;

    // Give a specific error for directory references before the generic
    // unresolved-reference check.
    let references: Vec<String> = manifest
        .referenced_entries()
        .into_iter()
        .map(str::to_string)
        .collect();
    for reference in &references {
        if let Some(i) = index.get(reference) {
            if entries[*i].is_dir {
                return Err(ZmdError::EntryUnusable {
                    name: reference.clone(),
                    reason: "manifest references a directory entry".into(),
                });
            }
        }
    }
    manifest.validate_references(file_entries.iter().copied())?;

    // Media and companions MUST be stored.
    for name in manifest.stored_entries() {
        let info = index
            .get(name)
            .map(|i| &entries[*i])
            .ok_or_else(|| ZmdError::EntryNotFound(name.to_string()))?;
        if info.method != Method::Stored {
            return Err(ZmdError::EntryUnusable {
                name: name.to_string(),
                reason: "media entries and companions must use STORE".into(),
            });
        }
    }
    Ok(())
}

/// A bounded `Read + Seek` view over a byte range of an owned source.
///
/// Unlike [`EntryReader`], a `DirectEntry` owns its source, so it can outlive
/// the archive it came from and several of them can be used independently.
/// Offsets are relative to the start of the range; seeks outside the range are
/// rejected and reads never cross the end.
pub struct DirectEntry<R> {
    inner: R,
    start: u64,
    len: u64,
    pos: u64,
}

impl<R: Read + Seek> DirectEntry<R> {
    /// Create a bounded view. `start + len` must not overflow.
    pub fn new(mut inner: R, start: u64, len: u64) -> Result<Self> {
        let end = start
            .checked_add(len)
            .ok_or_else(|| ZmdError::EntryUnusable {
                name: "<direct>".into(),
                reason: "range overflows u64".into(),
            })?;
        inner.seek(SeekFrom::Start(start))?;
        let actual_len = inner.seek(SeekFrom::End(0))?;
        if end > actual_len {
            return Err(ZmdError::EntryUnusable {
                name: "<direct>".into(),
                reason: "range extends beyond the source".into(),
            });
        }
        inner.seek(SeekFrom::Start(start))?;
        Ok(Self {
            inner,
            start,
            len,
            pos: 0,
        })
    }

    /// Length of the bounded range.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Whether the range is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Current position relative to the range.
    pub fn position(&self) -> u64 {
        self.pos
    }

    /// Consume and return the source.
    pub fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: Read + Seek> Read for DirectEntry<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.len - self.pos;
        if remaining == 0 {
            return Ok(0);
        }
        let max = std::cmp::min(remaining, buf.len() as u64) as usize;
        let n = self.inner.read(&mut buf[..max])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for DirectEntry<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(offset) => self.len.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.pos.checked_add_signed(offset),
        };
        let target = target
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid seek position"))?;
        if target > self.len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek beyond the end of the entry",
            ));
        }
        self.inner.seek(SeekFrom::Start(self.start + target))?;
        self.pos = target;
        Ok(target)
    }
}

enum EntryReaderInner<'a, R: Read + Seek> {
    Stored(StoredEntry<'a, R>),
    Deflated(ZipFile<'a, R>),
}

/// Error carried inside `io::Error` by [`EntryReader`] so extraction can map
/// it back to a structured [`ZmdError`].
#[derive(Debug)]
pub(crate) enum EntryReadError {
    /// A configured limit was exceeded.
    Limit {
        /// Limit name.
        what: &'static str,
        /// Configured value.
        limit: u64,
    },
    /// The produced size disagrees with the central directory.
    Size {
        /// Declared size.
        declared: u64,
        /// Produced size.
        produced: u64,
        /// True when more than declared was produced.
        over: bool,
    },
}

impl std::fmt::Display for EntryReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EntryReadError::Limit { what, limit } => {
                write!(f, "resource limit exceeded: {what} (limit {limit})")
            }
            EntryReadError::Size {
                declared,
                produced,
                over,
            } => write!(
                f,
                "entry size mismatch: declared {declared}, produced {produced}{}",
                if *over { " (over)" } else { " (under)" }
            ),
        }
    }
}

impl std::error::Error for EntryReadError {}

fn entry_io_error(err: EntryReadError) -> io::Error {
    let kind = match &err {
        EntryReadError::Limit { .. } => io::ErrorKind::InvalidData,
        EntryReadError::Size { over: true, .. } => io::ErrorKind::InvalidData,
        EntryReadError::Size { .. } => io::ErrorKind::UnexpectedEof,
    };
    io::Error::new(kind, err)
}

/// A reader over one entry.
///
/// STORE entries implement [`Seek`] with validated bounds. DEFLATE entries are
/// streaming only; seeking returns an error. CRC32 is verified by the ZIP layer
/// when a compressed entry is read to EOF, but a random-access read of a STORE
/// entry does **not** verify CRC32. Use [`crate::verify::verify_entry`] when
/// full validation is required.
pub struct EntryReader<'a, R: Read + Seek> {
    name: String,
    len: u64,
    compressed: u64,
    method: Method,
    limits: Limits,
    produced: u64,
    failed: Option<(io::ErrorKind, String)>,
    inner: EntryReaderInner<'a, R>,
}

impl<R: Read + Seek> EntryReader<'_, R> {
    /// Entry name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Uncompressed length.
    pub fn len(&self) -> u64 {
        self.len
    }
    /// Whether the entry is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Whether [`Seek`] is supported.
    pub fn is_seekable(&self) -> bool {
        matches!(self.inner, EntryReaderInner::Stored(_))
    }
    /// Compression method.
    pub fn method(&self) -> Method {
        self.method
    }
    /// Bytes produced so far by this handle.
    pub fn position(&self) -> u64 {
        self.produced
    }
}

impl<R: Read + Seek> EntryReader<'_, R> {
    fn fail(&mut self, err: EntryReadError) -> io::Error {
        let io_err = entry_io_error(err);
        self.failed = Some((io_err.kind(), io_err.to_string()));
        io_err
    }

    fn poisoned(&self) -> Option<io::Error> {
        self.failed.as_ref().map(|(kind, message)| {
            io::Error::new(
                *kind,
                format!("entry reader is in a failed state: {message}"),
            )
        })
    }
}

impl<R: Read + Seek> Read for EntryReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // Once an unrecoverable error happened, never return data or EOF again.
        if let Some(err) = self.poisoned() {
            return Err(err);
        }
        if buf.is_empty() {
            // A zero-length read is a no-op even before EOF.
            return Ok(0);
        }
        let read = match &mut self.inner {
            EntryReaderInner::Stored(s) => s.read(buf),
            EntryReaderInner::Deflated(z) => z.read(buf),
        };
        let n = match read {
            Ok(n) => n,
            Err(e) => {
                // Interrupted (and WouldBlock) are retryable and do not poison
                // the reader; every other error is unrecoverable.
                if !matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) {
                    self.failed = Some((e.kind(), e.to_string()));
                }
                return Err(e);
            }
        };
        if n == 0 {
            // EOF: the declared uncompressed size must have been produced.
            if self.produced != self.len {
                return Err(self.fail(EntryReadError::Size {
                    declared: self.len,
                    produced: self.produced,
                    over: false,
                }));
            }
            return Ok(0);
        }
        let next = match self.produced.checked_add(n as u64) {
            Some(next) => next,
            None => {
                return Err(self.fail(EntryReadError::Size {
                    declared: self.len,
                    produced: u64::MAX,
                    over: true,
                }))
            }
        };
        if next > self.len {
            // The stream produced more than the central directory declared.
            return Err(self.fail(EntryReadError::Size {
                declared: self.len,
                produced: next,
                over: true,
            }));
        }
        self.produced = next;
        if self.method == Method::Deflated {
            if let Err(e) = self.limits.check_ratio(self.compressed, self.produced) {
                let (what, limit) = match &e {
                    ZmdError::LimitExceeded { what, limit } => (*what, *limit),
                    _ => ("entry decompression", 0),
                };
                return Err(self.fail(EntryReadError::Limit { what, limit }));
            }
        }
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for EntryReader<'_, R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if let Some(err) = self.poisoned() {
            return Err(err);
        }
        match &mut self.inner {
            EntryReaderInner::Stored(s) => {
                // Validate against the real entry length before delegating.
                let target = match pos {
                    SeekFrom::Start(offset) => Some(offset),
                    SeekFrom::End(offset) => self.len.checked_add_signed(offset),
                    SeekFrom::Current(offset) => self.produced.checked_add_signed(offset),
                };
                let target = target.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "invalid seek position")
                })?;
                if target > self.len {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "seek beyond the end of the entry",
                    ));
                }
                s.seek_start(target)?;
                self.produced = target;
                Ok(target)
            }
            EntryReaderInner::Deflated(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "DEFLATE entries are streaming only",
            )),
        }
    }
}
