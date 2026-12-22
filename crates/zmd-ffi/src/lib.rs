//! # zmd-ffi
//!
//! Experimental C ABI for the ZMD reference implementation.
//!
//! The ABI is intentionally small: version, open/close, probe/manifest/media
//! enumeration, and bounded random access to STORE entries. It is designed for
//! C/C++ emulators and frontends. The ABI is **experimental** in the 0.1.x
//! series and may change.
//!
//! Ownership rules:
//! - `zmd_archive_open` returns an archive handle that must be released with
//!   `zmd_archive_close`.
//! - `zmd_entry_open` returns an entry handle that owns an independent file
//!   descriptor. It must be released with `zmd_entry_close` and remains valid
//!   even if the archive handle is closed first.
//! - Strings returned as `char *` are allocated by Rust and must be freed with
//!   `zmd_string_free`. `zmd_version_string` and `zmd_last_error_message`
//!   return borrowed strings that must not be freed.
//!
//! Thread safety: handles are not internally synchronized. A single handle must
//! not be used from two threads at the same time; different handles may be used
//! concurrently. The last-error message is thread local.

#![deny(missing_docs)]

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::raw::{c_char, c_int, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use zmd_core::manifest::{Manifest, SUPPORTED_SPEC_VERSION};
use zmd_core::{Limits, ZmdArchive, ZmdError};

/// Status codes returned by the ABI.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZmdStatus {
    /// Success.
    Ok = 0,
    /// Invalid argument (NULL pointer, bad UTF-8, ...).
    InvalidArgument = 1,
    /// I/O failure.
    Io = 2,
    /// The file is not a ZMD archive.
    NotZmd = 3,
    /// Unsupported specification version.
    UnsupportedVersion = 4,
    /// A resource limit was exceeded.
    Limit = 5,
    /// Entry not found.
    NotFound = 6,
    /// Unsafe path or destination.
    UnsafePath = 7,
    /// Integrity failure.
    Integrity = 8,
    /// Unsupported operation.
    Unsupported = 9,
    /// Entry is not seekable.
    NotSeekable = 10,
    /// A Rust panic was caught at the FFI boundary.
    Panic = 11,
    /// Any other error.
    Other = 100,
}

fn code_for(err: &ZmdError) -> ZmdStatus {
    match err {
        ZmdError::Io(_) | ZmdError::Zip(_) => ZmdStatus::Io,
        ZmdError::Json(_) | ZmdError::DuplicateJsonKey { .. } | ZmdError::Manifest(_) => {
            ZmdStatus::Other
        }
        ZmdError::NotZmd(_) => ZmdStatus::NotZmd,
        ZmdError::UnsupportedVersion(_) => ZmdStatus::UnsupportedVersion,
        ZmdError::LimitExceeded { .. } => ZmdStatus::Limit,
        ZmdError::EntryNotFound(_) => ZmdStatus::NotFound,
        ZmdError::UnsafePath { .. } | ZmdError::UnsafeDestination { .. } => ZmdStatus::UnsafePath,
        ZmdError::Integrity { .. } => ZmdStatus::Integrity,
        ZmdError::EntryNotSeekable(_) => ZmdStatus::NotSeekable,
        ZmdError::Unsupported(_) | ZmdError::NotImplemented(_) => ZmdStatus::Unsupported,
        _ => ZmdStatus::Other,
    }
}

thread_local! {
    static LAST_ERROR: RefCell<Option<(ZmdStatus, CString)>> = const { RefCell::new(None) };
}

fn set_error(status: ZmdStatus, message: impl Into<String>) {
    let text = message.into().replace('\0', "\\0");
    let cstring = CString::new(text).unwrap_or_else(|_| CString::new("error").unwrap());
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some((status, cstring)));
}

fn record_err(err: &ZmdError) -> ZmdStatus {
    let status = code_for(err);
    set_error(status, err.to_string());
    status
}

fn panic_status() -> ZmdStatus {
    set_error(ZmdStatus::Panic, "panic caught at the FFI boundary");
    ZmdStatus::Panic
}

