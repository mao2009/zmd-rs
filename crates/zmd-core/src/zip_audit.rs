//! Structural ZIP audit.
//!
//! The `zip` crate performs the actual parsing and decompression. This module
//! adds the checks that ZMD section 8 requires but that a general purpose ZIP
//! reader does not necessarily enforce: duplicate names, local/central header
//! consistency, overlapping entry ranges, encryption, split archives, special
//! file types and path safety. It is deliberately read-only and never
//! decompresses entry data.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};

use crate::error::{Result, ZmdError};
use crate::limits::Limits;
use crate::path::{check_collisions, validate_entry_name};

const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const LOCAL_SIG: u32 = 0x0403_4b50;
const ZIP64_EXTRA_ID: u16 = 0x0001;

/// One entry as described by the central directory plus its local header.
#[derive(Debug, Clone)]
pub struct AuditEntry {
    /// Entry name.
    pub name: String,
    /// ZIP compression method.
    pub method: u16,
    /// General purpose flags.
    pub flags: u16,
    /// CRC32 from the central directory.
    pub crc32: u32,
    /// Compressed size.
    pub compressed_size: u64,
    /// Uncompressed size.
    pub uncompressed_size: u64,
    /// Offset of the local header relative to the archive start.
    pub local_header_offset: u64,
    /// Absolute offset of entry data in the underlying reader.
    pub data_start: u64,
    /// External attributes.
    pub external_attributes: u32,
    /// Unix mode from external attributes, if any.
    pub unix_mode: Option<u32>,
    /// Whether the entry is a directory.
    pub is_dir: bool,
}

impl AuditEntry {
    /// Absolute end offset (exclusive) of the entry data.
    pub fn data_end(&self) -> u64 {
        self.data_start.saturating_add(self.compressed_size)
    }
}

/// Result of a structural audit.
#[derive(Debug, Clone)]
pub struct ZipAudit {
    /// Number of central directory entries.
    pub entry_count: u64,
    /// Bytes prepended before the archive, if any.
    pub archive_offset: u64,
    /// Absolute start of the central directory.
    pub central_directory_start: u64,
    /// Audited entries in central directory order.
    pub entries: Vec<AuditEntry>,
}

impl ZipAudit {
    /// Find an entry by exact name.
    pub fn entry(&self, name: &str) -> Option<&AuditEntry> {
        self.entries.iter().find(|e| e.name == name)
    }
}

struct Bounded<'a, R> {
    inner: &'a mut R,
    pos: u64,
    end: u64,
}

