//! Zoom pieces of a weapon HUD (`nhdt`), for a zooming weapon that draws
//! another game's weapon HUD (docs/games/h1/asset-store.md, "Mixed
//! sandboxes"; docs/games/h1-runtime/hud-weapons.md, "Zoom level").
//!
//! Halo 2 gates a widget on the unit's zoom state in show and hide word A:
//! `0x40` unzoomed, `0x80` zoom level 0, `0x100` zoom level 1 (Halo 2
//! `0x0013a0df`..`0x0013a127`). A weapon HUD that has nothing shown on `0x80`
//! or `0x100` draws nothing while the unit zooms: no crosshair, no label, no
//! scope screen effect (the Halo 2 magnum's). The role ladder gives a Halo 1
//! pistol that HUD; the build then copies the zoom pieces of another Halo 2
//! weapon's HUD onto its own copy of it.
//!
//! A zoom piece is a bitmap widget, text widget or screen effect that shows
//! in a zoomed state and not while unzoomed. The pieces are copied whole, so
//! their state words, sequences, offsets and effects stay as authored. The
//! weapon is matched to a weapon of the HUD sandbox by its zoom:
//! [`distance`], then the sandbox's `zoom_donors` order.

use tags::defs::{Record, Val};

/// The zoom levels' bits of word A.
pub const ZOOMED: i64 = 0x80 | 0x100;
/// The unzoomed bit of word A.
pub const UNZOOMED: i64 = 0x40;

/// The blocks of an `nhdt` that hold widgets, each with its show and hide
/// fields: widgets have `show_when_a` and `hide_when_a`; a screen effect
/// has the lists `show_when` and `hide_when`, whose first word is A.
const BLOCKS: [&str; 3] = ["bitmap_widgets", "text_widgets", "screen_effects"];

/// A weapon's zoom: `weap +0x1fe`, `+0x200`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub levels: i64,
    pub range: [f32; 2],
}

/// The weapon's zoom, `None` when it does not zoom.
pub fn zoom_of(weapon: &Record) -> Option<Zoom> {
    let levels = match weapon.get("magnification_levels") {
        Some(Val::Int(n)) => *n,
        _ => return None,
    };
    if levels <= 0 {
        return None;
    }
    let range = match weapon.get("magnification_range") {
        Some(Val::List(l)) => match l.as_slice() {
            [Val::Float(a), Val::Float(b)] => [*a, *b],
            _ => [0.0; 2],
        },
        _ => [0.0; 2],
    };
    Some(Zoom { levels, range })
}

/// How far `b`'s zoom is from `a`'s: levels apart, then the range's
/// difference in thousandths. Smaller is nearer.
pub fn distance(a: Zoom, b: Zoom) -> (i64, i64) {
    let range = (a.range[0] - b.range[0]).abs() + (a.range[1] - b.range[1]).abs();
    ((a.levels - b.levels).abs(), (range * 1000.0).round() as i64)
}

fn int(v: Option<&Val>) -> i64 {
    match v {
        Some(Val::Int(n)) => *n,
        Some(Val::Flags(n) | Val::Word(n)) => i64::from(*n),
        Some(Val::Enum(n)) => i64::from(*n),
        _ => 0,
    }
}

/// Word A of a widget's or effect's show and hide gates.
fn gates(piece: &Record) -> (i64, i64) {
    let a = |list: &str, field: &str| match piece.get(list) {
        Some(Val::List(l)) => int(l.first()),
        _ => int(piece.get(field)),
    };
    (a("show_when", "show_when_a"), a("hide_when", "hide_when_a"))
}

/// Whether the piece draws in a zoomed state and not while unzoomed.
pub fn is_zoom_piece(piece: &Record) -> bool {
    let (show, hide) = gates(piece);
    show & ZOOMED != 0 && (show & UNZOOMED == 0 || hide & UNZOOMED != 0)
}

fn block<'a>(hud: &'a Record, name: &str) -> &'a [Record] {
    match hud.get(name) {
        Some(Val::Block(b)) => b,
        _ => &[],
    }
}

/// The zoom pieces of `hud`, by block name.
pub fn pieces(hud: &Record) -> Vec<(&'static str, Record)> {
    BLOCKS
        .iter()
        .flat_map(|name| block(hud, name).iter().filter(|p| is_zoom_piece(p)).map(move |p| (*name, p.clone())))
        .collect()
}

/// Whether `hud` has a zoom piece.
pub fn has_zoom(hud: &Record) -> bool {
    BLOCKS.iter().any(|name| block(hud, name).iter().any(is_zoom_piece))
}