/// Opaque archive handle.
pub struct ZmdArchiveHandle {
    archive: ZmdArchive<File>,
    /// A duplicate of the file descriptor used for the audit. Entry handles
    /// are derived from this object, never from the path.
    file: File,
    /// Serializes cursor-affecting positioned reads on platforms where the
    /// positioned API updates the shared file cursor (Windows per the Rust
    /// documentation; other non-Unix targets in the fallback).
    #[cfg_attr(unix, allow(dead_code))]
    cursor_lock: Arc<Mutex<()>>,
    file_len: u64,
    modified: Option<std::time::SystemTime>,
    manifest_json: CString,
    probe_json: CString,
    media_json: Vec<CString>,
    entry_names_json: CString,
}

/// Opaque entry handle.
pub struct ZmdEntryHandle {
    entry: PositionedEntry,
    name: CString,
}

/// Bounded random-access view using positioned I/O.
///
/// `File::try_clone` duplicates the descriptor but shares the file offset on
/// Unix. Positioned reads (`pread`/`seek_read`) ignore that shared offset, so
/// several handles have independent logical cursors while all refer to the
/// same open file description. This is why positioned I/O is used instead of
/// `seek` + `read` on a cloned file.
struct PositionedEntry {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
    #[cfg_attr(unix, allow(dead_code))]
    cursor_lock: Arc<Mutex<()>>,
}

impl PositionedEntry {
    fn new(
        file: File,
        start: u64,
        len: u64,
        cursor_lock: Arc<Mutex<()>>,
    ) -> Result<Self, ZmdError> {
        start
            .checked_add(len)
            .ok_or_else(|| ZmdError::EntryUnusable {
                name: "<ffi>".into(),
                reason: "entry range overflows u64".into(),
            })?;
        Ok(Self {
            file,
            start,
            len,
            pos: 0,
            cursor_lock,
        })
    }

    fn len(&self) -> u64 {
        self.len
    }
}

impl Read for PositionedEntry {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let remaining = self.len - self.pos;
        if remaining == 0 {
            return Ok(0);
        }
        let max = std::cmp::min(remaining, buf.len() as u64) as usize;
        let offset = self.start.checked_add(self.pos).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "offset overflow")
        })?;
        #[cfg(unix)]
        let n = {
            use std::os::unix::fs::FileExt;
            self.file.read_at(&mut buf[..max], offset)?
        };
        #[cfg(windows)]
        let n = {
            use std::os::windows::fs::FileExt;
            // The Rust documentation states that seek_read affects the file
            // cursor, and duplicated handles share that cursor. Serialize all
            // positioned reads from this archive so handles cannot interleave
            // a cursor update with another handle's read.
            let _guard = self
                .cursor_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            self.file.seek_read(&mut buf[..max], offset)?
        };
        #[cfg(not(any(unix, windows)))]
        let n = {
            // Fallback for other targets: the shared file offset is used, so
            // it is serialized as well.
            let _guard = self
                .cursor_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            self.file.seek(SeekFrom::Start(offset))?;
            self.file.read(&mut buf[..max])?
        };
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "file is shorter than the audited entry",
            ));
        }
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for PositionedEntry {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(offset) => self.len.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.pos.checked_add_signed(offset),
        };
        let target = target
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid seek"))?;
        if target > self.len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek beyond the end of the entry",
            ));
        }
        self.pos = target;
        Ok(target)
    }
}

fn path_from_c(path: *const c_char) -> Result<PathBuf, ZmdStatus> {
    if path.is_null() {
        set_error(ZmdStatus::InvalidArgument, "path is NULL");
        return Err(ZmdStatus::InvalidArgument);
    }
    // SAFETY: the caller promises a NUL-terminated string; we only read it.
    let cstr = unsafe { CStr::from_ptr(path) };
    let text = cstr.to_str().map_err(|_| {
        set_error(ZmdStatus::InvalidArgument, "path is not valid UTF-8");
        ZmdStatus::InvalidArgument
    })?;
    if text.is_empty() {
        set_error(ZmdStatus::InvalidArgument, "path is empty");
        return Err(ZmdStatus::InvalidArgument);
    }
    Ok(PathBuf::from(text))
}

fn json_string(value: &impl serde::Serialize) -> CString {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "null".into());
    CString::new(text.replace('\0', "")).unwrap_or_else(|_| CString::new("null").unwrap())
}

