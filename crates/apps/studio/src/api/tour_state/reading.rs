//! The Getting ready page part way through a disc, held there.

use serde::Deserialize;

use crate::App;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Reading {
    None,
    Reading,
    Failed,
}

/// The maps of a disc with its Map Pack, by file name. The first fourteen
/// are read.
const ORDER: [&str; 43] = [
    "00a_introduction", "01a_tutorial", "01b_spacestation", "03a_oldmombasa", "03b_newmombasa", "04a_gasgiant", "04b_floodlab",
    "05a_deltaapproach", "05b_deltatowers", "06a_sentinelwalls", "06b_floodzone", "07a_highcharity", "07b_forerunnership",
    "08a_deltacliffs", "08b_deltacontrol", "mainmenu", "shared", "single_player_shared", "ascension", "beavercreek",
    "burial_mounds", "coagulation", "colossus", "cyclotron", "foundation", "headlong", "lockout", "midship", "waterworks",
    "zanzibar", "backwash", "containment", "deltatap", "derelict", "dune", "elongation", "gemini", "highplains", "needle",
    "street_sweeper", "triplicate", "turf", "warlock",
];
const READ: usize = 14;

/// Hold `state`. Whether anything is held.
pub(super) fn apply(app: &mut App, state: Reading) -> bool {
    match state {
        Reading::None => app.let_reading_go(),
        Reading::Reading => app.hold_reading(&ORDER, READ),
        Reading::Failed => app.hold_reading_failed("ascension.map: the file ends too soon"),
    }
    !matches!(state, Reading::None)
}
