//! The Cinematic on the disc's maps (docs/apps/studio/design/cinematic.md),
//! drawn headless with Dear ImGui's asserts on: 01b_spacestation's intro
//! and an 08b_deltacontrol scene that plays in another BSP, each with the
//! timeline at its start and at its end, and a picked shot through its
//! camera and from the level; and a map with no scenes. One PNG each in
//! `<temp>/studio-frame-shots/cine-*.png`. Needs `disc/halo2.iso` or
//! `$H2_DISC`; without it the test passes without a look.
use std::path::{Path, PathBuf};

use super::*;
use crate::app::cinematics::timeline::Target;
use crate::app::level_tab::LevelTab;
use crate::app::{Action, App};
use serde_json::{Value, json};

/// A multiplayer map with no scenes: the first of these on the disc.
const NO_SCENES: [&str; 3] = ["lockout", "midship", "ascension"];

pub(super) fn disc() -> Option<PathBuf> {
    let iso = std::env::var_os("H2_DISC")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
    iso.exists().then_some(iso)
}

/// The shared maps, the executable and `maps` copied into `dir`; `None` for a map the
/// disc lacks.
pub(super) fn extract(iso: &Path, dir: &Path, maps: &[&str]) -> Vec<Option<PathBuf>> {
    let mut disc = xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(iso).unwrap())).unwrap();
    // The executable names the scripts' functions and types.
    for extra in ["maps/shared.map", "maps/single_player_shared.map", "default.xbe"] {
        if let Ok(e) = disc.find(extra) {
            let name = extra.rsplit('/').next().unwrap();
            std::fs::write(dir.join(name), disc.read(&e).unwrap()).unwrap();
        }
    }
    maps.iter()
        .map(|name| {
            let e = disc.find(&format!("maps/{name}.map")).ok()?;
            let path = dir.join(format!("{name}.map"));
            std::fs::write(&path, disc.read(&e).unwrap()).unwrap();
            Some(path)
        })
        .collect()
}

pub(super) fn call(app: &mut App, method: &str, params: Value) -> Value {
    crate::api::Api::new().call(app, method, params).unwrap_or_else(|e| panic!("{method}: {e:?}"))
}

/// `map` open on its Cinematics tab, its scenes listed.
pub(super) fn open(h: &mut Headless, dir: &Path, map: &Path) -> App {
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(map.to_path_buf()));
    h.frames(&mut app, 4).unwrap();
    for _ in 0..600 {
        if app.session.is_open() && app.choose_level_tab(LevelTab::Cinematics) {
            break;
        }
        h.frames(&mut app, 1).unwrap();
    }
    for _ in 0..600 {
        app.sync_cinematics();
        if app.cinematics.rows.as_ref().is_some_and(|r| r.is_ok()) {
            break;
        }
        h.frames(&mut app, 1).unwrap();
    }
    h.frames(&mut app, 4).unwrap();
    app
}

pub(super) fn scenes(app: &App) -> Vec<String> {
    match &app.cinematics.rows {
        Some(Ok(rows)) => rows.iter().map(|r| r.name.clone()).collect(),
        other => panic!("the scenes did not list: {other:?}"),
    }
}

/// The timeline over its first and its last ten seconds, then the shot in
/// `shot` picked, through its camera and from the level with the shot in
/// the corner.
fn shoot(h: &mut Headless, app: &mut App, scene: &str, tag: &str, shot: usize) {
    let shots = super::frame_shots::out_dir();
    call(app, "cinematic.scrub", json!({"name": scene, "tick": 0}));
    h.frames(app, 6).unwrap();
    let whole = app.cinematics.length();
    let part = whole.min(300);
    for (end, from) in [("start", 0), ("end", whole - part)] {
        let v = call(app, "cinematic.view", json!({"from": from, "to": from + part}));
        h.frames(app, 4).unwrap();
        eprintln!("{tag} {end}: asked {v}, drawn {:?}", app.cinematics.view.sight);
        h.screenshot(app, 4, &shots.join(format!("cine-{tag}-{end}.png"))).unwrap();
    }
    let picked = app.cinematics.piece().and_then(|p| {
        let i = shot.min(p.shots.len().checked_sub(1)?);
        let s = &p.shots[i];
        Some((i, s.start, s.points.first().cloned()))
    });
    let Some((i, start, point)) = picked else { panic!("{scene}: no shots in its set piece") };
    call(app, "cinematic.scrub", json!({"name": scene, "tick": start}));
    app.cinematics.picked = Some(Target::Shot(i, point));
    h.frames(app, 6).unwrap();
    eprintln!("{tag}: shot {i} at {start}, BSP {:?}", app.cinematics.shot_bsp);
    call(app, "cinematic.view", json!({"all": true}));
    for (see, name) in [("shot", "through"), ("both", "level")] {
        call(app, "cinematic.stage", json!({"see": see}));
        h.frames(app, 4).unwrap();
        h.screenshot(app, 4, &shots.join(format!("cine-{tag}-{name}.png"))).unwrap();
    }
    call(app, "cinematic.stage", json!({"see": "shot"}));
}