/// Appends each zoom piece of `from` to `hud`, and returns how many. An
/// error when `from` has none, or `hud` lacks a block a piece goes in.
pub fn add_zoom(hud: &mut Record, from: &Record) -> Result<usize, String> {
    let found = pieces(from);
    if found.is_empty() {
        return Err("the zoom donor's HUD has no zoom piece".into());
    }
    let n = found.len();
    for (name, piece) in found {
        match hud.get_mut(name) {
            Some(Val::Block(b)) => b.push(piece),
            _ => return Err(format!("the HUD has no {name} block")),
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::defs::default_record;

    fn nhdt() -> &'static tags::defs::StructDef {
        crate::edit::def_of(map::FourCC(*b"nhdt")).unwrap()
    }

    /// A bitmap widget with show and hide word A.
    fn widget(show: i64, hide: i64) -> Record {
        let mut w = default_record(nhdt().child("bitmap_widgets").unwrap());
        for (field, n) in [("show_when_a", show), ("hide_when_a", hide)] {
            // The field's own kind: flags or a plain word.
            let v = match w.get(field) {
                Some(Val::Int(_)) => Val::Int(n),
                _ => Val::Flags(n as u32),
            };
            w.set(field, v).unwrap();
        }
        w
    }

    fn effect(show: i64, hide: i64) -> Record {
        let mut e = default_record(nhdt().child("screen_effects").unwrap());
        let words = |a: i64| Val::List([a, 0, 0, 0].into_iter().map(Val::Int).collect());
        e.set("show_when", words(show)).unwrap();
        e.set("hide_when", words(hide)).unwrap();
        e
    }

    fn hud(widgets: Vec<Record>, effects: Vec<Record>) -> Record {
        let mut h = default_record(nhdt());
        h.set("bitmap_widgets", Val::Block(widgets)).unwrap();
        h.set("screen_effects", Val::Block(effects)).unwrap();
        h
    }

    #[test]
    fn a_piece_is_zoom_when_it_shows_zoomed_and_not_unzoomed() {
        // The sniper's labels and the retail scope mask.
        assert!(is_zoom_piece(&widget(0x90, 0x140)));
        assert!(is_zoom_piece(&widget(0x110, 0xc0)));
        assert!(is_zoom_piece(&effect(0x190, 0x40)));
        // Always shown, with no hide on zoom: it is not a zoom piece.
        assert!(!is_zoom_piece(&widget(0x1d0, 0)));
        // The unzoomed crosshair, and a panel with no zoom word.
        assert!(!is_zoom_piece(&widget(0x40, 0x180)));
        assert!(!is_zoom_piece(&widget(0x10, 0)));
    }

    #[test]
    fn a_magnum_like_hud_has_no_zoom_and_a_scoped_one_does() {
        let magnum = hud(vec![widget(0x50, 0x180)], Vec::new());
        let scoped = hud(vec![widget(0x50, 0x180), widget(0x90, 0x40)], vec![effect(0x190, 0x40)]);
        assert!(!has_zoom(&magnum));
        assert!(has_zoom(&scoped));
        assert_eq!(pieces(&scoped).len(), 2);
    }

    #[test]
    fn zoom_pieces_are_appended_whole_and_the_donors_own_stay() {
        let mut magnum = hud(vec![widget(0x50, 0x180)], Vec::new());
        let scoped = hud(vec![widget(0x50, 0x180), widget(0x90, 0x40)], vec![effect(0x190, 0x40)]);
        assert_eq!(add_zoom(&mut magnum, &scoped), Ok(2));
        assert_eq!(block(&magnum, "bitmap_widgets").len(), 2);
        assert_eq!(block(&magnum, "screen_effects").len(), 1);
        assert_eq!(block(&magnum, "bitmap_widgets")[1], block(&scoped, "bitmap_widgets")[1]);
        assert!(has_zoom(&magnum));
        let mut empty = hud(Vec::new(), Vec::new());
        assert!(add_zoom(&mut empty, &hud(vec![widget(0x50, 0x180)], Vec::new())).is_err());
    }

    #[test]
    fn zoom_distance_orders_by_levels_then_range() {
        let z = |levels, a, b| Zoom { levels, range: [a, b] };
        let pistol = z(1, 2.0, 2.0);
        assert!(distance(pistol, z(1, 2.0, 2.0)) < distance(pistol, z(1, 2.0, 3.0)));
        assert!(distance(pistol, z(1, 2.0, 3.0)) < distance(pistol, z(2, 2.0, 2.0)));
        assert_eq!(zoom_of(&default_record(crate::edit::def_of(map::FourCC(*b"weap")).unwrap())), None);
    }
}
