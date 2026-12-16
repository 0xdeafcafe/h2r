//! The World viewport's picture is opaque in every Lighting look
//! (docs/apps/studio/editor-scenario.md, the Game view's alpha): the game's
//! frame keeps its own data in the colour's alpha, which the ImGui image
//! and a PNG reader take as opacity. `view.snapshot` of lockout in each look,
//! one PNG each in `<temp>/studio-frame-shots/world-alpha/`.
use std::path::{Path, PathBuf};

use super::*;
use crate::app::{Action, App};

fn disc() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    std::env::var_os("H2_DISC").map_or_else(|| root.join("disc/halo2.iso"), PathBuf::from)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_world_viewport_is_opaque_in_every_look() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("world-alpha");
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else {
        return;
    };
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(disc()));
    app.dispatch(Action::SelectMap("lockout".into()));
    h.frames(&mut app, 6).unwrap();
    let dir = super::frame_shots::out_dir().join("world-alpha");
    std::fs::create_dir_all(&dir).unwrap();
    let mut api = crate::api::Api::new();
    let mut translucent = Vec::new();
    for look in ["game", "flat", "lightmap", "lightmap_density", "collision"] {
        api.call(&mut app, studio_proto::method::VIEW_LIGHTING, serde_json::json!({"mode": look})).expect("view.lighting");
        let out = dir.join(format!("lockout-{look}.png"));
        let params = serde_json::json!({"out": out.display().to_string(), "size": [640, 360]});
        let got = api.call(&mut app, studio_proto::method::VIEW_SNAPSHOT, params).expect("view.snapshot");
        eprintln!("world shot: {} {}", out.display(), got["picture"]);
        let ([w, hh], rgba) = crate::play::vr::read_png(&out.display().to_string()).unwrap();
        let alphas: Vec<u8> = rgba.chunks_exact(4).map(|p| p[3]).filter(|&a| a != 255).collect();
        let (min, mean) = (alphas.iter().copied().min(), alphas.iter().map(|&a| f64::from(a)).sum::<f64>() / alphas.len().max(1) as f64);
        eprintln!("{look}: {w}x{hh}, {} pixels under alpha 255 (min {min:?}, mean {mean:.1})", alphas.len());
        assert_eq!(got["picture"]["game"], true, "{look}: the level is the game renderer's: {got}");
        if !alphas.is_empty() {
            translucent.push(format!("{look}: {} pixels, min {min:?}", alphas.len()));
        }
    }
    assert!(translucent.is_empty(), "the World viewport's picture is opaque in every look: {translucent:?}");
}
