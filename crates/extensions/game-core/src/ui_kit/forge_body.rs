//! The Settings and Game Setup body pickers address the same local seat
//! the Forge session flies. The map kit is built after the lobby, so these
//! menus choose a preference. The running session checks its actual kit.

use std::sync::Arc;

use forge_doc::bodies::Body;
use settings::Store;

use crate::skulls::DEFAULT_PROFILE;
use crate::ui_kit::picker::Pick;

pub const LABEL: &str = "Forge Body";
pub const HELP: &str =
    "Choose the body you fly in Forge. Press D-pad Up to switch between editing and playing.";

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
    let owner = if profile == DEFAULT_PROFILE {
        "Default Forge body".to_owned()
    } else {
        format!("For {profile}")
    };
    let details = Body::ALL
        .map(|body| {
            let line = match body {
                Body::Monitor => "Fly the Monitor in edit mode.",
                Body::Sentinel => "Fly a Sentinel on maps that support it.",
                Body::Prophet => "Play as a Prophet on maps that support it.",
            };
            format!("{owner}\n{line}")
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
    .over(crate::ui_kit::view::Opener {
        name: "settings.forge-body",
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
    use crate::ui_kit::picker;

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
        // B can dismiss it without committing anything.
        assert!(store.profile_get("Ada", forge::body::KEY).is_none());
        (ada.set)(2);
        let lobby = pick(Arc::clone(&store), "Ada".into());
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
