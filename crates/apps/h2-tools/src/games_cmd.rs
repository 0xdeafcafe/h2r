//! `h2 games`: the games this build hosts and each one's answer to every
//! engine capability (docs/dev/game-capabilities.md, `game_registry`).
use anyhow::Result;
use cli_help::Help;
use game_registry::{Capability, State};

pub(crate) static HELP: Help = Help {
    name: "h2 games",
    usage: &["h2 games list", "h2 games explain [GAME|CAPABILITY]"],
    summary: "Print the games this build hosts and what each answers for every capability: own, host, derive, borrow or off.",
    commands: &[
        ("list", "each game's key and name, with its count of owed answers"),
        ("explain", "every game's answers"),
        ("explain GAME", "one game's answers (GAME is a key: halo1, halo2, halo3)"),
        ("explain CAPABILITY", "every game's answer to one capability (unit.health, vehicle.drive, ...)"),
    ],
    options: &[],
    sections: &[("EXIT STATUS", &[("1", "GAME or CAPABILITY names nothing registered")])],
    examples: &["h2 games explain halo1", "h2 games explain vehicle.drive"],
    see: &["docs/dev/game-capabilities.md"],
};

/// The games `h2-tools` hosts: the same ones boot registers, in its order.
pub(crate) fn register() {
    h2_game::register();
    h1_game::register();
    h3_game::register();
    campaign_evolved_game::register();
}

pub fn run(args: Vec<String>) -> Result<()> {
    register();
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("list") => {
            for game in game_registry::games() {
                let owed = Capability::ALL.into_iter().filter(|c| game.answer(*c).state == State::Owed).count();
                println!("{:8} {}  ({owed} owed)", game.key(), game.name());
            }
            Ok(())
        }
        Some("explain") => match args.next() {
            None => {
                for game in game_registry::games() {
                    println!("{}", game_registry::explain(game));
                }
                Ok(())
            }
            Some(word) => {
                if let Some(game) = game_registry::find(&word) {
                    print!("{}", game_registry::explain(game));
                } else if let Some(capability) = Capability::from_word(&word) {
                    print!("{}", game_registry::explain_capability(&game_registry::games(), capability));
                } else {
                    return Err(HELP.error(format!("{word:?} is no registered game or capability")));
                }
                Ok(())
            }
        },
        Some("-h" | "--help") | None => HELP.exit(),
        Some(other) => Err(HELP.error(format!("unknown games command {other:?}"))),
    }
}
