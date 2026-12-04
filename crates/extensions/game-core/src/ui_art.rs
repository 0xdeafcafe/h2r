//! The art our screens add to retail bitmaps: which ids, in which order
//! (docs/extensions/game/adding-ui.md, "Art for a new screen").
//!
//! The UI package (`content/ui/package.toml`) lists each bitmap's PNGs as
//! one `bitmap-images` item, using each PNG's file stem as its id. The package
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
    /// The PNG file stems, in the order they are appended.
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
    ],
};

/// VR HUD and menu controls in the square, alpha-bearing 64 px HUD bitmap.
pub const VR_CONTROLS: Art = Art {
    bitmap: r"ui\hud\bitmaps\hud_sweeper",
    retail_images: Some(1),
    ids: &[
        "icon-a",
        "icon-a-pressed",
        "controller-right-a",
        "controller-right-a-pressed",
        "icon-b",
        "icon-b-pressed",
        "controller-right-b",
        "controller-right-b-pressed",
        "icon-x",
        "icon-x-pressed",
        "controller-left-x",
        "controller-left-x-pressed",
        "icon-y",
        "icon-y-pressed",
        "controller-left-y",
        "controller-left-y-pressed",
        "icon-right-trigger",
        "icon-right-trigger-pressed",
        "controller-right-trigger",
        "controller-right-trigger-pressed",
        "icon-left-trigger",
        "icon-left-trigger-pressed",
        "controller-left-trigger",
        "controller-left-trigger-pressed",
        "icon-right-grip",
        "icon-right-grip-pressed",
        "controller-right-grip",
        "controller-right-grip-pressed",
        "icon-left-grip",
        "icon-left-grip-pressed",
        "controller-left-grip",
        "controller-left-grip-pressed",
        "icon-left-stick-move",
        "icon-left-stick-move-pressed",
        "controller-left-stick-move",
        "controller-left-stick-move-pressed",
        "icon-left-stick-click",
        "icon-left-stick-click-pressed",
        "controller-left-stick-click",
        "controller-left-stick-click-pressed",
        "icon-right-stick-turn",
        "icon-right-stick-turn-pressed",
        "controller-right-stick-turn",
        "controller-right-stick-turn-pressed",
        "icon-right-stick-click",
        "icon-right-stick-click-pressed",
        "controller-right-stick-click",
        "controller-right-stick-click-pressed",
        "icon-menu",
        "icon-menu-pressed",
        "controller-left-menu",
        "controller-left-menu-pressed",
        "controller-left",
        "controller-right",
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
    ids: &["picture-party-games", "picture-firefight", "picture-siege"],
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
    fn the_ids_are_unique_within_a_bitmap() {
        for art in ALL {
            let mut ids = art.ids.to_vec();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), art.ids.len(), "{}", art.bitmap);
        }
    }
}
