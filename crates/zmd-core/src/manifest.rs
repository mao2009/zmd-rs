//! The `manifest.json` data model.
//!
//! The ZMD draft defines a small set of required fields and leaves optional
//! schemas provisional (sections 4 and 6). Unknown optional fields are kept in
//! `extra` maps so a reader/editor can round-trip a manifest without dropping
//! data it does not understand. Required fields are strongly typed and
//! validated.

use std::collections::{BTreeSet, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Result, ZmdError};
use crate::json::{classify_json_error, parse_strict};
use crate::limits::Limits;
use crate::path::validate_entry_name;

/// Specification version implemented by this crate.
pub const SUPPORTED_SPEC_VERSION: &str = "0.1.0-draft";
/// Manifest format marker.
pub const FORMAT_MARKER: &str = "ZMD";
/// Conventional manifest entry name.
pub const MANIFEST_ENTRY: &str = "manifest.json";

fn is_empty_map(map: &Map<String, Value>) -> bool {
    map.is_empty()
}

fn is_empty_vec<T>(vec: &[T]) -> bool {
    vec.is_empty()
}

fn is_none<T>(v: &Option<T>) -> bool {
    v.is_none()
}

/// Root manifest object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Must be `ZMD`.
    pub format: String,
    /// Specification version, e.g. `0.1.0-draft`.
    pub version: String,
    /// Game identity and metadata.
    pub game: Game,
    /// Non-empty list of media.
    pub media: Vec<Media>,
    /// Optional manuals.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub manuals: Vec<Manual>,
    /// Optional assets such as scans and screenshots.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub assets: Vec<Asset>,
    /// Optional related documents.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub documents: Vec<Document>,
    /// Optional external dependencies (BIOS, peripherals, ...).
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub dependencies: Vec<Value>,
    /// Namespaced extensions.
    #[serde(default, skip_serializing_if = "is_empty_map")]
    pub extensions: Map<String, Value>,
    /// Unknown optional fields preserved verbatim.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Game-level identity and metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    /// Platform identifier (e.g. `ps1`). Registry is provisional.
    pub platform: String,
    /// Non-empty map of BCP 47 language tag to title.
    pub titles: std::collections::BTreeMap<String, String>,
    /// Optional alternative titles.
    #[serde(default, skip_serializing_if = "is_empty_map")]
    pub alternative_titles: Map<String, Value>,
    /// Regions.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub regions: Vec<String>,
    /// Languages.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub languages: Vec<String>,
    /// Release date as written in the manifest.
    #[serde(default, skip_serializing_if = "is_none")]
    pub release_date: Option<String>,
    /// Developers.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub developers: Vec<String>,
    /// Publishers.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub publishers: Vec<String>,
    /// Genres.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub genres: Vec<String>,
    /// Localized descriptions.
    #[serde(default, skip_serializing_if = "is_empty_map")]
    pub descriptions: Map<String, Value>,
    /// Product codes.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub product_codes: Vec<String>,
    /// Player count information.
    #[serde(default, skip_serializing_if = "is_none")]
    pub players: Option<Value>,
    /// Ratings.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub ratings: Vec<Value>,
    /// External database identifiers.
    #[serde(default, skip_serializing_if = "is_empty_map")]
    pub external_ids: Map<String, Value>,
    /// Unknown optional fields preserved verbatim.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One media image (or media set such as BIN/CUE).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Media {
    /// Unique identifier inside the manifest.
    pub id: String,
    /// Media type, e.g. `optical-disc`.
    #[serde(rename = "type")]
    pub media_type: String,
    /// Media format, e.g. `chd`, `bin-cue`, `iso`.
    pub format: String,
    /// Primary entry (archive-root relative).
    pub entry: String,
    /// Companion entries. When present it must include `entry`.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub files: Vec<String>,
    /// Optional positive presentation order.
    #[serde(default, skip_serializing_if = "is_none")]
    pub sequence: Option<u32>,
    /// Optional human readable label.
    #[serde(default, skip_serializing_if = "is_none")]
    pub label: Option<String>,
    /// Optional role.
    #[serde(default, skip_serializing_if = "is_none")]
    pub role: Option<String>,
    /// Unknown optional fields preserved verbatim.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A manual entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manual {
    /// Identifier.
    pub id: String,
    /// BCP 47 language tag.
    #[serde(default, skip_serializing_if = "is_none")]
    pub language: Option<String>,
    /// `image-sequence` or `pdf` (provisional registry).
    pub format: String,
    /// Ordered page entries for `image-sequence`.
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub pages: Vec<String>,
    /// Single entry for `pdf`.
    #[serde(default, skip_serializing_if = "is_none")]
    pub entry: Option<String>,
    /// Reading direction.
    #[serde(default, skip_serializing_if = "is_none")]
    pub reading_direction: Option<String>,
    /// Label.
    #[serde(default, skip_serializing_if = "is_none")]
    pub label: Option<String>,
    /// Provenance information.
    #[serde(default, skip_serializing_if = "is_none")]
    pub provenance: Option<Value>,
    /// Unknown optional fields preserved verbatim.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An image or other asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    /// Identifier.
    pub id: String,
    /// Archive entry.
    pub entry: String,
    /// Role, e.g. `cover-front`.
    #[serde(default, skip_serializing_if = "is_none")]
    pub role: Option<String>,
    /// Language.
    #[serde(default, skip_serializing_if = "is_none")]
    pub language: Option<String>,
    /// Label.
    #[serde(default, skip_serializing_if = "is_none")]
    pub label: Option<String>,
    /// Provenance information.
    #[serde(default, skip_serializing_if = "is_none")]
    pub provenance: Option<Value>,
    /// Unknown optional fields preserved verbatim.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A related document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    /// Identifier.
    pub id: String,
    /// Archive entry.
    pub entry: String,
    /// Role or kind.
    #[serde(default, skip_serializing_if = "is_none")]
    pub role: Option<String>,
    /// Language.
    #[serde(default, skip_serializing_if = "is_none")]
    pub language: Option<String>,
    /// Label.
    #[serde(default, skip_serializing_if = "is_none")]
    pub label: Option<String>,
    /// Provenance information.
    #[serde(default, skip_serializing_if = "is_none")]
    pub provenance: Option<Value>,
    /// Unknown optional fields preserved verbatim.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Manifest {
    /// Parse and validate a manifest document.
    pub fn from_json(text: &str, limits: &Limits) -> Result<Self> {
        if text.len() as u64 > limits.max_manifest_bytes {
            return Err(ZmdError::LimitExceeded {
                what: "manifest bytes",
                limit: limits.max_manifest_bytes,
            });
        }
        let value = parse_strict(text, limits.max_json_depth).map_err(|e| match e {
            ZmdError::Json(err) => classify_json_error(err),
            other => other,
        })?;
        let manifest: Manifest = serde_json::from_value(value)?;
        manifest.validate(limits)?;
        Ok(manifest)
    }

    /// Serialize to pretty JSON with a trailing newline.
    pub fn to_json_pretty(&self) -> Result<String> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }

    /// Structural validation that does not require the archive.
    pub fn validate(&self, limits: &Limits) -> Result<()> {
        if self.format != FORMAT_MARKER {
            return Err(ZmdError::NotZmd(format!(
                "manifest format is {:?}, expected ZMD",
                self.format
            )));
        }
        if self.version != SUPPORTED_SPEC_VERSION {
            return Err(ZmdError::UnsupportedVersion(self.version.clone()));
        }
        if self.game.platform.trim().is_empty() {
            return Err(ZmdError::Manifest("game.platform must be non-empty".into()));
        }
        if self.game.titles.is_empty() {
            return Err(ZmdError::Manifest("game.titles must be non-empty".into()));
        }
        for (lang, title) in &self.game.titles {
            if lang.trim().is_empty() {
                return Err(ZmdError::Manifest(
                    "game.titles contains an empty language tag".into(),
                ));
            }
            if title.trim().is_empty() {
                return Err(ZmdError::Manifest(format!(
                    "game.titles[{lang:?}] must be non-empty"
                )));
            }
        }
        if self.media.is_empty() {
            return Err(ZmdError::Manifest("media must be non-empty".into()));
        }

        let mut ids = HashSet::new();
        for media in &self.media {
            require_nonempty("media.id", &media.id)?;
            require_nonempty("media.type", &media.media_type)?;
            require_nonempty("media.format", &media.format)?;
            require_nonempty("media.entry", &media.entry)?;
            if !ids.insert(media.id.clone()) {
                return Err(ZmdError::Manifest(format!(
                    "duplicate media id {:?}",
                    media.id
                )));
            }
            if media.sequence == Some(0) {
                return Err(ZmdError::Manifest(format!(
                    "media {:?} has sequence 0; it must be positive",
                    media.id
                )));
            }
            validate_entry_name(&media.entry, limits)?;
            let mut files = HashSet::new();
            for file in &media.files {
                validate_entry_name(file, limits)?;
                if !files.insert(file) {
                    return Err(ZmdError::Manifest(format!(
                        "media {:?} lists companion {:?} twice",
                        media.id, file
                    )));
                }
            }
            if !media.files.is_empty() {
                let includes_entry = media.files.iter().any(|f| {
                    f == &media.entry
                        || crate::path::resolve_reference(&media.entry, f)
                            .map(|resolved| resolved == media.entry)
                            .unwrap_or(false)
                });
                if !includes_entry {
                    return Err(ZmdError::Manifest(format!(
                        "media {:?} has a files list that does not include its entry {:?}",
                        media.id, media.entry
                    )));
                }
            }
        }

        let mut manual_ids = HashSet::new();
        for manual in &self.manuals {
            require_nonempty("manuals.id", &manual.id)?;
            require_nonempty("manuals.format", &manual.format)?;
            if !manual_ids.insert(manual.id.clone()) {
                return Err(ZmdError::Manifest(format!(
                    "duplicate manual id {:?}",
                    manual.id
                )));
            }
            match manual.format.as_str() {
                "image-sequence" => {
                    if manual.pages.is_empty() {
                        return Err(ZmdError::Manifest(format!(
                            "manual {:?} is an image-sequence without pages",
                            manual.id
                        )));
                    }
                    for page in &manual.pages {
                        validate_entry_name(page, limits)?;
                    }
                }
                "pdf" => {
                    let entry = manual.entry.as_ref().ok_or_else(|| {
                        ZmdError::Manifest(format!(
                            "manual {:?} is a PDF without an entry",
                            manual.id
                        ))
                    })?;
                    validate_entry_name(entry, limits)?;
                }
                other => {
                    // Provisional registry: accept unknown formats but
                    // require at least one entry reference.
                    if manual.entry.is_none() && manual.pages.is_empty() {
                        return Err(ZmdError::Manifest(format!(
                            "manual {:?} ({other}) references no entry",
                            manual.id
                        )));
                    }
                }
            }
            if let Some(entry) = &manual.entry {
                validate_entry_name(entry, limits)?;
            }
        }

        let mut asset_ids = HashSet::new();
        for asset in &self.assets {
            require_nonempty("assets.id", &asset.id)?;
            validate_entry_name(&asset.entry, limits)?;
            if !asset_ids.insert(asset.id.clone()) {
                return Err(ZmdError::Manifest(format!(
                    "duplicate asset id {:?}",
                    asset.id
                )));
            }
        }
        let mut doc_ids = HashSet::new();
        for doc in &self.documents {
            require_nonempty("documents.id", &doc.id)?;
            validate_entry_name(&doc.entry, limits)?;
            if !doc_ids.insert(doc.id.clone()) {
                return Err(ZmdError::Manifest(format!(
                    "duplicate document id {:?}",
                    doc.id
                )));
            }
        }
        Ok(())
    }

    /// Canonicalize companion references in `media.files` to archive-root
    /// relative names.
    ///
    /// ZMD section 5 says companion references resolve relative to the
    /// referring file, while the specification example uses root-relative
    /// names. Both forms are accepted; this method rewrites the relative form
    /// to the root-relative form so later checks and re-serialization are
    /// unambiguous.
    pub fn canonicalize_references<'a, I>(&mut self, entry_names: I) -> Result<()>
    where
        I: IntoIterator<Item = &'a str> + Clone,
    {
        let names: HashSet<&str> = entry_names.into_iter().collect();
        for media in &mut self.media {
            let referrer = media.entry.clone();
            for file in &mut media.files {
                if names.contains(file.as_str()) {
                    continue;
                }
                let resolved = crate::path::resolve_reference(&referrer, file)?;
                if names.contains(resolved.as_str()) {
                    *file = resolved;
                } else {
                    return Err(ZmdError::UnresolvedReference {
                        referrer,
                        reference: file.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Validate references against the entry names present in an archive.
    ///
    /// `entry_names` must contain every non-directory entry.
    pub fn validate_references<'a, I>(&self, entry_names: I) -> Result<()>
    where
        I: IntoIterator<Item = &'a str> + Clone,
    {
        let names: HashSet<&str> = entry_names.into_iter().collect();
        let require = |name: &str, referrer: &str| -> Result<()> {
            if names.contains(name) {
                Ok(())
            } else {
                Err(ZmdError::UnresolvedReference {
                    referrer: referrer.to_string(),
                    reference: name.to_string(),
                })
            }
        };
        for media in &self.media {
            require(&media.entry, "media")?;
            for file in &media.files {
                require(file, &media.entry)?;
            }
        }
        for manual in &self.manuals {
            if let Some(entry) = &manual.entry {
                require(entry, "manuals")?;
            }
            for page in &manual.pages {
                require(page, "manuals")?;
            }
        }
        for asset in &self.assets {
            require(&asset.entry, "assets")?;
        }
        for doc in &self.documents {
            require(&doc.entry, "documents")?;
        }
        Ok(())
    }

    /// Every entry name referenced by the manifest.
    pub fn referenced_entries(&self) -> BTreeSet<&str> {
        let mut set = BTreeSet::new();
        for media in &self.media {
            set.insert(media.entry.as_str());
            for file in &media.files {
                set.insert(file.as_str());
            }
        }
        for manual in &self.manuals {
            if let Some(entry) = &manual.entry {
                set.insert(entry.as_str());
            }
            for page in &manual.pages {
                set.insert(page.as_str());
            }
        }
        for asset in &self.assets {
            set.insert(asset.entry.as_str());
        }
        for doc in &self.documents {
            set.insert(doc.entry.as_str());
        }
        set
    }

    /// Entries that must be STORE-compressed (media and companions).
    pub fn stored_entries(&self) -> BTreeSet<&str> {
        let mut set = BTreeSet::new();
        for media in &self.media {
            set.insert(media.entry.as_str());
            for file in &media.files {
                set.insert(file.as_str());
            }
        }
        set
    }
}

fn require_nonempty(field: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(ZmdError::Manifest(format!("{field} must be non-empty")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"{
      "format": "ZMD",
      "version": "0.1.0-draft",
      "game": {"platform": "ps1", "titles": {"en": "Example Game"}},
      "media": [
        {"id": "disc1", "type": "optical-disc", "format": "chd", "entry": "media/disc1.chd"},
        {"id": "disc2", "type": "optical-disc", "format": "bin-cue", "entry": "media/disc2/disc.cue", "files": ["media/disc2/disc.cue", "media/disc2/disc.bin"]}
      ],
      "manuals": [{"id": "manual-en", "language": "en", "format": "image-sequence", "pages": ["manuals/en/0001.png"]}]
    }"#;

    #[test]
    fn parses_spec_example() {
        let m = Manifest::from_json(EXAMPLE, &Limits::default()).unwrap();
        assert_eq!(m.media.len(), 2);
        assert_eq!(m.game.platform, "ps1");
    }

    #[test]
    fn rejects_duplicate_ids() {
        let text = EXAMPLE.replace("\"disc2\"", "\"disc1\"");
        assert!(Manifest::from_json(&text, &Limits::default()).is_err());
    }

    #[test]
    fn rejects_empty_media() {
        let text = EXAMPLE.replace("\"media\": [", "\"media\": [] , \"x\": [");
        assert!(Manifest::from_json(&text, &Limits::default()).is_err());
    }

    #[test]
    fn rejects_unsupported_version() {
        let text = EXAMPLE.replace("0.1.0-draft", "9.9.9");
        assert!(matches!(
            Manifest::from_json(&text, &Limits::default()),
            Err(ZmdError::UnsupportedVersion(_))
        ));
    }

    #[test]
    fn preserves_unknown_fields() {
        let text = EXAMPLE.replace(
            "\"format\": \"ZMD\",",
            "\"format\": \"ZMD\", \"x-vendor\": {\"a\": 1},",
        );
        let m = Manifest::from_json(&text, &Limits::default()).unwrap();
        assert_eq!(m.extra.get("x-vendor"), Some(&serde_json::json!({"a": 1})));
        let round = m.to_json_pretty().unwrap();
        assert!(round.contains("x-vendor"));
    }
}
