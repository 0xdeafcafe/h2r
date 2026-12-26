//! The tag library sidebar (docs/apps/studio/frame.md, "The tag library
//! sidebar"): a fixed region at the window's left edge, from the strip down
//! to the drawer, beside the document's pages and the tag tools
//! (`App::library_beside`). Any other page takes the whole width, and the
//! library opens over its left edge when it is asked (Cmd+L).
//!
//! ```text
//! +---------+------------------------------+      +-+--------------------+
//! | Tag Explorer  v p |  the page in front |      |T| page, with the     |
//! | home refresh filter open new           |      |a| sidebar open over  |
//! | [ search ]                             |      |g| its left edge      |
//! | All tags | lockout | Changed 2         |      |s|                    |
//! | tree ...          |                    |      | |                    |
//! +---------+------------------------------+      +-+--------------------+
//!    docked, 1200 pt of window and over          folded strip, 40 pt
//! ```
//!
//! Docked, it takes its width off the page (280 pt; a drag sets 220 to 420,
//! a double-click on the divider gives 280 back). Folded, it is a rail of
//! [`LibraryState::STRIP`] points with the Tags icon as its one tab, the
//! same rail as the World's tools (`theme::RAIL_W`). Under
//! [`LibraryState::NARROW`] points of window it starts folded and a click on
//! the strip opens it over the page, with a hairline and a scrim at its right
//! edge; a click on the page, Escape, or a tag opened folds it again. Over a
//! page it does not stand beside (Home, Games, Devices...) it opens the same
//! way and closes the same ways.
//!
//! The scope over the list: **All tags** is the library's tree and
//! **Changed** what a package or an edit changes of it
//! ([`library::draw`](super::super::library::draw)), the level between them
//! the open level's tags
//! ([`SidebarTagsUi`](super::super::sidebar_tags::SidebarTagsUi)). What
//! stands over every list is [`tag_explorer`](super::super::tag_explorer).
use super::*;
use super::super::kit::menu::{self, MenuRow};
use super::super::kit::pane::{PaneHit, Splitter, Title};
use super::super::kit::tabs;
use super::super::kit::tips::Bound;
use super::super::kit::tokens::{size, space};
use crate::app::frame::{LibraryMode, LibraryScope, LibraryState};

/// The window the sidebar's body draws in (`win:tag-library`).
const BODY: &str = "Tags###tag-library";
/// The strip's window.
const STRIP: &str = "##tag-library-strip";

/// Where the sidebar and the page go in `main` (what is above the drawer's
/// body): the sidebar's rectangle, and what the page keeps.
pub(super) struct Places {
    /// The strip or the docked body.
    pub sidebar: Rect,
    /// What is left of the width for the page.
    pub page: Rect,
    /// The body open over the page's left edge, if it is.
    pub overlay: Option<Rect>,
}

/// The sidebar's width in the window as the app has it: its docked width,
/// or the strip's.
pub(super) fn width(app: &App) -> f32 {
    match app.frame.library.mode() {
        LibraryMode::Docked(w) => w,
        LibraryMode::Strip | LibraryMode::Overlay(_) => LibraryState::STRIP,
    }
}

/// The sidebar's and the page's rectangles in `main`. A page the library
/// does not stand beside (`beside` false) keeps all of `main`: the library
/// opened over its left edge is the overlay, and `sidebar` is nothing.
pub(super) fn places(app: &App, main: Rect, beside: bool) -> Places {
    let over = |page: Rect| {
        match app.frame.library.mode() {
            LibraryMode::Overlay(w) => Some(Rect::new(page.pos[0], page.pos[1], w.min(page.size[0]), page.size[1])),
            _ => None,
        }
    };
    if !beside {
        return Places { sidebar: Rect::default(), page: main, overlay: over(main) };
    }
    let (sidebar, page) = main.split_x(width(app));
    Places { sidebar, page, overlay: over(page) }
}

