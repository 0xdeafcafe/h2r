//! A multiplayer map from the disc, its Structure summary and Form with
//! **Structure leaves** (thousands of elements) open as a table, at 1440
//! and 900 wide: the page's top, the table, then the shown element's
//! fields under it.
//! Without the disc it passes without a look. One PNG each in
//! `<temp>/studio-frame-shots/`
//! (`tag-bsp-summary-<w>.png`, `tagdata-bsp-top-<w>.png`,
//! `tagdata-bsp-leaves-<w>.png`, `tagdata-bsp-leaves-<w>-picked.png`),
//! and a sound's Wave view (`tag-wave-<w>.png`).
//! Needs `disc/halo2.iso` or `$H2_DISC`.
use super::*;
use crate::app::{Action, App, Doc, ToolKind};
use crate::script::{Button, Step};
use serde_json::{Value, json};

/// Maps tried in order; the first on the disc is used.
const MAPS: [&str; 3] = ["burial_mounds", "lockout", "midship"];

/// The disc image the disc tests read.
fn disc() -> Option<std::path::PathBuf> {
    let iso = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
    iso.exists().then_some(iso)
}

/// The first of [`MAPS`] on the disc, and `shared.map`, copied into `dir`.
fn extract(iso: &std::path::Path, dir: &std::path::Path) -> std::path::PathBuf {
    let mut disc = xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(iso).unwrap())).unwrap();
    for extra in ["maps/shared.map", "maps/single_player_shared.map"] {
        if let Ok(e) = disc.find(extra) {
            let name = extra.rsplit('/').next().unwrap();
            std::fs::write(dir.join(name), disc.read(&e).unwrap()).unwrap();
        }
    }
    for name in MAPS {
        if let Ok(e) = disc.find(&format!("maps/{name}.map")) {
            let path = dir.join(format!("{name}.map"));
            std::fs::write(&path, disc.read(&e).unwrap()).unwrap();
            return path;
        }
    }
    panic!("none of {MAPS:?} on the disc");
}

fn call(app: &mut App, method: &str, params: Value) -> Value {
    crate::api::Api::new().call(app, method, params).unwrap_or_else(|e| panic!("{method}: {e:?}"))
}

