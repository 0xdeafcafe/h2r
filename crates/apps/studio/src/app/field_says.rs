//! A field and its value as the tag form writes them, from its tag's group
//! and its path alone: no map has to be open. An angle, which the file has
//! in radians, is in degrees; a number has its unit after it; a choice, a
//! flag and a tag have the names their pickers list, and a packed colour is
//! `#aarrggbb`
//! (docs/apps/studio/tag-fields.md, "Units, sliders and drags").

use serde_json::Value;
use tags::registry::{Field, FieldView, Hint, Kind, Registry};

use super::field_addr::FieldPath;
use super::{field_units, tag_api};
use crate::fields::{colour, row};

/// What an angle's number is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Angles {
    /// Radians, as the file and a package have it.
    Stored,
    /// Degrees, as the form and `tag.set` have it.
    Shown,
}

/// The field at `path` of tag `key` (`weap:objects\a`), where its group has
/// a definition with it.
pub struct Says {
    group: map::FourCC,
    path: String,
    field: Field,
}

impl Says {
    pub fn of(key: &str, path: &str) -> Option<Self> {
        Self::in_registry(Registry::builtin(), key, path)
    }

    fn in_registry(registry: &Registry, key: &str, path: &str) -> Option<Self> {
        let group = tags::defs::parse_fourcc(key.split_once(':').map_or(key, |(group, _)| group))?;
        let path = FieldPath::new(path);
        // A payload is bytes: its field's kind says nothing of them.
        if path.is_data() {
            return None;
        }
        let field = tag_api::field_of(registry, group, path.as_str())?;
        Some(Self { group, path: path.as_str().to_owned(), field })
    }

    /// What the form calls it.
    pub fn label(&self) -> String {
        row::label(&self.field)
    }

    /// `value` in the form's words.
    pub fn value(&self, value: &Value, angles: Angles) -> String {
        match &self.field.kind {
            Kind::Float { hint, .. } => {
                let shown = if row::is_angle(&self.field) && angles == Angles::Stored { row::degrees_json(value) } else { value.clone() };
                self.numbers(&shown, if *hint == Hint::Bounds { " to " } else { ", " })
            }
            Kind::Int { .. } => packed(&self.field, value).unwrap_or_else(|| self.numbers(value, ", ")),
            _ => named(&self.field, value).unwrap_or_else(|| plain(value)),
        }
    }

    /// A number, or several, with the unit after the last.
    fn numbers(&self, value: &Value, between: &str) -> String {
        let one = |v: &Value| v.as_f64().map_or_else(|| plain(v), number);
        let said = match value {
            Value::Array(all) => all.iter().map(one).collect::<Vec<_>>().join(between),
            Value::Number(_) => one(value),
            other => return plain(other),
        };
        let unit = field_units::guide(self.group, &self.path, &self.field).and_then(|g| g.unit).and_then(|(u, _)| row::suffix(u));
        match unit {
            // A sign stands at the number, a word after it.
            Some(unit) if unit.starts_with(|c: char| c.is_alphabetic()) => format!("{said} {unit}"),
            Some(unit) => format!("{said}{unit}"),
            None => said,
        }
    }
}

/// `value` of `field` by the names its pickers list: a choice, switches and
/// a tag. None for a field that has no names.
pub fn named(field: &Field, value: &Value) -> Option<String> {
    if let Some(colour) = packed(field, value) {
        return Some(colour);
    }
    Some(match &field.kind {
        Kind::Enum { values, .. } => choice(values, value),
        Kind::Flags { .. } => match value.as_array()? {
            on if on.is_empty() => "none".to_owned(),
            on => on.iter().map(|bit| bit.as_str().map_or_else(|| plain(bit), bit_name)).collect::<Vec<_>>().join(", "),
        },
        Kind::TagRef { .. } | Kind::Datum { .. } => tag_name(value.as_str()?),
        _ => return None,
    })
}

/// A colour packed in a whole number as its box writes it, `#aarrggbb`.
fn packed(field: &Field, value: &Value) -> Option<String> {
    let form = field.view.filter(|v| matches!(v, FieldView::Rgb8 | FieldView::Argb8 | FieldView::Xrgb8))?;
    let word = u32::try_from(value.as_u64()?).ok()?;
    Some(colour::hex(colour::decode(form, &word.to_le_bytes())))
}

/// A choice by the name its list has, whether it is kept by name or number.
fn choice(names: &[String], value: &Value) -> String {
    let at = match value {
        Value::String(name) => names.iter().position(|n| n == name).and_then(|n| u32::try_from(n).ok()),
        other => other.as_u64().and_then(|n| u32::try_from(n).ok()),
    };
    match (at, value) {
        (Some(at), _) => row::choice_text(names, at),
        (None, Value::String(name)) => row::words(name),
        (None, other) => plain(other),
    }
}

/// A switch by its name, or `Bit 7` for `bit7`, which has none.
fn bit_name(name: &str) -> String {
    match name.strip_prefix("bit").filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
        Some(n) => format!("Bit {n}"),
        None => row::words(name),
    }
}

