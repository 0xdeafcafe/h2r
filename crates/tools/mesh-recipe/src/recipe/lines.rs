//! Locate a semantic fault only on failure. Ask the same YAML reader to
//! expect a scalar at the offending map, so comments, flow style and key
//! order all give the same mark as syntax errors.
use serde::Deserialize;
use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

struct Locate<'a>(&'a [(&'static str, usize)]);

impl<'de> DeserializeSeed<'de> for Locate<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        match self.0.first() {
            None => bool::deserialize(d).map(drop),
            Some(("", _)) => d.deserialize_seq(self),
            Some(_) => d.deserialize_map(self),
        }
    }
}
impl<'de> Visitor<'de> for Locate<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("recipe location")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if key == self.0[0].0 {
                return map.next_value_seed(Locate(&self.0[1..]));
            }
            map.next_value::<IgnoredAny>()?;
        }
        Ok(())
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<(), S::Error> {
        for _ in 0..self.0[0].1 {
            seq.next_element::<IgnoredAny>()?;
        }
        seq.next_element_seed(Locate(&self.0[1..])).map(drop)
    }
}
pub(super) fn of(text: &str, part: usize, shape: Option<usize>) -> usize {
    let path = [("parts", part), ("shapes", shape.unwrap_or(0))];
    at(text, &path[..if shape.is_some() { 2 } else { 1 }])
}

pub(super) fn at(text: &str, fields: &[(&'static str, usize)]) -> usize {
    let path: Vec<_> = fields
        .iter()
        .flat_map(|&(key, index)| [(key, 0), ("", index)])
        .collect();
    Locate(&path)
        .deserialize(serde_yaml_ng::Deserializer::from_str(text))
        .err()
        .and_then(|e| e.location())
        .map_or(1, |l| l.line())
}

/// A wrong field can prevent the typed document from reading even when
/// the surrounding part has a perfectly good name.
pub(super) fn describe(text: &str, error: serde_yaml_ng::Error) -> String {
    #[derive(Deserialize)]
    struct Names {
        parts: Vec<Name>,
    }
    #[derive(Deserialize)]
    struct Name {
        name: Option<String>,
    }

    let line = error.location().map_or(1, |l| l.line());
    let message = error.to_string();
    if let Some((index, _)) = message
        .strip_prefix("parts[")
        .and_then(|s| s.split_once(']'))
        && let Ok(i) = index.parse::<usize>()
        && let Ok(names) = serde_yaml_ng::from_str::<Names>(text)
        && let Some(name) = names.parts.get(i).and_then(|p| p.name.as_deref())
    {
        return format!("line {line}: {name}: {message}");
    }
    format!("line {line}: {message}")
}
