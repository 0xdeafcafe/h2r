//! What the **Launch** dialog starts beside a game type: the level in
//! Forge, with the open map variant (`play::start::forge_label`), and the
//! bots seated in it (docs/apps/studio/editor-play.md, "Walk here and
//! Launch"). The Game drawer's Bots section draws the same list.

use boot::editor_bots::{Difficulty, Request as Bots};
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::play::{Play, start};
use crate::theme;
use crate::ui::controls::option_row;
use crate::ui::kit::tips;
use crate::ui::states;

/// The Forge row, when `search` leaves it in. Whether it was picked.
pub(super) fn forge_row(ui: &Ui, app: &App, search: &str) -> bool {
    let label = start::forge_label(app);
    label.to_lowercase().contains(&search.trim().to_lowercase())
        && option_row(ui, format!("{label}##launch-forge"), false)
}

/// The own game's bots: how many Clankers it starts with and how well they
/// play, each picked from a list (`Play::bots`, `h2 play --editor --bots N`).
/// The choice applies at the next start; `bots.add` and `bots.remove`
/// change a running game's.
pub(super) fn bots_picker(ui: &Ui, play: &mut Play) {
    let count = play.bots.map_or(0, |b| b.count);
    let difficulty = play.bots.map_or(Difficulty::default(), |b| b.difficulty);
    let shown = |n: u8| if n == 0 { "None".to_owned() } else { n.to_string() };
    if let Some(_combo) = theme::combo(ui, "Bots", shown(count).as_str(), 124.0) {
        for n in 0..=15u8 {
            if option_row(ui, shown(n).as_str(), n == count) {
                play.bots = Bots::new(n, difficulty).ok();
            }
        }
    }
    tips::says(ui, "Bots in the own game, from its next start");
    states::help(
        ui,
        "play-bots",
        "With bots, the level is hosted as a System Link lobby on this Mac only, and you play \
         beside them.",
    );
    if count == 0 {
        return;
    }
    if let Some(_combo) = theme::combo(ui, "Difficulty##bots", difficulty.label(), 124.0) {
        for d in Difficulty::ALL {
            if option_row(ui, d.label(), d == difficulty) {
                play.bots = Bots::new(count, d).ok();
            }
        }
    }
    tips::says(ui, "How well the bots play; Mixed is Normal, Heroic and Easy in turn");
}
