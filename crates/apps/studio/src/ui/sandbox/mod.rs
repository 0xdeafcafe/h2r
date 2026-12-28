//! Play setup and the three HUDs share a local, resolved level. All
//! selections below are also available through the Studio socket API.
pub(crate) mod art;
mod canvas;
pub(crate) mod game_picture;
pub(crate) mod compare;
mod load;
mod names;
mod save;
pub(crate) use save::save;
pub(crate) mod mixer;
pub(crate) mod pieces;
pub(crate) mod playback;
mod tools;
pub(crate) mod weapons;

use crate::App;
use crate::app::shell::{Doc, Page};
use crate::ui::kit::{feedback::{self, PictureNotice}, icon::Icon, layout::Area, tokens::size};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};
use hud_edit::{HudSession, WidgetKey};
use workspace::{hud_arsenal, weapon_draw};

pub(crate) const GAMES: [&str; 3] = ["halo1", "halo2", "halo3"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Off,
    Mixer,
    Design,
    Weapons,
    Compare,
}

#[derive(Default)]
pub(crate) struct Desk {
    pub(crate) playback: playback::Playback,
    pub(crate) follow_player: bool,
    pub(crate) hold_in_game: bool,
    pub(crate) mode: Mode,
    pub(crate) game: usize,
    pub(crate) pick: Option<WidgetKey>,
    pub(crate) sessions: [Option<HudSession>; 3],
    requests: [Option<load::Request>; 3],
    retained: Vec<(load::Request, load::Opened)>,
    picture_gaps: [Vec<workspace::sandbox_source::WeaponPictureGap>; 3],
    /// Conversions can replace the tags a cached preview reads.
    import_stamp: u64,
    saved_base: Option<workspace::hud_design::Designs>,
    mixer: mixer::Mixer,
    live: load::Live,
    pub(crate) weapons: weapons::Weapons,
    model: Option<weapon_draw::Weapon>,
    model_icons: std::cell::RefCell<[Option<ModelIcon>; 3]>,
    compare: compare::Compare,
    art: art::Art,
    say: tags::say::Say,
    return_to: Option<Doc>,
    pub(crate) failure: Option<String>,
    free_drag: bool,
    pub(crate) picture_view: crate::app::pieces::Show,
    game_picture: game_picture::GamePicture,
}

impl Desk {
    pub(crate) fn imported(&mut self) {
        self.import_stamp += 1;
    }

    /// What [`save`] would write that is not kept yet: the games whose HUD
    /// has edits, then the weapon pictures and the saved mix that changed.
    pub(crate) fn unsaved(&self) -> Vec<&str> {
        let edited = |game: usize| {
            self.sessions[game].as_ref().is_some_and(HudSession::is_dirty)
                || self.retained.iter().any(|(request, old)| {
                    old.session.is_dirty() && request.hud().as_deref() == Some(GAMES[game])
                })
        };
        let huds = ["Halo", "Halo 2", "Halo 3"].into_iter().enumerate();
        let mut names: Vec<_> = huds.filter(|(game, _)| edited(*game)).map(|(_, name)| name).collect();
        names.extend(self.weapons.unsaved().then_some("weapon pictures"));
        names.extend(self.mixer.unsaved());
        names
    }

    fn mark_saved(&mut self) {
        self.sessions.iter_mut().flatten().for_each(HudSession::mark_saved);
        self.retained.iter_mut().for_each(|(_, old)| old.session.mark_saved());
        self.weapons.mark_saved();
    }
}

struct ModelIcon {
    size: [usize; 2],
    fit: weapons::Fit,
    pixels: Vec<u8>,
}

pub(crate) struct Sandbox;

pub(crate) fn editing(app: &App) -> bool {
    app.sandbox_design.mode != Mode::Off && app.front_doc() == Some(Doc::Hud)
}

/// What the tab calls the mixer: the saved mix it shows, or Sandbox.
pub(crate) fn mix_title(app: &App) -> Option<&str> {
    (editing(app) && app.sandbox_design.mode == Mode::Mixer).then(|| app.sandbox_design.mixer.title())
}

