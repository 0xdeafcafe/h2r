//! "Water of": whose water the picked one is, Halo 1's, Halo 2's or Halo 3's,
//! first in what the pane says of its look; and whose the next one is, on the
//! options bar.

use super::{placed, told};
use crate::app::water_of::{Halo, own_material};
use crate::app::{Action, App};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, tabs};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

const NAME: &str = "Water of";

/// What a Halo's water is, and whether it is the one water has until somebody
/// picks: its name alone is on its button, which has no room for more.
fn does(cx: &Cx<'_, '_>, of: Halo) -> String {
    if of == cx.app.water_usual_of() { format!("{}. Water has it until you pick", of.about()) } else { of.about().to_owned() }
}

/// The three of them, joined. The one that was pressed.
fn three(cx: &Cx<'_, '_>, id: &str, ids: [&str; 3], on: Option<Halo>, off: Option<&str>, width: Option<f32>) -> Option<Halo> {
    let does = Halo::ALL.map(|of| does(cx, of));
    let words: [(&str, &str); 3] = std::array::from_fn(|n| (Halo::ALL[n].name(), does[n].as_str()));
    let on = on.and_then(|on| Halo::ALL.iter().position(|of| *of == on)).unwrap_or(usize::MAX);
    let picked = tabs::named_choices(cx.ui, id, &ids, &words, &[off; 3], on, width);
    picked.filter(|n| *n != on).map(|n| Halo::ALL[n])
}

/// On the options bar: water about to be made.
pub(super) fn options(cx: &mut Cx<'_, '_>) {
    bar::said(cx.ui, NAME);
    bar::next(cx.ui);
    let next = cx.app.water_next_of();
    let ids = ["water-of-halo1", "water-of-halo2", "water-of-halo3"];
    if let Some(of) = bar::centred(cx.ui, size::field(), || three(cx, "water-of", ids, Some(next), None, None)) {
        let done = cx.app.water_next_is(of);
        told(cx.app, done);
    }
}

/// Why the picked water is not anyone's but the level's.
fn off(app: &App) -> Option<&'static str> {
    let waters = app.level_water()?;
    let look = if app.pool_level() { &waters.level.look } else { &app.pool()?.look };
    own_material(&waters.look(look)?)
}

/// Whose the picked water is. `whole` is whether a pick is for all of the
/// level's water.
pub(super) fn row(cx: &mut Cx<'_, '_>, whole: bool) {
    let ui = cx.ui;
    let on = cx.app.water_picked_of();
    let mut to = None;
    if let Some(key) = cx.app.water.selected_key() {
        // It can be as it was made too.
        let picked = if cx.app.water.builtin_selected.is_some() {
            placed::own_style(cx, cx.app.water.doc().styles.get(&key).map(String::as_str))
        } else {
            placed::style(cx, cx.app.water.style_of(&key))
        };
        if let Some(picked) = picked {
            to = Halo::known(picked);
            if to.is_none() {
                let done = cx.app.desk_mut().water_set_style(picked);
                told(cx.app, done);
            }
        }
    } else {
        // A pick for all of it takes a material off its look too.
        let off = off(cx.app).filter(|_| !whole);
        let tip = Tip::new(NAME, "Which Halo's water it is drawn as. Any of them goes in any level");
        let ids = ["water-whose-halo1", "water-whose-halo2", "water-whose-halo3"];
        land::property(ui, "water-whose", tip, None, |width| to = three(cx, "water-whose", ids, on, off, Some(width)));
    }
    let Some(of) = to else { return };
    if whole {
        cx.actions.push(Action::WaterOf(of));
        return;
    }
    let done = cx.app.water_picked_is(of);
    told(cx.app, done);
}

/// Whether what is picked is for all of the level's water. Ticked, all of it
/// is of the Halo the picked one is.
pub(super) fn all(cx: &mut Cx<'_, '_>, whole: &mut bool) {
    let does = cx.app.water.short().unwrap_or("Changes all of the level's water together, and what is made next. A look is for the water you made");
    if !land::tick(cx.ui, "water-of-all", "Changes", "All water in this level", does, whole) || !*whole {
        return;
    }
    if let Some(of) = cx.app.water_picked_of() {
        cx.actions.push(Action::WaterOf(of));
    }
}