/// The pane's title and its own menu. Hiding it folds it to its strip.
fn pane_title(ui: &Ui, app: &mut App, width: f32) {
    const MENU: &str = "##tag-library-menu";
    let title = Title {
        id: "tag-library",
        words: "Tag Explorer",
        focused: app.frame.library.inside,
        pinned: true,
        closes: false,
        moves: false,
        key: Bound::Own("Cmd+L"),
    };
    match title.show(ui, width) {
        Some(PaneHit::Pin) => app.frame.library.fold(),
        Some(PaneHit::Menu) => menu::open_below(ui, MENU, false),
        _ => {}
    }
    if let Some(_list) = menu::popup(ui, MENU) {
        let docked = matches!(app.frame.library.mode(), LibraryMode::Docked(_));
        let off = if app.frame.panel.locked {
            Some("The panels are locked: unlock them in View, Layout first")
        } else if !docked {
            Some("It is open over the page: a wider window docks it")
        } else {
            app.frame.library.width.is_none().then_some("It has its usual width")
        };
        if MenuRow::new("tag-library-width", "Usual width").does("Makes the pane 280 wide again").off(off).show(ui) {
            app.frame.library.width = None;
        }
        if MenuRow::new("tag-library-hide", "Hide").does("Slides the pane away to the window's edge").show(ui) {
            app.frame.library.fold();
        }
    }
}

impl Studio {
    /// The sidebar in `r`: its strip when it is that narrow, else its body.
    pub(super) fn sidebar(&mut self, ui: &Ui, app: &mut App, r: Rect, actions: &mut Vec<Action>) {
        if r.size[0] <= LibraryState::STRIP + 0.5 {
            self.sidebar_strip(ui, app, r);
        } else {
            self.sidebar_body(ui, app, r, actions);
        }
    }

