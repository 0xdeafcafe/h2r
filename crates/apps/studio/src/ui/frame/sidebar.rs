//! The tag library sidebar (docs/apps/studio/frame.md, "The tag library
//! sidebar"): a fixed region at the window's left edge, from the strip down
//! to the drawer, beside the document's pages and the tag tools
//! (`App::library_beside`). Any other page takes the whole width, and the
//! library opens over its left edge when it is asked (Cmd+L).
//!
//! ```text
//! +---------+------------------------------+      +-+--------------------+
//! | Tags  « |  the page in front           |      |T| page, with the     |
//! | [This scenario|Everything]              |      |a| sidebar open over  |
//! | [ search ] [type] [origin]              |      |g| its left edge      |
//! | tree ...                                |      |s|                    |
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
//! The head holds the scope: **This scenario** lists the open level's tags
//! ([`SidebarTagsUi`](super::super::sidebar_tags::SidebarTagsUi)), **Everything**
//! the library's tree ([`library::draw`](super::super::library::draw)).
use super::*;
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

impl Studio {
    /// The sidebar in `r`: its strip when it is that narrow, else its body.
    pub(super) fn sidebar(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        if r.size[0] <= LibraryState::STRIP + 0.5 {
            self.sidebar_strip(ui, app, r);
        } else {
            self.sidebar_body(ui, app, gpu, r, actions);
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
            let _face = theme::panel_face(ui, false);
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

    /// The body: the head (the name, the scope, Fold), then the scope's list.
    fn sidebar_body(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let _t = crate::perf::span("ui.library");
        let level = app.session.is_open();
        // A pinned pane normally stays behind the other panes even on
        // focus. The narrow overlay must come above the page for clicks.
        let mut window = pinned(ui.window(BODY), r, WindowFlags::empty());
        if app.frame.library.overlay {
            window = window.flags(PANE - WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS);
        }
        let window = window.focused(app.frame.library.focus);
        window.build(|| {
            app.frame.library.inside = ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS);
            let _face = theme::panel_face(ui, app.frame.library.overlay);
            use super::super::interact::{self, Panel};
            interact::panel(ui, Panel::Library);
            let io = ui.io();
            if interact::find_asked(Panel::Library)
                || app.frame.library.inside && ((io.key_ctrl() || io.key_super()) && ui.is_key_pressed(Key::F)
                    || !io.want_text_input() && ui.is_key_pressed(Key::Tab))
            {
                app.frame.library.focus = true;
            }
            // Escape in a docked sidebar gives the keyboard back to the page.
            if app.frame.library.inside && ui.is_key_pressed(Key::Escape) && matches!(app.frame.library.mode(), LibraryMode::Docked(_)) {
                theme::leave_panel();
                app.frame.library.inside = false;
            }
            let _dense = theme::density(ui, theme::Density::Compact);
            use crate::ui::tags::grid;
            let top = grid::head_top(ui);
            grid::head_row(ui);
            ui.align_text_to_frame_padding();
            {
                let _bold = ui.push_font(self.fonts.bold);
                ui.text_colored(theme::TEXT, "Tags");
            }
            let fold = theme::control_h();
            ui.same_line_with_pos((ui.cursor_pos()[0] + ui.content_region_avail()[0] - fold).max(0.0));
            if theme::chevron_button(ui, "tag-library-fold", "Fold the tag library", theme::Chevron::Left) {
                app.frame.library.fold();
            }
            let x = ui.window_pos()[0];
            let y = top + grid::HEAD_H;
            theme::paint().add_line([x, y], [x + ui.window_size()[0], y], theme::LINE_STRONG).build();
            ui.set_cursor_screen_pos([x + grid::EDGE, y + grid::GAP]);
            let off = [(!level).then_some("Open a scenario first"), None];
            let on = usize::from(app.library_scope() == LibraryScope::Everything);
            if let Some(i) = controls::segmented_off(ui, &["This scenario", "Everything"], &off, "tag-library-scope", on) {
                app.set_library_scope(if i == 0 { LibraryScope::Scenario } else { LibraryScope::Everything });
            }
            match app.library_scope() {
                LibraryScope::Scenario => self.map_tags_tool(ui, app),
                LibraryScope::Everything => {
                    super::super::library::draw(ui, app, &mut self.library, "here", gpu, &mut self.map_list, actions);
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
    pub(super) fn sidebar_overlay(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, places: &Places, actions: &mut Vec<Action>) {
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
        self.sidebar_body(ui, app, gpu, over, actions);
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
        let r = Rect::new(sidebar.pos[0] + sidebar.size[0] + gap * 0.5 - DIVIDER_W * 0.5, sidebar.pos[1], DIVIDER_W, sidebar.size[1]);
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, [0.0; 4]);
        // As in the dock, the divider appears after the search takes focus.
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE | WindowFlags::NO_FOCUS_ON_APPEARING;
        let window = pinned(ui.window("##dock-divider-library"), r, flags);
        window.build(|| {
            let _popups = theme::popup_padding(ui);
            let _disabled = theme::off_if(ui, locked, "The panel is locked: unlock it to move this divider");
            ui.invisible_button("##divider", r.size);
            let hot = ui.is_item_hovered() || ui.is_item_active();
            if hot && !locked {
                ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
            }
            if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
                app.frame.library.width = None;
            } else if ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                app.frame.library.set_width(ui.io().mouse_pos()[0] - sidebar.pos[0]);
            }
            if !locked {
                ui.set_item_tooltip("Drag to resize, double-click for 280");
            }
            if hot {
                let x = r.pos[0] + r.size[0] * 0.5;
                ui.get_window_draw_list().add_line([x, r.pos[1]], [x, r.pos[1] + r.size[1]], theme::DIM).thickness(2.0).build();
            }
        });
    }
}
