//! Reading fields of a decoded tag by name, with a sentence when one is
//! not there.

use tags::defs::value::{Record, Target, Val};
use tags::shader::IndexRange;

use crate::{Result, refuse};

/// An integer field.
pub fn int(r: &Record, name: &str) -> Result<i64> {
    match r.get(name) {
        Some(Val::Int(v)) => Ok(*v),
        _ => refuse(format!("the shader has no whole number `{name}`")),
    }
}

/// A block's elements. A block the tag only counts is empty when its
/// count is.
pub fn block<'a>(r: &'a Record, name: &str) -> Result<&'a [Record]> {
    match r.get(name) {
        Some(Val::Block(list)) => Ok(list),
        Some(Val::Unresolved { count: 0, .. }) => Ok(&[]),
        Some(Val::Unresolved { .. }) => refuse(format!("`{name}` points outside the shader")),
        _ => refuse(format!("the shader has no list `{name}`")),
    }
}

/// A packed range (first in the low 9 bits, count in the high 7).
pub fn range(r: &Record, name: &str) -> Result<IndexRange> {
    let v = int(r, name)?;
    match u16::try_from(v) {
        Ok(v) => Ok(IndexRange::decode(v)),
        Err(_) => refuse(format!("`{name}` is not a range")),
    }
}

/// The elements a range names.
pub fn part<'a, T>(list: &'a [T], r: IndexRange, what: &str) -> Result<&'a [T]> {
    match list.get(r.indices()) {
        Some(p) => Ok(p),
        None if r.is_empty() => Ok(&[]),
        None => refuse(format!("a range runs past the end of {what}")),
    }
}

/// A reference's tag path, or none.
pub fn named(v: Option<&Val>) -> Option<String> {
    match v {
        Some(Val::Ref { target, .. } | Val::Datum(target)) => match target {
            Target::Null => None,
            Target::Key(k) => Some(k.path.clone()),
            Target::Id(id) => Some(format!("{:#010x}", id.0)),
        },
        _ => None,
    }
}

/// The last part of a tag path, which is what a person calls it.
pub fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}
