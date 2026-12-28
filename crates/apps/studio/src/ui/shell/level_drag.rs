//! A level carried from a list of them (docs/apps/studio/design/games.md,
//! "Levels"): let go on the strip of open documents or on the World it
//! opens there, as Return on it does. Resting on the World's tab brings the
//! World in front first.

use std::cell::RefCell;

use dear_imgui_rs::{TextureId, Ui};

use crate::app::{Action, App};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::touch::Touch;

/// What a level is an entry of, for [`Cargo::Entry`].
const LEVEL: &str = "level";
const DOES: &str = "Opens it in the World";
/// Anything else that was open before, from Home: the tabs take it, the
/// World does not.
#[cfg(feature = "native")]
const WORK: &str = "work";

/// How a level opens: the app does it, and in the browser the page reads
/// its map.
#[cfg(feature = "native")]
pub(in crate::ui) type Open = Action;
#[cfg(not(feature = "native"))]
pub(in crate::ui) type Open = crate::web::start::Ask;

thread_local! {
    /// How the one that is carried opens, or why it does not.
    static OPENS: RefCell<Option<Result<Open, String>>> = const { RefCell::new(None) };
}

/// The level just drawn as `on` can be carried. `opens` says how it opens,
/// or why it can't.
pub(in crate::ui) fn carry(ui: &Ui, on: &Touch, name: &str, picture: Option<TextureId>, opens: impl FnOnce() -> Result<Open, String>) {
    drag::carry(ui, on, || {
        OPENS.set(Some(opens()));
        Carried { what: Cargo::Entry { of: LEVEL.to_owned(), key: String::new() }, name: name.to_owned(), icon: Icon::Level, picture, count: 1 }
    });
}

/// What Home had open that is no level can be carried, to the tabs only.
#[cfg(feature = "native")]
pub(in crate::ui) fn carry_work(ui: &Ui, on: &Touch, name: &str, icon: Icon, picture: Option<TextureId>, opens: Open) {
    drag::carry(ui, on, || {
        OPENS.set(Some(Ok(opens)));
        Carried { what: Cargo::Entry { of: WORK.to_owned(), key: String::new() }, name: name.to_owned(), icon, picture, count: 1 }
    });
}

/// A level is carried.
fn carrying() -> bool {
    drag::carries(LEVEL)
}

/// `a`..`b` of the window being drawn takes a level: how the one that was
/// let go on it opens.
pub(in crate::ui) fn land(ui: &Ui, a: [f32; 2], b: [f32; 2]) -> Option<Open> {
    if !carrying() {
        return None;
    }
    drop_on(ui, a, b, DOES)
}

/// The same for the strip of open documents, which takes any of Home's
/// rows.
pub(in crate::ui) fn land_tab(ui: &Ui, a: [f32; 2], b: [f32; 2]) -> Option<Open> {
    #[cfg(feature = "native")]
    if drag::carries(WORK) {
        return drop_on(ui, a, b, "Opens it in a tab");
    }
    land(ui, a, b)
}

fn drop_on(ui: &Ui, a: [f32; 2], b: [f32; 2], does: &str) -> Option<Open> {
    let said = OPENS.with(|o| o.borrow().as_ref().map(|o| o.as_ref().map(|_| does.to_owned()).map_err(Clone::clone)));
    drag::land(ui, a, b, |_| said)?;
    OPENS.take()?.ok()
}

/// Open what was let go.
pub(in crate::ui) fn open(app: &mut App, actions: &mut Vec<Action>, open: Open) {
    #[cfg(feature = "native")]
    {
        let _ = app;
        actions.push(open);
    }
    #[cfg(not(feature = "native"))]
    {
        let _ = actions;
        if app.start.reading.is_none() {
            app.start.ask(open);
        }
    }
}