impl<'a, R: Read + Seek> Bounded<'a, R> {
    fn new(inner: &'a mut R, start: u64, end: u64) -> Result<Self> {
        if start > end {
            return Err(malformed("invalid range"));
        }
        inner.seek(SeekFrom::Start(start))?;
        Ok(Self {
            inner,
            pos: start,
            end,
        })
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<()> {
        let len = buf.len() as u64;
        if self.pos.checked_add(len).is_none_or(|p| p > self.end) {
            return Err(malformed("truncated structure"));
        }
        self.inner.read_exact(buf)?;
        self.pos += len;
        Ok(())
    }

    fn skip(&mut self, len: u64) -> Result<()> {
        if self.pos.checked_add(len).is_none_or(|p| p > self.end) {
            return Err(malformed("truncated structure"));
        }
        self.inner.seek(SeekFrom::Current(len as i64))?;
        self.pos += len;
        Ok(())
    }

    fn u16(&mut self) -> Result<u16> {
        let mut b = [0u8; 2];
        self.read_exact(&mut b)?;
        Ok(u16::from_le_bytes(b))
    }

    fn u32(&mut self) -> Result<u32> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
}

fn malformed(detail: &'static str) -> ZmdError {
    ZmdError::from_zip(zip::result::ZipError::InvalidArchive(
        std::borrow::Cow::Borrowed(detail),
    ))
}

/// Audit the ZIP structure of a seekable source.
pub fn audit<R: Read + Seek>(reader: &mut R, limits: &Limits) -> Result<ZipAudit> {
    let file_len = reader.seek(SeekFrom::End(0))?;
    if file_len < 22 {
        return Err(malformed("file too small to be a ZIP archive"));
    }

    let tail_len = std::cmp::min(file_len, 22 + 65_535);
    let tail_start = file_len - tail_len;
    reader.seek(SeekFrom::Start(tail_start))?;
    let mut tail = vec![0u8; tail_len as usize];
    reader.read_exact(&mut tail)?;

    let eocd_pos =
        find_eocd(&tail).ok_or_else(|| malformed("end of central directory not found"))?;
    let eocd_abs = tail_start + eocd_pos as u64;
    let eocd = &tail[eocd_pos..];
    let disk_number = u16::from_le_bytes([eocd[4], eocd[5]]);
    let cd_disk = u16::from_le_bytes([eocd[6], eocd[7]]);
    let entries_disk = u16::from_le_bytes([eocd[8], eocd[9]]);
    let entries_total = u16::from_le_bytes([eocd[10], eocd[11]]);
    let cd_size32 = u32::from_le_bytes([eocd[12], eocd[13], eocd[14], eocd[15]]);
    let cd_offset32 = u32::from_le_bytes([eocd[16], eocd[17], eocd[18], eocd[19]]);

    // A field equal to its sentinel does not by itself prove ZIP64: a plain
    // archive can legitimately have exactly 65535 entries. Require the ZIP64
    // locator signature to be present before taking the ZIP64 branch.
    let has_zip64_locator = eocd_pos >= 20
        && u32::from_le_bytes(tail[eocd_pos - 20..eocd_pos - 16].try_into().unwrap())
            == ZIP64_LOCATOR_SIG;
    let needs_zip64 = entries_total == u16::MAX
        || entries_disk == u16::MAX
        || cd_size32 == u32::MAX
        || cd_offset32 == u32::MAX;

    let (entries_total, cd_size, cd_offset, cd_end) = if needs_zip64 && has_zip64_locator {
        let locator_abs = eocd_abs
            .checked_sub(20)
            .ok_or_else(|| malformed("missing ZIP64 locator"))?;
        reader.seek(SeekFrom::Start(locator_abs))?;
        let mut loc = [0u8; 20];
        reader.read_exact(&mut loc)?;
        if u32::from_le_bytes(loc[0..4].try_into().unwrap()) != ZIP64_LOCATOR_SIG {
            return Err(malformed("ZIP64 locator signature missing"));
        }
        let disks = u32::from_le_bytes(loc[16..20].try_into().unwrap());
        if disks > 1 {
            return Err(ZmdError::SplitArchive);
        }
        // The locator offset can be unreliable for archives with a prefix,
        // so search backwards for the ZIP64 EOCD signature.
        let search_len = std::cmp::min(locator_abs, 1024);
        let search_start = locator_abs - search_len;
        reader.seek(SeekFrom::Start(search_start))?;
        let mut window = vec![0u8; search_len as usize];
        reader.read_exact(&mut window)?;
        let rel = window
            .windows(4)
            .rposition(|w| u32::from_le_bytes(w.try_into().unwrap()) == ZIP64_EOCD_SIG)
            .ok_or_else(|| malformed("ZIP64 end of central directory not found"))?;
        let zip64_abs = search_start + rel as u64;
        reader.seek(SeekFrom::Start(zip64_abs))?;
        let mut z = [0u8; 56];
        reader.read_exact(&mut z)?;
        let size = u64::from_le_bytes(z[4..12].try_into().unwrap());
        if size < 44 {
            return Err(malformed("invalid ZIP64 EOCD size"));
        }
        let disk = u32::from_le_bytes(z[16..20].try_into().unwrap());
        let cd_disk = u32::from_le_bytes(z[20..24].try_into().unwrap());
        let entries_disk = u64::from_le_bytes(z[24..32].try_into().unwrap());
        let entries_total = u64::from_le_bytes(z[32..40].try_into().unwrap());
        let cd_size = u64::from_le_bytes(z[40..48].try_into().unwrap());
        let cd_offset = u64::from_le_bytes(z[48..56].try_into().unwrap());
        if disk != 0 || cd_disk != 0 || entries_disk != entries_total {
            return Err(ZmdError::SplitArchive);
        }
        (entries_total, cd_size, cd_offset, zip64_abs)
    } else {
        if needs_zip64 && (cd_size32 == u32::MAX || cd_offset32 == u32::MAX) {
            return Err(malformed("ZIP64 locator is missing"));
        }
        if disk_number != 0 || cd_disk != 0 || entries_disk != entries_total {
            return Err(ZmdError::SplitArchive);
        }
        (
            entries_total as u64,
            cd_size32 as u64,
            cd_offset32 as u64,
            eocd_abs,
        )
    };

    limits.check_entries(entries_total)?;
    let cd_start = cd_end
        .checked_sub(cd_size)
        .ok_or_else(|| malformed("central directory size exceeds archive"))?;
    let archive_offset = cd_start
        .checked_sub(cd_offset)
        .ok_or_else(|| malformed("central directory offset is inconsistent"))?;

    let mut entries = Vec::with_capacity(entries_total.min(1_000_000) as usize);
    {
        let mut bounded = Bounded::new(reader, cd_start, cd_end)?;
        for _ in 0..entries_total {
            let sig = bounded.u32()?;
            if sig != CENTRAL_SIG {
                return Err(malformed("central directory entry signature missing"));
            }
            let _version_made = bounded.u16()?;
            let _version_needed = bounded.u16()?;
            let flags = bounded.u16()?;
            let method = bounded.u16()?;
            let _mtime = bounded.u16()?;
            let _mdate = bounded.u16()?;
            let crc32 = bounded.u32()?;
            let mut compressed = bounded.u32()? as u64;
            let mut uncompressed = bounded.u32()? as u64;
            let name_len = bounded.u16()? as u64;
            let extra_len = bounded.u16()? as u64;
            let comment_len = bounded.u16()? as u64;
            let mut disk_start = bounded.u16()? as u64;
            let _internal = bounded.u16()?;
            let external = bounded.u32()?;
            let mut local_offset = bounded.u32()? as u64;

            let mut name_bytes = vec![0u8; name_len as usize];
            bounded.read_exact(&mut name_bytes)?;
            let name = String::from_utf8(name_bytes)
                .map_err(|_| malformed("entry name is not valid UTF-8"))?;

            let mut extra = vec![0u8; extra_len as usize];
            bounded.read_exact(&mut extra)?;
            bounded.skip(comment_len)?;

            // ZIP64 extended information: fields appear only for sentinels,
            // in this fixed order.
            let mut rest = extra.as_slice();
            let mut zip64 = None;
            while rest.len() >= 4 {
                let id = u16::from_le_bytes([rest[0], rest[1]]);
                let len = u16::from_le_bytes([rest[2], rest[3]]) as usize;
                if rest.len() < 4 + len {
                    return Err(malformed("truncated extra field"));
                }
                if id == ZIP64_EXTRA_ID {
                    zip64 = Some(&rest[4..4 + len]);
                }
                rest = &rest[4 + len..];
            }
            if let Some(mut z) = zip64 {
                let mut take = |cur: &mut u64, sentinel: u64| -> Result<bool> {
                    if *cur == sentinel {
                        if z.len() < 8 {
                            return Err(malformed("truncated ZIP64 extra field"));
                        }
                        *cur = u64::from_le_bytes(z[..8].try_into().unwrap());
                        z = &z[8..];
                        Ok(true)
                    } else {
                        Ok(false)
                    }
                };
                take(&mut uncompressed, u32::MAX as u64)?;
                take(&mut compressed, u32::MAX as u64)?;
                take(&mut local_offset, u32::MAX as u64)?;
                if disk_start == u16::MAX as u64 {
                    if z.len() < 4 {
                        return Err(malformed("truncated ZIP64 disk field"));
                    }
                    disk_start = u32::from_le_bytes(z[..4].try_into().unwrap()) as u64;
                }
            }
            if disk_start != 0 {
                return Err(ZmdError::SplitArchive);
            }
            if flags & 0x0001 != 0 || flags & 0x0040 != 0 {
                return Err(ZmdError::Encrypted(name));
            }
            if flags & 0x2000 != 0 {
                return Err(malformed("masked local header is not supported"));
            }
            if method != 0 && method != 8 {
                return Err(ZmdError::UnsupportedCompression {
                    name: name.clone(),
                    method,
                });
            }
            if method == 0 && compressed != uncompressed {
                return Err(malformed(
                    "STORE entry has different compressed and uncompressed sizes",
                ));
            }
            validate_entry_name(&name, limits)?;

            let unix_mode = if external >> 16 != 0 {
                Some(external >> 16)
            } else {
                None
            };
            if let Some(mode) = unix_mode {
                let kind = mode & 0o170000;
                if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                    return Err(ZmdError::UnsafePath {
                        path: name.clone(),
                        reason: "symlink or special file",
                    });
                }
            }
            let is_dir =
                name.ends_with('/') || unix_mode.map(|m| m & 0o170000 == 0o040000).unwrap_or(false);

            entries.push(AuditEntry {
                name,
                method,
                flags,
                crc32,
                compressed_size: compressed,
                uncompressed_size: uncompressed,
                local_header_offset: local_offset,
                data_start: 0,
                external_attributes: external,
                unix_mode,
                is_dir,
            });
        }
    }