fn manifest_json(manifest: &Manifest) -> CString {
    json_string(manifest)
}

fn probe_json(archive: &ZmdArchive<File>) -> CString {
    let probe = archive.probe();
    json_string(&serde_json::json!({
        "format": probe.format,
        "spec_version": probe.spec_version,
        "platform": probe.platform,
        "title": probe.title,
        "titles": probe.titles,
        "media_count": probe.media_count,
        "media_formats": probe.media_formats,
        "manifest_entry": probe.manifest_entry,
    }))
}

/// Library version as a static NUL-terminated string.
#[no_mangle]
pub extern "C" fn zmd_version_string() -> *const c_char {
    static VERSION: OnceLock<CString> = OnceLock::new();
    VERSION
        .get_or_init(|| {
            CString::new(format!(
                "{} (ZMD spec {})",
                env!("CARGO_PKG_VERSION"),
                SUPPORTED_SPEC_VERSION
            ))
            .unwrap_or_else(|_| CString::new("zmd").unwrap())
        })
        .as_ptr()
}

/// Specification version implemented by this library (borrowed string).
#[no_mangle]
pub extern "C" fn zmd_spec_version_string() -> *const c_char {
    static VERSION: std::sync::OnceLock<CString> = std::sync::OnceLock::new();
    VERSION
        .get_or_init(|| {
            CString::new(SUPPORTED_SPEC_VERSION).unwrap_or_else(|_| CString::new("").unwrap())
        })
        .as_ptr()
}

/// Free a string returned by this library.
///
/// # Safety
/// `ptr` must be NULL or a pointer returned by a `zmd_*` function that
/// documents an owned string, and it must not have been freed already.
#[no_mangle]
pub unsafe extern "C" fn zmd_string_free(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: guaranteed by the caller contract above.
    drop(unsafe { CString::from_raw(ptr) });
}

/// Open a ZMD archive.
///
/// On success `*out` receives an owned handle. On failure `*out` is set to NULL.
///
/// # Safety
/// `path` must be a NUL-terminated string and `out` must be a valid pointer to
/// a `zmd_archive *` slot.
#[no_mangle]
pub unsafe extern "C" fn zmd_archive_open(
    path: *const c_char,
    out: *mut *mut ZmdArchiveHandle,
) -> ZmdStatus {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            set_error(ZmdStatus::InvalidArgument, "out is NULL");
            return ZmdStatus::InvalidArgument;
        }
        // SAFETY: out is non-NULL and writable per the caller contract.
        unsafe { *out = std::ptr::null_mut() };
        let path = match path_from_c(path) {
            Ok(path) => path,
            Err(status) => return status,
        };
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                return ZmdStatus::Io;
            }
        };
        // Keep a descriptor to the exact file object that was audited. Entry
        // handles are derived from it with positioned I/O; the path is never
        // reopened.
        let file_for_entries = match file.try_clone() {
            Ok(file) => file,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                return ZmdStatus::Io;
            }
        };
        let meta = match file_for_entries.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                return ZmdStatus::Io;
            }
        };
        let modified = match meta.modified() {
            Ok(time) => time,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                return ZmdStatus::Io;
            }
        };
        match ZmdArchive::from_source(file, Limits::default()) {
            Ok(archive) => {
                let manifest_json = manifest_json(archive.manifest());
                let probe_json = probe_json(&archive);
                let media_json = archive.manifest().media.iter().map(json_string).collect();
                let entry_names_json = json_string(
                    &archive
                        .entries()
                        .iter()
                        .map(|e| e.name.clone())
                        .collect::<Vec<_>>(),
                );
                let handle = Box::new(ZmdArchiveHandle {
                    archive,
                    file: file_for_entries,
                    cursor_lock: Arc::new(Mutex::new(())),
                    file_len: meta.len(),
                    modified: Some(modified),
                    manifest_json,
                    probe_json,
                    media_json,
                    entry_names_json,
                });
                // SAFETY: out is valid; ownership passes to the caller.
                unsafe { *out = Box::into_raw(handle) };
                ZmdStatus::Ok
            }
            Err(err) => record_err(&err),
        }
    }));
    result.unwrap_or_else(|_| panic_status())
}

