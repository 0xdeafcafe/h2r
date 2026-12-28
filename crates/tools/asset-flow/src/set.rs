//! Any field of the document by its path, for the agent API: `concept.words`,
//! `materials.paint.look`, `physics.marks.driver.at`. An entry of a list is
//! named by its number, its `name` or its `when`, and `+` adds one.

use serde_json::Value;

use crate::doc::Asset;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SetError {
    #[error("there is no {0} in an asset")]
    NoField(String),
    #[error("{0} stays as it was made: make another asset instead")]
    Fixed(String),
    #[error("{path} does not take that: {why}")]
    Value { path: String, why: String },
    #[error(transparent)]
    Doc(#[from] crate::Error),
}

fn entry(list: &[Value], key: &str) -> Option<usize> {
    key.parse().ok().filter(|n| *n < list.len()).or_else(|| list.iter().position(|v| ["name", "when"].iter().any(|k| v.get(k).and_then(Value::as_str) == Some(key))))
}

/// The value at `path`.
pub fn get(asset: &Asset, path: &str) -> Option<Value> {
    let mut at = serde_json::to_value(asset).ok()?;
    for key in path.split('.') {
        at = match &mut at {
            Value::Object(map) => map.remove(key)?,
            Value::Array(list) => {
                let n = entry(list, key)?;
                list.swap_remove(n)
            }
            _ => return None,
        };
    }
    Some(at)
}

/// Every key of `asked` that `kept` did not take in.
fn lost(asked: &Value, kept: &Value) -> Option<String> {
    match (asked, kept) {
        (Value::Object(a), Value::Object(k)) => a.iter().find_map(|(key, v)| match k.get(key) {
            Some(k) => lost(v, k),
            None => Some(key.clone()),
        }),
        (Value::Array(a), Value::Array(k)) => a.iter().zip(k).find_map(|(a, k)| lost(a, k)),
        _ => None,
    }
}

/// `asset` with `value` at `path`. Null empties a field, and takes an entry
/// out of a list.
pub fn set(asset: &Asset, path: &str, value: Value) -> Result<Asset, SetError> {
    let keys: Vec<&str> = path.split('.').collect();
    let no = || SetError::NoField(path.to_owned());
    if let ["format" | "name" | "kind", ..] = keys[..] {
        return Err(SetError::Fixed(keys[0].to_owned()));
    }
    let bad = |why: serde_json::Error| SetError::Value { path: path.to_owned(), why: why.to_string() };
    let mut all = serde_json::to_value(asset).map_err(bad)?;
    let (last, way) = keys.split_last().ok_or_else(no)?;
    let mut at = &mut all;
    for key in way {
        at = match at {
            Value::Object(map) => map.get_mut(*key).ok_or_else(no)?,
            Value::Array(list) => {
                let n = entry(list, key).ok_or_else(no)?;
                &mut list[n]
            }
            _ => return Err(no()),
        };
    }
    let gone = value.is_null();
    let mut place = (*last).to_owned();
    match at {
        Value::Object(map) => {
            if gone {
                map.remove(*last).ok_or_else(no)?;
            } else {
                map.insert(place.clone(), value.clone());
            }
        }
        Value::Array(list) if *last == "+" && !gone => {
            place = list.len().to_string();
            list.push(value.clone());
        }
        Value::Array(list) => {
            let n = entry(list, last).ok_or_else(no)?;
            if gone {
                list.remove(n);
            } else {
                // A new name does not lose the entry it is given to.
                place = n.to_string();
                list[n] = value.clone();
            }
        }
        _ => return Err(no()),
    }
    let next: Asset = serde_json::from_value(all).map_err(bad)?;
    if !gone {
        let full = way.iter().copied().chain([place.as_str()]).collect::<Vec<_>>().join(".");
        let kept = get(&next, &full).ok_or_else(no)?;
        if let Some(key) = lost(&value, &kept) {
            return Err(SetError::NoField(format!("{path}.{key}")));
        }
    }
    next.check()?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Kind, Look, Start};
    use serde_json::json;

    #[test]
    fn a_field_is_set_by_its_path_and_an_unknown_one_is_refused() {
        let asset = Asset::new("truck", Kind::Vehicle, Start::Scratch).unwrap();
        let asset = set(&asset, "concept.words", json!("a farm truck")).unwrap();
        assert_eq!(asset.concept.words, "a farm truck");
        let asset = set(&asset, "materials.paint", json!({"look": "rubber"})).unwrap();
        assert_eq!(asset.materials["paint"].look, Look::Rubber);
        let asset = set(&asset, "physics.marks.+", json!({"name": "lamp", "at": [1, 0, 0.5], "what": "lamp"})).unwrap();
        let asset = set(&asset, "physics.marks.lamp.at", json!([2.0, 0.0, 0.5])).unwrap();
        assert_eq!(asset.physics.marks[0].at[0], 2.0);
        assert_eq!(get(&asset, "physics.marks.lamp.facing"), Some(json!(0.0)));
        assert!(matches!(set(&asset, "concept.word", json!("x")), Err(SetError::NoField(_))));
        assert!(matches!(set(&asset, "materials.paint", json!({"lok": "rubber"})), Err(SetError::NoField(_))));
        assert!(matches!(set(&asset, "materials.paint.look", json!("wood")), Err(SetError::Value { .. })));
        assert!(matches!(set(&asset, "name", json!("car")), Err(SetError::Fixed(_))));
        assert!(matches!(set(&asset, "physics.weight", json!(-1)), Err(SetError::Doc(_))));
        assert!(set(&asset, "physics.marks.lamp", Value::Null).unwrap().physics.marks.is_empty());
    }
}
