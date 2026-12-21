//! Strict JSON parsing.
//!
//! `serde_json` keeps the last value when an object repeats a key, while ZMD
//! section 4 requires the manifest to have no duplicate keys. We therefore run
//! a strict validation pass that rejects duplicate keys and enforces a nesting
//! limit before the document is deserialized into the manifest model.

use std::collections::HashSet;
use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

use crate::error::{Result, ZmdError};

/// Validate a complete JSON document, rejecting duplicate object keys.
pub fn validate_strict(text: &str, max_depth: usize) -> Result<()> {
    let mut de = serde_json::Deserializer::from_str(text);
    StrictSeed {
        max_depth,
        depth: 0,
    }
    .deserialize(&mut de)?;
    de.end()?;
    Ok(())
}

/// Validate strictly and return the plain `serde_json::Value`.
pub fn parse_strict(text: &str, max_depth: usize) -> Result<Value> {
    validate_strict(text, max_depth)?;
    Ok(serde_json::from_str(text)?)
}

struct StrictSeed {
    max_depth: usize,
    depth: usize,
}

impl<'de> DeserializeSeed<'de> for StrictSeed {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<(), D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(StrictVisitor {
            max_depth: self.max_depth,
            depth: self.depth,
        })
    }
}

struct StrictVisitor {
    max_depth: usize,
    depth: usize,
}

impl StrictVisitor {
    fn enter<E: serde::de::Error>(&self) -> std::result::Result<usize, E> {
        let next = self.depth + 1;
        if next > self.max_depth {
            return Err(E::custom(format!(
                "JSON nesting exceeds maximum depth {}",
                self.max_depth
            )));
        }
        Ok(next)
    }
}

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E>(self, _v: bool) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _v: i64) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _v: u64) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _v: f64) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _v: &str) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_string<E>(self, _v: String) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_none<E>(self) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> std::result::Result<(), E> {
        Ok(())
    }

    fn visit_some<D>(self, deserializer: D) -> std::result::Result<(), D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A>(self, mut seq: A) -> std::result::Result<(), A::Error>
    where
        A: SeqAccess<'de>,
    {
        let depth = self.enter()?;
        while seq
            .next_element_seed(StrictSeed {
                max_depth: self.max_depth,
                depth,
            })?
            .is_some()
        {}
        Ok(())
    }

    fn visit_map<A>(self, mut map: A) -> std::result::Result<(), A::Error>
    where
        A: MapAccess<'de>,
    {
        let depth = self.enter()?;
        let mut seen: HashSet<String> = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(serde::de::Error::custom(format!(
                    "duplicate JSON key: {key}"
                )));
            }
            map.next_value_seed(StrictSeed {
                max_depth: self.max_depth,
                depth,
            })?;
        }
        Ok(())
    }
}

/// Map a serde_json error that represents a duplicate key to the dedicated
/// error variant.
pub fn classify_json_error(err: serde_json::Error) -> ZmdError {
    let message = err.to_string();
    if let Some(key) = message.strip_prefix("duplicate JSON key: ") {
        return ZmdError::DuplicateJsonKey {
            key: key.to_string(),
        };
    }
    ZmdError::Json(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicate_keys() {
        let err = parse_strict(r#"{"a": 1, "a": 2}"#, 8).unwrap_err();
        assert!(err.to_string().contains("duplicate JSON key"));
    }

    #[test]
    fn accepts_distinct_keys() {
        parse_strict(r#"{"a": 1, "b": {"c": [1, 2, 3]}}"#, 8).unwrap();
    }

    #[test]
    fn rejects_excessive_depth() {
        let text = format!("{}{}", "[".repeat(5), "]".repeat(5));
        assert!(parse_strict(&text, 4).is_err());
        assert!(parse_strict(&text, 5).is_ok());
    }

    #[test]
    fn rejects_trailing_data() {
        assert!(parse_strict("{} {}", 8).is_err());
    }
}
