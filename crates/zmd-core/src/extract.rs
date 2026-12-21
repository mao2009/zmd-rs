//! Secure extraction.
//!
//! Extraction never writes outside the destination, even when the archive
//! contains hostile names or when the destination already contains symlinks.
//! Each file is written to a temporary file in its final directory and then
//! atomically renamed, so a truncated extraction cannot leave a half-written
//! media image behind.

use std::fs;
use std::io::{Read, Seek};
use std::path::{Component, Path, PathBuf};

use crate::error::{Result, ZmdError};
use crate::limits::Limits;
use crate::path::find_collisions;
use crate::reader::ZmdArchive;

/// Extraction options.
#[derive(Debug, Clone)]
pub struct ExtractOptions {
    /// Replace existing regular files.
    pub overwrite: bool,
    /// Extract `manifest.json` as an ordinary file.
    pub include_manifest: bool,
    /// Resource limits.
    pub limits: Limits,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            overwrite: false,
            include_manifest: true,
            limits: Limits::default(),
        }
    }
}

/// One extracted file.
#[derive(Debug, Clone)]
pub struct ExtractedFile {
    /// Archive entry name.
    pub name: String,
    /// Destination path.
    pub path: PathBuf,
    /// Bytes written.
    pub size: u64,
}

/// Summary of an extraction.
#[derive(Debug, Clone, Default)]
pub struct ExtractReport {
    /// Extracted files.
    pub files: Vec<ExtractedFile>,
    /// Directories created.
    pub directories: Vec<PathBuf>,
    /// Total bytes written.
    pub bytes: u64,
}

/// Extract every entry below `dest`.
pub fn extract_all<R: Read + Seek>(
    archive: &mut ZmdArchive<R>,
    dest: impl AsRef<Path>,
    options: &ExtractOptions,
) -> Result<ExtractReport> {
    let dest = dest.as_ref();
    fs::create_dir_all(dest)?;
    let root = fs::canonicalize(dest)?;

    let entries: Vec<(String, bool, u64, u64)> = archive
        .entries()
        .iter()
        .filter(|e| options.include_manifest || e.name != crate::MANIFEST_ENTRY)
        .map(|e| (e.name.clone(), e.is_dir, e.size, e.compressed_size))
        .collect();

    // Reject case/normalization collisions before writing anything: on a
    // case-insensitive filesystem two entries would silently overwrite.
    let file_names: Vec<&str> = entries
        .iter()
        .filter(|(_, dir, _, _)| !dir)
        .map(|(n, _, _, _)| n.as_str())
        .collect();
    let mut strict_limits = options.limits.clone();
    strict_limits.reject_case_collisions = true;
    strict_limits.reject_normalization_collisions = true;
    if let Some((a, b, kind)) = find_collisions(file_names, &strict_limits)
        .into_iter()
        .next()
    {
        return Err(ZmdError::EntryNameCollision { a, b, kind });
    }

    let mut report = ExtractReport::default();
    let mut total = 0u64;
    for (name, is_dir, _size, compressed) in entries {
        let target = safe_target(&root, &name)?;
        if is_dir {
            ensure_directory_chain(&root, &target)?;
            report.directories.push(target);
            continue;
        }
        ensure_parent_chain(&root, &target)?;
        let parent = target.parent().ok_or_else(|| ZmdError::UnsafeDestination {
            path: target.display().to_string(),
            reason: "no parent directory".into(),
        })?;

        // The final component must not be an existing symlink or directory.
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(ZmdError::UnsafeDestination {
                    path: target.display().to_string(),
                    reason: "existing non-regular file or symlink".into(),
                });
            }
            if !options.overwrite {
                return Err(ZmdError::WouldOverwrite(target.display().to_string()));
            }
        }

        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        let written = archive.extract_entry(&name, temp.as_file_mut())?;
        options.limits.check_ratio(compressed, written)?;
        total = total.checked_add(written).ok_or(ZmdError::LimitExceeded {
            what: "total uncompressed bytes",
            limit: u64::MAX,
        })?;
        options.limits.check_total(total)?;
        temp.as_file_mut().sync_all()?;
        let persisted = if options.overwrite {
            temp.persist(&target)
        } else {
            temp.persist_noclobber(&target)
        };
        persisted.map_err(|e| ZmdError::Io(e.error))?;
        report.files.push(ExtractedFile {
            name,
            path: target,
            size: written,
        });
    }
    report.bytes = total;
    Ok(report)
}

