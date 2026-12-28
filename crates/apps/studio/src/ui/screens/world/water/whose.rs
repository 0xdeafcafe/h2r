//! "Water of": whose water the picked one is, Halo 1's, Halo 2's or Halo 3's,
//! first in the pane; and whose the next one is, on the options bar.

use super::{NOT_LISTED, placed, told};
use crate::app::water::STYLES;
use crate::app::water_of::{Halo, own_material};
use crate::app::{Action, App};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, tabs};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

const NAME: &str = "Water of";

/// The three of them, joined. The one that was pressed.
fn three(cx: &Cx<'_, '_>, id: &str, ids: [&str; 3], on: Option<Halo>, off: Option<&str>, width: Option<f32>) -> Option<Halo> {
    let words = Halo::ALL.map(|of| (of.name(), of.about()));
    let on = on.and_then(|on| Halo::ALL.iter().position(|of| *of == on)).unwrap_or(usize::MAX);
    let picked = tabs::named_choices(cx.ui, id, &ids, &words, &[off; 3], on, width);
    picked.filter(|n| *n != on).map(|n| Halo::ALL[n])
}

/// On the options bar: water about to be made.
pub(super) fn options(cx: &mut Cx<'_, '_>) {
    bar::said(cx.ui, NAME);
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

/// First in the pane. `whole` is whether a pick is for all of the level's
/// water.
pub(super) fn row(cx: &mut Cx<'_, '_>, whole: &mut bool) {
    let ui = cx.ui;
    let on = cx.app.water_picked_of();
    let mut to = None;
    if let Some(key) = cx.app.water.selected_key() {
        // Water that was there before has one more: as it was made.
        let style = cx.app.water.style_of(&key).to_owned();
        if let Some(n) = placed::style(cx, &style) {
            to = Halo::known(STYLES[n].0);
            if to.is_none() {
                let done = cx.app.desk_mut().water_set_style(STYLES[n].0);
                told(cx.app, done);
            }
        }
    } else {
        // A pick for all of it takes a material off its look too.
        let off = off(cx.app).filter(|_| !*whole);
        let tip = Tip::new(NAME, "Which Halo's water it is drawn as. Any of them goes in any level");
        let ids = ["water-whose-halo1", "water-whose-halo2", "water-whose-halo3"];
        land::property(ui, "water-whose", tip, None, |width| to = three(cx, "water-whose", ids, on, off, Some(width)));
    }
    let listed = cx.app.water.listed;
    let does = if listed { "Changes all of the level's water together, and what is made next" } else { NOT_LISTED };
    if land::tick(ui, "water-of-all", "Changes", "All water in this level", does, whole) && *whole {
        to = to.or(on);
    }
    let Some(of) = to else { return };
    if *whole {
        cx.actions.push(Action::WaterOf(of));
        return;
    }
    let done = cx.app.water_picked_is(of);
    told(cx.app, done);
}