/// Why Save has nothing to do on the document in front.
pub(crate) fn save_off(app: &App) -> &'static str {
    if app.sandbox_design.mode == Mode::Mixer { "Name the mix in Properties to save it, or change a saved one" } else { "The HUDs have no unsaved edits" }
}

pub(crate) fn hold_off(app: &App) -> Option<&str> {
    app.pairing.link.as_ref().map_or(Some("No game is paired"), |link| link.hud_hold_off.as_deref())
}

pub(crate) fn history(app: &App) -> (bool, bool) {
    let d = &app.sandbox_design;
    match d.mode {
        Mode::Mixer => d.mixer.history(),
        Mode::Weapons => (weapons::can_undo(app, true), weapons::can_undo(app, false)),
        Mode::Compare => compare::can_step(app),
        _ => d.sessions[d.game]
            .as_ref()
            .map_or((false, false), |s| (s.can_undo(), s.can_redo())),
    }
}

pub(crate) fn step(app: &mut App, undo: bool) -> bool {
    let (past, future) = history(app);
    if !(if undo { past } else { future }) {
        return false;
    }
    let game = app.sandbox_design.game;
    match app.sandbox_design.mode {
        Mode::Mixer => {
            mixer::step(app, undo);
            true
        }
        Mode::Weapons => weapons::undo(app, undo),
        Mode::Compare => compare::history(app, !undo),
        _ => app.sandbox_design.sessions[game]
            .as_mut()
            .and_then(|s| if undo { s.undo() } else { s.redo() })
            .is_some(),
    }
}

pub(crate) fn enter(app: &mut App, mode: Mode) {
    if app.sandbox_design.mode == Mode::Off || app.front_doc() != Some(Doc::Hud) {
        app.sandbox_design.return_to = app.front_doc();
        app.open_single(Doc::Hud);
    }
    if mode == Mode::Mixer {
        app.sandbox_design.playback = Default::default();
    }
    if matches!(mode, Mode::Mixer | Mode::Compare) && app.sandbox_design.picture_view.of_game() {
        game_picture::pick(app, crate::app::pieces::Show::Now, false);
    }
    if mode != Mode::Design {
        app.sandbox_design.follow_player = false;
        app.sandbox_design.hold_in_game = false;
    }
    app.sandbox_design.mode = mode;
    let (name, left, right) = match mode {
        Mode::Mixer => ("sandbox", "mixes", "mix-properties"),
        Mode::Compare => ("sandbox-compare", "pieces", "copy"),
        Mode::Weapons => ("sandbox-design", "weapons", "picture"),
        _ => ("sandbox-design", "pieces", "properties"),
    };
    let layout = app.frame.panes.edit(name);
    layout.show(left, Place::Left);
    layout.show(right, Place::Right);
}
pub(crate) fn exit(app: &mut App) {
    app.sandbox_design.playback = Default::default();
    app.sandbox_design.hold_in_game = false;
    app.sandbox_design.follow_player = false;
    app.sandbox_design.mode = Mode::Off;
    game_picture::pick(app, crate::app::pieces::Show::Now, false);
    if let Some(doc) = app.sandbox_design.return_to.take() {
        app.dispatch(crate::app::Action::FocusDoc(doc));
    }
}

pub(crate) fn open_mixer(app: &mut App, id: &str) -> Result<(), String> {
    mixer::select(app, id)?;
    enter(app, Mode::Mixer);
    Ok(())
}

fn mix_picture(cx: &mut Cx<'_, '_>, id: &str, room: [f32; 2]) {
    let Ok(request) = load::Request::preview(cx.app, id.into()) else {
        feedback::empty(
            cx.ui,
            "mix-level",
            Icon::Level,
            "Open a level",
            "Choose the level to play this mix on",
            None,
            room,
        );
        return;
    };
    let mut live = std::mem::take(&mut cx.app.sandbox_design.live);
    match live.update(cx.app, request) {
        Some(Ok(opened)) => canvas::preview(cx, &mut opened.session, room),
        Some(Err(why)) => {
            feedback::empty(
                cx.ui,
                "mix-error",
                Icon::Warning,
                "This mix cannot be drawn",
                why,
                None,
                room,
            );
        }
        None => {
            let area = Area::here(cx.ui, room);
            let ([x, y], _) = area.corners();
            feedback::picture_notice(cx.ui, [x, y, area.width(), area.height()], "Building the level picture", PictureNotice::Waiting);
            crate::perf::keep_drawing("mix-picture");
        }
    }
    cx.app.sandbox_design.live = live;
}

