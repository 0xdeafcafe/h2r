//! Native screen callbacks. Boot supplies the selected entries and reads
//! their instructions. The screen code owns the calls, returns and targets.

mod browser;
use guest_callback::site as callback_abi;
pub mod destructors;
mod dialogs;
#[cfg(test)]
use callback_tests as harness;
mod main_menu;
mod message_views;
mod messages;
mod panes;
mod pause;
mod preferences;
mod progress;
mod saved_games;
mod widgets;

use guest_callback::site::Family;

macro_rules! screens {
    ($module:ident, $feature:literal, $name:literal) => {
        Family {
            feature: $feature,
            name: $name,
            sites: &$module::SITES,
            callees: &$module::CALLEES,
            references: &$module::REFERENCES,
        }
    };
}

pub static FAMILIES: &[Family] = &[
    screens!(pause, "host:pause_screen_methods", "Pause screen method"),
    screens!(dialogs, "host:screen_dialog_methods", "Screen dialog"),
    screens!(panes, "host:list_panes", "Player list pane"),
    screens!(browser, "host:screen_browser", "Squad and playlist browser"),
    screens!(main_menu, "host:main_menu", "Main menu and settings"),
    screens!(messages, "host:message_screens", "Message screen"),
    screens!(
        message_views,
        "host:message_views",
        "Message display and recording"
    ),
    screens!(preferences, "host:screen_preferences", "Player preferences"),
    screens!(progress, "host:screen_progress", "Loading and progress"),
    screens!(saved_games, "host:saved_game_screens", "Saved game screen"),
    screens!(widgets, "host:screen_widgets", "Screen widget"),
];
