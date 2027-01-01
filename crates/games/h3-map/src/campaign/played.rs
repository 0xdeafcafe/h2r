//! Which zone sets a mission is played in: the ones its scripts load and
//! the ones a trigger volume commits. A set that only a film at the end of
//! the mission loads is not one of them.

use std::collections::BTreeSet;

use super::scripts::{Expr, Kind, Program};
use super::{Mission, Result, fields};

/// The builtins only a film's own scripts call.
pub const FILM: &[&str] = &["cinematic_set_shot", "camera_set_cinematic_scene", "camera_set_cinematic", "cinematic_set"];

fn builtin(e: &Expr, names: &[&str]) -> bool {
    e.kind == Kind::Builtin && e.name.as_deref().is_some_and(|n| names.contains(&n))
}

/// Whether a script is a film's: it sets a shot or holds the film's camera.
pub fn is_film(root: &Expr) -> bool {
    root.walk().any(|e| builtin(e, FILM))
}

/// The zone sets the mission is played in, in its own order, the one it
/// opens in too.
pub fn played(mission: &Mission, opening: usize) -> Result<Vec<usize>> {
    let program = Program::read(&mission.scenario.root)?;
    let mut zones = loaded(&program);
    zones.insert(opening);
    for row in fields(&mission.scenario.root).block("zone_set_switch_trigger_volumes")? {
        zones.extend(usize::try_from(fields(row).int("commit_zone_set_index")?).ok());
    }
    zones.retain(|&zone| mission.zones.get(zone).is_some_and(|z| z.mask != 0));
    Ok(zones.into_iter().collect())
}

/// The zone sets the scripts load while the mission is played.
fn loaded(program: &Program) -> BTreeSet<usize> {
    let film: Vec<_> = program.scripts.iter().map(|s| is_film(&s.root)).collect();
    let mut zones = BTreeSet::new();
    for script in run(program, []).into_iter().filter(|&i| !film[i]) {
        let calls: Vec<_> = program.scripts[script].root.walk().collect();
        for (at, call) in calls.iter().enumerate() {
            let Some(zone) = switched(call) else { continue };
            if ends_in_film(program, &film, &calls[at..]) {
                continue;
            }
            zones.insert(zone);
        }
    }
    zones
}

/// The scripts that run: those that start by themselves, those an actor is
/// given, those of `also`, and whatever these call or wake. The developers'
/// own, which only a console starts, are none of them.
pub fn run(program: &Program, also: impl IntoIterator<Item = usize>) -> BTreeSet<usize> {
    let starts = |s: &Option<&str>| matches!(s, Some("startup" | "continuous" | "command_script"));
    let mut left: Vec<_> = (0..program.scripts.len()).filter(|&i| starts(&program.scripts[i].schedule)).collect();
    left.extend(also.into_iter().filter(|&i| i < program.scripts.len()));
    let mut seen = BTreeSet::new();
    while let Some(script) = left.pop() {
        if !seen.insert(script) {
            continue;
        }
        left.extend(program.scripts[script].root.walk().filter_map(|e| match e.kind {
            Kind::Call(i) | Kind::Script(i) if i < program.scripts.len() => Some(i),
            _ => None,
        }));
    }
    seen
}

/// The zone set a call loads.
fn switched(e: &Expr) -> Option<usize> {
    if !builtin(e, &["switch_zone_set"]) {
        return None;
    }
    match e.args.first()?.kind {
        Kind::Literal(word) if word != u32::MAX => Some((word >> 16) as usize),
        _ => None,
    }
}

/// Whether what is left of a script plays a film and wins the mission.
fn ends_in_film(program: &Program, film: &[bool], rest: &[&Expr]) -> bool {
    let wins = |i: usize| program.scripts.get(i).is_some_and(|s| s.root.walk().any(won));
    rest.iter().any(|&e| called(e).is_some_and(|i| film.get(i) == Some(&true)))
        && rest.iter().any(|&e| won(e) || called(e).is_some_and(wins))
}

fn called(e: &Expr) -> Option<usize> {
    match e.kind {
        Kind::Call(i) => Some(i),
        _ => None,
    }
}

fn won(e: &Expr) -> bool {
    builtin(e, &["game_won"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagId;
    use crate::campaign::scripts::Definition;

    fn expr(kind: Kind, name: &str, args: Vec<Expr>) -> Expr {
        Expr { id: TagId(0), line: 0, opcode: 0, ty: "void", name: Some(name.into()), kind, args }
    }

    fn call(name: &str, args: Vec<Expr>) -> Expr {
        expr(Kind::Builtin, name, args)
    }

    fn load(zone: u32) -> Expr {
        call("switch_zone_set", vec![expr(Kind::Literal(zone << 16), "a_set", vec![])])
    }

    fn script(schedule: &'static str, body: Vec<Expr>) -> Definition {
        Definition { name: String::new(), schedule: Some(schedule), parameters: Vec::new(), root: call("begin", body) }
    }

    fn wake(i: usize) -> Expr {
        call("wake", vec![expr(Kind::Script(i), "a_script", vec![])])
    }

    fn program(scripts: Vec<Definition>) -> Program {
        Program { scripts, globals: Vec::new() }
    }

    #[test]
    fn a_set_counts_when_a_script_that_runs_loads_it() {
        let p = program(vec![
            script("startup", vec![wake(1)]),
            script("dormant", vec![load(3), expr(Kind::Call(2), "next", vec![])]),
            script("static", vec![load(5)]),
            script("static", vec![load(7)]),
        ]);
        assert_eq!(loaded(&p), BTreeSet::from([3, 5]), "nothing starts the last script");
    }

    #[test]
    fn the_sets_of_the_last_film_are_left_out() {
        let film = || expr(Kind::Call(1), "a_film", vec![]);
        let end = || expr(Kind::Call(2), "end", vec![]);
        let p = program(vec![
            script("startup", vec![load(1), wake(3)]),
            script("static", vec![call("cinematic_set_shot", vec![]), load(9)]),
            script("static", vec![call("game_won", vec![])]),
            script("dormant", vec![load(4), film(), load(5), film(), end()]),
            script("continuous", vec![film(), load(6), end()]),
            script("continuous", vec![load(7), film()]),
        ]);
        assert_eq!(loaded(&p), BTreeSet::from([1, 6, 7]), "a film in the middle takes no set away");
    }
}