fn ensure(app: &mut App, game: usize, row: Option<usize>) -> Result<(), String> {
    let held = row.and_then(|i| app.sandbox_design.weapons.rows.get(i));
    let mix = load::design_mix(game, held.map_or(game, |r| r.game))?;
    let request = load::Request::new(app, mix, held.map(|r| r.path.clone()))?;
    let desk = &app.sandbox_design;
    if desk.requests[game].as_ref() == Some(&request)
        || desk.requests[game].as_ref().is_some_and(|prev| {
            desk.sessions[game]
                .as_ref()
                .is_some_and(|s| prev.already_holding(&request, s))
        })
    {
        app.problems.set_weapon_picture_gaps(&desk.picture_gaps[game]);
        return Ok(());
    }
    let saved = app
        .sandbox_design
        .retained
        .iter()
        .position(|(key, _)| key == &request);
    let load::Opened { mut session, gaps } = if let Some(i) = saved {
        app.sandbox_design.retained.swap_remove(i).1
    } else {
        request.open(app)?
    };
    app.problems.set_weapon_picture_gaps(&gaps);
    let d = &mut app.sandbox_design;
    let previous_gaps = std::mem::replace(&mut d.picture_gaps[game], gaps);
    session.set_say(d.say);
    if let (Some(key), Some(previous)) = (
        d.requests[game].replace(request),
        d.sessions[game].replace(session),
    ) && (previous.can_undo() || previous.can_redo())
    {
        // Saved edits stay too: the next save writes each HUD whole, from
        // the session that holds its edits.
        d.retained.push((key, load::Opened { session: previous, gaps: previous_gaps }));
    }
    Ok(())
}

pub(crate) fn select_game(app: &mut App, game: usize) -> Result<(), String> {
    let selected = app.sandbox_design.weapons.selected;
    ensure(app, game, selected)?;
    let d = &mut app.sandbox_design;
    if d.game != game {
        let old = d.sessions[d.game]
            .as_ref()
            .and_then(|s| s.hud())
            .and_then(|h| h.widget(d.pick?));
        d.pick = d.sessions[game]
            .as_ref()
            .and_then(|s| s.hud())
            .and_then(|h| compare::counterpart(old?, h));
    }
    d.game = game;
    d.failure = None;
    Ok(())
}

pub(crate) fn catalogue(app: &mut App) -> Result<(), String> {
    if app.sandbox_design.weapons.rows.is_empty() {
        let store = app.tags_root();
        let set = crate::app::assets::read_set(&app.data_root()).loaded();
        let resolved = workspace::card::resolved_sandboxes(&store, &set)?;
        app.sandbox_design.weapons.rows = hud_arsenal::list(&store, &resolved)?
            .into_iter()
            .map(|r| weapons::Row {
                review: r.icon.chunks_exact(4).all(|p| p[3] == 0),
                game: r.game,
                path: r.path,
                icon: r.icon,
                label: r.label,
            })
            .collect();
        save::restore(app)?;
        app.sandbox_design.weapons.mark_saved();
    }
    Ok(())
}

/// Prime the preview cache with invented HUDs and a held weapon for socket
/// examples. Their level remains open in the editor throughout.
#[cfg(test)]
pub(crate) fn example_huds(app: &mut App) {
    let (bytes, player, weapon, _) = hud_edit::fixture::build();
    let source = scenario_edit::MapSource {
        bytes: Some(bytes.into()),
        ..scenario_edit::MapSource::file("hudtest.map")
    };
    let path = r"invented\weapons\blaster";
    for game in 0..GAMES.len() {
        let mix = load::design_mix(game, 0).unwrap();
        let request = load::Request::new(app, mix, Some(path.into())).unwrap();
        let mut session = HudSession::open_with(source.clone(), "Fixture", None).unwrap();
        session.select(player).unwrap();
        session.set_with(weapon, true).unwrap();
        app.sandbox_design.requests[game] = Some(request);
        app.sandbox_design.sessions[game] = Some(session);
    }
    let weapons = &mut app.sandbox_design.weapons;
    weapons.rows.push(weapons::Row {
        label: "Blaster".into(), game: 0, path: path.into(), icon: Vec::new(), review: false,
    });
    weapons.selected = Some(0);
}

