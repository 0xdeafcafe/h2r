//! Insert Rally Point after the retail level choice, including an accepted
//! locked level. Leave Resume, the lobby and direct difficulty requests alone.
use super::{options::DIFFICULTY_LOADER, rally_screen::Page};
use crate::campaigns::SELECTED_MAP;
use crate::skulls_screen::start::Mission;
use crate::ui::Chosen;
use guest_layout::GuestMemory;
use std::sync::Mutex;

// LEVEL_SELECT_CHOSEN calls SCREEN_REQUEST at 0x2c5191 after writing the map.
// Our own request for the same loader comes from OPEN_SCREEN instead.
const LEVEL_CHOSEN_RETURN: u32 = 0x002c_5196;
pub(super) const START: &str = "Mission Start";
static PAGE: Mutex<Option<Page>> = Mutex::new(None);

pub(super) fn is_level_request(ret: u32, loader: Option<u32>) -> bool {
    ret == LEVEL_CHOSEN_RETURN && loader == Some(DIFFICULTY_LOADER)
}

pub(super) fn prepare(m: &dyn GuestMemory, campaign: u32) {
    let mission = Mission::selected(m, m.u32(SELECTED_MAP).ok(), Some(campaign), 0);
    *PAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Page {
        mission: mission.level,
        picture: mission.picture,
        // Imported insertion metadata alone cannot establish the encounters,
        // objectives and player starts needed to launch midway through a map.
        points: Vec::new(),
    });
}

pub(super) fn page() -> Page {
    PAGE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

pub(crate) fn selected_label() -> String {
    START.into()
}

pub(super) fn choose(row: usize) -> Chosen {
    if row != 0 {
        return Chosen::Nothing;
    }
    Chosen::Retail {
        line: format!("campaigns: {}", selected_label()),
        calls: Vec::new(),
        loader: DIFFICULTY_LOADER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_level_select_opens_rally_and_continue_cannot_reenter_it() {
        assert!(is_level_request(
            LEVEL_CHOSEN_RETURN,
            Some(DIFFICULTY_LOADER)
        ));
        assert!(!is_level_request(LEVEL_CHOSEN_RETURN, Some(0x002b_b432)));
        assert!(!is_level_request(LEVEL_CHOSEN_RETURN, None));
        let Chosen::Retail { loader, calls, .. } = choose(0) else {
            panic!("missing Difficulty")
        };
        assert!(calls.is_empty());
        assert_eq!(loader, DIFFICULTY_LOADER);
        assert!(!is_level_request(
            super::super::OPEN_SCREEN_REQUEST_RET,
            Some(loader)
        ));
        assert!(matches!(choose(1), Chosen::Nothing));
    }
}
