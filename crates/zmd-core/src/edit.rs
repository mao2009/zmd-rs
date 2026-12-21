//! Archive editing by safe rebuild.
//!
//! In-place modification is not required by ZMD and is easy to get wrong. The
//! editor copies every kept entry into a new archive, applies additions,
//! replacements and removals, validates the resulting manifest, and only then
//! atomically replaces the original file. Media bytes are copied unchanged.

use std::collections::{BTreeSet, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::{Result, ZmdError};
use crate::limits::Limits;
use crate::manifest::Manifest;
use crate::reader::ZmdArchive;
use crate::writer::{ArchiveWriter, EntryRole, WriteOptions, WriteReport};

/// Where a new entry comes from.
#[derive(Debug, Clone)]
pub enum EntrySource {
    /// A file on disk.
    File(PathBuf),
    /// In-memory bytes (for small metadata files).
    Bytes(Vec<u8>),
}

/// One pending change.
#[derive(Debug, Clone)]
enum Change {
    Add {
        name: String,
        source: EntrySource,
        role: EntryRole,
    },
    Replace {
        name: String,
        source: EntrySource,
    },
    Remove {
        name: String,
    },
}

/// Editor options.
#[derive(Debug, Clone)]
pub struct EditOptions {
    /// Writer options (overwrite is forced to true for the target itself).
    pub write: WriteOptions,
    /// Keep the archive usable if the edit would orphan a manifest reference.
    pub allow_orphan_references: bool,
}

impl Default for EditOptions {
    fn default() -> Self {
        Self {
            write: WriteOptions {
                overwrite: true,
                ..WriteOptions::default()
            },
            allow_orphan_references: false,
        }
    }
}

/// Result of an edit.
#[derive(Debug, Clone)]
pub struct EditReport {
    /// Writer report for the rebuilt archive.
    pub write: WriteReport,
    /// Entries added.
    pub added: Vec<String>,
    /// Entries replaced.
    pub replaced: Vec<String>,
    /// Entries removed.
    pub removed: Vec<String>,
}

/// An open archive being edited.
pub struct ArchiveEditor {
    archive: ZmdArchive<std::fs::File>,
    target: PathBuf,
    changes: Vec<Change>,
    options: EditOptions,
}

impl ArchiveEditor {
    /// Open an archive for editing.
    pub fn open(path: impl AsRef<Path>, options: EditOptions) -> Result<Self> {
        let target = path.as_ref().to_path_buf();
        let archive = ZmdArchive::open_with_limits(&target, options.write.limits.clone())?;
        Ok(Self {
            archive,
            target,
            changes: Vec::new(),
            options,
        })
    }

    /// Current manifest.
    pub fn manifest(&self) -> &Manifest {
        self.archive.manifest()
    }

    /// Mutable manifest; changes are validated on commit.
    pub fn manifest_mut(&mut self) -> &mut Manifest {
        self.archive.manifest_mut()
    }

    /// Replace the whole manifest.
    pub fn set_manifest(&mut self, manifest: Manifest) {
        *self.archive.manifest_mut() = manifest;
    }

    /// Entry names present in the source archive.
    pub fn entry_names(&self) -> Vec<String> {
        self.archive
            .entries()
            .iter()
            .map(|e| e.name.clone())
            .collect()
    }

    /// Schedule an entry for removal.
    pub fn remove_entry(&mut self, name: impl Into<String>) -> Result<()> {
        let name = name.into();
        if name == crate::MANIFEST_ENTRY {
            return Err(ZmdError::EntryUnusable {
                name,
                reason: "the manifest is managed through the manifest API".into(),
            });
        }
        if self.archive.entry_info(&name).is_none() {
            return Err(ZmdError::EntryNotFound(name));
        }
        self.changes.push(Change::Remove { name });
        Ok(())
    }

    /// Schedule an entry for replacement.
    pub fn replace_entry(&mut self, name: impl Into<String>, source: EntrySource) -> Result<()> {
        let name = name.into();
        if name == crate::MANIFEST_ENTRY {
            return Err(ZmdError::EntryUnusable {
                name,
                reason: "the manifest is managed through the manifest API".into(),
            });
        }
        if self.archive.entry_info(&name).is_none() {
            return Err(ZmdError::EntryNotFound(name));
        }
        self.changes.push(Change::Replace { name, source });
        Ok(())
    }

    /// Schedule a new entry.
    pub fn add_entry(
        &mut self,
        name: impl Into<String>,
        source: EntrySource,
        role: EntryRole,
    ) -> Result<()> {
        let name = name.into();
        if name == crate::MANIFEST_ENTRY {
            return Err(ZmdError::EntryUnusable {
                name,
                reason: "the manifest is managed through the manifest API".into(),
            });
        }
        if self.archive.entry_info(&name).is_some() {
            return Err(ZmdError::DuplicateEntry(name));
        }
        self.changes.push(Change::Add { name, source, role });
        Ok(())
    }

    /// Rebuild the archive and atomically replace it.
    pub fn commit(mut self) -> Result<EditReport> {
        let mut manifest = self.archive.manifest().clone();
        manifest.validate(&self.options.write.limits)?;

        let mut removed = BTreeSet::new();
        let mut added_names = HashSet::new();
        let mut replaced = BTreeSet::new();
        for change in &self.changes {
            match change {
                Change::Remove { name } => {
                    removed.insert(name.clone());
                }
                Change::Replace { name, .. } => {
                    replaced.insert(name.clone());
                }
                Change::Add { name, .. } => {
                    if !added_names.insert(name.clone()) {
                        return Err(ZmdError::DuplicateEntry(name.clone()));
                    }
                }
            }
        }
        for name in &removed {
            if replaced.contains(name) {
                return Err(ZmdError::EntryUnusable {
                    name: name.clone(),
                    reason: "entry is both removed and replaced".into(),
                });
            }
        }

        // Compute the final name set.
        let mut final_names: BTreeSet<String> = self
            .archive
            .entries()
            .iter()
            .filter(|e| !e.is_dir && !removed.contains(&e.name))
            .map(|e| e.name.clone())
            .collect();
        final_names.extend(added_names.iter().cloned());

        if !self.options.allow_orphan_references {
            manifest.canonicalize_references(final_names.iter().map(|s| s.as_str()))?;
            manifest
                .validate_references(final_names.iter().map(|s| s.as_str()))
                .map_err(|e| ZmdError::Manifest(format!("edit would break a reference: {e}")))?;
        }

        // A manifest change may turn an existing DEFLATE entry into media or
        // a companion. Reject that unless the entry is replaced/added in the
        // same edit (which rewrites it as STORE) instead of silently
        // recompressing it.
        for name in manifest.stored_entries() {
            if added_names.contains(name) || replaced.contains(name) {
                continue;
            }
            if let Some(info) = self.archive.entry_info(name) {
                if info.method != crate::reader::Method::Stored {
                    return Err(ZmdError::EntryUnusable {
                        name: name.to_string(),
                        reason: "media entries and companions must use STORE; replace the entry explicitly"
                            .into(),
                    });
                }
            }
        }

        let mut options = self.options.write.clone();
        options.overwrite = true;
        let mut writer = ArchiveWriter::create(&self.target, manifest.clone(), options)?;

        let stored = manifest.stored_entries();
        let entries: Vec<_> = self.archive.entries().to_vec();
        for info in &entries {
            if info.is_dir || info.name == crate::MANIFEST_ENTRY || removed.contains(&info.name) {
                continue;
            }
            let role = role_for(&manifest, &stored, &info.name);
            if let Some(Change::Replace { source, .. }) = self
                .changes
                .iter()
                .find(|c| matches!(c, Change::Replace { name, .. } if name == &info.name))
            {
                add_source(&mut writer, &info.name, source, role)?;
                continue;
            }
            let mut reader = self.archive.open_entry(&info.name)?;
            writer.add_entry_with_method(
                &info.name,
                &mut reader,
                Some(info.size),
                role,
                Some(info.method),
            )?;
        }

        let mut added = Vec::new();
        for change in &self.changes {
            if let Change::Add { name, source, role } = change {
                add_source(&mut writer, name, source, *role)?;
                added.push(name.clone());
            }
        }

        let (write, pending) = writer.finish_pending()?;
        // Release the source archive before replacing the file.
        drop(self.archive);
        pending.commit()?;
        Ok(EditReport {
            write,
            added,
            replaced: replaced.into_iter().collect(),
            removed: removed.into_iter().collect(),
        })
    }
}

fn role_for(manifest: &Manifest, stored: &BTreeSet<&str>, name: &str) -> EntryRole {
    if stored.contains(name) {
        if manifest.media.iter().any(|m| m.entry == name) {
            EntryRole::Media
        } else {
            EntryRole::Companion
        }
    } else if manifest
        .manuals
        .iter()
        .any(|m| m.entry.as_deref() == Some(name) || m.pages.iter().any(|p| p == name))
    {
        EntryRole::Manual
    } else if manifest.assets.iter().any(|a| a.entry == name) {
        EntryRole::Asset
    } else if manifest.documents.iter().any(|d| d.entry == name) {
        EntryRole::Document
    } else {
        EntryRole::Other
    }
}

fn add_source(
    writer: &mut ArchiveWriter,
    name: &str,
    source: &EntrySource,
    role: EntryRole,
) -> Result<u64> {
    match source {
        EntrySource::File(path) => writer.add_file(name, path, role),
        EntrySource::Bytes(bytes) => {
            let hint = Some(bytes.len() as u64);
            writer.add_entry(name, bytes.as_slice(), hint, role)
        }
    }
}

/// Convenience helper: open, edit and commit in one call.
pub fn edit_archive<F>(
    path: impl AsRef<Path>,
    options: EditOptions,
    mutate: F,
) -> Result<EditReport>
where
    F: FnOnce(&mut ArchiveEditor) -> Result<()>,
{
    let mut editor = ArchiveEditor::open(path, options)?;
    mutate(&mut editor)?;
    editor.commit()
}

/// Limits used by editors.
pub fn editor_limits() -> Limits {
    Limits::default()
}

// Keep `Read` in scope for callers that pass readers in future versions.
#[allow(dead_code)]
fn _read_trait_bound<R: Read>(_: R) {}
