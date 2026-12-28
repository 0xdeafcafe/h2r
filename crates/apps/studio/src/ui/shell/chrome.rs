//! The rows over every screen, top to bottom: the title row, the menus and
//! the toolbar (`toolbar`). The page under them is `docks`, and the foot of
//! the window `foot`.

use dear_imgui_rs::Ui;

use super::{Status, row, toolbar};
use crate::app::shortcuts::Command as K;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::bar::{self, Top};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch;
use crate::ui::{Studio, about, interact};
use crate::update::Restart;

/// The rows and the open documents' tabs together: what floats over the
/// page starts this far down.
#[inline(always)]
pub(in crate::ui) fn height() -> f32 {
    size::TITLE + size::MENU_BAR + size::toolbar() + size::PANE_GAP + super::doc_tabs::HEIGHT
}

/// What the rows keep between frames.
#[derive(Default)]
pub(crate) struct Chrome {
    /// The system's window lights stand in the title row.
    lights: bool,
    /// The part of the title row that moves the window.
    free: Option<[[f32; 2]; 2]>,
    /// The find box was pressed: the command pane opens after the frame.
    find: bool,
    pub(super) toolbar: toolbar::State,
    pub(super) review: super::review::Review,
    pub(super) changes: super::changes::Folds,
    /// The status line of the screen in front, and the cell of it pressed.
    pub(super) said: Status,
    pub(super) pressed: Option<&'static str>,
}

/// `names`' front tab as the title says it, its star after it.
fn title(front: Option<&str>) -> String {
    let product = crate::brand::PRODUCT;
    match front {
        Some(name) => match name.strip_prefix("* ") {
            Some(name) => format!("{name}* - {product}"),
            None => format!("{name} - {product}"),
        },
        None => product.to_owned(),
    }
}

impl Studio {
    /// Draw the rows and return the space left for the page.
    pub(in crate::ui) fn chrome(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) -> Area {
        app.frame.hovered = None;
        let vp = ui.main_viewport();
        let all = Area::new(vp.work_pos(), vp.work_size());
        let mut dock = Dock::new(ui, all);
        let title = dock.cut(Edge::Top, Len::Is(size::TITLE));
        let menus = dock.cut(Edge::Top, Len::Is(size::MENU_BAR));
        let tools = dock.cut(Edge::Top, Len::Is(size::toolbar()));
        if self.title_row(ui, app, title) {
            app.dispatch(Action::RestartStudio);
        }
        let ask = self.want_menu.take();
        row(ui, "##menu-row", menus, || {
            bar::top(ui, Top::Menu, menus.width());
            self.menu_row(ui, app, ask, actions);
        });
        self.toolbar(ui, app, tools, actions);
        dock.rest()
    }

    /// The find box was pressed since this was last asked.
    pub(in crate::ui) fn open_find(&mut self) {
        if std::mem::take(&mut self.chrome.find) {
            self.palette.open();
        }
    }

    /// Whether ick is to start again: a new one is there, and it was pressed.
    fn title_row(&mut self, ui: &Ui, app: &App, area: Area) -> bool {
        self.chrome.free = None;
        let mut restart = false;
        row(ui, "##title-row", area, || {
            bar::top(ui, Top::Title, area.width());
            let mut dock = Dock::new(ui, area);
            dock.cut(Edge::Right, Len::Is(space::icon()));
            let find = dock.gap(space::WORD).cut(
                Edge::Right,
                Len::Part { share: 0.4, least: 0.0, most: size::WINDOW_SEARCH },
            );
            // Over every page, for as long as it waits.
            if let Some(waits) = app.update.bar_items().into_iter().find(|i| i.kind == Restart::Studio) {
                let button = Button::new("title-update", waits.label, &waits.tip).tone(Tone::Primary);
                let slot = dock.gap(space::WORD).cut(Edge::Right, Len::Is(button.natural(ui)));
                restart = slot.stick(Stick::Right, [slot.width(), size::BUTTON]).draw(ui, |_| button.show(ui)).unwrap_or(false);
            }
            let free = dock.rest();
            let (a, b) = free.corners();
            self.chrome.free = Some([a, b]);

            // Leave the system's title-bar lights room at the left.
            let left = if self.chrome.lights { size::WINDOW_LIGHTS } else { space::WORD };
            let mut name = Dock::new(ui, free.pad(Pad { left, ..Pad::default() }));
            if let Some(mark) = about::title_mark() {
                let slot = name.gap(space::WORD).cut(Edge::Left, Len::Is(size::BUTTON));
                let side = size::BUTTON.min(slot.width()).min(slot.height());
                let picture = slot.stick(Stick::Left, [side; 2]);
                icon::mark(ui, mark, picture.corners().0, side);
            }
            let name = name.rest();
            let ([x, y], _) = name.corners();
            let front = app.front_tab_name();
            let home = || (app.home_front() && !super::empty::shows(app, app.front_page())).then_some("Home");
            touch::text(ui, &theme::paint(), x, y, name.height(), name.width(), t::DIM, &title(front.as_deref().or_else(home)));

            find.stick(Stick::Right, [find.width(), size::SEARCH]).draw(ui, |area| self.title_find(ui, area.width()));
        });
        restart
    }