/// Close an archive handle. NULL is ignored.
///
/// # Safety
/// `archive` must be NULL or a handle from `zmd_archive_open` that has not
/// been closed yet.
#[no_mangle]
pub unsafe extern "C" fn zmd_archive_close(archive: *mut ZmdArchiveHandle) {
    if archive.is_null() {
        return;
    }
    // SAFETY: caller contract guarantees a live handle.
    drop(unsafe { Box::from_raw(archive) });
}

fn with_archive<T>(
    archive: *const ZmdArchiveHandle,
    f: impl FnOnce(&ZmdArchiveHandle) -> T,
) -> Option<T> {
    if archive.is_null() {
        set_error(ZmdStatus::InvalidArgument, "archive is NULL");
        return None;
    }
    // SAFETY: caller contract guarantees a live handle valid for this call.
    Some(f(unsafe { &*archive }))
}

/// Return the manifest as a JSON string. Free with `zmd_string_free`.
///
/// # Safety
/// `archive` must be NULL or a live archive handle.
#[no_mangle]
pub unsafe extern "C" fn zmd_archive_manifest_json(
    archive: *const ZmdArchiveHandle,
) -> *mut c_char {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_archive(archive, |a| a.manifest_json.clone().into_raw())
            .unwrap_or(std::ptr::null_mut())
    }));
    result.unwrap_or_else(|_| {
        panic_status();
        std::ptr::null_mut()
    })
}

/// Return probe information as a JSON string. Free with `zmd_string_free`.
///
/// # Safety
/// `archive` must be NULL or a live archive handle.
#[no_mangle]
pub unsafe extern "C" fn zmd_archive_probe_json(archive: *const ZmdArchiveHandle) -> *mut c_char {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_archive(archive, |a| a.probe_json.clone().into_raw()).unwrap_or(std::ptr::null_mut())
    }));
    result.unwrap_or_else(|_| {
        panic_status();
        std::ptr::null_mut()
    })
}

/// Return all entry names as a JSON array string. Free with `zmd_string_free`.
///
/// # Safety
/// `archive` must be NULL or a live archive handle.
#[no_mangle]
pub unsafe extern "C" fn zmd_archive_entry_names_json(
    archive: *const ZmdArchiveHandle,
) -> *mut c_char {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_archive(archive, |a| a.entry_names_json.clone().into_raw())
            .unwrap_or(std::ptr::null_mut())
    }));
    result.unwrap_or_else(|_| {
        panic_status();
        std::ptr::null_mut()
    })
}

/// Number of media objects, or 0 when `archive` is NULL.
///
/// # Safety
/// `archive` must be NULL or a live archive handle.
#[no_mangle]
pub unsafe extern "C" fn zmd_archive_media_count(archive: *const ZmdArchiveHandle) -> usize {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_archive(archive, |a| a.media_json.len()).unwrap_or(0)
    }));
    result.unwrap_or_else(|_| {
        panic_status();
        0
    })
}

/// Return one media object as JSON, or NULL on error.
/// Free with `zmd_string_free`.
///
/// # Safety
/// `archive` must be NULL or a live archive handle.
#[no_mangle]
pub unsafe extern "C" fn zmd_archive_media_json(
    archive: *const ZmdArchiveHandle,
    index: usize,
) -> *mut c_char {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_archive(archive, |a| match a.media_json.get(index) {
            Some(value) => value.clone().into_raw(),
            None => {
                set_error(
                    ZmdStatus::NotFound,
                    format!("media index {index} out of range"),
                );
                std::ptr::null_mut()
            }
        })
        .unwrap_or(std::ptr::null_mut())
    }));
    result.unwrap_or_else(|_| {
        panic_status();
        std::ptr::null_mut()
    })
}

