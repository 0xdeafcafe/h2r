//! A weapon's or a grenade's picture beside its name: the glyph the game's
//! pick-up line shows, or the one an import drew for a Halo 1 or Halo 3 item
//! (`app::item_glyph`). A weapon with none has its outline, drawn in code
//! from its own model (`weapon_glyph::draw`), so every weapon a level has
//! gets a picture, whichever game it came from. An item collection has the
//! picture of its first weapon.
//!
//! A part asks with [`of`] and [`upload`] puts what is read on the GPU for
//! the next frame. Until then, and for what is no weapon, its kind's icon
//! stands there.

use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::Ui;

use super::card::Shown;
use super::icon::{self, Icon};
use super::tokens::{self as t, size};
use crate::app::art_reads::MapKey;

/// The place of a mark in a row or a wide field.
pub(crate) const SLOT: [f32; 2] = [48.0, 16.0];
/// In a tree, or a field too narrow to spare that and still say the name.
pub(crate) const NARROW: [f32; 2] = [32.0, 16.0];
/// A field at least this wide has the whole of [`SLOT`].
const WIDE_FIELD: f32 = 240.0;
/// What a mark is drawn at: the slot at double density.
pub(crate) const TEXELS: [u32; 2] = [96, 32];

/// The pictures on the GPU are under this.
const KEYS: &str = "weapon-mark:";

/// The classes of what has a picture: weapons, equipment, item collections.
const CLASSES: [&str; 3] = ["weap", "eqip", "itmc"];

#[derive(Clone, Copy, Debug)]
pub(crate) enum Mark {
    /// It is being read, or this row of a list of weapons is none: the icon,
    /// in the middle of the place.
    Icon,
    Shown(Shown),
}

#[derive(Default)]
struct Marks {
    map: MapKey,
    rev: u64,
    wanted: Vec<String>,
    /// What came of each: none when it has no picture.
    shown: HashMap<String, Option<Shown>>,
}

thread_local! {
    static MARKS: RefCell<Marks> = RefCell::default();
}

/// The place of the picture of the tag `path` of `class` (`weap`, `eqip`, or
/// an item collection's `itmc`). None for any other class and for one that has no
/// picture.
pub(crate) fn of(class: &str, path: &str) -> Option<Mark> {
    if path.is_empty() || !CLASSES.contains(&class) {
        return None;
    }
    let key = format!("{class}:{path}");
    MARKS.with_borrow_mut(|marks| match marks.shown.get(&key) {
        Some(shown) => shown.map(Mark::Shown),
        None => {
            if !marks.wanted.contains(&key) {
                marks.wanted.push(key);
            }
            Some(Mark::Icon)
        }
    })
}

/// [`of`] the tag at `address` (`tag:weap:path`, or `weap:path`), for a list:
/// one with no picture keeps the place, so that the names line up.
pub(crate) fn at(address: &str) -> Option<Mark> {
    let (class, path) = address.strip_prefix("tag:").unwrap_or(address).split_once(':')?;
    listed(class, path.split(['@', '#']).next().unwrap_or(path))
}

/// [`at`], by class and path.
pub(crate) fn listed(class: &str, path: &str) -> Option<Mark> {
    of(class, path).or(CLASSES.contains(&class).then_some(Mark::Icon))
}

/// Whether what is at `address` may have a picture.
pub(crate) fn has_place(address: &str) -> bool {
    let class = address.strip_prefix("tag:").unwrap_or(address).split(':').next();
    class.is_some_and(|class| CLASSES.contains(&class))
}

/// The place in a field `width` wide.
pub(crate) fn slot(width: f32) -> [f32; 2] {
    if width >= WIDE_FIELD { SLOT } else { NARROW }
}

/// Draws `mark` at `[x, y]` in `slot`, or `icon` in the middle of it.
pub(crate) fn draw(ui: &Ui, mark: Mark, icon: Icon, [x, y]: [f32; 2], slot: [f32; 2], alpha: f32, lit: bool) {
    match mark {
        Mark::Icon => {
            let at = [x + (slot[0] - size::ICON) * 0.5, y + (slot[1] - size::ICON) * 0.5];
            icon::on_face(ui, icon, at, size::ICON, alpha, lit);
        }
        Mark::Shown((texture, texels)) => {
            let mut tint = crate::theme::ink(t::TEXT);
            tint[3] *= alpha;
            super::card::picture::fitted(ui, texture, texels.map(|n| n as f32), [[x, y], slot], f32::INFINITY, tint);
        }
    }
}

/// Reads what was asked for since the last frame and puts it on the GPU. All
/// go when another map is shown; one that had none is tried again when the
/// tags change.
pub(crate) fn upload(gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut crate::ui::map_list::MapListUi, app: &mut crate::app::App) {
    let (map, rev) = (app.art_map(), app.shown_tags().rev());
    let wanted = MARKS.with_borrow_mut(|marks| {
        if marks.map != map {
            pictures.forget(gpu, KEYS);
            *marks = Marks { map, rev, wanted: std::mem::take(&mut marks.wanted), ..Marks::default() };
        } else if marks.rev != rev {
            marks.rev = rev;
            marks.shown.retain(|_, shown| shown.is_some());
        }
        // A window made anew has none of the pictures of the one before it.
        marks.shown.retain(|key, shown| shown.is_none_or(|(texture, _)| pictures.held(&format!("{KEYS}{key}")) == Some(texture)));
        std::mem::take(&mut marks.wanted)
    });
    for key in wanted {
        // One not in yet is asked for again by what shows it.
        let Some(read) = app.art_weapon(&key) else {
            crate::perf::keep_drawing("weapon pictures");
            continue;
        };
        let shown = read.ok().and_then(|p| {
            let picture = std::sync::Arc::new(p);
            Some((pictures.picture(gpu, &format!("{KEYS}{key}"), &picture)?, [picture.width, picture.height]))
        });
        MARKS.with_borrow_mut(|marks| marks.shown.insert(key, shown));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_weapon_or_a_collection_has_a_place_and_it_is_asked_for_once() {
        assert!(of("bipd", r"objects\characters\marine\marine").is_none());
        assert!(of("weap", "").is_none());
        for _ in 0..2 {
            assert!(matches!(of("weap", r"objects\a"), Some(Mark::Icon)));
            assert!(matches!(of("itmc", r"objects\a"), Some(Mark::Icon)));
        }
        MARKS.with_borrow_mut(|marks| {
            assert_eq!(marks.wanted, [r"weap:objects\a", r"itmc:objects\a"]);
            marks.shown.insert(r"weap:objects\a".to_owned(), None);
        });
        assert!(of("weap", r"objects\a").is_none(), "one with no picture keeps its icon's usual place");
    }

    #[test]
    fn an_address_s_map_and_part_are_no_part_of_its_name() {
        assert!(at(r"tag:weap:objects\b@lockout#barrels").is_some());
        MARKS.with_borrow(|marks| assert_eq!(marks.wanted, [r"weap:objects\b"]));
        assert!(at("map:lockout").is_none());
    }

    #[test]
    fn a_narrow_field_keeps_room_for_the_name() {
        assert_eq!(slot(400.0), SLOT);
        assert!(slot(180.0)[0] < SLOT[0]);
    }
}