/// Extract a single entry to `dest` (a file path).
pub fn extract_entry<R: Read + Seek>(
    archive: &mut ZmdArchive<R>,
    name: &str,
    dest: impl AsRef<Path>,
    options: &ExtractOptions,
) -> Result<ExtractedFile> {
    let dest = dest.as_ref();
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let root = fs::canonicalize(parent)?;
    let file_name = dest
        .file_name()
        .ok_or_else(|| ZmdError::UnsafeDestination {
            path: dest.display().to_string(),
            reason: "missing file name".into(),
        })?;
    let target = safe_target(&root, &file_name.to_string_lossy())?;
    ensure_parent_chain(&root, &target)?;
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(ZmdError::UnsafeDestination {
                path: target.display().to_string(),
                reason: "existing non-regular file or symlink".into(),
            });
        }
        if !options.overwrite {
            return Err(ZmdError::WouldOverwrite(target.display().to_string()));
        }
    }
    let compressed = archive
        .entry_info(name)
        .ok_or_else(|| ZmdError::EntryNotFound(name.to_string()))?
        .compressed_size;
    let mut temp = tempfile::NamedTempFile::new_in(target.parent().unwrap())?;
    let written = archive.extract_entry(name, temp.as_file_mut())?;
    options.limits.check_ratio(compressed, written)?;
    options.limits.check_total(written)?;
    temp.as_file_mut().sync_all()?;
    let persisted = if options.overwrite {
        temp.persist(&target)
    } else {
        temp.persist_noclobber(&target)
    };
    persisted.map_err(|e| ZmdError::Io(e.error))?;
    Ok(ExtractedFile {
        name: name.to_string(),
        path: target,
        size: written,
    })
}

fn safe_target(root: &Path, name: &str) -> Result<PathBuf> {
    let relative = Path::new(name);
    if relative.is_absolute() {
        return Err(ZmdError::UnsafeDestination {
            path: name.to_string(),
            reason: "absolute path".into(),
        });
    }
    let mut out = root.to_path_buf();
    for component in relative.components() {
        match component {
            Component::Normal(part) => out.push(part),
            _ => {
                return Err(ZmdError::UnsafeDestination {
                    path: name.to_string(),
                    reason: "non-normal path component".into(),
                })
            }
        }
    }
    Ok(out)
}

/// Create every missing parent of `target`, rejecting symlinks.
fn ensure_parent_chain(root: &Path, target: &Path) -> Result<()> {
    let parent = target.parent().ok_or_else(|| ZmdError::UnsafeDestination {
        path: target.display().to_string(),
        reason: "no parent".into(),
    })?;
    ensure_directory_chain(root, parent)
}

fn ensure_directory_chain(root: &Path, dir: &Path) -> Result<()> {
    let relative = dir
        .strip_prefix(root)
        .map_err(|_| ZmdError::UnsafeDestination {
            path: dir.display().to_string(),
            reason: "outside destination".into(),
        })?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return Err(ZmdError::UnsafeDestination {
                path: dir.display().to_string(),
                reason: "non-normal component".into(),
            });
        };
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(ZmdError::UnsafeDestination {
                        path: current.display().to_string(),
                        reason: "path traverses a symlink".into(),
                    });
                }
                if !meta.is_dir() {
                    return Err(ZmdError::UnsafeDestination {
                        path: current.display().to_string(),
                        reason: "not a directory".into(),
                    });
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current)?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Ensure `dest` is not inside a symlinked path.
pub fn assert_safe_destination(dest: &Path) -> Result<()> {
    let mut current = PathBuf::new();
    for component in dest.components() {
        current.push(component);
        if let Ok(meta) = fs::symlink_metadata(&current) {
            if meta.file_type().is_symlink() {
                return Err(ZmdError::UnsafeDestination {
                    path: current.display().to_string(),
                    reason: "destination contains a symlink".into(),
                });
            }
        }
    }
    Ok(())
}
