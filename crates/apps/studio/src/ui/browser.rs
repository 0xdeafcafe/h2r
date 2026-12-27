//! The browser build's `ui`: the kit, the shell and its screens, and what
//! they use of the rest, all from the native build's own files
//! (docs/apps/studio-web/viewport-desk.md, "The shell"). [`Studio`] is the
//! window's state here: what a screen asks of it that is not a field below
//! does not build in the browser.

use dear_imgui_rs::{PopupQueryFlags, Ui};

use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::{self, Command, Context};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::viewport::edit_picture::EditPicture;
use crate::viewport::modal::{Axis, Kind};
use crate::viewport::{Gpu, ViewportView};

pub mod kit;
pub mod map_list;
pub(crate) mod screens;
pub(crate) mod shell;

/// What the kit and the viewport use of the native controls.
pub mod controls {
    pub mod anchored;
    pub mod overlay;
    pub mod popup_anchor;

    pub use anchored::{Anchor, Host, anchored_window};
    pub(crate) use overlay::card_keep_out;
    pub use overlay::{OverlayText, check_overlay, fit_text, overlay_texts, record_overlay, record_overlay_block};
    pub use popup_anchor::{
        begin_popup_below, context_menu, enter_pressed, next_popup_at, next_popup_size, next_popup_under_right, open_popup_below, open_popup_from,
    };
}

/// A part of the window.
pub(crate) mod frame {
    pub(crate) mod rect;
    pub(crate) use rect::{PANE, Rect, pinned};
}

pub(crate) mod interact {
    use dear_imgui_rs::Ui;

    mod keys;
    pub(crate) use keys::{key_of, pressed};

    /// The pinch since it was last taken: a page gets none of its own.
    pub(crate) fn pinch_take() -> f32 {
        0.0
    }

    /// Put `text` on the clipboard: Dear ImGui's own, which other pages
    /// cannot read (`web::gated`, "Clipboard").
    pub(crate) fn set_system_text(ui: &Ui, text: &str) {
        if let Ok(text) = std::ffi::CString::new(text.replace('\0', " ")) {
            // SAFETY: the owned C string outlives the synchronous clipboard call.
            ui.with_bound_context(|| unsafe { dear_imgui_rs::sys::igSetClipboardText(text.as_ptr()) });
        }
    }
}

/// The window's state that outlives a level.
pub(crate) struct Studio {
    pub(crate) viewport: ViewportView,
    /// The level's picture. The native build's is the game's.
    pub(crate) picture: EditPicture,
    map_list: map_list::MapListUi,
    shell: shell::Shell,
    /// What the shell leaves for its status bar.
    chrome: shell::chrome::Chrome,
}

impl Studio {
    pub(crate) fn new() -> Self {
        Self {
            viewport: ViewportView::new(),
            picture: EditPicture::default(),
            map_list: Default::default(),
            shell: shell::Shell::new(),
            chrome: Default::default(),
        }
    }

    /// One frame of the page in front, over `r`. The commands it asked for
    /// run after it.
    pub(crate) fn frame(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: frame::Rect) {
        kit::icon::upload(gpu, &mut self.map_list);
        kit::begin_frame(ui);
        let mut actions = Vec::new();
        self.keys(ui, app, &mut actions);
        let page = app.front_page();
        self.page_frame(ui, app, gpu, page, r, &mut actions);
        kit::end_frame(ui);
        for action in actions {
            app.dispatch(action);
        }
    }

    /// The panes round the page in front for the page's own Window menu
    /// (`web/shell.rs`): the key of each, its name and whether it shows.
    pub(crate) fn panes(&self, app: &App) -> Vec<(&'static str, &'static str, bool)> {
        app.frame.panes.seen.iter().map(|p| (p.id, p.words, p.rect.is_some())).collect()
    }

    /// Show the pane `id`, or close it while it shows.
    pub(crate) fn pick_pane(&mut self, id: &'static str) {
        self.shell.pick(id);
    }

    /// The level's keys, from the one table (`app::shortcuts`), as the
    /// native window's `Studio::shortcuts` runs them. Undo and Redo are the
    /// page's (`web/shell.rs`), which has the tags' too.
    fn keys(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        // A tool's key held for long only lent the tool.
        if let Some(key) = app.world_tool_pressed().and_then(WorldTool::key).and_then(interact::key_of)
            && !ui.is_key_down(key)
        {
            app.release_world_tool(ui.time());
        }
        let popup = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
        if self.viewport.modal_active() || popup {
            return;
        }
        let typing = ui.io().want_text_input();
        let world = app.front_page() == Page::World;
        for chord in interact::pressed(ui) {
            let go = shortcuts::resolve(Context::Global, chord).and_then(shell::Go::of);
            if let Some(go) = go {
                self.shell.go(go);
                continue;
            }
            if typing {
                continue;
            }
            // A pane gives the keyboard back before the level's own Escape.
            if chord.key == "Escape" && !(world && self.viewport.hovered()) && self.shell.step_out() {
                continue;
            }
            // The right button is held: W, A, S, D, Q and E fly the camera.
            if self.viewport.looking() && shortcuts::flies(chord) {
                continue;
            }
            let Some(command) = shortcuts::resolve(Context::Viewport, chord) else { continue };
            match command {
                Command::CheatSheet if world => app.show_page(Page::Link(LinkPage::Shortcuts)),
                Command::CheatSheet => app.close_tool_page(LinkPage::Shortcuts),
                _ if !world => {}
                Command::Take(tool) => app.press_world_tool(tool, ui.time()),
                Command::Along(axis) => {
                    let kind = match app.world_tool() {
                        WorldTool::Move => Kind::Grab,
                        WorldTool::Rotate => Kind::Rotate,
                        WorldTool::Scale => Kind::Scale,
                        _ => continue,
                    };
                    if app.session.selected_transform().is_some() {
                        self.viewport.begin_modal(ui, app, kind, Some(Axis::ALL[usize::from(axis)]));
                    }
                }
                Command::DuplicateGrab if app.session.selected().is_some() => {
                    app.dispatch(Action::Duplicate);
                    self.viewport.begin_modal(ui, app, Kind::Grab, None);
                    if let Some(run) = self.viewport.modal.as_mut() {
                        run.duplicated = true;
                    }
                }
                Command::StepOut => {
                    if app.world_tool() == WorldTool::Volume {
                        let _ = app.take_world_tool(WorldTool::Select);
                    } else {
                        actions.push(Action::Select(None));
                    }
                }
                Command::LocalAxes => self.viewport.local = !self.viewport.local,
                Command::Frame => actions.push(Action::FocusSelected),
                Command::FrameAll => actions.push(Action::FrameAll),
                Command::Duplicate if app.session.selected().is_some() => actions.push(Action::Duplicate),
                Command::Delete => actions.push(Action::Delete),
                _ => {}
            }
        }
    }
}
