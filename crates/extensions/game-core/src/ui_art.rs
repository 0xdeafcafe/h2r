//! The art our screens add to retail bitmaps: which ids, in which order
//! (docs/extensions/game/adding-ui.md, "Art for a new screen").
//!
//! The UI package (`content/ui/package.toml`) lists each bitmap's PNGs as
//! one `bitmap-images` item, `inputs = ["art/<id>.png", ...]`. The package
//! build appends them in that order, so an id's image index is the bitmap's
//! retail image count plus its position. The lists here are the same
//! order: the game reads an index from them, and
//! `workspace::bitmap_images::tests::the_ui_package_lists_the_art_the_game_reads`
//! fails when the two differ.

/// One bitmap that gets appended images.
pub struct Art {
    /// The retail bitmap's tag path, or its bare name when the package
    /// names it so (the item's `tag`).
    pub bitmap: &'static str,
    /// Its image count before ours, when the game needs an index from it.
    pub retail_images: Option<i16>,
    /// The ids of the PNGs (`art/<id>.png`), in the order they are appended.
    pub ids: &'static [&'static str],
}

impl Art {
    /// The image index of `id`, if it is one of this bitmap's and the
    /// retail count is known.
    pub fn image(&self, id: &str) -> Option<i16> {
        let retail = self.retail_images?;
        let position = self.ids.iter().position(|i| *i == id)?;
        Some(retail + position as i16)
    }
}

/// The Xbox Live menu's pane pictures.
pub const XBOX_LIVE: Art = Art {
    bitmap: r"ui\screens\game_shell\xbox_live\xbox_live_main_menu\xbox_live",
    retail_images: Some(XBOX_LIVE_RETAIL_IMAGES),
    ids: &XBOX_LIVE_IDS,
};
/// Retail's `xbox_live` bitmap holds images 0 to 7 (3 and 5 are blank, 4
/// by 4).
pub const XBOX_LIVE_RETAIL_IMAGES: i16 = 8;
pub const XBOX_LIVE_IDS: [&str; 7] = [
    "live-clankermatch",
    "live-coop",
    "live-forge",
    "live-firefight",
    "live-browser",
    "live-mods",
    "live-custom-games",
];

/// The menu icons (40 by 40, shaped like retail image 0).
pub const MP_GAMES2: Art = Art {
    bitmap: "mp_games2",
    // `ui_kit::dialog::icon::COUNT`.
    retail_images: Some(11),
    ids: &[
        "icon-firefight",
        "icon-clankers",
        "icon-clankermatch",
        "icon-halo1",
        "icon-filters",
        "icon-quick-options",
        "icon-video",
        "icon-voice",
        "icon-siege",
        "icon-forge",
        "icon-party-games",
        "icon-incursion",
    ],
};

/// VR HUD and menu prompts. Image 0 is the neutral right controller.
pub const VR_CONTROLS: Art = Art {
    bitmap: r"ui\vr_controls",
    retail_images: Some(1),
    ids: &[
        "vr-controls/controller-left",
        "vr-controls/button-a",
        "vr-controls/button-a-pressed",
        "vr-controls/controller-right-button-a",
        "vr-controls/controller-right-button-a-pressed",
        "vr-controls/button-b",
        "vr-controls/button-b-pressed",
        "vr-controls/controller-right-button-b",
        "vr-controls/controller-right-button-b-pressed",
        "vr-controls/button-x",
        "vr-controls/button-x-pressed",
        "vr-controls/controller-left-button-x",
        "vr-controls/controller-left-button-x-pressed",
        "vr-controls/button-y",
        "vr-controls/button-y-pressed",
        "vr-controls/controller-left-button-y",
        "vr-controls/controller-left-button-y-pressed",
        "vr-controls/left-trigger",
        "vr-controls/left-trigger-pressed",
        "vr-controls/controller-left-trigger",
        "vr-controls/controller-left-trigger-pressed",
        "vr-controls/right-trigger",
        "vr-controls/right-trigger-pressed",
        "vr-controls/controller-right-trigger",
        "vr-controls/controller-right-trigger-pressed",
        "vr-controls/left-grip",
        "vr-controls/left-grip-pressed",
        "vr-controls/controller-left-grip",
        "vr-controls/controller-left-grip-pressed",
        "vr-controls/right-grip",
        "vr-controls/right-grip-pressed",
        "vr-controls/controller-right-grip",
        "vr-controls/controller-right-grip-pressed",
        "vr-controls/left-stick-move",
        "vr-controls/left-stick-move-pressed",
        "vr-controls/controller-left-stick-move",
        "vr-controls/controller-left-stick-move-pressed",
        "vr-controls/left-stick-click",
        "vr-controls/left-stick-click-pressed",
        "vr-controls/controller-left-stick-click",
        "vr-controls/controller-left-stick-click-pressed",
        "vr-controls/right-stick-turn",
        "vr-controls/right-stick-turn-pressed",
        "vr-controls/controller-right-stick-turn",
        "vr-controls/controller-right-stick-turn-pressed",
        "vr-controls/right-stick-click",
        "vr-controls/right-stick-click-pressed",
        "vr-controls/controller-right-stick-click",
        "vr-controls/controller-right-stick-click-pressed",
        "vr-controls/menu",
        "vr-controls/menu-pressed",
        "vr-controls/controller-left-menu",
        "vr-controls/controller-left-menu-pressed",
    ],
};

