//! # zmd-core
//!
//! Reference library for **ZMD (ZIP Multi Disc)** - *One Game, One File.*
//!
//! ZMD is a proposed open ZIP/ZIP64-based archive specification for game
//! media, metadata, manuals, images and related documents. This crate
//! implements the container, the manifest model, a reader with bounded random
//! access to STORE entries, a writer, validation and secure extraction.
//!
//! The implemented specification baseline is the ZMD draft
//! `0.1.0-draft` (see `docs/specification-baseline.md`). This is **not** a
//! claim of conformance to a ratified ZMD 1.0.
//!
//! ## Quick start
//!
//! ```no_run
//! use zmd_core::ZmdArchive;
//!
//! # fn main() -> zmd_core::Result<()> {
//! let mut archive = ZmdArchive::open("game.zmd")?;
//! let probe = archive.probe();
//! println!("{} ({} media)", probe.title, probe.media_count);
//!
//! // Bounded random access: only the requested bytes are read.
//! let mut sector = [0u8; 2048];
//! let n = archive.read_at("media/disc1.bin", 0, &mut sector)?;
//! # let _ = n;
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod edit;
pub mod error;
pub mod extract;
pub mod json;
pub mod limits;
pub mod manifest;
pub mod path;
pub mod reader;
pub mod verify;
pub mod writer;
pub mod zip_audit;

pub use edit::{edit_archive, ArchiveEditor, EditOptions, EditReport, EntrySource};
pub use error::{Result, ZipError, ZmdError};
pub use extract::{extract_all, extract_entry, ExtractOptions, ExtractReport, ExtractedFile};
pub use limits::Limits;
pub use manifest::{
    Asset, Document, Game, Manifest, Manual, Media, FORMAT_MARKER, MANIFEST_ENTRY,
    SUPPORTED_SPEC_VERSION,
};
pub use reader::{DirectEntry, EntryInfo, EntryReader, Method, ProbeInfo, ZmdArchive};
pub use verify::{verify_archive, verify_entry, EntryDigest, VerifyFailure, VerifyReport};
pub use writer::{ArchiveWriter, EntryRole, Timestamp, WriteOptions, WriteReport, ZmdWriter};
