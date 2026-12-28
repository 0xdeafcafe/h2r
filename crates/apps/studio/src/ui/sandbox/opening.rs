//! Opening a HUD page. Each HUD is read from a level built for it, which
//! takes seconds, so the window's thread asks for the parts
//! ([`App::hud_waits`]) and the page says what it waits for. Each part that
//! comes in tries the page again ([`carry_on`]), until nothing is missing.
use super::{Mode, catalogue, ensure, enter, hold, load, select_game};
use crate::App;

/// Why a page is not open yet.
pub(super) enum Stop {
    /// A worker makes what it needs.
    Waits,
    Refused(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Self {
        Stop::Refused(why)
    }
}

impl From<&str> for Stop {
    fn from(why: &str) -> Self {
        Stop::Refused(why.into())
    }
}

/// Whether a page asked for is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opens {
    Now,
    /// Once what it needs is made. The page is up and says so.
    Later,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    Page { mode: Mode, game: usize, weapon: Option<String> },
    /// Another weapon in the HUD that is open, by its path.
    Hold(String),
}

pub(super) struct Opening {
    ask: Ask,
    /// An agent's call asked, and runs again itself.
    call: bool,
    /// The view before, for a page that cannot be opened.
    from: Mode,
}

/// Open a HUD page, with `weapon` held when one is named: by its path, or
/// by the name the Weapons pane gives it.
pub(crate) fn open(app: &mut App, mode: Mode, game: usize, weapon: Option<&str>) -> Result<Opens, String> {
    if !matches!(mode, Mode::Design | Mode::Weapons | Mode::Compare) || game >= 3 {
        return Err("Choose a HUD and a view".into());
    }
    start(app, Ask::Page { mode, game, weapon: weapon.map(str::to_owned) })
}

/// Hold the weapon of a row of the Weapons pane.
pub(crate) fn choose(app: &mut App, row: usize) -> Result<Opens, String> {
    let path = app.sandbox_design.weapons.rows.get(row).ok_or("Choose a weapon")?.path.clone();
    start(app, Ask::Hold(path))
}

fn start(app: &mut App, ask: Ask) -> Result<Opens, String> {
    let result = attempt(app, &ask);
    settle(app, ask, result)
}

/// Go on with the page being opened: a part of it came in
/// ([`App::poll_loads`]).
pub(crate) fn carry_on(app: &mut App) {
    let Some(opening) = app.sandbox_design.opening.as_ref().filter(|opening| !opening.call) else {
        return;
    };
    let ask = opening.ask.clone();
    let result = attempt(app, &ask);
    let Err(why) = settle(app, ask.clone(), result) else {
        return;
    };
    match ask {
        Ask::Hold(_) => app.sandbox_design.weapons.refused = Some(why),
        Ask::Page { .. } => {
            app.error(format!("Could not open the HUD: {why}"));
            app.sandbox_design.failure = Some(why);
        }
    }
}

fn settle(app: &mut App, ask: Ask, result: Result<(), Stop>) -> Result<Opens, String> {
    let was = app.sandbox_design.opening.take();
    let from = was.as_ref().map_or(app.sandbox_design.mode, |was| was.from);
    let mode = match &ask {
        Ask::Page { mode, .. } => Some(*mode),
        Ask::Hold(_) => None,
    };
    // The page is up from the first try. The person may be on another by now.
    let shown = was.is_some_and(|was| was.ask == ask && !was.call);
    if let Some(mode) = mode.filter(|_| !shown && !matches!(result, Err(Stop::Refused(_)))) {
        enter(app, mode);
    }
    match result {
        Ok(()) => {
            app.hud_reads_done();
            Ok(Opens::Now)
        }
        Err(Stop::Waits) => {
            let call = app.reads.hud_call;
            app.sandbox_design.opening = Some(Opening { ask, call, from });
            Ok(Opens::Later)
        }
        Err(Stop::Refused(why)) => {
            app.hud_reads_done();
            // A page with nothing to show goes back to the one before.
            if from == Mode::Off || mode == Some(Mode::Compare) {
                app.sandbox_design.mode = from;
            }
            Err(why)
        }
    }
}