pub(crate) fn hold(app: &mut App, row: usize) -> Result<(), String> {
    let d = &app.sandbox_design;
    let game = d.game;
    let path = d
        .weapons
        .rows
        .get(row)
        .ok_or("Choose a weapon")?
        .path
        .clone();
    let model = hud_arsenal::model(&app.tags_root(), &path)?;
    if let Err(why) = ensure(app, game, Some(row)) {
        app.sandbox_design.weapons.rows[row].review = true;
        return Err(why);
    }
    let d = &mut app.sandbox_design;
    d.weapons.selected = Some(row);
    d.weapons.rows[row].review = false;
    d.model = Some(model);
    *d.model_icons.get_mut() = Default::default();
    d.weapons.panel = None;
    d.pick = None;
    app.hud
        .state
        .set_weapon_pass(Some(hud_edit::state::WeaponPass::Primary));
    app.hud.state.gate = true;
    Ok(())
}

fn icon(app: &App, w: usize, h: usize) -> Result<Vec<u8>, String> {
    icon_for(app, app.sandbox_design.game, w, h)
}

fn icon_for(app: &App, game: usize, w: usize, h: usize) -> Result<Vec<u8>, String> {
    let fit = weapons::fit_for(app, game);
    let d = &app.sandbox_design;
    if fit.source != "model" {
        let row = d
            .weapons
            .selected
            .and_then(|i| d.weapons.rows.get(i))
            .ok_or("Choose a weapon")?;
        return art::icon(app, &fit, &row.path, w, h);
    }
    let mut icons = d.model_icons.borrow_mut();
    if let Some(icon) = &icons[game]
        && icon.size == [w, h]
        && icon.fit == fit
    {
        return Ok(icon.pixels.clone());
    }
    let weapon = d.model.as_ref().ok_or("Choose a weapon")?;
    let icon = weapon_draw::adjusted_icon(weapon, w, h, fit.turn, fit.size, fit.place, fit.lines)?;
    let pixels: Vec<u8> = icon
        .cover
        .iter()
        .zip(&icon.cut)
        .flat_map(|(&a, &b)| [255, 255, 255, (255.0 * a * (1.0 - 0.5 * b)).round() as u8])
        .collect();
    icons[game] = Some(ModelIcon {
        size: [w, h],
        fit,
        pixels: pixels.clone(),
    });
    Ok(pixels)
}

pub(crate) fn open(
    app: &mut App,
    mode: Mode,
    game: usize,
    weapon: Option<&str>,
) -> Result<(), String> {
    if !matches!(mode, Mode::Design | Mode::Weapons | Mode::Compare) || game >= 3 {
        return Err("Choose a HUD and a view".into());
    }
    if app.sandbox_design.sessions.iter().all(Option::is_none) {
        app.hud.state.gate = true;
        app.hud
            .state
            .set_weapon_pass(Some(hud_edit::state::WeaponPass::Primary));
    }
    if mode == Mode::Weapons || weapon.is_some() {
        catalogue(app)?;
    }
    if let Some(path) = weapon {
        let i = app
            .sandbox_design
            .weapons
            .rows
            .iter()
            .position(|w| w.path == path)
            .ok_or("Choose an installed weapon")?;
        let old = app.sandbox_design.game;
        app.sandbox_design.game = game;
        if let Err(why) = hold(app, i) {
            app.sandbox_design.game = old;
            return Err(why);
        }
    } else {
        select_game(app, game)?;
    }
    if matches!(mode, Mode::Weapons | Mode::Compare)
        && app.sandbox_design.weapons.selected.is_none()
    {
        catalogue(app)?;
        let session = app.sandbox_design.sessions[game]
            .as_ref()
            .ok_or("Open a HUD first")?;
        let held = session
            .current
            .into_iter()
            .chain(session.with.iter().copied())
            .filter_map(|id| session.entry(id))
            .flat_map(|entry| &entry.owners)
            .find(|o| o.group.0 == *b"weap")
            .and_then(|owner| {
                app.sandbox_design
                    .weapons
                    .rows
                    .iter()
                    .position(|w| w.path.eq_ignore_ascii_case(&owner.name))
            });
        if let Some(row) = held {
            let pick = app.sandbox_design.pick;
            let state = app.hud.state.clone();
            let result = hold(app, row);
            app.hud.state = state;
            app.sandbox_design.pick = pick;
            if let Err(why) = result {
                if mode == Mode::Compare {
                    return Err(why);
                }
                app.sandbox_design.failure = Some(why);
            }
        } else if mode == Mode::Compare {
            return Err("Choose a weapon in the Weapons tab".into());
        }
    }
    if mode == Mode::Compare {
        let selected = app.sandbox_design.weapons.selected;
        for i in 0..3 {
            ensure(app, i, selected)?;
        }
    }
    enter(app, mode);
    Ok(())
}