#[test]
fn a_bsps_structure_leaves_open_as_a_table_at_1440_and_900() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(iso) = disc() else { return };
    let dir = std::env::temp_dir().join(format!("h2studio-bsp-shots-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = extract(&iso, &dir);
    let shots = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&shots);
    for size in [[1440.0, 900.0], [900.0, 640.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { break };
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map.clone()));
        app.dispatch(Action::SetTool(ToolKind::Tags));
        app.frame.world_beside = Some(false);
        h.frames(&mut app, 4).unwrap();
        // A real map may read on a worker: frames until its tags are in.
        for _ in 0..600 {
            if app.tags.tags().iter().any(|t| t.group == map::FourCC(*b"sbsp")) {
                break;
            }
            h.frames(&mut app, 1).unwrap();
        }
        let bsp = app.tags.tags().iter().find(|t| t.group == map::FourCC(*b"sbsp")).map(|t| (t.id, t.name.clone()));
        let (id, name) = bsp.expect("the map has a structure BSP");
        let key = ::tags::repo::TagKey::new(map::FourCC(*b"sbsp"), &name);
        app.frame.chain.restore(None);
        app.frame.chain.hop(crate::app::frame::Link {
            address: crate::app::graph::Address::tag(&key),
            lens: "primary".into(),
            selection: None,
            scope: crate::app::frame::Scope::Everywhere,
        });
        h.frames(&mut app, 2).unwrap();
        if app.front_doc() != Some(Doc::Tag(id)) {
            app.dispatch(Action::OpenDoc(Doc::Tag(id)));
        }
        h.frames(&mut app, 4).unwrap();
        let w = size[0] as u32;
        for id in ["###tag-lens", "###tag-reach", "###bsp-open-geometry", "###bsp-frame"] {
            assert!(h.scene.find(id).is_ok(), "{w}: Structure has {id}");
        }
        h.screenshot(&mut app, 4, &shots.join(format!("tag-bsp-summary-{w}.png"))).unwrap();
        let click = |name: &str| Step::Click(name.into(), Button::Left);
        if h.scene.find("###tag-lens-1").is_ok() {
            h.step(&mut app, &click("###tag-lens-1")).unwrap();
        } else {
            h.step(&mut app, &click("###tag-lens")).unwrap();
            h.step(&mut app, &click("###menu-tag-lens-1")).unwrap();
        }
        h.frames(&mut app, 4).unwrap();
        h.scene.find("win:###screen-tag").expect("the structure's form");
        assert!(app.tag_tab_shown(id).is_some_and(|s| s.tab == "data"), "{w}: the BSP is on Form");
        h.screenshot(&mut app, 4, &shots.join(format!("tagdata-bsp-top-{w}.png"))).unwrap();

        let leaves = "structure_leaves";
        let list = super::tagdata_3::list_key(&app, id, leaves).expect("the leaves list");
        call(&mut app, "tag.view", json!({"tag": id.0, "field": leaves}));
        // The block opens as a list. Switch to a table in its menu.
        call(&mut app, "tag.form", json!({"tag": id.0, "open": [leaves]}));
        h.frames(&mut app, 6).unwrap();
        if !h.studio.tags.panel.settings.form.table(id, leaves).table {
            h.step(&mut app, &click(&format!("##{list}-more"))).unwrap();
            h.step(&mut app, &click("###menu-list-table")).unwrap();
        }
        crate::probe::want(vec!["##table-filter".into(), "##table-jump".into()]);
        h.frames(&mut app, 3).unwrap();
        crate::probe::want(Vec::new());
        for control in ["##table-filter", "##table-jump", "###table-columns"] {
            assert!(h.scene.find(control).is_ok(), "{w}: leaves table has {control}");
        }
        h.screenshot(&mut app, 4, &shots.join(format!("tagdata-bsp-leaves-{w}.png"))).unwrap();
        let table = call(&mut app, "tag.table", json!({"tag": id.0, "path": leaves}));
        eprintln!("{name}: {w} wide, leaves {}", table["count"]);

        // Pick a different leaf, then focus its cluster below the table.
        h.step(&mut app, &click("##row1")).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(h.studio.tags.panel.settings.form.element(id, leaves), 1);
        let cluster = "structure_leaves[1].cluster";
        call(&mut app, "tag.view", json!({"tag": id.0, "field": cluster}));
        h.frames(&mut app, 6).unwrap();
        assert!(h.studio.tags.panel.drawn.iter().any(|row| row.path == cluster));
        h.screenshot(&mut app, 4, &shots.join(format!("tagdata-bsp-leaves-{w}-picked.png"))).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

/// A real sound's Wave view, with its
/// facts in a grid on the document's edge, the waveform, the transport,
/// at 1440 and 900 wide (`tag-wave-<w>.png`).
#[test]
fn a_real_sounds_wave_tab_at_1440_and_900() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(iso) = disc() else { return };
    let dir = std::env::temp_dir().join(format!("h2studio-wave-shots-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = extract(&iso, &dir);
    let shots = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&shots);
    for size in [[1440.0, 900.0], [900.0, 640.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { break };
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map.clone()));
        app.dispatch(Action::SetTool(ToolKind::Tags));
        app.frame.world_beside = Some(false);
        h.frames(&mut app, 4).unwrap();
        let sound = map::FourCC(*b"snd!");
        for _ in 0..600 {
            if app.tags.tags().iter().any(|t| t.group == sound) {
                break;
            }
            h.frames(&mut app, 1).unwrap();
        }
        // A weapon's sound, a short one with a shape to see.
        let pick = {
            let sounds: Vec<_> = app.tags.tags().iter().filter(|t| t.group == sound).collect();
            let weapon = sounds.iter().find(|t| t.name.contains("weapons") && t.name.contains("fire"));
            weapon.or(sounds.first()).map(|t| (t.id, t.name.clone()))
        };
        let (id, name) = pick.expect("the map has a sound");
        let key = ::tags::repo::TagKey::new(sound, &name);
        app.frame.chain.restore(None);
        app.frame.chain.hop(crate::app::frame::Link {
            address: crate::app::graph::Address::tag(&key),
            lens: "primary".into(),
            selection: None,
            scope: crate::app::frame::Scope::Everywhere,
        });
        h.frames(&mut app, 2).unwrap();
        if app.front_doc() != Some(Doc::Tag(id)) {
            app.dispatch(Action::OpenDoc(Doc::Tag(id)));
        }
        // The read runs on a worker: frames until the waveform is drawn.
        for _ in 0..600 {
            if h.scene.find("###sound-wave-clip-1").is_ok() {
                break;
            }
            h.frames(&mut app, 1).unwrap();
        }
        let w = size[0] as u32;
        assert!(h.scene.find("win:###screen-sound").is_ok(), "{w}: a sound opens on Wave");
        h.scene.find("tools-sound>##tag-head-more").expect("tag actions on the Sound toolbar");
        assert!(h.scene.find("###sound-wave-clip-1").is_ok(), "{w}: {name}'s waveform is drawn");
        // The permutations are a table's rows; only speech is offered a new
        // pane; each take's full-scale samples and clipped runs.
        let info = app.sound_info(id).unwrap();
        let rows = app.sound_rows(id).unwrap();
        if rows.len() > 1 {
            assert!(h.scene.find("##sound-perm-0-0").is_ok(), "{w}: the Permutations table's first row");
        }
        let speech = crate::ui::sound::is_dialogue(&info, &rows);
        if !speech {
            assert!(h.scene.find("sound-new-line").is_err(), "{w}: class {} is not speech: no new line", info.class);
        }
        for r in &rows {
            if let Ok(l) = &r.levels {
                eprintln!(
                    "{name} [{}.{}]: peak {:.1} dBFS, {} samples at full scale, {} clipped runs",
                    r.range, r.permutation, l.peak_dbfs, l.clipped, l.clip_runs
                );
            }
        }
        eprintln!("{name}: {w} wide, class {}, flags {:#06x}", info.class, info.flags);
        h.screenshot(&mut app, 4, &shots.join(format!("tag-wave-{w}.png"))).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}
