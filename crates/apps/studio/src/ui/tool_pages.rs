//! Single-document tools in the shell. Lightmaps owns its heading and viewport.
use super::{kit, light_dialog};
use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::ui::kit::icon::Icon;
use crate::ui::shell::{Cx, Pane, Place, Screen};

pub(super) struct Tools(pub(super) LinkPage);

impl Screen for Tools {
    fn id(&self) -> &'static str {
        self.0.key()
    }

    fn shows(&self, _: &App, page: Page) -> bool {
        page == Page::Link(self.0)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if self.0 != LinkPage::GenerateLightmaps {
            return Vec::new();
        }
        let mut panes = vec![
            Pane::new("lightmap-levels", "Levels", Icon::Level, Place::Left),
            Pane::new("lightmap-rooms", "Rooms", Icon::Light, Place::Left),
            Pane::new("lightmap-settings", "Bake", Icon::Sun, Place::Right),
        ];
        if !app.light_bake.queue.items.is_empty() {
            panes.push(Pane::new("lightmap-queue", "Queue", Icon::Clock, Place::Foot));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        light_dialog::pane(id, cx);
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let _t = crate::perf::span("ui.tool_page");
        let ui = cx.ui;
        kit::pane::window::inset(ui, self.id(), cx.room, || {
            if self.0 == LinkPage::Kit {
                kit::page::draw(ui, &cx.studio.fonts);
            } else {
                light_dialog::page(cx);
            }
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
        let Ok(mut h) = Headless::new([1280.0, 800.0], 1.0) else { return };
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
            app.open_page("home").unwrap();
            h.frame(&mut app, 1.0 / 60.0).unwrap();
            assert!(app.home_front(), "{id}");
            assert!(app.link_page_open(page), "{id} stays open behind Home");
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

    /// A tool's menu command opens its tab. Closing the tab turns its
    /// switch off, `shell.open` turns it on, and `shell.dialog` closes both.
    #[test]
    fn tool_pages_keep_their_switch_and_tab_in_step() {
        let openers: [(LinkPage, fn(&mut App), fn(&App) -> bool); 3] = [
            (LinkPage::Make, |a| a.maker.ui.open = true, |a| a.maker.ui.open),
            (LinkPage::NewPicture, |a| a.new_asset.form.open = true, |a| a.new_asset.form.open),
            (LinkPage::GenerateLightmaps, |a| a.light_bake.dialog.open = true, |a| a.light_bake.dialog.open),
        ];
        for (page, open, on) in openers {
            let mut app = App::new();
            open(&mut app);
            app.sync_tool_pages();
            assert_eq!(app.front_page(), Page::Link(page), "{page:?}");
            // A second open brings the same tab forward.
            app.open_page("home").unwrap();
            assert!(app.home_front());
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