/// Open a STORE entry for bounded random access.
///
/// The entry handle owns its own file descriptor and stays valid if the
/// archive handle is closed afterwards.
///
/// # Safety
/// `archive` must be live, `name` NUL-terminated, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn zmd_entry_open(
    archive: *const ZmdArchiveHandle,
    name: *const c_char,
    out: *mut *mut ZmdEntryHandle,
) -> ZmdStatus {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            set_error(ZmdStatus::InvalidArgument, "out is NULL");
            return ZmdStatus::InvalidArgument;
        }
        // SAFETY: out is valid per caller contract.
        unsafe { *out = std::ptr::null_mut() };
        if archive.is_null() || name.is_null() {
            set_error(ZmdStatus::InvalidArgument, "archive or name is NULL");
            return ZmdStatus::InvalidArgument;
        }
        // SAFETY: archive is live and name is NUL-terminated per contract.
        let handle = unsafe { &*archive };
        let name_str = match unsafe { CStr::from_ptr(name) }.to_str() {
            Ok(s) => s,
            Err(_) => {
                set_error(ZmdStatus::InvalidArgument, "name is not valid UTF-8");
                return ZmdStatus::InvalidArgument;
            }
        };
        let (start, len) = match handle.archive.stored_span(name_str) {
            Ok(span) => span,
            Err(err) => return record_err(&err),
        };
        // Duplicate the audited descriptor. Positioned I/O below ignores the
        // shared file offset, so handles stay independent.
        let file = match handle.file.try_clone() {
            Ok(file) => file,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                return ZmdStatus::Io;
            }
        };
        let meta = match file.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                return ZmdStatus::Io;
            }
        };
        // Best-effort detection of in-place modification or truncation since
        // the archive was audited. A path-level replacement does not affect
        // this descriptor and is intentionally not an error.
        if meta.len() != handle.file_len || meta.modified().ok() != handle.modified {
            set_error(
                ZmdStatus::Integrity,
                "archive was modified or truncated after it was opened",
            );
            return ZmdStatus::Integrity;
        }
        if start.checked_add(len).is_none_or(|end| end > meta.len()) {
            set_error(ZmdStatus::Integrity, "entry range exceeds the file");
            return ZmdStatus::Integrity;
        }
        match PositionedEntry::new(file, start, len, handle.cursor_lock.clone()) {
            Ok(entry) => {
                let handle = ZmdEntryHandle {
                    entry,
                    name: CString::new(name_str).unwrap_or_else(|_| CString::new("").unwrap()),
                };
                // SAFETY: out is valid; ownership passes to the caller.
                unsafe { *out = Box::into_raw(Box::new(handle)) };
                ZmdStatus::Ok
            }
            Err(err) => record_err(&err),
        }
    }));
    result.unwrap_or_else(|_| panic_status())
}

/// Close an entry handle. NULL is ignored.
///
/// # Safety
/// `entry` must be NULL or a live handle from `zmd_entry_open`.
#[no_mangle]
pub unsafe extern "C" fn zmd_entry_close(entry: *mut ZmdEntryHandle) {
    if entry.is_null() {
        return;
    }
    // SAFETY: caller contract guarantees a live handle.
    drop(unsafe { Box::from_raw(entry) });
}

/// Entry name (borrowed, valid until the handle is closed).
///
/// # Safety
/// `entry` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn zmd_entry_name(entry: *const ZmdEntryHandle) -> *const c_char {
    if entry.is_null() {
        set_error(ZmdStatus::InvalidArgument, "entry is NULL");
        return std::ptr::null();
    }
    // SAFETY: caller contract guarantees a live handle.
    unsafe { (*entry).name.as_ptr() }
}

/// Entry length in bytes, or 0 for NULL.
///
/// # Safety
/// `entry` must be NULL or a live handle.
#[no_mangle]
pub unsafe extern "C" fn zmd_entry_size(entry: *const ZmdEntryHandle) -> u64 {
    if entry.is_null() {
        set_error(ZmdStatus::InvalidArgument, "entry is NULL");
        return 0;
    }
    // SAFETY: caller contract guarantees a live handle.
    unsafe { (*entry).entry.len() }
}