/// Leave the page being opened, if one is.
pub(super) fn cancel(app: &mut App) {
    if app.sandbox_design.opening.take().is_some() {
        app.hud_reads_done();
    }
}

/// What is said in the place of the HUD on show while another is made.
pub(super) fn building(app: &App) -> Option<&'static str> {
    let d = &app.sandbox_design;
    let Ask::Page { mode, game, .. } = d.opening.as_ref()?.ask else {
        return None;
    };
    (mode != Mode::Compare && (game != d.game || d.sessions[game].is_none())).then_some(load::BUILDING[game])
}

/// What a column of Compare says until its HUD is there.
pub(super) fn column(app: &App, game: usize) -> Option<&'static str> {
    let d = &app.sandbox_design;
    (d.opening.is_some() && d.sessions[game].is_none()).then_some(load::BUILDING[game])
}

/// The HUD asked for: the one being made, else the one on show.
pub(super) fn asked(app: &App) -> usize {
    match app.sandbox_design.opening.as_ref().map(|opening| &opening.ask) {
        Some(Ask::Page { game, .. }) => *game,
        _ => app.sandbox_design.game,
    }
}

/// The weapon that is being read, by its path.
pub(super) fn held(app: &App) -> Option<&str> {
    match &app.sandbox_design.opening.as_ref()?.ask {
        Ask::Hold(path) => Some(path.as_str()),
        Ask::Page { weapon, .. } => weapon.as_deref(),
    }
}

/// Everything a page needs, in the order it is needed. What is in is kept,
/// so a second try starts where this one stopped.
fn attempt(app: &mut App, ask: &Ask) -> Result<(), Stop> {
    let (mode, game, weapon) = match ask {
        Ask::Hold(path) => {
            let row = app.sandbox_design.weapons.rows.iter().position(|row| row.path == *path);
            return hold(app, row.ok_or("Choose a weapon")?);
        }
        Ask::Page { mode, game, weapon } => (*mode, *game, weapon.as_deref()),
    };
    if app.sandbox_design.sessions.iter().all(Option::is_none) {
        app.hud.state.gate = true;
        app.hud.state.set_weapon_pass(Some(hud_edit::state::WeaponPass::Primary));
    }
    let listed = if mode == Mode::Design && weapon.is_none() { Ok(()) } else { catalogue(app) };
    if let Some(name) = weapon {
        listed?;
        let row = named(app, game, name).ok_or("No installed weapon has this name. hud.weapons lists them")?;
        let old = std::mem::replace(&mut app.sandbox_design.game, game);
        if let Err(why) = hold(app, row) {
            app.sandbox_design.game = old;
            return Err(why);
        }
    } else {
        // The HUD and the weapons are read side by side.
        match (select_game(app, game), listed) {
            (Ok(()), Ok(())) => {}
            (Err(Stop::Refused(why)), _) | (_, Err(Stop::Refused(why))) => return Err(Stop::Refused(why)),
            _ => return Err(Stop::Waits),
        }
    }
    if mode != Mode::Design && app.sandbox_design.weapons.selected.is_none() {
        hold_carried(app, mode, game)?;
    }
    if mode == Mode::Compare {
        let selected = app.sandbox_design.weapons.selected;
        let mut waits = false;
        for game in 0..3 {
            match ensure(app, game, selected) {
                Ok(()) => {}
                Err(Stop::Waits) => waits = true,
                Err(why) => return Err(why),
            }
        }
        if waits {
            return Err(Stop::Waits);
        }
    }
    Ok(())
}