/// `proj:objects\a\battle_rifle` as its picker lists it.
fn tag_name(tag: &str) -> String {
    match tag.split_once(':').and_then(|(group, path)| Some((tags::defs::parse_fourcc(group)?, path))) {
        Some((group, path)) => tag_api::path_name(path, group),
        None => tag.to_owned(),
    }
}

/// A number with no more places than a single has, and no trailing zeros.
fn number(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{v:.0}");
    }
    // Whole singles are written whole, small ones with a power.
    let text = format!("{}", v as f32);
    if text.len() > 12 { format!("{v:e}") } else { text }
}

/// A value with no definition.
pub fn plain(value: &Value) -> String {
    match value {
        Value::Null => "none".to_owned(),
        Value::Bool(on) => if *on { "on" } else { "off" }.to_owned(),
        Value::Number(n) if n.is_f64() => n.as_f64().map_or_else(|| n.to_string(), number),
        Value::Number(n) => n.to_string(),
        // Bytes and hashes are cut.
        Value::String(s) if s.chars().count() > 60 => format!("{}\u{2026}", s.chars().take(24).collect::<String>()),
        Value::String(s) => s.clone(),
        Value::Array(all) if all.is_empty() => "none".to_owned(),
        Value::Array(all) => all.iter().map(plain).collect::<Vec<_>>().join(", "),
        Value::Object(_) => "{\u{2026}}".to_owned(),
    }
}

/// `value` of the field at `path` of tag `key` in the form's words; as it
/// stands where no definition has the field.
pub fn value(key: &str, path: &str, value: &Value, angles: Angles) -> String {
    Says::of(key, path).map_or_else(|| plain(value), |says| says.value(value, angles))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The first field of a list-less place in `group` that `is` takes.
    fn first(group: &[u8; 4], is: impl Fn(&Field) -> bool) -> (String, String) {
        let layout = Registry::builtin().group(map::FourCC(*group)).unwrap();
        let field = layout.fields.iter().find(|f| f.named && is(f)).unwrap();
        (format!("{}:a\\b", String::from_utf8_lossy(group)), tag_api::step_name(layout, field))
    }

    #[test]
    fn an_angle_that_was_set_to_45_degrees_reads_45_degrees() {
        let (key, path) = first(b"weap", |f| row::is_angle(f) && f.kind.width() == 4);
        let stored = row::radians_json(&json!(45.0));
        assert_eq!(value(&key, &path, &stored, Angles::Stored), "45\u{b0}");
        assert_eq!(value(&key, &path, &json!(45.0), Angles::Shown), "45\u{b0}");
    }

    /// A material's colour is one whole number in the tag.
    #[test]
    fn a_packed_colour_reads_as_its_box_writes_it() {
        let path = "postprocess[0].colors[0].color";
        let says = |v| value("shad:a\\b", path, &v, Angles::Stored);
        assert_eq!(says(json!(0xffff_0000u32)), "#ffff0000");
        assert_eq!(says(json!(0x00b6_995fu32)), "#00b6995f");
        let field = Says::of("shad:a\\b", path).unwrap().field;
        assert_eq!(named(&field, &json!(0xffff_0000u32)).as_deref(), Some("#ffff0000"));
        assert_eq!(value("shad:a\\b", "postprocess[0].bitmaps[0].image", &json!(4), Angles::Stored), "4");
    }

    #[test]
    fn choices_and_flags_have_the_names_of_their_lists() {
        let named = |f: &Field| matches!(&f.kind, Kind::Enum { values, .. } if values.len() > 1 && values[1].contains('_') && row::is_name(&values[1]));
        let (key, path) = first(b"weap", named);
        let says = Says::of(&key, &path).unwrap();
        let Kind::Enum { values, .. } = &says.field.kind else { unreachable!() };
        let name = row::choice_text(values, 1);
        assert!(!name.contains('_'), "{name}");
        assert_eq!(says.value(&json!(values[1]), Angles::Stored), name);
        assert_eq!(says.value(&json!(1), Angles::Stored), name, "by its number too");
        let (key, path) = first(b"weap", |f| matches!(f.kind, Kind::Flags { .. }));
        assert_eq!(value(&key, &path, &json!(["must_be_picked", "bit7"]), Angles::Stored), "Must be picked, Bit 7");
        assert_eq!(value(&key, &path, &json!([]), Angles::Stored), "none");
    }

    #[test]
    fn a_tag_is_called_what_its_picker_calls_it_and_the_unknown_is_as_it_stands() {
        assert_eq!(tag_name("proj:objects\\weapons\\rifle\\battle_rifle\\battle_rifle"), tag_api::path_name("objects\\weapons\\rifle\\battle_rifle\\battle_rifle", map::FourCC(*b"proj")));
        assert_eq!(value("weap:a", "no_such_field", &json!(0.25), Angles::Stored), "0.25");
        assert_eq!(plain(&json!([1.0, 0.1f32, null])), "1, 0.1, none");
    }
}
