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
//!
//! The zoom label of a Halo 2 HUD is baked art: a bitmap widget named for
//! its number (`5x`, `10x`, `2x`), shown on one zoom level. A weapon whose
//! magnifications are not its HUD's numbers ([`fits`]; the numbers are the
//! HUD sandbox's `zoom_labels`) draws a copy of the HUD in which each such
//! widget is a text widget ([`replace_labels`]) at the same place, with the
//! same gates, on the HUD input of the held weapon's current magnification
//! ([`hud_kit_core::walk::ZOOM_INPUT`]). The engine draws that input's number
//! followed by "x" (`render_bridge::native_hud::zoom`), in the font and
//! shader of a text widget the HUD already has, and in the HUD's colour.

use hud_kit_core::walk::ZOOM_INPUT;
use tags::defs::{Record, Str, Val};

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
    // A HUD for a weapon without a scope can keep its reticle on every
    // zoom level. A borrowed scope with its own aim art replaces it on
    // those levels. A label or a screen effect alone still needs it.
    const AIM: i64 = 4;
    let mut replaced = 0;
    let mut surround = 0;
    for (name, piece) in &found {
        if *name != "bitmap_widgets" || int(piece.get("anchor")) != AIM || label_number(piece).is_some() {
            continue;
        }
        let (show, hide) = gates(piece);
        let levels = show & ZOOMED & !hide;
        // The rifle's scope mask, side brackets and range ticks surround
        // its persistent crosshair. None supplies the central aim point.
        if let Some(Val::String(Str::Text(s))) = piece.get("name")
            && (s == "scope" || s.starts_with("scope_"))
        {
            surround |= levels;
        } else {
            replaced |= levels;
        }
    }
    if (replaced | surround) != 0 && let Some(Val::Block(base)) = hud.get_mut("bitmap_widgets") {
        for piece in base.iter_mut().filter(|p| int(p.get("anchor")) == AIM) {
            // A primary slot match can satisfy show even with no bit in
            // word A. Hide takes precedence across all four words.
            let (show, mut hide) = gates(piece);
            // The magnum has no native zoom. Its crosshair explicitly
            // hides at both levels even when its weapon slot matches.
            if let Some(Val::String(Str::Text(s))) = piece.get("name")
                && s.ends_with("_crosshair")
                && hide & UNZOOMED == 0
            {
                let keep = surround & !replaced;
                hide &= !keep;
                if show & UNZOOMED != 0 && keep != 0 {
                    piece.set("show_when_a", Val::Flags((show | keep) as u32)).map_err(|e| format!("reticle show_when_a: {e}"))?;
                }
            }
            let hide = hide | replaced;
            piece.set("hide_when_a", Val::Flags(hide as u32)).map_err(|e| format!("reticle hide_when_a: {e}"))?;
        }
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

/// The number a bitmap widget's name gives when it is a zoom label: `5x`
/// is 5. A name that is not whole digits then `x` is none.
pub fn label_number(widget: &Record) -> Option<u32> {
    let Some(Val::String(Str::Text(name))) = widget.get("name") else { return None };
    let digits = name.strip_suffix('x')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The zoom label widgets of `hud`: each bitmap widget that is a zoom piece
/// and is named for a number, as its index in `bitmap_widgets` and the
/// number.
pub fn labels(hud: &Record) -> Vec<(usize, u32)> {
    block(hud, "bitmap_widgets")
        .iter()
        .enumerate()
        .filter(|(_, w)| is_zoom_piece(w))
        .filter_map(|(i, w)| label_number(w).map(|n| (i, n)))
        .collect()
}

/// The magnification of each zoom level of `zoom`, as the engine's
/// camera and aim assist take it (`0x00101090`): level `l` of `n` is
/// `min * (max / min) ^ (l / (n - 1))` (the minimum alone for one level),
/// a bound not above zero reading as 1.
pub fn magnifications(zoom: Zoom) -> Vec<f32> {
    let bound = |v: f32| if v > 0.0 { v } else { 1.0 };
    let (min, max) = (bound(zoom.range[0]), bound(zoom.range[1]));
    let steps = zoom.levels - 1;
    (0..zoom.levels)
        .map(|level| {
            let t = if steps > 0 { level as f32 / steps as f32 } else { 0.0 };
            min * (max / min).powf(t)
        })
        .collect()
}

/// Whether magnifications `mags` are the label numbers `numbers`: as many,
/// each equal to the tenth.
pub fn fits(mags: &[f32], numbers: &[u32]) -> bool {
    let mut tenths: Vec<i64> = mags.iter().map(|m| (m * 10.0).round() as i64).collect();
    tenths.sort_unstable();
    let mut wanted: Vec<i64> = numbers.iter().map(|&n| i64::from(n) * 10).collect();
    wanted.sort_unstable();
    tenths == wanted
}

/// The string row of a magnification text widget: the engine draws the
/// number itself, so the row only makes the string non-empty.
pub const ZOOM_TEXT_NAME: &str = "zoom_magnification";

/// The fields a text widget takes from the label it replaces: where it is
/// and when it shows (the same names in both widget kinds).
const FROM_LABEL: [&str; 16] = [
    "show_when_a", "show_when_b", "show_when_c", "show_when_d",
    "hide_when_a", "hide_when_b", "hide_when_c", "hide_when_d",
    "threshold_battery", "threshold_loaded", "threshold_reserve",
    "anchor", "offset_full", "offset_half", "offset_quarter", "h1_screen",
];

/// A text widget of `template`'s font, scale and shader that draws the
/// held weapon's zoom magnification where and when `label` drew its baked
/// number. Its justification follows the label's registration point.
fn magnification_text(template: &Record, label: &Record) -> Result<Record, String> {
    let mut text = template.clone();
    let mut put = |field: &str, v: Val| text.set(field, v).map_err(|e| e.to_string());
    for field in FROM_LABEL {
        let Some(v) = label.get(field) else { return Err(format!("the label has no {field}")) };
        put(field, v.clone())?;
    }
    put("name", Val::String(Str::Text(ZOOM_TEXT_NAME.into())))?;
    put("text", Val::String(Str::Text(ZOOM_TEXT_NAME.into())))?;
    for (i, input) in ["input_1", "input_2", "input_3", "input_4"].into_iter().enumerate() {
        put(input, Val::Int(if i == 0 { i64::from(ZOOM_INPUT) } else { 0 }))?;
    }
    put("flags", Val::Flags(0))?;
    put("effects", Val::Block(Vec::new()))?;
    // The label's registration point (full-screen, x) puts the sprite's
    // middle on the offset for a centred label; the text is placed from its
    // start, middle or end by the same fraction.
    let x = match label.get("registration_full") {
        Some(Val::List(l)) => match l.first() {
            Some(Val::Float(x)) => *x,
            _ => 0.5,
        },
        _ => 0.5,
    };
    let justification = if x < 1.0 / 3.0 { 0 } else if x > 2.0 / 3.0 { 2 } else { 1 };
    put("justification", Val::Enum(justification))?;
    Ok(text)
}

/// Replaces each zoom label widget of `hud` with a text widget that draws
/// the held weapon's zoom magnification at its place and gates
/// ([`magnification_text`]), and returns how many. The text takes its font,
/// scale and shader from the HUD's own number text widget (else its first
/// text widget). An error when `hud` has no label or no text widget to take
/// a font from.
pub fn replace_labels(hud: &mut Record) -> Result<usize, String> {
    let found = labels(hud);
    if found.is_empty() {
        return Err("the HUD has no zoom label".into());
    }
    let texts = block(hud, "text_widgets");
    let is_number = |w: &Record| matches!(w.get("flags"), Some(Val::Flags(f)) if f & u32::from(hud_kit_core::walk::TEXT_NUMBER) != 0);
    let Some(template) = texts.iter().find(|w| is_number(w)).or(texts.first()).cloned() else {
        return Err("the HUD has no text widget to take a font and shader from".into());
    };
    let mut made = Vec::new();
    for &(index, _) in &found {
        made.push(magnification_text(&template, &block(hud, "bitmap_widgets")[index])?);
    }
    let Some(Val::Block(bitmaps)) = hud.get_mut("bitmap_widgets") else { return Err("the HUD has no bitmap_widgets block".into()) };
    for &(index, _) in found.iter().rev() {
        bitmaps.remove(index);
    }
    let Some(Val::Block(texts)) = hud.get_mut("text_widgets") else { return Err("the HUD has no text_widgets block".into()) };
    texts.extend(made);
    Ok(found.len())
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
    fn a_borrowed_surround_unhides_the_magnum_reticle_only_on_its_own_level() {
        let mut aim = widget(0, 0x180);
        aim.set("anchor", Val::Enum(4)).unwrap();
        aim.set("name", Val::text("pistol_crosshair")).unwrap();
        aim.set("show_when_c", Val::Flags(3)).unwrap();
        let mut icon = aim.clone();
        icon.set("name", Val::text("meter")).unwrap();
        let mut pistol = hud(vec![aim, icon], Vec::new());
        let mut mask = widget(0x80, 0x140);
        mask.set("anchor", Val::Enum(4)).unwrap();
        mask.set("name", Val::text("scope")).unwrap();
        add_zoom(&mut pistol, &hud(vec![mask], Vec::new())).unwrap();
        let b = block(&pistol, "bitmap_widgets");
        assert_eq!(gates(&b[0]), (0, 0x100));
        assert_eq!(int(b[0].get("show_when_c")), 3);
        assert_eq!(gates(&b[1]), (0, 0x180));
    }

    #[test]
    fn a_borrowed_scope_replaces_only_the_aim_art_on_its_visible_level() {
        let aim = |hide| {
            let mut w = widget(0x1c0, hide);
            w.set("anchor", Val::Enum(4)).unwrap();
            w
        };
        let mut pistol = hud(vec![aim(0x10), widget(0x1c0, 0)], Vec::new());
        let scope = hud(vec![aim(0x140)], Vec::new());
        assert_eq!(add_zoom(&mut pistol, &scope), Ok(1));
        let b = block(&pistol, "bitmap_widgets");
        assert_eq!(gates(&b[0]), (0x1c0, 0x90));
        assert_eq!(gates(&b[1]), (0x1c0, 0));
        assert_eq!(gates(&b[2]), (0x1c0, 0x140));

        let mut pistol = hud(vec![aim(0)], Vec::new());
        let mut surround = aim(0x140);
        surround.set("name", Val::text("scope_crosshair1")).unwrap();
        assert_eq!(add_zoom(&mut pistol, &hud(vec![surround], Vec::new())), Ok(1));
        assert_eq!(gates(&block(&pistol, "bitmap_widgets")[0]), (0x1c0, 0));

        let mut pistol = hud(vec![aim(0)], Vec::new());
        let mut number = aim(0x40);
        number.set("name", Val::String(Str::Text("2x".into()))).unwrap();
        let label_only = hud(vec![number], vec![effect(0x190, 0x40)]);
        assert_eq!(add_zoom(&mut pistol, &label_only), Ok(2));
        assert_eq!(gates(&block(&pistol, "bitmap_widgets")[0]), (0x1c0, 0));
    }

    /// A zoom label widget named `name`, shown on `show` and hidden on
    /// `hide`, placed at `offset` with registration `x`.
    fn label(name: &str, show: i64, hide: i64, offset: i64, x: f32) -> Record {
        let mut w = widget(show, hide);
        w.set("name", Val::String(Str::Text(name.into()))).unwrap();
        w.set("anchor", Val::Enum(2)).unwrap();
        w.set("offset_full", Val::List(vec![Val::Int(offset), Val::Int(-9)])).unwrap();
        w.set("registration_full", Val::List(vec![Val::Float(x), Val::Float(0.5)])).unwrap();
        w
    }

    /// A number text widget (the ammunition count) with font 1.
    fn number_text() -> Record {
        let mut t = default_record(nhdt().child("text_widgets").unwrap());
        t.set("flags", Val::Flags(1)).unwrap();
        t.set("font_full", Val::Int(1)).unwrap();
        t.set("input_1", Val::Int(0x31)).unwrap();
        t
    }

    /// The sniper's HUD: a panel, "5x" on level 0, "10x" on level 1, a
    /// scope mask and an ammunition count.
    fn sniper() -> Record {
        let mut h = hud(
            vec![
                widget(0x50, 0x180),
                label("5x", 0x90, 0x140, 20, 0.5),
                label("10x", 0x110, 0xc0, 24, 0.5),
            ],
            vec![effect(0x190, 0x40)],
        );
        h.set("text_widgets", Val::Block(vec![number_text()])).unwrap();
        h
    }

    #[test]
    fn a_label_is_a_zoom_bitmap_named_for_a_number() {
        assert_eq!(label_number(&label("5x", 0x90, 0x140, 0, 0.5)), Some(5));
        assert_eq!(label_number(&label("10x", 0x90, 0x140, 0, 0.5)), Some(10));
        for name in ["x", "5", "2.5x", "h1_zoom_level_1", "5 x", ""] {
            assert_eq!(label_number(&label(name, 0x90, 0x140, 0, 0.5)), None, "{name:?}");
        }
        // An unnamed widget is none.
        assert_eq!(label_number(&widget(0x90, 0x140)), None);
        // A numbered widget that is not a zoom piece is not a label.
        let mut h = sniper();
        h.set("bitmap_widgets", Val::Block(vec![label("5x", 0x50, 0x180, 0, 0.5), label("10x", 0x110, 0xc0, 0, 0.5)])).unwrap();
        assert_eq!(labels(&h), vec![(1, 10)]);
        assert_eq!(labels(&sniper()), vec![(1, 5), (2, 10)]);
    }

    #[test]
    fn a_zoom_levels_magnification_is_the_cameras() {
        let z = |levels, a, b| Zoom { levels, range: [a, b] };
        // The sniper rifle's: 5x then 10x.
        assert_eq!(magnifications(z(2, 5.0, 10.0)), vec![5.0, 10.0]);
        // Halo 1's sniper: 2x then 8x.
        let h1 = magnifications(z(2, 2.0, 8.0));
        assert!((h1[0] - 2.0).abs() < 1e-5 && (h1[1] - 8.0).abs() < 1e-4, "{h1:?}");
        // Three levels step by the same ratio: 2, 4, 8.
        let three = magnifications(z(3, 2.0, 8.0));
        assert!((three[1] - 4.0).abs() < 1e-4, "{three:?}");
        // One level is the minimum; a bound not above zero is 1.
        assert_eq!(magnifications(z(1, 2.0, 2.0)), vec![2.0]);
        assert_eq!(magnifications(z(1, 0.0, 0.0)), vec![1.0]);
    }

    #[test]
    fn magnifications_fit_labels_when_they_are_the_numbers_to_the_tenth() {
        let z = |levels, a, b| Zoom { levels, range: [a, b] };
        assert!(fits(&magnifications(z(2, 5.0, 10.0)), &[5, 10]));
        assert!(fits(&magnifications(z(1, 2.0, 2.0)), &[2]));
        assert!(!fits(&magnifications(z(2, 2.0, 8.0)), &[5, 10]), "Halo 1's sniper");
        assert!(!fits(&magnifications(z(1, 4.0, 4.0)), &[2]));
        assert!(!fits(&magnifications(z(2, 2.0, 4.0)), &[2]), "two levels, one label");
        assert!(!fits(&magnifications(z(1, 2.5, 2.5)), &[2]));
    }

    #[test]
    fn labels_become_magnification_texts_in_the_huds_font_gated_as_they_were() {
        let mut h = sniper();
        assert_eq!(replace_labels(&mut h), Ok(2));
        // The panel stays; the two labels are gone.
        assert_eq!(block(&h, "bitmap_widgets").len(), 1);
        assert!(labels(&h).is_empty());
        // The ammunition count, then one text per label, in label order.
        let texts = block(&h, "text_widgets");
        assert_eq!(texts.len(), 3);
        let (five, ten) = (&texts[1], &texts[2]);
        for (t, show, hide, offset) in [(five, 0x90, 0x140, 20), (ten, 0x110, 0xc0, 24)] {
            // Drawn on the zoom input only, where and when its label was.
            assert_eq!(t.get("input_1"), Some(&Val::Int(i64::from(ZOOM_INPUT))));
            assert_eq!((t.get("input_2"), t.get("input_4")), (Some(&Val::Int(0)), Some(&Val::Int(0))));
            assert_eq!(gates(t), (show, hide));
            assert_eq!(t.get("anchor"), Some(&Val::Enum(2)));
            assert_eq!(t.get("offset_full"), Some(&Val::List(vec![Val::Int(offset), Val::Int(-9)])));
            // The HUD's number text's font; no number flags; centred.
            assert_eq!(t.get("font_full"), Some(&Val::Int(1)));
            assert_eq!(t.get("flags"), Some(&Val::Flags(0)));
            assert_eq!(t.get("justification"), Some(&Val::Enum(1)));
            assert_eq!(t.get("text"), Some(&Val::String(Str::Text(ZOOM_TEXT_NAME.into()))));
            assert!(is_zoom_piece(t));
        }
        // The mask is untouched.
        assert_eq!(block(&h, "screen_effects").len(), 1);
    }

    #[test]
    fn a_label_on_the_left_or_right_starts_or_ends_its_text() {
        let place = |x| {
            let mut h = hud(vec![label("2x", 0x90, 0x140, 0, x)], Vec::new());
            h.set("text_widgets", Val::Block(vec![number_text()])).unwrap();
            replace_labels(&mut h).unwrap();
            block(&h, "text_widgets")[1].get("justification").cloned()
        };
        assert_eq!(place(0.0), Some(Val::Enum(0)));
        assert_eq!(place(0.5), Some(Val::Enum(1)));
        assert_eq!(place(1.0), Some(Val::Enum(2)));
    }

    #[test]
    fn replacing_labels_names_what_is_missing() {
        let mut none = hud(vec![widget(0x50, 0x180)], Vec::new());
        assert!(replace_labels(&mut none).unwrap_err().contains("no zoom label"));
        // A label with no text widget to take a font from.
        let mut bare = hud(vec![label("2x", 0x90, 0x140, 0, 0.5)], Vec::new());
        bare.set("text_widgets", Val::Block(Vec::new())).unwrap();
        assert!(replace_labels(&mut bare).unwrap_err().contains("no text widget"));
        assert_eq!(block(&bare, "bitmap_widgets").len(), 1, "left as it was");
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