/// The skull pictures' bases (shaped like retail image 3). The game reads
/// no index from them yet.
pub const DIFFICULTY_OPTIONS: Art = Art {
    bitmap: "difficulty_options",
    retail_images: None,
    ids: &["skull-base-silver", "skull-base-gold"],
};

/// The Settings list's pane pictures (256 by 512, shaped like retail image
/// 1, Game Variants' own): what the Video and Voice rows show in the pane
/// on the right, and what the Video page shows beside its list
/// (`crate::video_screen`).
pub const SETTINGS: Art = Art {
    bitmap: r"ui\screens\game_shell\settings_screen\settings",
    // Player Profiles' picture, Game Variants', and a blank one (4 by 4).
    retail_images: Some(SETTINGS_RETAIL_IMAGES),
    ids: &["picture-video", "picture-voice"],
};

/// Retail's `settings` bitmap holds images 0 to 2: the two panes' pictures
/// and a blank third. An index one short shows the blank one, so the pane
/// is empty (`ui_kit::preview::retail_tests` reads the count from the disc).
pub const SETTINGS_RETAIL_IMAGES: i16 = 3;

/// The large pictures on both Select Game screens (256 by 128).
pub const MP_GAMES: Art = Art {
    bitmap: r"ui\screens\game_shell\mp_game_select\mp_games",
    retail_images: Some(9),
    ids: &[
        "picture-party-games",
        "picture-firefight",
        "picture-siege",
        "picture-party-games-2",
        "picture-firefight-2",
        "picture-siege-2",
        "picture-incursion",
    ],
};

/// Every bitmap, in the order `content/ui/package.toml` lists its item.
pub const ALL: [&Art; 6] = [
    &XBOX_LIVE,
    &MP_GAMES2,
    &VR_CONTROLS,
    &DIFFICULTY_OPTIONS,
    &SETTINGS,
    &MP_GAMES,
];

/// The `xbox_live` image of `id`, in a constant: an id that is not in
/// [`XBOX_LIVE_IDS`] is an error where the constant is evaluated.
pub const fn xbox_live_image(id: &str) -> i16 {
    let mut i = 0;
    while i < XBOX_LIVE_IDS.len() {
        if same(XBOX_LIVE_IDS[i], id) {
            return XBOX_LIVE_RETAIL_IMAGES + i as i16;
        }
        i += 1;
    }
    panic!("not an id of XBOX_LIVE_IDS");
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_the_retail_count_plus_its_position() {
        assert_eq!(xbox_live_image("live-clankermatch"), 8);
        assert_eq!(xbox_live_image("live-firefight"), 11);
        assert_eq!(xbox_live_image("live-mods"), 13);
        assert_eq!(xbox_live_image("live-custom-games"), 14);
        assert_eq!(XBOX_LIVE.image("live-forge"), Some(10));
        assert_eq!(MP_GAMES2.image("icon-firefight"), Some(11));
        assert_eq!(MP_GAMES2.image("icon-party-games"), Some(21));
        assert_eq!(DIFFICULTY_OPTIONS.image("skull-base-gold"), None);
        assert_eq!(XBOX_LIVE.image("nope"), None);
        // Past the blank retail image 2.
        assert_eq!(SETTINGS.image("picture-video"), Some(3));
        assert_eq!(SETTINGS.image("picture-voice"), Some(4));
        assert_eq!(SETTINGS.image("icon-video"), None, "the pane shows a picture, not an icon");
    }

    #[test]
    fn select_game_keeps_existing_picture_and_icon_indices() {
        for (index, id) in [
            (9, "picture-party-games"),
            (10, "picture-firefight"),
            (11, "picture-siege"),
        ] {
            assert_eq!(MP_GAMES.image(id), Some(index), "{id}");
        }
        for (index, id) in [
            (11, "icon-firefight"),
            (12, "icon-clankers"),
            (13, "icon-clankermatch"),
            (14, "icon-halo1"),
            (15, "icon-filters"),
            (16, "icon-quick-options"),
            (17, "icon-video"),
            (18, "icon-voice"),
            (19, "icon-siege"),
            (20, "icon-forge"),
            (21, "icon-party-games"),
        ] {
            assert_eq!(MP_GAMES2.image(id), Some(index), "{id}");
        }
    }

    #[test]
    fn the_ids_are_unique_within_a_bitmap() {
        for art in ALL {
            let mut ids = art.ids.to_vec();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), art.ids.len(), "{}", art.bitmap);
        }
    }
}
