//! Error type shared by every ZMD operation.
//!
//! Errors are intentionally specific: callers that produce archives (for
//! example OpenDumper) need to distinguish a malformed manifest from an
//! unsafe path or an I/O failure.

use std::io;

/// Result alias used throughout `zmd-core`.
pub type Result<T> = std::result::Result<T, ZmdError>;

/// All failures reported by `zmd-core`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ZmdError {
    /// Underlying I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),

    /// Failure reported by the ZIP layer.
    #[error("ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),

    /// JSON syntax failure.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Duplicate key found in a JSON object.
    #[error("duplicate JSON key: {key}")]
    DuplicateJsonKey {
        /// Offending key.
        key: String,
    },

    /// Manifest does not satisfy the ZMD manifest rules.
    #[error("invalid manifest: {0}")]
    Manifest(String),

    /// The archive is structurally valid but is not a ZMD archive.
    #[error("not a ZMD archive: {0}")]
    NotZmd(String),

    /// Manifest declares a version this implementation does not support.
    #[error("unsupported ZMD specification version: {0}")]
    UnsupportedVersion(String),

    /// Entry name is unsafe or malformed.
    #[error("unsafe entry path {path:?}: {reason}")]
    UnsafePath {
        /// Offending path.
        path: String,
        /// Why it was rejected.
        reason: &'static str,
    },

    /// The same entry name appears more than once.
    #[error("duplicate entry: {0}")]
    DuplicateEntry(String),

    /// Entry names collide after Unicode normalization or case folding.
    #[error("entry name collision: {a:?} and {b:?} ({kind})")]
    EntryNameCollision {
        /// First name.
        a: String,
        /// Second name.
        b: String,
        /// Kind of collision (`nfc`, `case-fold`, ...).
        kind: &'static str,
    },

    /// A configured resource limit was exceeded.
    #[error("resource limit exceeded: {what} (limit {limit})")]
    LimitExceeded {
        /// Limit that was hit.
        what: &'static str,
        /// Configured value.
        limit: u64,
    },

    /// Referenced entry does not exist.
    #[error("entry not found: {0}")]
    EntryNotFound(String),

    /// Entry exists but cannot be used for the requested operation.
    #[error("entry {name:?} is not usable: {reason}")]
    EntryUnusable {
        /// Entry name.
        name: String,
        /// Why.
        reason: String,
    },

    /// Entry is compressed and therefore not seekable.
    #[error("entry {0:?} is compressed and does not support random access")]
    EntryNotSeekable(String),

    /// Compression method not allowed by ZMD.
    #[error("unsupported compression method {method} for {name:?}")]
    UnsupportedCompression {
        /// Entry name.
        name: String,
        /// ZIP method id.
        method: u16,
    },

    /// Encrypted entries are prohibited by ZMD.
    #[error("encrypted entry is prohibited: {0}")]
    Encrypted(String),

    /// Split/multi-volume archives are prohibited by ZMD.
    #[error("split or multi-volume ZIP archives are prohibited")]
    SplitArchive,

    /// CRC32, size or digest mismatch.
    #[error("integrity failure for {name:?}: {detail}")]
    Integrity {
        /// Entry name.
        name: String,
        /// Detail of the mismatch.
        detail: String,
    },

    /// Manifest path semantics could not be resolved.
    #[error("unresolved reference {reference:?} from {referrer:?}")]
    UnresolvedReference {
        /// Referrer entry.
        referrer: String,
        /// Reference as written.
        reference: String,
    },

    /// Operation would overwrite an existing file without permission.
    #[error("refusing to overwrite existing path: {0}")]
    WouldOverwrite(String),

    /// Extraction destination is not safe.
    #[error("unsafe extraction destination {path:?}: {reason}")]
    UnsafeDestination {
        /// Destination path.
        path: String,
        /// Why.
        reason: String,
    },

    /// A bounded allocation could not be reserved.
    #[error("allocation failed for {requested} bytes")]
    AllocationFailed {
        /// Requested size.
        requested: u64,
    },

    /// Requested operation is not supported by this build.
    #[error("unsupported operation: {0}")]
    Unsupported(String),

    /// Feature not implemented yet (never reported as success).
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
}
