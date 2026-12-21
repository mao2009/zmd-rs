//! Secure extraction.
//!
//! Extraction never writes outside the destination for a hostile *archive* or
//! for *pre-existing* files in the destination: no symlink below the resolved
//! destination root is followed. A concurrent process that mutates the
//! destination during extraction is outside this threat model (see
//! `docs/security.md` and issue #4).
//! Each file is written to a temporary file in its final directory and then
//! atomically renamed, so a truncated extraction cannot leave a half-written
//! media image behind.

use std::fs;
use std::io::{Read, Seek};
use std::path::{Component, Path, PathBuf};

use crate::error::{Result, ZmdError};
use crate::limits::Limits;
use crate::path::find_collisions;
use crate::reader::{EntryReadError, ZmdArchive};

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
    let root = prepare_root(dest)?;
    // The per-operation profile may only tighten the archive profile, and the
    // archive profile governs the cumulative total across entries as well.
    let mut effective_limits = archive.limits().clone();
    effective_limits.tighten(&options.limits);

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

    // Reject file/directory hierarchy conflicts before writing anything.
    check_hierarchy(&entries)?;

    let mut report = ExtractReport::default();
    let mut total = 0u64;
    for (name, is_dir, size, compressed) in entries {
        let target = safe_target(&root, &name)?;
        if is_dir {
            ensure_directory_chain(&root, &target)?;
            report.directories.push(target);
            continue;
        }
        // Fail before creating a temporary file if the declared size would
        // exceed the cumulative limit.
        effective_limits.check_total_add(total, size)?;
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
        let written = archive
            .extract_entry_with_limits(&name, temp.as_file_mut(), &options.limits)
            .map_err(|e| map_extract_error(e, &name))?;
        effective_limits.check_ratio(compressed, written)?;
        total = total.checked_add(written).ok_or(ZmdError::LimitExceeded {
            what: "total uncompressed bytes",
            limit: u64::MAX,
        })?;
        effective_limits.check_total(total)?;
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
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let root = prepare_root(parent)?;
    let file_name = dest
        .file_name()
        .ok_or_else(|| ZmdError::UnsafeDestination {
            path: dest.display().to_string(),
            reason: "missing file name".into(),
        })?;
    let target = safe_target_os(&root, Path::new(file_name))?;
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
    let written = archive
        .extract_entry_with_limits(name, temp.as_file_mut(), &options.limits)
        .map_err(|e| map_extract_error(e, name))?;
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

/// Detect entries that would need the same path to be both a file and a
/// directory (for example `a` and `a/b`, or an explicit `a/` with a file `a`).
fn check_hierarchy(entries: &[(String, bool, u64, u64)]) -> Result<()> {
    use std::collections::HashSet;
    let mut files: HashSet<PathBuf> = HashSet::new();
    let mut dirs: HashSet<PathBuf> = HashSet::new();
    for (name, is_dir, _, _) in entries {
        let path = PathBuf::from(name.trim_end_matches('/'));
        if *is_dir {
            dirs.insert(path);
        } else {
            if dirs.contains(&path) {
                return Err(ZmdError::UnsafeDestination {
                    path: name.clone(),
                    reason: "file conflicts with a directory entry".into(),
                });
            }
            files.insert(path);
        }
        let mut parent = PathBuf::from(name.trim_end_matches('/'));
        while let Some(p) = parent.parent() {
            if p.as_os_str().is_empty() {
                break;
            }
            dirs.insert(p.to_path_buf());
            parent = p.to_path_buf();
        }
    }
    for file in files {
        if dirs.contains(&file) {
            return Err(ZmdError::UnsafeDestination {
                path: file.display().to_string(),
                reason: "file path is also used as a directory".into(),
            });
        }
    }
    Ok(())
}

/// Windows-specific component checks (reserved device names, trailing dots or
/// spaces, alternate data streams). Only compiled on Windows; runtime
/// behaviour there is not yet verified.
#[cfg(windows)]
fn check_windows_component(component: &str) -> Result<()> {
    let reject = |reason: &str| {
        Err(ZmdError::UnsafeDestination {
            path: component.to_string(),
            reason: reason.into(),
        })
    };
    if component.ends_with('.') || component.ends_with(' ') {
        return reject("Windows: trailing dot or space");
    }
    if component.contains(':') {
        return reject("Windows: alternate data stream or drive syntax");
    }
    let stem = component.split('.').next().unwrap_or(component);
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit()
            && upper.as_bytes()[3] != b'0');
    if reserved {
        return reject("Windows: reserved device name");
    }
    Ok(())
}

/// Translate an I/O error carrying [`EntryReadError`] into a structured
/// [`ZmdError`].
fn map_extract_error(err: ZmdError, name: &str) -> ZmdError {
    let ZmdError::Io(io_err) = err else {
        return err;
    };
    match io_err
        .get_ref()
        .and_then(|e| e.downcast_ref::<EntryReadError>())
    {
        Some(EntryReadError::Limit { what, limit }) => ZmdError::LimitExceeded {
            what,
            limit: *limit,
        },
        Some(EntryReadError::Size {
            declared,
            produced,
            over,
        }) => ZmdError::Integrity {
            name: name.to_string(),
            detail: format!(
                "entry size mismatch: declared {declared}, produced {produced}{}",
                if *over { " (over)" } else { " (under)" }
            ),
        },
        None => ZmdError::Io(io_err),
    }
}

/// Prepare a destination root directory.
///
/// The immediate root must not be a symlink or a non-directory. Ancestors are
/// resolved once by `canonicalize` (they may legitimately be symlinks, e.g.
/// `/tmp` on some systems); no symlink below the returned root is followed.
fn prepare_root(path: &Path) -> Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(ZmdError::UnsafeDestination {
                path: path.display().to_string(),
                reason: "destination root is a symlink".into(),
            })
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(ZmdError::UnsafeDestination {
                path: path.display().to_string(),
                reason: "destination root is not a directory".into(),
            })
        }
        _ => {}
    }
    fs::create_dir_all(path)?;
    Ok(fs::canonicalize(path)?)
}

fn safe_target(root: &Path, name: &str) -> Result<PathBuf> {
    safe_target_os(root, Path::new(name))
}

/// Like [`safe_target`] but for an OS path that may not be UTF-8.
fn safe_target_os(root: &Path, relative: &Path) -> Result<PathBuf> {
    if relative.is_absolute() {
        return Err(ZmdError::UnsafeDestination {
            path: relative.display().to_string(),
            reason: "absolute path".into(),
        });
    }
    let mut out = root.to_path_buf();
    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                #[cfg(windows)]
                check_windows_component(&part.to_string_lossy())?;
                out.push(part);
            }
            _ => {
                return Err(ZmdError::UnsafeDestination {
                    path: relative.display().to_string(),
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
