//! What a start of Studio's own game takes beside its mode
//! (`play::mode`): the bots it is seated with, and the open Forge map
//! variant it opens in Forge with (docs/apps/studio/game-view.md, "Bots"
//! and "Forge in the own game").
//!
//! `game.start {bots, bot_difficulty}` and the **Launch** dialog's Bots
//! list set the same choice, `Play::bots`, which every later start keeps
//! until it is set again.

use boot::editor_bots::{Difficulty, Request as Bots};

use crate::app::App;

/// The bots a `game.start` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seats {
    /// It names none: the choice stays as it is.
    Kept,
    /// The choice from this start on. `None` is no bots.
    Set(Option<Bots>),
}

impl Seats {
    /// `bots` is 0 (none) to 15, `bot_difficulty` one of
    /// [`Difficulty::ALL`]'s names, Normal when left out.
    pub fn from_params(count: Option<u64>, difficulty: Option<&str>) -> Result<Seats, String> {
        let Some(count) = count else {
            return match difficulty {
                Some(_) => Err("bot_difficulty needs bots: give the count too".into()),
                None => Ok(Seats::Kept),
            };
        };
        let difficulty = difficulty
            .map(Difficulty::parse)
            .transpose()
            .map_err(|why| format!("bot_{why}"))?
            .unwrap_or_default();
        if count == 0 {
            return Ok(Seats::Set(None));
        }
        let count = u8::try_from(count).map_err(|_| format!("bots: a count of 0 to 15, not {count}"))?;
        Bots::new(count, difficulty).map(|bots| Seats::Set(Some(bots)))
    }

    /// Whether it seats any, which only a multiplayer map can.
    pub fn any(self) -> bool {
        matches!(self, Seats::Set(Some(_)))
    }
}

/// The title of the open Forge document when it is a map variant of the
/// open map: what a Forge start opens with (`play::forge`).
pub fn forge_variant(app: &App) -> Option<&str> {
    let open = app.forge_variants.open.as_ref()?;
    open.map.eq_ignore_ascii_case(app.loaded_map()?).then_some(open.doc.title.as_str())
}

/// The **Launch** dialog's Forge row: it names the map variant Forge
/// opens with.
pub fn forge_label(app: &App) -> String {
    match forge_variant(app) {
        Some(title) => format!("Forge: {title}"),
        None => "Forge: no map variant".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::forge_variants::{Open, Origin, tests::doc};
    use crate::play::Play;
    use crate::play::mode::tests::launch_with;
    use crate::play::pair::Request;

    #[test]
    fn bots_params_give_a_count_and_a_difficulty_or_keep_the_choice() {
        assert_eq!(Seats::from_params(None, None), Ok(Seats::Kept));
        assert_eq!(Seats::from_params(Some(0), None), Ok(Seats::Set(None)));
        let three = Seats::from_params(Some(3), None).unwrap();
        assert_eq!(three, Seats::Set(Some(Bots { count: 3, difficulty: Difficulty::Normal })));
        assert_eq!(
            Seats::from_params(Some(15), Some("legendary")),
            Ok(Seats::Set(Some(Bots { count: 15, difficulty: Difficulty::Legendary })))
        );
        assert!(three.any() && !Seats::Kept.any() && !Seats::Set(None).any());

        for (count, difficulty, says) in [
            (Some(16), None, "1 to 15"),
            (Some(300), None, "300"),
            (Some(2), Some("nightmare"), "bot_difficulty"),
            (None, Some("easy"), "needs bots"),
        ] {
            let why = Seats::from_params(count, difficulty).unwrap_err();
            assert!(why.contains(says), "{why}");
        }
    }

    #[test]
    fn a_bots_request_is_the_choice_the_next_start_carries() {
        let mut app = App::new();
        let mut play = Play::new();
        let bots = Bots { count: 4, difficulty: Difficulty::Heroic };
        play.request(Request::Bots(Some(bots)));
        play.update(&mut app);
        assert_eq!(play.bots, Some(bots));
        play.request(Request::Bots(None));
        play.update(&mut app);
        assert_eq!(play.bots, None);
    }

    #[test]
    fn a_forge_start_names_the_open_variant_of_the_open_map_only() {
        let mut app = App::new();
        app.set_loaded_map("fixture");
        assert_eq!(forge_label(&app), "Forge: no map variant");
        app.forge_variants.open = Some(Open::new("castle", Origin::Store, doc("Castle")));
        assert_eq!(forge_variant(&app), Some("Castle"));
        assert_eq!(forge_label(&app), "Forge: Castle");
        app.set_loaded_map("another");
        assert_eq!(forge_variant(&app), None);
        assert_eq!(forge_label(&app), "Forge: no map variant");
    }

    #[test]
    fn a_forge_launch_with_bots_carries_the_variant_and_the_seats() {
        let mut launch = launch_with(None);
        launch.forge = true;
        launch.map_variant_file = Some("/scratch/forge.h2mapvariant".into());
        launch.bots = Some(Bots { count: 2, difficulty: Difficulty::Easy });
        let (_, args, _) = launch.command();
        assert!(args.windows(4).any(|w| w == ["--bots", "2", "--bot-difficulty", "easy"]), "{args:?}");
        assert!(args.windows(3).any(|w| w == ["--forge", "--map-variant", "/scratch/forge.h2mapvariant"]), "{args:?}");
    }
}
