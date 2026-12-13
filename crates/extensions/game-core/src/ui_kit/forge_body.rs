//! The Settings and Game Setup body pickers address the same local seat
//! the Forge session flies. The map kit is built after the lobby, so these
//! menus choose a preference. The running session checks its actual kit.

use std::sync::Arc;

use forge_doc::bodies::Body;
use settings::Store;

use crate::skulls::DEFAULT_PROFILE;
use crate::ui_kit::picker::Pick;
use crate::ui_kit::view::Opener;

pub const LABEL: &str = "Forge Body";
pub const HELP: &str =
    "Choose your body for Forge edit mode. Press D-pad Up to switch between editing and playing.";

const SETTINGS: &str = "settings.forge-body";
const GAME_SETUP: &str = "game-setup.forge-body";

/// Both entry points use the standard value picker. Identify them by
/// their opener, independently of the title or the highlighted row.
pub fn is_picker(pick: &Pick) -> bool {
    matches!(pick.opener.name, SETTINGS | GAME_SETUP)
}

pub(crate) fn lobby_pick(store: Arc<Store>, profile: String) -> Pick {
    pick(store, profile).over(Opener {
        name: GAME_SETUP,
        focus: 2,
        ..Opener::GAME_SETUP_FORGE
    })
}

pub(crate) fn lobby_help(store: &Store, profile: &str) -> String {
    let (body, _) = load(store, profile);
    format!(
        "{} selected. Choose your body for Forge edit mode.",
        body.name()
    )
}

/// A choice made before sign-in is the default for profiles that have
/// never picked a body. A named profile's own preference always wins.
pub fn load(store: &Store, profile: &str) -> (Body, Option<String>) {
    let saved =
        if profile != DEFAULT_PROFILE && store.profile_get(profile, forge::body::KEY).is_none() {
            DEFAULT_PROFILE
        } else {
            profile
        };
    forge::body::load(store, saved)
}

