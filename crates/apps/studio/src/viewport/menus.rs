//! What the World's keys and middle button ask the viewport to open at the
//! cursor: the add menu (Shift+A), the pie menu (Q or a middle click that
//! does not drag) and the lists of the toolbar's More menu
//! (`ui::viewport_menus` draws them, `ui::toolbar::keyed` names them).

use super::placing::Hit;
use super::tools::Pointer;
use super::ViewportView;
use super::stage::Stage;

/// A menu to open at the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Add,
    Pie,
    /// A More list, by its tool id (`ui::toolbar::tool_id`).
    Tool(&'static str),
}

/// The pointer's side of the menus.
#[derive(Default)]
pub struct Menus {
    /// Opens at the next frame's draw.
    pub ask: Option<Ask>,
    /// Where the cursor was when the menu was asked for.
    pub at: [f32; 2],
    /// Where the cursor met the level then: the add menu places here.
    pub hit: Option<Hit>,
    /// The add menu's search text.
    pub query: String,
    /// The add menu's search box takes the keyboard on its first frame.
    pub focus: bool,
    /// The tool whose list is open.
    pub tool: Option<&'static str>,
    /// The pointer the last frame over the picture, for a menu asked by a key.
    pub pointer: Option<Pointer>,
    /// Where the middle button went down: released near it, it is a click.
    pub middle: Option<[f32; 2]>,
}

/// The most the cursor may travel between a middle press and release for
/// the release to be a click and not a pan.
const CLICK_SLOP: f32 = 4.0;

impl Menus {
    /// A middle release at `at`: whether it ends a click that did not drag.
    pub fn middle_click(&mut self, at: [f32; 2]) -> bool {
        self.middle.take().is_some_and(|from| (at[0] - from[0]).hypot(at[1] - from[1]) < CLICK_SLOP)
    }
}

impl Menus {
    /// Open `ask` in the place of the menu now open, keeping where it was
    /// asked and what the cursor met then.
    pub fn reopen(&mut self, ask: Ask) {
        self.ask = Some(ask);
        if ask == Ask::Add {
            self.query.clear();
            self.focus = true;
        }
    }
}

impl ViewportView {
    /// Ask for `ask` to open at the cursor `at`, noting where the cursor
    /// meets the level now (snapped to the grid when it is on) for the
    /// menu's placements.
    pub(crate) fn ask_menu(&mut self, stage: &dyn Stage, ask: Ask, at: [f32; 2]) {
        self.menus.hit = self.menus.pointer.and_then(|p| self.level_hit(stage, &p));
        self.menus.at = at;
        self.menus.reopen(ask);
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_middle_release_near_the_press_is_a_click_and_a_far_one_a_pan() {
        let mut m = Menus::default();
        m.middle = Some([100.0, 100.0]);
        assert!(m.middle_click([102.0, 101.0]));
        // Taken: a second release is not a click.
        assert!(!m.middle_click([102.0, 101.0]));
        m.middle = Some([100.0, 100.0]);
        assert!(!m.middle_click([140.0, 100.0]));
        assert!(m.middle.is_none());
    }
}