pub(crate) fn panel(app: &mut App, name: &str) -> Result<(), String> {
    let d = &mut app.sandbox_design;
    let session = d.sessions[d.game].as_mut().ok_or("Open a HUD first")?;
    let id = session
        .current
        .into_iter()
        .chain(session.with.iter().copied())
        .find(|&id| session.entry(id).is_some_and(|entry| entry.name == name))
        .ok_or("Select one of the drawn panels")?;
    let old = session.current;
    session.select(id).map_err(|why| why.to_string())?;
    if let Some(old) = old {
        session.set_with(old, true).map_err(|why| why.to_string())?;
    }
    d.pick = None;
    Ok(())
}

pub(crate) fn render(app: &mut App, game: usize, path: &std::path::Path) -> Result<(), String> {
    if app.sandbox_design.picture_view.of_game() {
        return game_picture::export(app, path);
    }
    let mut session = app.sandbox_design.sessions[game]
        .take()
        .ok_or("Open the HUD first")?;
    let result = canvas::render(app, game, &mut session, path);
    app.sandbox_design.sessions[game] = Some(session);
    result
}

pub(crate) fn entry(cx: &mut Cx<'_, '_>) {
    tools::entry(cx)
}

impl Screen for Sandbox {
    fn id(&self) -> &'static str {
        "sandbox"
    }
    fn kept_as(&self, app: &App) -> &'static str {
        match app.sandbox_design.mode {
            Mode::Mixer => "sandbox",
            Mode::Compare => "sandbox-compare",
            _ => "sandbox-design",
        }
    }
    fn shows(&self, app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Hud) && app.sandbox_design.mode != Mode::Off
    }
    fn panes(&self, app: &App) -> Vec<Pane> {
        let mode = app.sandbox_design.mode;
        if mode == Mode::Mixer {
            return vec![
                Pane::new("mixes", "Mixes", Icon::Layers, Place::Left).size(size::LEFT.1[0]),
                Pane::new("mix-properties", "Properties", Icon::Settings, Place::Right).size(size::SANDBOX_PROPERTIES),
            ];
        }
        let pieces = Pane::new("pieces", "Pieces", Icon::Layers, Place::Left);
        let state = Pane::new("state", "State", Icon::Controller, Place::Below);
        if mode == Mode::Compare {
            return vec![
                pieces.size(size::SANDBOX_COMPARE_PIECES),
                Pane::new("copy", "Copy", Icon::Copy, Place::Right).size(size::SANDBOX_COMPARE_COPY),
                Pane::new("differences", "Differences", Icon::Measure, Place::Foot),
                state,
            ];
        }
        let mut panes = vec![
            pieces,
            Pane::new("weapons", "Weapons", Icon::Weapon, Place::Left),
        ];
        if mode == Mode::Weapons {
            panes.push(Pane::new("picture", "Picture", Icon::Picture, Place::Right));
            panes.push(state.size(size::WEAPON_STATE));
        } else {
            panes.push(Pane::new("properties", "Properties", Icon::Settings, Place::Right));
            panes.push(
                Pane::new("behaviour", "Behaviour", Icon::Play, Place::Foot).size(size::SCREEN_STRIP[0]),
            );
            panes.push(state.size(size::VITAL_STATE));
        }
        panes
    }
    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        let title = match id {
            "behaviour" => pieces::sample_title(app),
            "copy" => compare::copy_title(app),
            "picture" => return weapons::picture_title(app),
            _ => return None,
        };
        Some(title.to_owned())
    }
    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "mixes" | "mix-properties" => mixer::pane(id, cx),
            "copy" | "differences" => compare::pane(id, cx),
            "weapons" | "picture" => {
                if id == "weapons" && cx.app.sandbox_design.mode == Mode::Design {
                    let game = cx.app.sandbox_design.game;
                    match open(cx.app, Mode::Weapons, game, None) {
                        Ok(()) => {
                            cx.show_pane("picture");
                        }
                        Err(why) => {
                            cx.app.sandbox_design.failure = Some(why);
                            return;
                        }
                    }
                }
                weapons::pane(id, cx);
            }
            _ => {
                if id == "pieces" && cx.app.sandbox_design.mode == Mode::Weapons {
                    cx.app.sandbox_design.mode = Mode::Design;
                    cx.show_pane("properties");
                }
                pieces::pane(id, cx)
            }
        }
    }
    fn bars(&self, _: &App) -> Bars {
        Bars {
            tools: true,
            strip: false,
        }
    }
    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        if cx.app.sandbox_design.mode == Mode::Mixer {
            mixer::tools(cx)
        } else {
            tools::bar(cx)
        }
    }
    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let play = &mut cx.app.sandbox_design.playback;
        if play.playing {
            play.advance(cx.ui.io().delta_time().min(0.1));
            crate::perf::keep_animating("HUD playback");
        }
        match cx.app.sandbox_design.mode {
            Mode::Mixer => mixer::document(cx),
            Mode::Compare => compare::document(cx),
            mode => {
                let editing =
                    mode == Mode::Weapons && cx.app.sandbox_design.weapons.selected.is_some();
                canvas::document(cx, editing);
            }
        }
    }

    fn status(&self, app: &App) -> Status {
        use crate::app::pieces::Show;
        let cell = |id, words: String, does| Cell { id, words, does, acts: false };
        let showing = app.sandbox_design.picture_view;
        if showing.of_game() {
            let (words, hint) = if showing == Show::Difference {
                ("Difference", "Differences between the game picture and the current preview")
            } else {
                ("Game", "Picture of the paired game. Press Game again to take another")
            };
            return Status { hint: hint.into(), cells: vec![cell("sandbox-preview", words.into(), hint)] };
        }
        let preview = || cell("sandbox-preview", "Preview".into(), "Shows the editor's local preview");
        let (hint, cells) = match app.sandbox_design.mode {
            Mode::Mixer => ("Choose a game for each part.", vec![preview()]),
            Mode::Compare => ("Drag a piece onto another HUD to copy it.", vec![]),
            Mode::Weapons => ("Drag the picture to move it. Drag a corner to resize it.", vec![preview()]),
            Mode::Design => {
                let hint = if app.sandbox_design.game == 0 && pieces::selected_vital(app) == Some(17) {
                    "Health stays down until you pick up a health pack. Drag the meter or use the arrows."
                } else {
                    "Drag a piece to move it. Hold B to see its saved position."
                };
                let mut cells = vec![cell(
                    "sandbox-screen", ["Full screen", "Half screen", "Quarter screen"][app.hud.state.mode.index()].into(),
                    "The preview's screen size",
                )];
                if app.menus.window().size[0] > 640 {
                    cells.push(cell(
                        "sandbox-position",
                        if app.shapes.centred { "Centred" } else { "Edges" }.into(),
                        "Where the HUD is held on a wide screen",
                    ));
                }
                cells.push(preview());
                (hint, cells)
            }
            Mode::Off => return Status::default(),
        };
        Status { hint: hint.into(), cells }
    }
}
