//! The browser build's `ui`: the kit, the shell and its screens, and what
//! they use of the rest, all from the native build's own files
//! (docs/apps/studio-web/viewport-desk.md, "The shell"). [`Studio`] is the
//! window's state here: what a screen asks of it that is not a field below
//! does not build in the browser.

use dear_imgui_rs::Ui;

use crate::app::shell::Page;
use crate::app::{Action, App};
use crate::viewport::edit_picture::EditPicture;
use crate::viewport::{Gpu, ViewportView};

pub mod kit;
pub mod map_list;
pub(crate) mod screens;
pub(crate) mod shell;

/// What the kit and the viewport use of the native controls.
pub mod controls {
    pub mod overlay;
    pub mod popup_anchor;

    pub(crate) use overlay::card_keep_out;
    pub use overlay::{OverlayText, check_overlay, fit_text, overlay_texts, record_overlay, record_overlay_block};
    pub use popup_anchor::{
        begin_popup_below, context_menu, enter_pressed, next_popup_at, next_popup_size, next_popup_under_right, open_popup_below, open_popup_from,
    };
}

/// A part of the window.
pub(crate) mod frame {
    pub(crate) mod rect;
    pub(crate) use rect::{Rect, pinned};
}

pub(crate) mod interact {
    use dear_imgui_rs::Ui;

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
}

impl Studio {
    pub(crate) fn new() -> Self {
        Self { viewport: ViewportView::new(), picture: EditPicture::default(), map_list: Default::default(), shell: shell::Shell::new() }
    }

    /// One frame of the page in front, over `r`. The commands it asked for
    /// run after it.
    pub(crate) fn frame(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: frame::Rect) {
        kit::icon::upload(gpu, &mut self.map_list);
        kit::begin_frame(ui);
        let mut actions = Vec::new();
        let page = app.front_page();
        if !self.screen(ui, app, gpu, page, r, &mut actions) {
            // Every page the browser opens has a screen: go back to one.
            app.show_page(Page::World);
        }
        kit::end_frame(ui);
        for action in actions {
            app.dispatch(action);
        }
    }
}