/// The preference belongs to the profile at open, even if the player
/// signs out while the picker is on the stack.
pub fn pick(store: Arc<Store>, profile: String) -> Pick {
    let (selected, problem) = load(&store, &profile);
    if let Some(problem) = problem {
        logging::warn!(target: "forge", "{problem}");
    }
    let details = Body::ALL
        .map(|body| {
            let line = match body {
                Body::Monitor => "fly as the Monitor",
                Body::Sentinel => "fly as a Sentinel on supported maps",
                Body::Prophet => "ride a gravity throne on supported maps",
            };
            if profile == DEFAULT_PROFILE {
                format!("Players without a saved choice will {line}.")
            } else {
                format!("{profile} will {line}.")
            }
        })
        .to_vec();
    Pick::new(
        LABEL,
        Body::ALL.map(|body| body.name().to_owned()).to_vec(),
        usize::from(selected.code()),
        HELP,
        Arc::new(move |i| {
            let Some(&body) = Body::ALL.get(i) else {
                return format!("Unknown Forge body {i}");
            };
            match forge::body::save(&store, &profile, body) {
                Ok(None) => format!("Forge body for {profile}: {}", body.name()),
                Ok(Some(why)) => format!("Forge body for this run only: {why}"),
                Err(why) => format!("Could not set Forge body: {why}"),
            }
        }),
    )
    .details(details)
    .over(Opener {
        name: SETTINGS,
        tag: r"ui\screens\game_shell\settings_screen\settings",
        pane: 1,
        rows: &["Player Profiles", "Game Variants", "Video", "Voice", LABEL],
        focus: 4,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Chosen, List, RowKind};
    use crate::ui_kit::input::Input;
    use crate::ui_kit::page::{Focus, ListEffect, ListPage, Page, described};
    use crate::ui_kit::picker;
    use crate::ui_kit::spec::Describe;

    #[test]
    fn moving_the_highlight_and_cancelling_leave_the_saved_body_alone() {
        let store = Arc::new(Store::defaults(crate::setting_defs::ALL));
        forge::body::save(&store, DEFAULT_PROFILE, Body::Sentinel).unwrap();
        let picker = Arc::new(picker::Picker::new(false));
        let page = ListPage::new(picker.class(), described(&picker));
        let settings = || pick(Arc::clone(&store), "Ada".into());
        let lobby = || lobby_pick(Arc::clone(&store), "Ada".into());
        assert!(!is_picker(&settings().over(Opener::GAME_SETUP_FORGE)));

        assert_eq!(picker::offer(settings()), Some(picker::NAME));
        assert_eq!(picker::inspect(is_picker), Some(true));
        let mut focus = Focus(picker.spec().focus);
        assert_eq!(focus.0, 1);
        assert_eq!(page.step(&mut focus, Input::Down), ListEffect::Focus(2));
        assert_eq!(picker::inspect(|p| p.current), Some(1));
        assert_eq!(page.step(&mut focus, Input::B), ListEffect::Close);
        assert!(store.profile_get("Ada", forge::body::KEY).is_none());
        assert!(lobby_help(&store, "Ada").contains(Body::Sentinel.name()));

        let pick = lobby();
        assert_eq!(
            pick.opener.rows[pick.opener.focus],
            crate::lobby_mode::FORGE_BODY_LABEL
        );
        assert_eq!(picker::offer_list(pick), Some(picker::NAME));
        assert_eq!(picker::inspect(is_picker), Some(true));
        let mut focus = Focus(picker.spec().focus);
        assert_eq!(focus.0, 1);
        assert_eq!(page.step(&mut focus, Input::Down), ListEffect::Focus(2));
        assert_eq!(page.step(&mut focus, Input::A), ListEffect::Action);
        assert!(lobby_help(&store, "Ada").contains(Body::Prophet.name()));
        assert_eq!(picker::offer(settings()), Some(picker::NAME));
        assert_eq!(picker.spec().focus, 2);
    }

    #[test]
    fn settings_and_the_lobby_pick_the_same_body_without_changing_other_profiles() {
        let reopen = |text: &str| {
            let (store, problems) =
                Store::load_text(crate::setting_defs::ALL, text, &|_| None, &[]);
            assert!(problems.is_empty(), "{problems:?}");
            Arc::new(store)
        };
        let store = reopen("");
        let model =
            crate::video_screen::model(Arc::clone(&store), crate::video_screen::Switches::ALL)
                .unwrap();
        let index = model
            .index_of(List::Settings, &RowKind::Setting(forge::body::KEY))
            .unwrap();
        let row = model.row(List::Settings, index).unwrap();
        assert_eq!(model.press(row), Chosen::Open(picker::NAME));
        let default = picker::current().unwrap();
        assert_eq!(default.values, Body::ALL.map(Body::name));
        assert_eq!(default.current, 0);
        assert_eq!(default.opener.rows[default.opener.focus], LABEL);
        (default.set)(1);
        assert_eq!(load(&store, "Ada"), (Body::Sentinel, None));
        assert_eq!(
            model.press_for_profile(row, "Ada"),
            Chosen::Open(picker::NAME)
        );
        let ada = picker::current().unwrap();
        assert_eq!(ada.current, 1);
        assert!(ada.line(1).contains("Ada"));
        assert!(store.profile_get("Ada", forge::body::KEY).is_none());
        (ada.set)(2);
        let lobby = lobby_pick(Arc::clone(&store), "Ada".into());
        assert_eq!(lobby.current, 2);
        assert_eq!(load(&store, "Ada"), (Body::Prophet, None));
        assert_eq!(load(&store, "Grace"), (Body::Sentinel, None));
        (lobby.set)(0);
        (default.set)(2);
        assert_eq!(load(&store, "Ada"), (Body::Monitor, None));
        assert_eq!(load(&store, "Grace"), (Body::Prophet, None));
        (lobby.set)(usize::MAX);
        let store = reopen(&store.text().unwrap());
        assert_eq!(load(&store, "Ada"), (Body::Monitor, None));
        assert_eq!(load(&store, "Grace"), (Body::Prophet, None));
    }
}
