//! Entry-name validation.
//!
//! ZMD section 3 requires entry names to be UTF-8, relative, slash separated,
//! unique, and free of empty, dot or parent components, backslashes, NUL and
//! absolute/drive paths. These checks run on *every* entry of an archive, not
//! only on entries referenced by the manifest, because extraction safety must
//! not depend on the manifest.

use std::collections::HashMap;

use unicode_normalization::UnicodeNormalization;

use crate::error::{Result, ZmdError};
use crate::limits::Limits;

/// Validate one entry name (a file or a directory entry ending in `/`).
pub fn validate_entry_name(name: &str, limits: &Limits) -> Result<()> {
    let reject = |reason: &'static str| {
        Err(ZmdError::UnsafePath {
            path: name.to_string(),
            reason,
        })
    };

    if name.is_empty() {
        return reject("empty name");
    }
    if name.len() > limits.max_name_bytes {
        return Err(ZmdError::LimitExceeded {
            what: "entry name length",
            limit: limits.max_name_bytes as u64,
        });
    }
    if name.contains('\0') {
        return reject("contains NUL");
    }
    if name.contains('\\') {
        return reject("contains backslash");
    }
    // Control characters are never meaningful in a portable archive name.
    if name.chars().any(|c| c.is_control()) {
        return reject("contains control character");
    }
    if name.starts_with('/') {
        return reject("absolute path");
    }
    // Windows drive path such as `C:` or `c:/`.
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return reject("drive-letter path");
    }
    // UNC style paths are covered by the backslash rule, but reject `//` too.
    if name.contains("//") {
        return reject("empty path component");
    }

    let is_dir = name.ends_with('/');
    let body = if is_dir {
        &name[..name.len() - 1]
    } else {
        name
    };
    if body.is_empty() {
        return reject("empty path component");
    }
    for component in body.split('/') {
        if component.is_empty() {
            return reject("empty path component");
        }
        if component == "." || component == ".." {
            return reject("dot or parent component");
        }
    }
    Ok(())
}

/// True when the name denotes a directory entry.
pub fn is_directory_name(name: &str) -> bool {
    name.ends_with('/')
}

/// Detect case-folding and Unicode-normalization collisions among names.
///
/// ZMD only says portable writers *SHOULD* avoid these, so callers decide
/// whether a collision is an error (`Limits::reject_*`) or a warning.
pub fn find_collisions<'a, I>(names: I, limits: &Limits) -> Vec<(String, String, &'static str)>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut exact: HashMap<String, String> = HashMap::new();
    let mut nfc: HashMap<String, String> = HashMap::new();
    let mut folded: HashMap<String, String> = HashMap::new();
    let mut out = Vec::new();

    for name in names {
        if let Some(prev) = exact.insert(name.to_string(), name.to_string()) {
            out.push((prev, name.to_string(), "exact"));
            continue;
        }
        let normalized: String = name.nfc().collect();
        if let Some(prev) = nfc.insert(normalized, name.to_string()) {
            out.push((prev, name.to_string(), "nfc"));
        }
        let case: String = name.chars().map(|c| c.to_ascii_lowercase()).collect();
        if let Some(prev) = folded.insert(case, name.to_string()) {
            out.push((prev, name.to_string(), "case-fold"));
        }
    }
    out.retain(|(_, _, kind)| match *kind {
        "nfc" => limits.reject_normalization_collisions,
        "case-fold" => limits.reject_case_collisions,
        _ => true,
    });
    out
}

/// Enforce collisions according to the configured limits.
pub fn check_collisions<'a, I>(names: I, limits: &Limits) -> Result<()>
where
    I: IntoIterator<Item = &'a str>,
{
    if let Some((a, b, kind)) = find_collisions(names, limits).into_iter().next() {
        if kind == "exact" {
            return Err(ZmdError::DuplicateEntry(a));
        }
        return Err(ZmdError::EntryNameCollision { a, b, kind });
    }
    Ok(())
}

/// Resolve a reference written inside the manifest.
///
/// `entry` fields are archive-root relative. Companion references in `files`
/// may be root relative or relative to the referring entry, as allowed by
/// section 5 ("relative to their referring file"); the root-relative form is
/// tried first because the specification example uses it.
pub fn resolve_reference(referrer: &str, reference: &str) -> Result<String> {
    validate_reference_syntax(reference)?;
    // ZMD section 5: companion references resolve relative to the referring
    // file. A caller that also accepts root-relative names must try the exact
    // root name first; this function implements the relative interpretation.
    let parent = referrer.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    let joined = if parent.is_empty() {
        reference.to_string()
    } else {
        format!("{parent}/{reference}")
    };
    normalize_relative(&joined)
}

fn validate_reference_syntax(reference: &str) -> Result<()> {
    if reference.is_empty()
        || reference.starts_with('/')
        || reference.contains('\\')
        || reference.contains('\0')
    {
        return Err(ZmdError::UnsafePath {
            path: reference.to_string(),
            reason: "invalid reference",
        });
    }
    Ok(())
}

fn normalize_relative(path: &str) -> Result<String> {
    let mut components: Vec<&str> = Vec::new();
    for component in path.split('/') {
        match component {
            "" | "." => continue,
            ".." => {
                if components.pop().is_none() {
                    return Err(ZmdError::UnsafePath {
                        path: path.to_string(),
                        reason: "reference escapes the archive",
                    });
                }
            }
            other => components.push(other),
        }
    }
    if components.is_empty() {
        return Err(ZmdError::UnsafePath {
            path: path.to_string(),
            reason: "empty reference",
        });
    }
    Ok(components.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits::default()
    }

    #[test]
    fn accepts_ordinary_names() {
        for name in [
            "manifest.json",
            "media/disc1.chd",
            "media/disc 2/disc.cue",
            "説明書/表紙.png",
        ] {
            validate_entry_name(name, &limits()).unwrap();
        }
    }

    #[test]
    fn rejects_unsafe_names() {
        for name in [
            "", "/abs", "../x", "a/../b", "a//b", "a\\b", "C:/x", "c:", "a\0b", "./x",
        ] {
            assert!(
                validate_entry_name(name, &limits()).is_err(),
                "{name:?} should be rejected"
            );
        }
    }

    #[test]
    fn resolves_relative_references() {
        assert_eq!(
            resolve_reference("media/disc2/disc.cue", "disc.bin").unwrap(),
            "media/disc2/disc.bin"
        );
        assert_eq!(
            resolve_reference("media/disc2/disc.cue", "sub/disc.bin").unwrap(),
            "media/disc2/sub/disc.bin"
        );
        assert_eq!(
            resolve_reference("disc.cue", "disc.bin").unwrap(),
            "disc.bin"
        );
        assert!(resolve_reference("media/disc2/disc.cue", "../../../etc/passwd").is_err());
    }

    #[test]
    fn detects_normalization_collisions() {
        let names = ["caf\u{e9}", "cafe\u{301}"];
        let mut l = limits();
        assert!(find_collisions(names, &l).is_empty());
        l.reject_normalization_collisions = true;
        assert_eq!(find_collisions(names, &l).len(), 1);
    }
}
