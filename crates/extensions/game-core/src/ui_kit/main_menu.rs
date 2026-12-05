//! The main menu's retail list constructor, item text and press, and
//! THEATER, the one row of ours, after System Link and above Settings
//! (docs/extensions/forge/forge-firefight-ui.md "The main menu"). Forge and Firefight
//! are modes of the lobby Split Screen, System Link and Xbox Live open,
//! not rows here (docs/formats/firefight/firefight.md "The lobby").

use std::sync::atomic::{AtomicBool, Ordering};

pub const LIST_NAME: u32 = 0x0045_8b38;
pub const VTABLE: u32 = 0x0045_8a70;
pub const ROW_TEXT: u32 = 0x0023_07c8;
pub const ROW_CHOSEN: u32 = 0x0023_0827;
pub const LAST_ROW: u32 = 0x0051_0a14;
pub const LABEL: &str = crate::ui_kit::screen_ids::THEATER_MENU_LABEL;
pub const LABEL_ID: u32 = crate::ui_kit::ids::family("theater menu").id(0);

/// Retail's rows: 0 Campaign, 1 Xbox Live, 2 Split Screen, 3 System
/// Link, 4 Settings.
pub const VANILLA_ROWS: u32 = 5;
const SYSTEM_LINK_ROW: i16 = 3;
/// Theater's row: immediately after System Link.
pub const ROW: i16 = SYSTEM_LINK_ROW + 1;
/// The most rows the menu has: what the retail pane's item widgets
/// and the one added widget hold, so it never scrolls.
#[cfg(test)]
pub const MAX_ROWS: u32 = 6;

/// The menu's room (docs/extensions/forge/forge-firefight-ui.md "The main menu",
/// **V**): the first row's text is [`TEXT_HEIGHT`] units high from
/// [`FIRST_TOP`], and the safe area ends at [`SAFE_BOTTOM`].
pub const FIRST_TOP: i16 = -37;
pub const TEXT_HEIGHT: i16 = 28;
pub const SAFE_BOTTOM: i16 = -211;
/// The least pitch kept (`custom_games::MIN_PITCH`).
pub const MIN_PITCH: i16 = crate::custom_games::MIN_PITCH;

/// The pitch that holds `rows` rows between the first row's top and
/// the safe area's bottom; 29 for six. The list hook moves the rows
/// to it only when the skin lays them out farther apart
/// (`custom_games::repitch`).
pub fn pitch(rows: u32) -> i16 {
    let room = FIRST_TOP - SAFE_BOTTOM - TEXT_HEIGHT;
    if rows <= 1 {
        return room;
    }
    (room / (rows as i16 - 1)).max(MIN_PITCH)
}

/// Which rows of ours the menu has: Theater, or none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub theater: bool,
}

impl Rows {
    /// How many rows of ours.
    pub fn len(self) -> i16 {
        i16::from(self.theater)
    }

    pub fn any(self) -> bool {
        self.theater
    }

    pub fn is_empty(self) -> bool {
        !self.theater
    }

    /// Whether menu row `row` is Theater.
    pub fn is_theater(self, row: i16) -> bool {
        self.theater && row == ROW
    }

    /// The list's row count with ours added, for the retail list's
    /// constructor (`count` rows of the list named `name`).
    pub fn count(self, name: u32, count: u32) -> u32 {
        if name == LIST_NAME && count == VANILLA_ROWS {
            count + self.len() as u32
        } else {
            count
        }
    }

    /// Rows after ours still use their retail text and press handlers:
    /// the retail row a displayed row shows (Settings, under Theater).
    pub fn shifted_retail_row(self, row: i16) -> Option<i16> {
        let n = self.len();
        (n > 0 && (ROW + n..=VANILLA_ROWS as i16 + n - 1).contains(&row)).then(|| row - n)
    }
}

static THEATER: AtomicBool = AtomicBool::new(false);

/// Records the rows the hooks installed.
pub fn set_rows(rows: Rows) {
    THEATER.store(rows.theater, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::view::Opener;

    const THEATER_ON: Rows = Rows { theater: true };

    #[test]
    fn the_main_menu_has_six_rows_with_theater() {
        assert_eq!(THEATER_ON.count(LIST_NAME, VANILLA_ROWS), MAX_ROWS);
        assert_eq!(
            THEATER_ON.count(LIST_NAME, VANILLA_ROWS + 1),
            VANILLA_ROWS + 1,
            "a list already grown is left"
        );
        assert_eq!(
            THEATER_ON.count(crate::custom_games::LIST_NAME, VANILLA_ROWS),
            VANILLA_ROWS,
            "another list"
        );
        let rows = Opener::MAIN_MENU.rows;
        assert_eq!(rows.len() as u32, MAX_ROWS);
        assert_eq!(
            rows,
            [
                "Campaign",
                "Xbox Live",
                "Split Screen",
                "System Link",
                LABEL,
                "Settings"
            ]
        );
        assert_eq!(rows[ROW as usize], LABEL);
        assert!(THEATER_ON.is_theater(ROW));
        assert!(!THEATER_ON.is_theater(ROW - 1) && !THEATER_ON.is_theater(ROW + 1));
        // Campaign, Xbox Live, Split Screen and System Link keep their
        // rows; Settings, under Theater, is retail's row 4.
        let retail: Vec<_> = (0..6).map(|r| THEATER_ON.shifted_retail_row(r)).collect();
        assert_eq!(retail, [None, None, None, None, None, Some(4)]);
    }

    #[test]
    fn five_rows_without_theater() {
        let off = Rows::default();
        assert!(!off.any());
        assert_eq!(off.count(LIST_NAME, VANILLA_ROWS), VANILLA_ROWS);
        assert!(!off.is_theater(ROW));
        assert!((0..6).all(|r| off.shifted_retail_row(r).is_none()));
    }

    #[test]
    fn pitch_keeps_six_rows_above_the_footer() {
        for rows in [2, 5, MAX_ROWS] {
            let p = pitch(rows);
            let last_bottom = FIRST_TOP - (rows as i16 - 1) * p - TEXT_HEIGHT;
            assert!(last_bottom >= SAFE_BOTTOM, "{rows} rows end at {last_bottom}");
            assert!(p >= MIN_PITCH, "{rows} rows {p} apart");
        }
        assert_eq!(pitch(MAX_ROWS), 29, "one unit of gap between six rows");
        assert!(
            p_overlaps(7),
            "seven rows would overlap their text: the menu keeps six"
        );
    }

    fn p_overlaps(rows: u32) -> bool {
        pitch(rows) < TEXT_HEIGHT
    }

    #[test]
    fn the_label_is_a_menu_text() {
        assert!(crate::layout_glue::is_ours(LABEL_ID));
    }
}