/// The first shot of `app`'s scenes cut to a camera point (`camera_set`,
/// a travel in ticks), picked: how it comes in and how long it lasts are
/// fields at the right. Whether the map has one.
fn shoot_editable(h: &mut Headless, app: &mut App, tag: &str) -> bool {
    let names = scenes(app);
    let edit = names.iter().find_map(|n| {
        app.cinematic_select(n).ok()?;
        let i = app.cinematics.piece()?.shots.iter().position(|s| s.travel.is_some())?;
        Some((n.clone(), i))
    });
    let Some((scene, i)) = edit else { return false };
    let (start, point) = app.cinematics.piece().map(|p| (p.shots[i].start, p.shots[i].points.first().cloned())).unwrap();
    call(app, "cinematic.scrub", json!({"name": scene, "tick": start}));
    app.cinematics.picked = Some(Target::Shot(i, point));
    h.frames(app, 6).unwrap();
    for part in ["cine-own-in", "cine-own-lasts"] {
        assert!(h.scene.find(&format!("pane-cinematic-properties>{part}")).is_ok(), "{scene} shot {i}: {part}");
    }
    h.screenshot(app, 4, &super::frame_shots::out_dir().join(format!("cine-{tag}-shot-edit.png"))).unwrap();
    true
}
#[test]
fn the_cinematics_page_on_the_discs_scenes_and_a_map_with_none() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(iso) = disc() else { return };
    let dir = std::env::temp_dir().join(format!("h2studio-cine-shots-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let mut maps = vec!["01b_spacestation", "08b_deltacontrol", "mainmenu"];
    maps.extend(NO_SCENES);
    let paths = extract(&iso, &dir, &maps);
    let _ = std::fs::create_dir_all(super::frame_shots::out_dir());
    let Some(mut h) = super::gate::renderer([1600.0, 1000.0], 1.0) else { return };

    // 01b's intro.
    let mut app = open(&mut h, &dir, paths[0].as_deref().expect("01b_spacestation on the disc"));
    let names = scenes(&app);
    eprintln!("01b_spacestation scenes: {names:?}");
    // The level's intro is its first scene with shots (`x02_scene_01`):
    // the helpers listed before it (`end_segment`, the fades) have none.
    let intro = names
        .iter()
        .find(|n| app.cinematic_select(n).is_ok() && app.cinematics.piece().is_some_and(|p| !p.shots.is_empty()))
        .expect("01b has a scene with shots")
        .clone();
    shoot(&mut h, &mut app, &intro, "01b-intro", 1);
    // 08b: the first scene that plays in a BSP of its caller's.
    let mut app = open(&mut h, &dir, paths[1].as_deref().expect("08b_deltacontrol on the disc"));
    let names = scenes(&app);
    let mut found = None;
    for n in &names {
        if app.cinematic_select(n).is_ok()
            && app.cinematics.piece().is_some_and(|p| !p.shots.is_empty())
            && let Some(bsp) = app.cinematic_scene_bsp()
            && bsp != 0
        {
            found = Some((n.clone(), bsp));
            break;
        }
    }
    eprintln!("08b_deltacontrol scenes: {names:?}; in another BSP: {found:?}");
    let (scene, _) = found.expect("an 08b scene plays in another BSP");
    shoot(&mut h, &mut app, &scene, "08b-bsp", 0);
    let mut edited = shoot_editable(&mut h, &mut app, "08b");
    // Else the main menu's flythrough, which cuts between camera points.
    if !edited && let Some(menu) = paths[2].as_deref() {
        let mut app = open(&mut h, &dir, menu);
        edited = shoot_editable(&mut h, &mut app, "mainmenu");
    }
    assert!(edited, "no camera_set shot to show the editable rows on");

    // A map with no scenes: the page draws and asserts nothing.
    let none = paths[3..].iter().flatten().next().expect("a multiplayer map on the disc");
    let mut app = open(&mut h, &dir, none);
    assert!(scenes(&app).is_empty(), "{none:?} has no scenes");
    h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join("cine-no-scenes.png")).unwrap();

    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}