/// Read up to `len` bytes. Returns bytes read, 0 at EOF, or -1 on error.
///
/// # Safety
/// `entry` must be live; `buf` must point to at least `len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zmd_entry_read(
    entry: *mut ZmdEntryHandle,
    buf: *mut c_void,
    len: usize,
) -> isize {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if entry.is_null() || (buf.is_null() && len != 0) {
            set_error(ZmdStatus::InvalidArgument, "entry or buffer is NULL");
            return -1;
        }
        if len > isize::MAX as usize {
            set_error(ZmdStatus::InvalidArgument, "len exceeds isize::MAX");
            return -1;
        }
        if len == 0 {
            // A zero-length read is always EOF; avoid constructing a slice
            // from a possibly NULL pointer.
            return 0;
        }
        // SAFETY: caller guarantees the buffer is valid for len bytes and
        // len != 0 (so the pointer must be non-NULL).
        let slice = unsafe { std::slice::from_raw_parts_mut(buf as *mut u8, len) };
        // SAFETY: entry is live per caller contract.
        let handle = unsafe { &mut *entry };
        match handle.entry.read(slice) {
            Ok(n) => n as isize,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                -1
            }
        }
    }));
    result.unwrap_or_else(|_| {
        panic_status();
        -1
    })
}

/// Seek inside an entry. `whence` uses the C values of SEEK_SET/SEEK_CUR/SEEK_END.
/// Returns the new offset or -1 on error.
///
/// # Safety
/// `entry` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn zmd_entry_seek(
    entry: *mut ZmdEntryHandle,
    offset: i64,
    whence: c_int,
) -> i64 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if entry.is_null() {
            set_error(ZmdStatus::InvalidArgument, "entry is NULL");
            return -1;
        }
        let pos = match whence {
            libc::SEEK_SET => {
                if offset < 0 {
                    set_error(ZmdStatus::InvalidArgument, "negative SEEK_SET offset");
                    return -1;
                }
                SeekFrom::Start(offset as u64)
            }
            libc::SEEK_CUR => SeekFrom::Current(offset),
            libc::SEEK_END => SeekFrom::End(offset),
            _ => {
                set_error(ZmdStatus::InvalidArgument, "invalid whence");
                return -1;
            }
        };
        // SAFETY: entry is live per caller contract.
        let handle = unsafe { &mut *entry };
        match handle.entry.seek(pos) {
            Ok(n) => n as i64,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                -1
            }
        }
    }));
    result.unwrap_or_else(|_| {
        panic_status();
        -1
    })
}

/// Last error message for this thread. Borrowed; do not free.
#[no_mangle]
pub extern "C" fn zmd_last_error_message() -> *const c_char {
    LAST_ERROR.with(|slot| match &*slot.borrow() {
        Some((_, message)) => message.as_ptr(),
        None => std::ptr::null(),
    })
}