    fn title_find(&mut self, ui: &Ui, width: f32) {
        let tip = Tip::new("Search or run anything", "Goes to a tag, a level or a setting, and runs any command").key(Bound::Shell(K::CommandBar));
        let on = bar::find(ui, "bar-studio", "Search or run anything", &tip, width, self.palette.is_open(ui));
        self.chrome.find |= on.clicked;
        if let Some(_menu) = menu::context(ui, "bar-studio", &on) {
            // One line of it: a search has no more.
            let words = interact::system_text(ui).and_then(|text| text.lines().next().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned));
            let why = words.is_none().then_some("Copy a name first");
            if MenuRow::new("paste-search", "Paste and search").does("Searches for what was copied").icon(Icon::Paste).off(why).show(ui) {
                self.palette.open_on(words.unwrap_or_default());
            }
        }
        let takes = |c: &Carried| matches!(c.what, Cargo::Tag { .. }).then(|| Ok("List what uses it".to_owned()));
        if let Some(Carried { what: Cargo::Tag { path, class }, .. }) = drag::land(ui, on.min, on.max, takes)
            && let Some(class) = ::tags::defs::parse_fourcc(&format!("{class:4}"))
        {
            self.palette.open_users(::tags::repo::TagKey::new(class, path.replace('/', "\\")));
        }
    }

    /// The window's lights stand in the title row, which keeps clear of
    /// them: not in full screen, nor where the system draws a title bar.
    pub fn title_lights(&mut self, on: bool) {
        self.chrome.lights = on;
    }

    /// Whether a press at `at` moves the window: it is on the title row
    /// where nothing else takes it, with no menu or dialog up.
    pub fn title_takes(&self, at: [f32; 2]) -> bool {
        !self.popup_was_open && self.chrome.free.is_some_and(|[a, b]| (0..2).all(|i| at[i] >= a[i] && at[i] < b[i]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    #[test]
    fn the_title_puts_the_star_after_the_name() {
        assert_eq!(title(Some("* coagulation")), "coagulation* - ick");
        assert_eq!(title(Some("warthog.vehicle")), "warthog.vehicle - ick");
        assert_eq!(title(None), "ick");
    }

    /// The rows stand on one another with nothing between, the page starts
    /// under them, and no row's part leaves the window however narrow.
    #[test]
    fn the_rows_fill_the_top_and_stay_in_the_window() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        for width in [640.0, 940.0, 1440.0, 1600.0] {
            let Ok(mut h) = Headless::new([width, 700.0], 1.0) else { return };
            let mut app = App::new();
            for _ in 0..3 {
                h.frame(&mut app, 1.0 / 60.0).unwrap();
            }
            let (find, _) = h.scene.find("##title-row>###bar-studio").unwrap();
            assert_eq!(find[2], width - space::icon());
            assert_eq!(find[2] - find[0], (width * 0.4).round().min(300.0));
            if width == 1440.0 {
                assert_eq!(find, [1136.0, 3.0, 1436.0, 25.0]);
            }
            for name in ["##title-row", "##menu-row", "##studio-bar", "##document-tabs"] {
                let items: Vec<_> = h.scene.items.iter().filter(|i| i.window == name).collect();
                assert!(!items.is_empty(), "{name} at {width}");
                for i in items {
                    assert!(i.rect[0] >= 0.0 && i.rect[2] <= width, "{} in {name} at {width}: {:?}", i.label, i.rect);
                }
            }
        }
    }

    #[test]
    fn the_title_row_moves_the_window_but_not_at_its_find_box() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1200.0, 700.0], 1.0) else { return };
        let mut app = App::new();
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        assert!(h.studio.title_takes([400.0, 14.0]));
        assert!(!h.studio.title_takes([1100.0, 14.0]), "the find box");
        assert!(!h.studio.title_takes([400.0, 40.0]), "the menus");
    }
}
