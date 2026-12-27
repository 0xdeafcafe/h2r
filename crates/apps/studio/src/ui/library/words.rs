//! What the Tag Explorer and the screens beside it say of a tag, and how
//! one opens from a list: shared by the native window and the browser's.
use crate::app::graph::Address;
use crate::app::{App, kinds};

/// Catalogues encode groups containing spaces (including sky) as eight hex digits.
pub(crate) fn group_code(group: &str) -> map::FourCC {
    tags::defs::parse_fourcc(&kinds::normalise_group(group)).unwrap_or(map::FourCC(*b"????"))
}

/// `n` with a comma between thousands (`25,009`).
pub(crate) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub(in crate::ui) fn open_fields(app: &mut App, address: &str, map: Option<&str>) {
    open_lens(app, address, map, "data");
}

/// The tag in its own editor (the bench's primary lens), which is the field
/// form where its group has no other. What a click in a tag list does.
pub(in crate::ui) fn open_editor(app: &mut App, address: &str, map: Option<&str>) {
    let Ok(parsed) = Address::parse(address) else { return };
    open_lens(app, address, map, editor_lens(&parsed));
}

fn open_lens(app: &mut App, address: &str, map: Option<&str>, lens: &str) {
    let Ok(address) = Address::parse(address) else { return };
    use crate::app::frame::Scope;
    let scope = map.map_or(Scope::Everywhere, |map| Scope::Level(map.to_owned()));
    app.frame.chain.open(crate::app::frame::Link {
        address,
        lens: lens.into(),
        selection: None,
        scope,
    });
}

/// A scenario's primary lens is the level itself, which a tag list sits
/// beside already, so picking its tag shows its fields.
pub(in crate::ui) fn editor_lens(address: &Address) -> &'static str {
    match address {
        Address::Tag { key, .. } if key.group.0 == *b"scnr" => "data",
        _ => "primary",
    }
}