/// Hold the weapon the open HUD already carries, so the views of weapons
/// start with it.
fn hold_carried(app: &mut App, mode: Mode, game: usize) -> Result<(), Stop> {
    let d = &app.sandbox_design;
    let session = d.sessions[game].as_ref().ok_or("Open a HUD first")?;
    let carried = session
        .current
        .into_iter()
        .chain(session.with.iter().copied())
        .filter_map(|id| session.entry(id))
        .flat_map(|entry| &entry.owners)
        .find(|owner| owner.group.0 == *b"weap")
        .and_then(|owner| d.weapons.rows.iter().position(|row| row.path.eq_ignore_ascii_case(&owner.name)));
    let Some(row) = carried else {
        return if mode == Mode::Compare { Err("Choose a weapon in the Weapons tab".into()) } else { Ok(()) };
    };
    let pick = d.pick;
    let state = app.hud.state.clone();
    let result = hold(app, row);
    app.hud.state = state;
    app.sandbox_design.pick = pick;
    match result {
        Err(Stop::Refused(why)) if mode != Mode::Compare => {
            app.sandbox_design.failure = Some(why);
            Ok(())
        }
        result => result,
    }
}

/// The row of a weapon by its path, or by its name: of `game` first, then
/// of the others.
fn named(app: &App, game: usize, name: &str) -> Option<usize> {
    let rows = &app.sandbox_design.weapons.rows;
    let by_name = |of_game: bool| {
        rows.iter().position(|row| {
            let leaf = row.path.rsplit('\\').next().unwrap_or(&row.path);
            (row.game == game) == of_game && [row.label.as_str(), leaf].iter().any(|own| own.eq_ignore_ascii_case(name))
        })
    };
    rows.iter().position(|row| row.path == name).or_else(|| by_name(true)).or_else(|| by_name(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Action;

    /// An app on a level of a folder with no tags read, so a HUD's build
    /// starts and ends with that said.
    fn app(dir: &std::path::Path) -> App {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("alpha.map"), scenario_edit::fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.loads.background = true;
        app.dispatch(Action::OpenSource(dir.to_owned()));
        app.dispatch(Action::SelectMap("alpha".into()));
        app.wait_loads();
        assert_eq!(app.loaded_map(), Some("alpha"));
        app
    }

    #[test]
    fn a_hud_page_opens_at_once_and_its_huds_are_made_on_workers() {
        let dir = std::env::temp_dir().join(format!("h2-hud-opening-{}", std::process::id()));
        let mut app = app(&dir);
        assert_eq!(open(&mut app, Mode::Design, 2, None), Ok(Opens::Later));
        assert!(app.reads.busy());
        assert_eq!(app.sandbox_design.mode, Mode::Design, "the page is up while its HUD is made");
        assert_eq!((building(&app), asked(&app)), (Some("Building the Halo 3 HUD"), 2));

        app.wait_loads();
        assert!(app.sandbox_design.opening.is_none());
        assert_eq!(app.sandbox_design.mode, Mode::Off, "a page with nothing to show is left");
        let why = app.sandbox_design.failure.clone().unwrap();
        assert!(why.contains("tags are not read yet"), "{why}");

        // Leaving the page gives up on what it waited for.
        assert_eq!(open(&mut app, Mode::Compare, 1, None), Ok(Opens::Later));
        assert_eq!(column(&app, 0), Some("Building the Halo HUD"));
        app.sandbox_design.failure = None;
        super::super::exit(&mut app);
        app.wait_loads();
        assert_eq!((app.sandbox_design.mode, app.sandbox_design.failure.as_deref()), (Mode::Off, None));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_weapon_is_found_by_its_path_or_its_name() {
        let mut app = App::new();
        let row = |game, label: &str, path: &str| super::super::weapons::Row {
            label: label.into(), game, path: path.into(), icon: Vec::new(), review: false,
        };
        app.sandbox_design.weapons.rows = vec![
            row(0, "Assault Rifle", r"halo1\weapons\assault rifle\assault rifle"),
            row(2, "Assault Rifle", r"halo3\objects\weapons\rifle\assault_rifle\assault_rifle"),
        ];
        assert_eq!(named(&app, 0, "assault rifle"), Some(0));
        assert_eq!(named(&app, 2, "assault rifle"), Some(1), "the HUD's own game first");
        assert_eq!(named(&app, 1, "assault_rifle"), Some(1));
        assert_eq!(named(&app, 2, r"halo1\weapons\assault rifle\assault rifle"), Some(0));
        assert_eq!(named(&app, 0, "needler"), None);
    }
}
