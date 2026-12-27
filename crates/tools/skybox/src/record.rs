//! Reading the fields of a decoded tag.

use map::FourCC;
use tags::defs::{Defs, Record, StructDef, Target, Val, decode};
use tags::repo::{Body, LooseTag, TagKey, TagSource};

use crate::{Result, bad, of};

pub(crate) fn key(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

pub(crate) fn def(group: FourCC) -> Result<&'static StructDef> {
    Defs::builtin().group(group).ok_or_else(|| bad(format!("no definition of a {group} tag")))
}

/// The tag `key`, which is another's bytes in a map that shared them.
pub(crate) fn whole(src: &mut dyn TagSource, key: &TagKey) -> Result<LooseTag> {
    let mut at = key.clone();
    // Nobody shares through more than a few.
    for _ in 0..8 {
        let tag = src.read(&at).map_err(of(&at))?.ok_or_else(|| bad(format!("{at} is not there")))?;
        match &tag.body {
            Body::Tree(_) => return Ok(tag),
            Body::Alias { owner, offset: 0 } if owner.group == key.group => at = owner.clone(),
            Body::Alias { owner, .. } => {
                return Err(bad(format!("{key} is inside {owner} and is not read from there")));
            }
        }
    }
    Err(bad(format!("{key} is shared in a circle")))
}

pub(crate) fn read(src: &mut dyn TagSource, key: &TagKey) -> Result<Record> {
    let tag = whole(src, key)?;
    decode(def(key.group)?, &tag).map_err(of(key))
}

pub(crate) fn block<'a>(rec: &'a Record, name: &str) -> &'a [Record] {
    match rec.get(name) {
        Some(Val::Block(b)) => b,
        _ => &[],
    }
}

pub(crate) fn int(rec: &Record, name: &str) -> i64 {
    match rec.get(name) {
        Some(Val::Int(n)) => *n,
        Some(Val::Enum(n) | Val::Flags(n) | Val::Word(n)) => i64::from(*n),
        _ => 0,
    }
}

pub(crate) fn float(rec: &Record, name: &str) -> f32 {
    match rec.get(name) {
        Some(Val::Float(v)) if v.is_finite() => *v,
        _ => 0.0,
    }
}

pub(crate) fn floats<const N: usize>(rec: &Record, name: &str) -> [f32; N] {
    let mut out = [0.0; N];
    if let Some(Val::List(l)) = rec.get(name) {
        for (o, v) in out.iter_mut().zip(l) {
            if let Val::Float(f) = v
                && f.is_finite()
            {
                *o = *f;
            }
        }
    }
    out
}

/// The tag a reference names.
pub(crate) fn names(rec: &Record, name: &str) -> Option<TagKey> {
    match rec.get(name) {
        Some(Val::Ref { target: Target::Key(k), .. } | Val::Datum(Target::Key(k))) => Some(k.clone()),
        _ => None,
    }
}
