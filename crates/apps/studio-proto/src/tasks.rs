//! `h2studio tasks`: the words of the command that tries an assistant on
//! twenty tasks (docs/apps/studio/agent-api/studio-tools.md, "The bench").
//! `studio::tasks` runs it.

use anyhow::Result;
use cli_help::Help;

/// Minutes an outside player has for one task.
const MINUTES: u64 = 10;

pub static HELP: Help = Help {
    name: "h2studio tasks",
    usage: &["h2studio tasks", "h2studio tasks run [--only NAME]... [--json] [--player COMMAND [ARGS]...]"],
    summary: "Twenty small jobs for an assistant in Studio, each checked by itself. With no word it lists them.",
    commands: &[("run", "do them and count what was right, the calls, the bytes read and the time")],
    options: &[
        ("--only <NAME>", "this task alone; give it again for more"),
        ("--json", "print the results as JSON"),
        ("--minutes <N>", "how long an outside player has for one task (default 10)"),
        ("--yes", "start an outside player without asking first"),
        ("--player <COMMAND>", "the player, and everything after it is its arguments; without it the player written with the tasks does them"),
    ],
    sections: &[(
        "COMMAND",
        &[
            ("reads", "the owner's words from its input"),
            ("works", "over the socket $H2_STUDIO names: `h2studio mcp` finds it there"),
            ("answers", "with what it prints: its last words to the owner"),
        ],
    )],
    examples: &["h2studio tasks run", "h2studio tasks run --only heavier-warthog --player ./my-player"],
    see: &["docs/apps/studio/agent-api/studio-tools.md"],
};

/// What is asked of the command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    List,
    Run(Run),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The tasks by name; none for all of them.
    pub only: Vec<String>,
    pub json: bool,
    pub minutes: u64,
    pub yes: bool,
    /// The outside player and its arguments; none for the written one.
    pub player: Vec<String>,
}

/// `args` as what they ask for; `None` for the help.
pub fn parse(args: &[String]) -> Result<Option<Ask>> {
    let mut it = args.iter();
    match it.next().map(String::as_str) {
        None => return Ok(Some(Ask::List)),
        Some("-h" | "--help" | "help") => return Ok(None),
        Some("run") => {}
        Some(other) => return Err(HELP.unknown(other)),
    }
    let mut run = Run { only: Vec::new(), json: false, minutes: MINUTES, yes: false, player: Vec::new() };
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| HELP.error(format!("{arg} needs a value")));
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--only" => run.only.push(value()?),
            "--json" => run.json = true,
            "--yes" => run.yes = true,
            "--minutes" => {
                run.minutes = value()?.parse().ok().filter(|n| *n > 0).ok_or_else(|| HELP.error("--minutes takes a whole number from 1"))?;
            }
            "--player" => {
                run.player.push(value()?);
                run.player.extend(it.by_ref().cloned());
            }
            other => return Err(HELP.unknown(other)),
        }
    }
    Ok(Some(Ask::Run(run)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(line: &str) -> Result<Option<Ask>> {
        parse(&line.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn what_follows_the_player_is_the_players() {
        assert_eq!(asked("").unwrap(), Some(Ask::List));
        assert_eq!(asked("run --help").unwrap(), None);
        let Some(Ask::Run(run)) = asked("run --only a --only b --minutes 3 --player ./it --json --yes").unwrap() else { panic!() };
        assert_eq!((run.only, run.minutes), (vec!["a".to_owned(), "b".to_owned()], 3));
        assert_eq!(run.player, ["./it", "--json", "--yes"]);
        assert!(!run.json && !run.yes);
        for wrong in ["burn", "run --only", "run --minutes 0", "run --wat"] {
            assert!(asked(wrong).is_err(), "{wrong}");
        }
    }
}
