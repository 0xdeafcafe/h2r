//! The tools' pages (docs/apps/studio/frame.md, "Tool pages"): Make, the
//! image editor, the model editor, History, Clouds and the keyboard
//! shortcuts, each a page of the strip drawn over the whole width under
//! the strip, never a window over the frame. Each page is the page layout:
//! the header naming the tool (`controls::page_header`), then the tool's
//! own controls and body, scrolling under it. Which tool is open, and its
//! state, are the app's (`app::shell::tool_pages`).
//!
//! ```text
//! ┌ strip ─ World │ Tags │ History × ───────────────────────────────┐
//! │ ◆ History  tool                                                  │
//! │ ──────────────────────────────────────────────────────────────── │
//! │ the tool's controls and body                                     │
//! └──────────────────────────────────────────────────────────────────┘
//! ```

use dear_imgui_rs::{Ui, WindowFlags};

use super::controls::{self, PageHead};
use super::frame::{Rect, pinned};
use super::{Studio, asset_maker, clouds_editor, history, image_gen, interact, light_dialog, model_edit, new_asset};
use crate::app::shell::LinkPage;
use crate::app::{Action, App};
use crate::viewport::Gpu;

impl Studio {
    /// Tool page `page` over `r`, the region a link page's own page takes.
    pub(super) fn tool_page(
        &mut self,
        ui: &Ui,
        app: &mut App,
        page: LinkPage,
        gpu: &mut Gpu<'_>,
        r: Rect,
        actions: &mut Vec<Action>,
    ) {
        let _t = crate::perf::span("ui.tool_page");
        let title = format!("{}###page-body-{}", page.title(), page.key());
        let window = pinned(ui.window(&title), r, WindowFlags::empty());
        window.build(|| {
            let path = match page {
                LinkPage::ModelEditor => model_edit::title(app).unwrap_or_default(),
                LinkPage::ImageEditor => app.image_panel.slot.as_ref().map(|(bitmap, image)| format!("{bitmap} · image {image}")).unwrap_or_default(),
                _ => String::new(),
            };
            controls::page_header(ui, &PageHead {
                glyph: crate::theme::type_glyph::address(&page.address("")),
                title: page.title(),
                kind: "tool",
                path: &path,
                write: None,
                actions: &[],
            });
            ui.separator();
            ui.child_window(format!("##tool-page-{}", page.key())).size([0.0, 0.0]).build(ui, || match page {
                LinkPage::Make => asset_maker::page(ui, app, self.dialogs),
                LinkPage::ImageEditor => image_gen::page(ui, app, self.dialogs, actions, &mut self.image_editor, gpu),
                LinkPage::ModelEditor => {
                    model_edit::page(ui, app, &mut self.modeling.model_edit, gpu, &mut self.map_list, actions)
                }
                LinkPage::History => history::page(ui, app, &mut self.history, actions),
                LinkPage::Clouds => clouds_editor::page(ui, app, &mut self.tags.clouds, gpu),
                LinkPage::Shortcuts => interact::sheet_page(ui, app),
                LinkPage::NewPicture => new_asset::page(ui, app, &mut self.new_asset_ui, gpu),
                LinkPage::GenerateLightmaps => light_dialog::page(ui, app),
                _ => {}
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::app::shell::{Body, LinkPage, Page, TOOL_PAGES};
    use crate::headless::{Headless, ONE_CONTEXT};

    /// Each tool opens as one tab of the strip, by its `shell.dialog` id
    /// and by `shell.open {page}`; a second open brings the same tab
    /// forward, and the page draws its own body under the strip.
    #[test]
    fn tool_pages_open_as_one_tab_each_and_focus_it_again() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        let mut app = App::new();
        for page in TOOL_PAGES {
            let id = page.key();
            // The dialog's id opens the page.
            app.dialog_set(id, true, &serde_json::Value::Null, false).ok().unwrap();
            h.frame(&mut app, 1.0 / 60.0).unwrap();
            h.frame(&mut app, 1.0 / 60.0).unwrap();
            assert_eq!(app.front_page(), Page::Link(page), "{id}");
            assert!(app.dialog_open(id), "{id}");
            assert_eq!(app.frame.body_drawn, Some(Body::Page(page).id()), "{id}");
            assert!(h.scene.find(&format!("##document-tabs>###page-{id}")).is_ok(), "{id} is in the strip");

            // Another page in front, then a second open: the same tab.
            app.open_page("tags").unwrap();
            h.frame(&mut app, 1.0 / 60.0).unwrap();
            assert_ne!(app.front_page(), Page::Link(page), "{id}");
            app.open_page(id).unwrap();
            h.frame(&mut app, 1.0 / 60.0).unwrap();
            assert_eq!(app.front_page(), Page::Link(page), "{id}");
            let tabs = app.strip_pages().into_iter().filter(|p| *p == Page::Link(page)).count();
            assert_eq!(tabs, 1, "{id}: one tab");

            // Closing it closes the tool.
            app.dialog_set(id, false, &serde_json::Value::Null, false).ok().unwrap();
            h.frame(&mut app, 1.0 / 60.0).unwrap();
            assert!(!app.dialog_open(id), "{id}");
            assert!(!app.strip_pages().contains(&Page::Link(page)), "{id}");
        }
    }

    /// The switch each tool's own buttons set (its menu row, the
    /// inspector's History, the Environment tool's Clouds, the image
    /// editor's Make) opens its tab; closing the tab from the strip turns
    /// the switch off, `shell.open` turns it on, and `shell.dialog` closes
    /// both.
    #[test]
    fn tool_pages_keep_their_switch_and_tab_in_step() {
        use crate::app::Action;
        let openers: [(LinkPage, fn(&mut App), fn(&App) -> bool); 6] = [
            (LinkPage::Make, |a| a.maker.ui.open = true, |a| a.maker.ui.open),
            (LinkPage::ImageEditor, |a| a.image_panel.open = true, |a| a.image_panel.open),
            (LinkPage::History, |a| a.dispatch(Action::HistoryWindow(true)), |a| a.history.shown),
            (LinkPage::Clouds, crate::app::clouds::open_editor, |a| a.pairing.environment.clouds_editor),
            (LinkPage::NewPicture, |a| a.new_asset.form.open = true, |a| a.new_asset.form.open),
            (LinkPage::GenerateLightmaps, |a| a.light_bake.dialog.open = true, |a| a.light_bake.dialog.open),
        ];
        for (page, open, on) in openers {
            let mut app = App::new();
            open(&mut app);
            app.sync_tool_pages();
            assert_eq!(app.front_page(), Page::Link(page), "{page:?}");
            // A second open brings the same tab forward.
            app.open_page("tags").unwrap();
            open(&mut app);
            app.sync_tool_pages();
            app.open_page(page.key()).unwrap();
            app.sync_tool_pages();
            assert_eq!(app.front_page(), Page::Link(page), "{page:?}");
            assert_eq!(app.strip_pages().into_iter().filter(|p| *p == Page::Link(page)).count(), 1, "{page:?}");
            app.close_link_page(page);
            app.sync_tool_pages();
            assert!(!on(&app), "{page:?}: closing the tab closes the tool");
            app.open_page(page.key()).unwrap();
            app.sync_tool_pages();
            assert!(on(&app), "{page:?}: shell.open turns the tool on");
            app.close_tool_page(page);
            assert!(!on(&app) && !app.link_page_open(page), "{page:?}");
        }
    }

    /// Help > Keyboard shortcuts and Cmd+/ open the shortcuts page and
    /// close it again when it is in front.
    #[test]
    fn tool_pages_shortcuts_toggle_from_the_menu() {
        let mut app = App::new();
        crate::ui::interact::toggle_sheet(&mut app);
        assert_eq!(app.front_page(), Page::Link(LinkPage::Shortcuts));
        crate::ui::interact::toggle_sheet(&mut app);
        assert!(!app.link_page_open(LinkPage::Shortcuts));
    }
}