/// Last error code for this thread (0 when no error was recorded).
#[no_mangle]
pub extern "C" fn zmd_last_error_code() -> ZmdStatus {
    LAST_ERROR.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|(code, _)| *code)
            .unwrap_or(ZmdStatus::Ok)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::Path;

    use zmd_core::manifest::{Game, Manifest, Media};
    use zmd_core::writer::{ArchiveWriter, EntryRole, WriteOptions};

    fn manifest() -> Manifest {
        let mut titles = BTreeMap::new();
        titles.insert("en".to_string(), "FFI Test".to_string());
        Manifest {
            format: "ZMD".into(),
            version: "0.1.0-draft".into(),
            game: Game {
                platform: "ps1".into(),
                titles,
                alternative_titles: Default::default(),
                regions: vec![],
                languages: vec![],
                release_date: None,
                developers: vec![],
                publishers: vec![],
                genres: vec![],
                descriptions: Default::default(),
                product_codes: vec![],
                players: None,
                ratings: vec![],
                external_ids: Default::default(),
                extra: Default::default(),
            },
            media: vec![Media {
                id: "disc1".into(),
                media_type: "optical-disc".into(),
                format: "bin-cue".into(),
                entry: "media/disc1.bin".into(),
                files: vec![],
                sequence: Some(1),
                label: None,
                role: None,
                extra: Default::default(),
            }],
            manuals: vec![],
            assets: vec![],
            documents: vec![],
            dependencies: vec![],
            extensions: Default::default(),
            extra: Default::default(),
        }
    }

    fn write_archive(path: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = ArchiveWriter::create(path, manifest(), WriteOptions::default()).unwrap();
        for (name, data) in entries {
            let role = if *name == "media/disc1.bin" {
                EntryRole::Media
            } else {
                EntryRole::Other
            };
            writer
                .add_entry(name, *data, Some(data.len() as u64), role)
                .unwrap();
        }
        writer.finish().unwrap();
    }

    fn open(path: &Path) -> *mut ZmdArchiveHandle {
        let c = CString::new(path.to_str().unwrap()).unwrap();
        let mut out = std::ptr::null_mut();
        let status = unsafe { zmd_archive_open(c.as_ptr(), &mut out) };
        assert_eq!(status, ZmdStatus::Ok, "{:?}", last_error());
        out
    }

    fn open_entry(archive: *const ZmdArchiveHandle, name: &str) -> *mut ZmdEntryHandle {
        let c = CString::new(name).unwrap();
        let mut out = std::ptr::null_mut();
        let status = unsafe { zmd_entry_open(archive, c.as_ptr(), &mut out) };
        assert_eq!(status, ZmdStatus::Ok, "{:?}", last_error());
        out
    }

    fn last_error() -> Option<String> {
        unsafe {
            let ptr = zmd_last_error_message();
            if ptr.is_null() {
                None
            } else {
                Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
            }
        }
    }

    fn read_all(entry: *mut ZmdEntryHandle) -> Vec<u8> {
        let size = unsafe { zmd_entry_size(entry) } as usize;
        let mut buf = vec![0u8; size];
        read_exact_c(entry, &mut buf);
        buf
    }

    /// `read` may legally return fewer bytes than requested, so loop.
    fn read_exact_c(entry: *mut ZmdEntryHandle, buf: &mut [u8]) {
        let mut filled = 0;
        while filled < buf.len() {
            let n = unsafe {
                zmd_entry_read(
                    entry,
                    buf[filled..].as_mut_ptr() as *mut c_void,
                    buf.len() - filled,
                )
            };
            assert!(n >= 0, "{:?}", last_error());
            if n == 0 {
                break;
            }
            filled += n as usize;
        }
        assert_eq!(filled, buf.len(), "short read: {:?}", last_error());
    }

    #[test]
    fn archive_open_close_is_balanced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        write_archive(&path, &[("media/disc1.bin", &[1u8; 128])]);
        let archive = open(&path);
        unsafe { zmd_archive_close(archive) };
    }

    #[test]
    fn entry_open_close_is_balanced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        write_archive(&path, &[("media/disc1.bin", &[2u8; 128])]);
        let archive = open(&path);
        let entry = open_entry(archive, "media/disc1.bin");
        unsafe { zmd_entry_close(entry) };
        unsafe { zmd_archive_close(archive) };
    }

    #[test]
    fn entry_read_then_close_is_balanced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        write_archive(&path, &[("media/disc1.bin", &[3u8; 4096])]);
        let archive = open(&path);
        let entry = open_entry(archive, "media/disc1.bin");
        let mut buf = [0u8; 16];
        read_exact_c(entry, &mut buf);
        unsafe { zmd_entry_close(entry) };
        unsafe { zmd_archive_close(archive) };
    }

    #[test]
    fn entry_seek_then_close_is_balanced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        write_archive(&path, &[("media/disc1.bin", &[4u8; 4096])]);
        let archive = open(&path);
        let entry = open_entry(archive, "media/disc1.bin");
        let pos = unsafe { zmd_entry_seek(entry, 1000, libc::SEEK_SET) };
        assert_eq!(pos, 1000);
        unsafe { zmd_entry_close(entry) };
        unsafe { zmd_archive_close(archive) };
    }

    #[test]
    fn two_entries_open_close_is_balanced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        write_archive(
            &path,
            &[
                ("media/disc1.bin", &[5u8; 4096]),
                ("docs/b.bin", &[6u8; 8192]),
            ],
        );
        let archive = open(&path);
        let ea = open_entry(archive, "media/disc1.bin");
        let eb = open_entry(archive, "docs/b.bin");
        let mut buf = [0u8; 16];
        read_exact_c(ea, &mut buf);
        read_exact_c(eb, &mut buf);
        unsafe { zmd_entry_close(ea) };
        unsafe { zmd_entry_close(eb) };
        unsafe { zmd_archive_close(archive) };
    }

    #[test]
    fn entry_survives_archive_close_and_path_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        let data1 = vec![0x11u8; 4096];
        write_archive(&path, &[("media/disc1.bin", &data1)]);

        let archive = open(&path);
        let entry = open_entry(archive, "media/disc1.bin");

        // Replace the path with a different archive of the same size.
        let moved = dir.path().join("moved.zmd");
        std::fs::rename(&path, &moved).unwrap();
        let data2 = vec![0x22u8; 4096];
        write_archive(&path, &[("media/disc1.bin", &data2)]);

        // The archive handle may be closed before the entry is read.
        unsafe { zmd_archive_close(archive) };
        assert_eq!(read_all(entry), data1);
        unsafe { zmd_entry_close(entry) };
    }

    #[test]
    fn entry_handles_have_independent_cursors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        let a = (0..4096).map(|i| i as u8).collect::<Vec<_>>();
        let b = (0..8192).map(|i| (i * 3) as u8).collect::<Vec<_>>();
        write_archive(&path, &[("media/disc1.bin", &a), ("docs/b.bin", &b)]);
        let archive = open(&path);
        let ea = open_entry(archive, "media/disc1.bin");
        let eb = open_entry(archive, "docs/b.bin");

        let mut buf = [0u8; 16];
        read_exact_c(ea, &mut buf);
        assert_eq!(&buf, &a[..16]);
        read_exact_c(eb, &mut buf);
        assert_eq!(&buf, &b[..16]);
        unsafe { zmd_entry_seek(ea, 1000, libc::SEEK_SET) };
        read_exact_c(ea, &mut buf);
        assert_eq!(&buf, &a[1000..1016]);
        // eb's cursor was not affected by ea's seek.
        read_exact_c(eb, &mut buf);
        assert_eq!(&buf, &b[16..32]);

        unsafe { zmd_entry_close(ea) };
        unsafe { zmd_entry_close(eb) };
        unsafe { zmd_archive_close(archive) };
    }

    #[test]
    fn entry_handles_can_be_read_in_parallel() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        let data = (0..1_000_000).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        write_archive(&path, &[("media/disc1.bin", &data)]);
        let archive = open(&path);
        // Boxes are Send when the handle is Send; each box is used by exactly
        // one thread.
        let e1 = unsafe { Box::from_raw(open_entry(archive, "media/disc1.bin")) };
        let e2 = unsafe { Box::from_raw(open_entry(archive, "media/disc1.bin")) };
        unsafe { zmd_archive_close(archive) };

        let expected1 = data.clone();
        let expected2 = data.clone();
        let t1 = std::thread::spawn(move || {
            let mut e1 = e1;
            let got = read_all(&mut *e1);
            assert_eq!(got, expected1);
        });
        let t2 = std::thread::spawn(move || {
            let mut e2 = e2;
            let got = read_all(&mut *e2);
            assert_eq!(got, expected2);
        });
        t1.join().unwrap();
        t2.join().unwrap();
    }

    #[test]
    fn truncation_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        let data = vec![7u8; 100_000];
        write_archive(&path, &[("media/disc1.bin", &data)]);
        let archive = open(&path);
        let entry = open_entry(archive, "media/disc1.bin");
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(100).unwrap();
        let mut buf = [0u8; 4096];
        let mut saw_error = false;
        for _ in 0..4 {
            let n = unsafe { zmd_entry_read(entry, buf.as_mut_ptr() as *mut c_void, buf.len()) };
            if n == -1 {
                saw_error = true;
                break;
            }
        }
        assert!(saw_error, "truncated entry must eventually report an error");
        unsafe { zmd_entry_close(entry) };
        unsafe { zmd_archive_close(archive) };
    }

    #[test]
    fn relative_path_open_is_independent_of_cwd() {
        struct CwdGuard(std::path::PathBuf);
        impl Drop for CwdGuard {
            fn drop(&mut self) {
                let _ = std::env::set_current_dir(&self.0);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zmd");
        let data = vec![3u8; 2048];
        write_archive(&path, &[("media/disc1.bin", &data)]);

        let cwd = std::env::current_dir().unwrap();
        let _guard = CwdGuard(cwd);
        std::env::set_current_dir(dir.path()).unwrap();
        let archive = open(Path::new("game.zmd"));
        std::env::set_current_dir("/").unwrap();
        let entry = open_entry(archive, "media/disc1.bin");
        assert_eq!(read_all(entry), data);
        unsafe { zmd_entry_close(entry) };
        unsafe { zmd_archive_close(archive) };
    }
}
