//! # zmd-ffi
//!
//! Experimental C ABI for the ZMD reference implementation.
//!
//! The ABI is intentionally small: version, open/close, probe/manifest/media
//! enumeration, and bounded random access to STORE entries. It is designed for
//! C/C++ emulators and frontends. The ABI is **experimental** in 0.1.0 and may
//! change.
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

use zmd_core::manifest::{Manifest, SUPPORTED_SPEC_VERSION};
use zmd_core::reader::DirectEntry;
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
    path: PathBuf,
    file_len: u64,
    modified: Option<std::time::SystemTime>,
    manifest_json: CString,
    probe_json: CString,
    media_json: Vec<CString>,
    entry_names_json: CString,
}

/// Opaque entry handle.
pub struct ZmdEntryHandle {
    entry: DirectEntry<File>,
    name: CString,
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
    static VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (ZMD spec 0.1.0-draft)\0");
    VERSION.as_ptr() as *const c_char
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
        match ZmdArchive::open_with_limits(&path, Limits::default()) {
            Ok(archive) => {
                let meta = std::fs::metadata(&path).ok();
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
                    path,
                    file_len: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    modified: meta.and_then(|m| m.modified().ok()),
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
        let file = match File::open(&handle.path) {
            Ok(file) => file,
            Err(err) => {
                set_error(ZmdStatus::Io, err.to_string());
                return ZmdStatus::Io;
            }
        };
        // Detect a file changed after the archive was opened.
        if let Ok(meta) = file.metadata() {
            if meta.len() != handle.file_len || meta.modified().ok() != handle.modified {
                set_error(ZmdStatus::Integrity, "archive changed after it was opened");
                return ZmdStatus::Integrity;
            }
        }
        match DirectEntry::new(file, start, len) {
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