    /// The folded strip: a rail with one tab, the Tags icon, lit while the
    /// library is open over the page. A click shows the sidebar.
    fn sidebar_strip(&mut self, ui: &Ui, app: &mut App, r: Rect) {
        if !app.frame.library.overlay {
            app.frame.library.inside = false;
        }
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, theme::RAIL_BG);
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        pinned(ui.window(STRIP), r, flags).build(|| {
            let _face = theme::panel_face(ui);
            let _popups = theme::popup_padding(ui);
            let left = ((r.size[0] - theme::RAIL_ICON) * 0.5).max(0.0).round();
            ui.set_cursor_pos([left, theme::RAIL_INSET]);
            let (glyph, colour) = theme::type_glyph::tags_home();
            let label = format!("{glyph}###tag-library-open");
            if theme::rail_tab(ui, &label, (glyph, colour), app.frame.library.overlay) {
                app.show_library(None);
            }
            ui.set_item_tooltip("Tag library (Cmd+L)");
        });
    }

    /// The body: the pane's title, then what stands over the scope's list
    /// and the list, or the art bible's; at the foot the way between the
    /// two, where there is an art bible.
    fn sidebar_body(&mut self, ui: &Ui, app: &mut App, r: Rect, actions: &mut Vec<Action>) {
        let _t = crate::perf::span("ui.library");
        // A pinned pane normally stays behind the other panes even on
        // focus. The narrow overlay must come above the page for clicks.
        // Every part spans the pane, so it has no inset of its own.
        let still = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let mut window = pinned(ui.window(BODY), r, still);
        if app.frame.library.overlay {
            window = window.flags((PANE | still) - WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS);
        }
        let window = window.focused(app.frame.library.focus);
        window.build(|| {
            app.frame.library.inside = ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS);
            let _face = theme::panel_face(ui);
            let _popups = theme::popup_padding(ui);
            use super::super::interact::{self, Panel};
            interact::panel(ui, Panel::Library);
            let io = ui.io();
            if interact::find_asked(Panel::Library)
                || app.frame.library.inside && (io.key_ctrl() || io.key_super()) && ui.is_key_pressed(Key::F)
            {
                app.frame.library.focus = true;
            }
            // Escape in a docked sidebar gives the keyboard back to the page.
            if app.frame.library.inside && ui.is_key_pressed(Key::Escape) && matches!(app.frame.library.mode(), LibraryMode::Docked(_)) {
                theme::leave_panel();
                app.frame.library.inside = false;
            }
            let _dense = theme::density(ui, theme::Density::Compact);
            let [x, y] = ui.window_pos();
            let [width, tall] = ui.window_size();
            ui.set_cursor_screen_pos([x, y]);
            pane_title(ui, app, width);
            let end = ui.cursor_screen_pos()[1];
            ui.set_cursor_screen_pos([x, end + space::ICON]);

            let bible = super::super::reference::ready(app);
            let foot = if bible { size::FOOT_TAB } else { 0.0 };
            let changed = self.library.read_marks(app, ui.is_mouse_down(MouseButton::Left));
            let room = y + tall - foot - ui.cursor_screen_pos()[1];
            let shown = self.library.art_bible(ui, app, bible, room);
            if !shown {
                match app.library_scope() {
                    LibraryScope::Scenario => self.map_tags_tool(ui, app, changed, foot),
                    scope => {
                        let only = scope == LibraryScope::Changed;
                        super::super::library::draw(ui, app, &mut self.library, only, changed, foot, actions);
                    }
                }
            }
            if bible {
                ui.set_cursor_screen_pos([x, y + tall - foot]);
                if let Some(n) = tabs::foot_tabs(ui, "tag-library-pane", &["Tag Explorer", "Art Bible"], usize::from(shown), width) {
                    self.library.show_bible(n == 1);
                }
            }
            // The window must end on an item, not on a cursor set past its
            // content (`ImGui::End()`'s check).
            theme::settle_cursor(ui);
        });
    }

    /// The overlay of a narrow window: the body over the page's left edge,
    /// a scrim over the rest of the page and a hairline at its right edge. A
    /// click on the page or Escape folds it.
    pub(super) fn sidebar_overlay(&mut self, ui: &Ui, app: &mut App, places: &Places, actions: &mut Vec<Action>) {
        let Some(over) = places.overlay else { return };
        let page = places.page;
        let edge = over.pos[0] + over.size[0];
        // The page past the overlay dims, so the overlay reads as the one
        // thing to act on.
        let [px, py] = page.pos;
        let [pw, ph] = page.size;
        if edge < px + pw {
            ui.get_foreground_draw_list().add_rect([edge, py], [px + pw, py + ph], theme::black(0.35)).filled(true).build();
        }
        self.sidebar_body(ui, app, over, actions);
        ui.get_foreground_draw_list().add_line([edge, py], [edge, py + ph], theme::RULE_STRONG).build();
        let [mx, my] = ui.io().mouse_pos();
        let outside = mx > edge && mx < px + pw && my >= py && my < py + ph;
        if outside && ui.is_mouse_clicked(MouseButton::Left) {
            app.frame.library.fold();
        }
        if ui.is_key_pressed(Key::Escape) && !ui.io().want_text_input() {
            app.frame.library.fold();
        }
    }

    /// The divider between a docked sidebar and the page: a drag sets the
    /// width (220 to 420), a double click gives 280 back.
    pub(super) fn sidebar_divider(&mut self, ui: &Ui, app: &mut App, sidebar: Rect, locked: bool) {
        if !matches!(app.frame.library.mode(), LibraryMode::Docked(_)) {
            return;
        }
        let gap = PANE_GAP;
        let r = Rect::new(sidebar.pos[0] + sidebar.size[0] + (gap - size::PANE_GAP) * 0.5, sidebar.pos[1], size::PANE_GAP, sidebar.size[1]);
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, [0.0; 4]);
        // As in the dock, the divider appears after the search takes focus.
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE | WindowFlags::NO_FOCUS_ON_APPEARING;
        let window = pinned(ui.window("##dock-divider-library"), r, flags);
        window.build(|| {
            let _popups = theme::popup_padding(ui);
            let _disabled = theme::off_if(ui, locked, "The panel is locked: unlock it to move this divider");
            let splitter = Splitter {
                id: "divider",
                upright: true,
                length: r.size[1],
                after: false,
                usual: &[LibraryState::WIDTH],
                ends: [LibraryState::MIN, LibraryState::MAX],
            };
            let mut width = app.frame.library.open_width();
            if splitter.show(ui, &mut width) {
                app.frame.library.set_width(width);
                app.frame.library.width = app.frame.library.width.filter(|w| *w != LibraryState::WIDTH);
            }
        });
    }
}
