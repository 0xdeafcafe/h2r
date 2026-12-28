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
    let path = [
        ("parts", 0),
        ("", part),
        ("shapes", 0),
        ("", shape.unwrap_or(0)),
    ];
    Locate(&path[..if shape.is_some() { 4 } else { 2 }])
        .deserialize(serde_yaml_ng::Deserializer::from_str(text))
        .err()
        .and_then(|e| e.location())
        .map_or(1, |l| l.line())
}