    // Collisions: exact duplicates are always an error.
    {
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        check_collisions(names, limits)?;
    }

    // Local header consistency and entry ranges.
    let mut ranges: Vec<(u64, u64, &str)> = Vec::with_capacity(entries.len());
    for entry in &mut entries {
        let local_abs = archive_offset
            .checked_add(entry.local_header_offset)
            .ok_or_else(|| malformed("local header offset overflow"))?;
        let mut bounded = Bounded::new(reader, local_abs, cd_start.max(local_abs))?;
        let sig = bounded.u32()?;
        if sig != LOCAL_SIG {
            return Err(malformed("local header signature missing"));
        }
        let _version = bounded.u16()?;
        let local_flags = bounded.u16()?;
        let local_method = bounded.u16()?;
        let _mtime = bounded.u16()?;
        let _mdate = bounded.u16()?;
        let local_crc = bounded.u32()?;
        let local_compressed = bounded.u32()? as u64;
        let local_uncompressed = bounded.u32()? as u64;
        let local_name_len = bounded.u16()? as u64;
        let local_extra_len = bounded.u16()? as u64;

        let mut local_name = vec![0u8; local_name_len as usize];
        bounded.read_exact(&mut local_name)?;
        if local_name != entry.name.as_bytes() {
            return Err(malformed("local and central entry names differ"));
        }
        if local_flags != entry.flags {
            return Err(malformed("local and central flags differ"));
        }
        if local_method != entry.method {
            return Err(malformed("local and central compression methods differ"));
        }
        let mut local_extra = vec![0u8; local_extra_len as usize];
        bounded.read_exact(&mut local_extra)?;
        let data_start = local_abs
            .checked_add(30)
            .and_then(|v| v.checked_add(local_name_len))
            .and_then(|v| v.checked_add(local_extra_len))
            .ok_or_else(|| malformed("data offset overflow"))?;
        let data_end = data_start
            .checked_add(entry.compressed_size)
            .ok_or_else(|| malformed("data end overflow"))?;
        if data_end > cd_start {
            return Err(malformed("entry data overlaps the central directory"));
        }
        entry.data_start = data_start;

        if entry.flags & 0x0008 == 0 {
            if local_crc != entry.crc32 {
                return Err(malformed("local and central CRC differ"));
            }
            let mut lc = local_compressed;
            let mut lu = local_uncompressed;
            let mut rest = local_extra.as_slice();
            while rest.len() >= 4 {
                let id = u16::from_le_bytes([rest[0], rest[1]]);
                let len = u16::from_le_bytes([rest[2], rest[3]]) as usize;
                if rest.len() < 4 + len {
                    return Err(malformed("truncated local extra field"));
                }
                if id == ZIP64_EXTRA_ID {
                    let mut z = &rest[4..4 + len];
                    if lu == u32::MAX as u64 && z.len() >= 8 {
                        lu = u64::from_le_bytes(z[..8].try_into().unwrap());
                        z = &z[8..];
                    }
                    if lc == u32::MAX as u64 && z.len() >= 8 {
                        lc = u64::from_le_bytes(z[..8].try_into().unwrap());
                    }
                }
                rest = &rest[4 + len..];
            }
            if lc != entry.compressed_size || lu != entry.uncompressed_size {
                return Err(malformed("local and central sizes differ"));
            }
        }
        ranges.push((data_start, data_end, entry.name.as_str()));
    }

    ranges.sort_unstable();
    for pair in ranges.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err(malformed("overlapping entry data ranges"));
        }
    }

    // Every entry name must be unique; a HashSet is used to make the intent
    // explicit even though check_collisions already rejected duplicates.
    let mut seen = HashSet::new();
    for entry in &entries {
        if !seen.insert(entry.name.as_str()) {
            return Err(ZmdError::DuplicateEntry(entry.name.clone()));
        }
    }

    Ok(ZipAudit {
        entry_count: entries_total,
        archive_offset,
        central_directory_start: cd_start,
        entries,
    })
}

fn find_eocd(tail: &[u8]) -> Option<usize> {
    if tail.len() < 22 {
        return None;
    }
    for pos in (0..=tail.len() - 22).rev() {
        if u32::from_le_bytes(tail[pos..pos + 4].try_into().unwrap()) == EOCD_SIG {
            let comment_len = u16::from_le_bytes([tail[pos + 20], tail[pos + 21]]) as usize;
            if pos + 22 + comment_len == tail.len() {
                return Some(pos);
            }
        }
    }
    None
}
