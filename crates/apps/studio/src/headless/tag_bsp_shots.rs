//! A real BSP's Tag data (docs/apps/studio/editor-tags.md, "The form"): a
//! multiplayer map from the disc, its structure BSP on Tag data with
//! **Structure leaves** (thousands of elements) open as a table, at 1440
//! and 900 wide: the page's top, the table, then the shown element's
//! fields under it.
//! Without the disc it passes without a look. One PNG each in
//! `<temp>/studio-frame-shots/`
//! (`tagdata-bsp-leaves-<w>.png`, `tagdata-bsp-leaves-<w>-picked.png` down
//! the form,
//! `tagdata-bsp-top-<w>.png`), and a sound's Wave tab (`tag-wave-<w>.png`).
//! Needs `disc/halo2.iso` or `$H2_DISC`.
use super::*;
use crate::app::{Action, App, Doc, ToolKind};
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
            lens: "data".into(),
            selection: None,
            scope: crate::app::frame::Scope::Everywhere,
        });
        h.frames(&mut app, 2).unwrap();
        if app.front_doc() != Some(Doc::Tag(id)) {
            app.dispatch(Action::OpenDoc(Doc::Tag(id)));
        }
        h.frames(&mut app, 4).unwrap();
        let w = size[0] as u32;
        h.screenshot(&mut app, 4, &shots.join(format!("tagdata-bsp-top-{w}.png"))).unwrap();

        // The leaves list, by its label, focused through the navigation.
        let view = call(&mut app, "tag.view", json!({"tag": id.0}));
        let rows = view["rows"].as_array().cloned().unwrap_or_default();
        let leaves = rows
            .iter()
            .find(|r| r["label"].as_str() == Some("Structure leaves"))
            .and_then(|r| r["path"].as_str().map(str::to_owned))
            .unwrap_or_else(|| {
                let labels: Vec<&str> = rows.iter().filter_map(|r| r["label"].as_str()).collect();
                panic!("no Structure leaves row: {labels:?}")
            });
        call(&mut app, "tag.view", json!({"field": leaves}));
        // Open: its table and the shown element's fields under it.
        let mut settings = h.studio.tags.panel.settings.clone();
        settings.form.set_open(id, &leaves, true);
        h.studio.tags.panel.set_settings(settings);
        h.frames(&mut app, 6).unwrap();
        assert!(h.scene.find("table-columns").is_ok(), "{w}: 8,895 leaves open as a table");
        h.screenshot(&mut app, 4, &shots.join(format!("tagdata-bsp-leaves-{w}.png"))).unwrap();
        let table = call(&mut app, "tag.table", json!({"tag": id.0, "path": leaves}));
        eprintln!("{name}: {w} wide, leaves {}", table["count"]);

        // Down the form: the element's fields under the table.
        if let Some(form) = app.tag_views.live.drawn.form {
            h.mouse([(form[0] + form[2]) * 0.5, form[3] - 40.0], false);
            h.step(&mut app, &crate::script::Step::Wheel(-5.0)).unwrap();
        }
        h.frames(&mut app, 6).unwrap();
        h.screenshot(&mut app, 4, &shots.join(format!("tagdata-bsp-leaves-{w}-picked.png"))).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

/// A real sound's Wave tab (docs/apps/studio/tag-editing.md, "Tabs"): its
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
            if h.scene.find("##sound-wave").is_ok() {
                break;
            }
            h.frames(&mut app, 1).unwrap();
        }
        let w = size[0] as u32;
        assert!(h.scene.find("##tag-tab-wave").is_ok(), "{w}: a sound opens on Wave");
        assert!(h.scene.find("##sound-wave").is_ok(), "{w}: {name}'s waveform is drawn");
        // The permutations are a table's rows; only speech has the Lines
        // pane; each take's full-scale samples and clipped runs.
        let info = app.sound_info(id).unwrap();
        let rows = app.sound_rows(id).unwrap();
        if rows.len() > 1 {
            assert!(h.scene.find("##sound-perm-0-0").is_ok(), "{w}: the Permutations table's first row");
        }
        let speech = crate::ui::sound::is_dialogue(&info, &rows);
        if !speech {
            assert!(h.scene.find("##sound-line-new").is_err(), "{w}: class {} is not speech: no Lines pane", info.class);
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
