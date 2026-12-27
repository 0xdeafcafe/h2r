//! Studio's tools as pages of the strip (docs/apps/studio/frame.md, "Tool
//! pages"): Make, the image editor, the model editor, History, Clouds, the
//! keyboard shortcuts, New picture, Generate lightmaps and the component
//! kit each open as one
//! tab of the document strip, a [`LinkPage`], never as a window over the
//! frame. A second open brings the same tab forward.
//!
//! Most tools keep the switch they always had (`maker.ui.open`,
//! `image_panel.open`, `history.shown`, `environment.clouds_editor`,
//! `new_asset.form.open`, `light_bake.dialog.open`), set by
//! the buttons and calls that open them. [`App::sync_tool_pages`] keeps
//! each switch and its tab in step, both ways, from what changed since the
//! last frame: the switch turned on opens the tab (or brings it forward),
//! the tab opened (`shell.open {page}`, the strip) turns the switch on,
//! and closing either closes the other. A tool's state lives in the app,
//! so it is as it was left when its tab comes back, and closing the tab
//! loses nothing.

use super::LinkPage;
use crate::app::App;

/// The tools that are pages.
pub const TOOL_PAGES: [LinkPage; 10] = [
    LinkPage::Make,
    LinkPage::ImageEditor,
    LinkPage::ModelEditor,
    LinkPage::History,
    LinkPage::Clouds,
    LinkPage::Shortcuts,
    LinkPage::NewPicture,
    LinkPage::GenerateLightmaps,
    LinkPage::Training,
    LinkPage::Kit,
];

/// Each switched tool's switch and tab as the last sync saw them.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    last: Vec<(LinkPage, bool, bool)>,
}

impl Seen {
    fn get(&self, page: LinkPage) -> (bool, bool) {
        self.last.iter().find(|(p, ..)| *p == page).map_or((false, false), |(_, on, tab)| (*on, *tab))
    }

    fn set(&mut self, page: LinkPage, on: bool, tab: bool) {
        match self.last.iter_mut().find(|(p, ..)| *p == page) {
            Some(seen) => *seen = (page, on, tab),
            None => self.last.push((page, on, tab)),
        }
    }
}

impl LinkPage {
    /// Whether this page is a tool's ([`TOOL_PAGES`]).
    pub fn is_tool(self) -> bool {
        TOOL_PAGES.contains(&self)
    }

    /// Whether the tag library stands beside this page: the tools that
    /// open and edit tags. Every other link page (Home, Games, Devices,
    /// Imports, the Engine pages, Pose, Extract, VR, the films, the
    /// packages, History, Shortcuts, New picture, Lightmaps) takes the
    /// whole width, and the library opens over its left edge when it is
    /// asked (`App::show_library`).
    pub fn library_beside(self) -> bool {
        matches!(
            self,
            LinkPage::Make
                | LinkPage::ImageEditor
                | LinkPage::ModelEditor
                | LinkPage::Clouds
                | LinkPage::Textures
                | LinkPage::Strings
                | LinkPage::Fonts
        )
    }
}

impl App {
    /// Tool `page`'s own switch, for a tool that has one. The model editor
    /// follows edit mode (`ui::model_edit`); the shortcuts and the component
    /// kit have none.
    fn tool_switch(&self, page: LinkPage) -> Option<bool> {
        Some(match page {
            LinkPage::Make => self.maker.ui.open,
            LinkPage::ImageEditor => self.image_panel.open,
            LinkPage::History => self.history.shown,
            LinkPage::Clouds => self.pairing.environment.clouds_editor,
            LinkPage::NewPicture => self.new_asset.form.open,
            LinkPage::GenerateLightmaps => self.light_bake.dialog.open,
            _ => return None,
        })
    }

    fn set_tool_switch(&mut self, page: LinkPage, on: bool) {
        match page {
            LinkPage::Make => self.maker.ui.open = on,
            LinkPage::ImageEditor => self.image_panel.open = on,
            LinkPage::History => self.history.shown = on,
            LinkPage::Clouds => self.pairing.environment.clouds_editor = on,
            LinkPage::NewPicture => self.new_asset.form.open = on,
            LinkPage::GenerateLightmaps => self.light_bake.dialog.open = on,
            _ => {}
        }
    }

    /// Whether link page `page` is in the strip (or in front, before
    /// [`Self::sync_pages`] has kept it).
    pub fn link_page_open(&self, page: LinkPage) -> bool {
        self.tabs.links.iter().any(|(p, _)| *p == page) || self.front_page() == super::Page::Link(page)
    }

    /// Open tool `page`'s tab, or bring it forward, and turn its switch on.
    pub fn open_tool_page(&mut self, page: LinkPage) {
        self.set_tool_switch(page, true);
        self.open_link_page(page);
        self.sync_tool_pages();
    }

    /// Close tool `page`'s tab and turn its switch off.
    pub fn close_tool_page(&mut self, page: LinkPage) {
        self.set_tool_switch(page, false);
        self.close_link_page(page);
        self.sync_tool_pages();
    }

    /// Keep each tool's switch and its tab in step, from what changed
    /// since the last call: run before each frame reads its page.
    pub fn sync_tool_pages(&mut self) {
        for page in TOOL_PAGES {
            let Some(mut on) = self.tool_switch(page) else {
                continue;
            };
            let mut tab = self.link_page_open(page);
            let (was_on, was_tab) = self.tabs.tools.get(page);
            if on && !was_on {
                // Turned on by its button or a call: its tab comes forward.
                self.open_link_page(page);
                tab = true;
            } else if tab && !was_tab && !on {
                // Its tab opened (`shell.open`, a link): the tool is on.
                self.set_tool_switch(page, true);
                on = true;
            } else if !tab && was_tab && on {
                // Its tab closed: the tool is off.
                self.set_tool_switch(page, false);
                on = false;
            } else if !on && was_on && tab {
                // The tool turned itself off: its tab goes.
                self.close_link_page(page);
                tab = false;
            }
            self.tabs.tools.set(page, on, tab);
        }
    }
}
