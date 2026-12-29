//! A field's label and type in words (docs/apps/studio/tag-editing.md).
use tags::registry::{Field, Hint, Kind};

/// Words written in upper case in a derived label.
const ACRONYMS: [&str; 9] = ["lod", "hud", "ai", "bsp", "id", "fov", "uv", "adpcm", "wma"];

/// The label: a named field's name in words; an unnamed one by its type
/// and offset (`Value at +0x14`, `Padding, 8 bytes at +0x18`).
pub fn label(f: &Field) -> String {
    if let Some(label) = f.label.as_ref().filter(|_| f.named) {
        return label.clone();
    }
    if f.named {
        return words(&f.name);
    }
    match f.kind {
        Kind::Pad { len } => format!("Padding, {} at +{:#x}", bytes(len), f.offset),
        Kind::Unknown { .. } => format!("Value at +{:#x}", f.offset),
        ref k => format!("{} at +{:#x}", type_words(k), f.offset),
    }
}

/// The words a name's lone `t` belongs to: an identifier has no apostrophe.
const SHORTENED: [&str; 14] = [
    "aren", "can", "couldn", "didn", "doesn", "don", "hasn", "haven", "isn", "shouldn", "wasn", "weren", "won", "wouldn",
];

/// A name in words: underscores as spaces, the first letter upper case,
/// [`ACRONYMS`] upper case, and `doesn_t` with its apostrophe back.
pub fn words(name: &str) -> String {
    let mut out = String::new();
    // A name that starts with a digit is written `f_22_khz`: the `f_` is
    // only there to make an identifier.
    // An ordinal is written `n1st_hit` for the same reason.
    let digit = |rest: &&str| rest.starts_with(|c: char| c.is_ascii_digit());
    let ordinal = |rest: &&str| {
        let end = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        digit(rest) && ["st", "nd", "rd", "th"].contains(&end.split('_').next().unwrap_or_default())
    };
    let name = name.strip_prefix("f_").filter(digit).or_else(|| name.strip_prefix('n').filter(ordinal)).unwrap_or(name);
    for (i, w) in name.split('_').filter(|w| !w.is_empty()).enumerate() {
        if w == "t" && SHORTENED.contains(&out.rsplit(' ').next().unwrap_or_default().to_ascii_lowercase().as_str()) {
            out.push_str("'t");
            continue;
        }
        if i > 0 {
            out.push(' ');
        }
        if w.eq_ignore_ascii_case("khz") {
            out.push_str("kHz");
        } else if ACRONYMS.contains(&w.to_ascii_lowercase().as_str()) {
            out.push_str(&w.to_ascii_uppercase());
        } else if i == 0 {
            let mut c = w.chars();
            if let Some(first) = c.next() {
                out.extend(first.to_uppercase());
                out.push_str(c.as_str());
            }
        } else {
            out.push_str(w);
        }
    }
    out
}

/// The type in words, for tooltips, details and `tag.data`.
pub fn type_words(kind: &Kind) -> &'static str {
    match kind {
        Kind::Text { .. } => "Text",
        Kind::Int { .. } => "Whole number",
        Kind::Float { hint, .. } => match hint {
            Hint::Plain => "Decimal number",
            Hint::Angle => "Angle",
            Hint::Colour => "Colour",
            Hint::Bounds => "Range",
        },
        Kind::Enum { .. } => "Choice",
        Kind::Flags { .. } => "Switches",
        Kind::StringId => "Name",
        Kind::TagRef { .. } | Kind::Datum { .. } => "Tag reference",
        Kind::Block(_) => "List",
        Kind::Data => "Bytes",
        Kind::Raw | Kind::RawSize { .. } | Kind::Bsp | Kind::Word => "Internal value",
        Kind::Unknown { .. } => "Unnamed value",
        Kind::Pad { .. } => "Padding",
    }
}

/// A count of bytes in words: `1 byte`, `8 bytes`.
pub fn bytes(n: u32) -> String {
    if n == 1 {
        "1 byte".to_owned()
    } else {
        format!("{n} bytes")
    }
}
