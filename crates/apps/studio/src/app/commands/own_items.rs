//! The window's menu items that change what ick itself keeps and nothing of
//! a window's: how the layout stands, when the game starts, what is drawn,
//! and the windows that ask something. The window and an ick with none run
//! them the same way, so an agent and a test can press them in either.

use super::menu_bar::WindowItem::{self, *};
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App, Doc};
use crate::play::pair::GameStart;

impl App {
    /// Whether `item` is one of these, and why it is off when it is.
    pub(crate) fn own_item_off(&self, item: WindowItem) -> Option<Option<&'static str>> {
        Some(match item {
            About | NewMap | NewAsset | NewMade | SlideGround | PauseEditing | GameWhenNeeded | GameInBackground | GameOnPlay
            | GameNever | Review | FoldPanes | LockLayout | ColourTheme(_) => None,
            #[cfg(feature = "native")]
            AskSpark => None,
            PlaySetup => self.session.map_name().is_none().then_some("Open a level first"),
            Blockout | ExportMap => (!self.session.is_open()).then_some("Open a level first"),
            ExportXbox => self.xbox_export_off(),
            CloseScenario => (!self.tabs().iter().any(|t| t.doc == Doc::Map)).then_some("Open a level first"),
            LightLens | GameText => (!self.surface().is_map()).then_some("Switch to World"),
            ResetLayout => self.frame.panel.locked.then_some("The layout is locked: unlock it first"),
            GameWarmsUp => (self.pairing.game_start() != GameStart::Auto).then_some("Only when the game starts when needed"),
            _ => return None,
        })
    }

    /// Whether the switch `item` is on; none for one the window keeps.
    pub(crate) fn own_item_on(&self, item: WindowItem) -> Option<bool> {
        self.own_item_off(item)?;
        Some(match item {
            SlideGround => self.tool_options.slide,
            Blockout => self.blockout.on,
            PauseEditing => self.pairing.pause_while_editing,
            GameWhenNeeded => self.pairing.game_start() == GameStart::Auto,
            GameWarmsUp => self.pairing.game_warms,
            GameInBackground => self.pairing.game_start() == GameStart::Background,
            GameOnPlay => self.pairing.game_start() == GameStart::Play,
            GameNever => self.pairing.game_start() == GameStart::Never,
            GameText => self.game_text() != crate::app::game_says::Show::Off,
            Review => self.shows_reviews(),
            FoldPanes => self.frame.panes.folded,
            LockLayout => self.frame.panel.locked,
            ColourTheme(theme) => crate::theme::shown_choice() == theme,
            _ => false,
        })
    }

    /// History is in front with nothing but its reviews.
    fn shows_reviews(&self) -> bool {
        self.front_page() == Page::Link(LinkPage::History) && self.past.page.filter.reviews_only
    }

    /// Runs `item`. Whether it was one of these.
    pub(crate) fn run_own_item(&mut self, item: WindowItem) -> bool {
        if self.own_item_off(item).is_none() {
            return false;
        }
        match item {
            // ick's own About window (`ui::about`), on every host.
            About => {
                let _ = self.dialog_set("about", true, &serde_json::Value::Null, true);
            }
            PlaySetup => {
                let _ = self.dialog_set("play-setup", true, &serde_json::Value::Null, true);
            }
            #[cfg(feature = "native")]
            AskSpark => self.spark.call(),
            NewMap => {
                self.dialogs.new_map.get_or_insert_default();
            }
            NewAsset => self.dialogs.new_map.get_or_insert_default().route = 2,
            NewMade => self.ask_new_asset(),
            ExportMap => self.ask_game_export(),
            ExportXbox => self.ask_xbox_export(),
            // The level closes here, not from the strip: World is pinned
            // (docs/apps/studio/frame.md, "Pages and focus"). Its edits are
            // asked about first.
            CloseScenario => self.dispatch(Action::CloseDoc(Doc::Map)),
            LightLens => self.dispatch(Action::OpenSky),
            GameText => self.toggle_game_text(),
            SlideGround => self.tool_options.slide = !self.tool_options.slide,
            Blockout => {
                self.blockout_toggle(!self.blockout.on);
            }
            PauseEditing => self.pairing.pause_while_editing = !self.pairing.pause_while_editing,
            GameWhenNeeded => self.pairing.set_game_start(GameStart::Auto),
            GameWarmsUp => self.pairing.game_warms = !self.pairing.game_warms,
            GameInBackground => self.pairing.set_game_start(GameStart::Background),
            GameOnPlay => self.pairing.set_game_start(GameStart::Play),
            GameNever => self.pairing.set_game_start(GameStart::Never),
            Review if self.shows_reviews() => self.past.page.filter = Default::default(),
            Review => self.open_review_history(),
            FoldPanes => self.frame.panes.folded = !self.frame.panes.folded,
            LockLayout => self.frame.panel.locked = !self.frame.panel.locked,
            ResetLayout => self.reset_layout(),
            ColourTheme(theme) => {
                if let Err(why) = crate::theme::choose(theme) {
                    self.error(format!("The theme was not kept: {why}"));
                }
            }
            _ => return false,
        }
        true
    }
}
