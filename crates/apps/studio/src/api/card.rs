//! `card.*`: Halo 1 levels' menu pictures, rendered from their card
//! cameras (docs/games/h1/level-cards.md).
//!
//! `card.render` builds the level from the tag store under its native
//! sandbox (`workspace::card::build_native`), opens the built map as the
//! source, and draws the card's camera offscreen through `view.snapshot`'s
//! renderer, the level alone (Art layers, no labels) at 880x828. With no
//! wgpu adapter it answers `NO_GPU`; nothing else stands in for the
//! picture. `h2 h1 cards` calls it on `h2-editor --serve`. `halo2` names the
//! Halo 2 disc the built map takes its `default.xbe` and shared maps from.

use std::path::PathBuf;

use scenario_edit::layers::Preset;
use scenario_edit::native_view::Lighting;
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use workspace::card::{self, CARD_SIZE, CardCamera, LevelKind};

use super::view::{Gpu, draw, size_param};
use super::{P, Reply, err};
use crate::App;
use crate::app::Action;

fn kind_name(k: Option<LevelKind>) -> Value {
    match k {
        Some(LevelKind::Campaign) => json!("campaign"),
        Some(LevelKind::Multiplayer) => json!("multiplayer"),
        None => Value::Null,
    }
}

fn camera_json(c: &CardCamera) -> Value {
    let mut v = json!({ "level": c.level, "eye": c.eye, "fov": c.fov });
    match c.aim {
        card::Aim::LookAt(t) => v["look_at"] = json!(t),
        card::Aim::Angles { yaw, pitch } => {
            v["yaw"] = json!(yaw);
            v["pitch"] = json!(pitch);
        }
    }
    if let Some(l) = &c.lighting {
        v["lighting"] = json!(l);
    }
    v
}

fn store_of(app: &App, p: &P) -> Result<PathBuf, agent_proto::RpcError> {
    Ok(p.opt_str("store")?.map_or_else(|| app.tags_root(), PathBuf::from))
}

/// `card.list`: every card of the game's set, whether the store has its
/// level, and where `h2 h1 cards` writes its picture.
pub fn list(app: &mut App, p: &P) -> Reply {
    let _ = m::CARD_LIST;
    let store = store_of(app, p)?;
    let data = app.data_root();
    let set = crate::app::assets::read_set(&data).loaded();
    let (cards, problems) = card::cards_of(&set);
    let rows: Vec<Value> = cards
        .iter()
        .map(|c| {
            let (kind, store_error) = match card::store_kind(&store, &c.level) {
                Ok(k) => (k, None),
                Err(e) => (None, Some(e)),
            };
            let mut row = json!({
                "level": c.level,
                "kind": kind_name(kind),
                "in_store": kind.is_some(),
                "destinations": kind.map(|k| card::destinations(&data, &c.level, k)).unwrap_or_default(),
                "camera": camera_json(c),
            });
            if let Some(e) = store_error {
                row["store_error"] = json!(e);
            }
            row
        })
        .collect();
    Ok(json!({ "store": store, "cards": rows, "problems": problems }))
}

/// `card.render`: one level's picture (see the module).
pub fn render(gpu: &Gpu, app: &mut App, p: &P) -> Reply {
    let _ = m::CARD_RENDER;
    let level = p.str("level")?.to_ascii_lowercase();
    let store = store_of(app, p)?;
    let size = size_param(p, CARD_SIZE)?;
    let set = crate::app::assets::read_set(&app.data_root()).loaded();
    let camera = match p.get("camera") {
        Some(v) => CardCamera::from_json(v).map_err(|e| err(code::INVALID_PARAMS, e))?,
        None => {
            let (cards, _) = card::cards_of(&set);
            cards.into_iter().find(|c| c.level == level).ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!("no card for {level} in the game's packages (content/halo1/cards/{level}.card.yaml); pass camera"),
                )
            })?
        }
    };
    let lighting = match camera.lighting.as_deref() {
        None => Lighting::Game,
        Some(id) => Lighting::from_id(id).ok_or_else(|| {
            let ids: Vec<_> = Lighting::ALL.iter().map(|l| l.id()).collect();
            err(code::INVALID_PARAMS, format!("lighting: one of {}, not {id}", ids.join(", ")))
        })?,
    };
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir().join("cards").join(format!("{level}.png")),
    };
    super::docs::outside_git(&out)?;
    // The level as the game builds it on load, kept beside the pictures.
    let (built, kind) = card::build_native(&store, &set, &level).map_err(|e| err(code::FAILED, e))?;
    let map_path = studio_proto::output_dir().join("cards").join(format!("{level}.map"));
    if let Some(dir) = map_path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    std::fs::write(&map_path, &built.bytes)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", map_path.display())))?;
    // The built map sits alone in the cache: its scene palette comes from
    // the Halo 2 disc's `default.xbe`, and the Halo 2 tags it carries read
    // their pixels from the disc's shared maps.
    if let Some(disc) = p.opt_str("halo2")? {
        app.set_halo2_fallback(Some(PathBuf::from(disc)));
    }
    app.perform(Action::OpenSource(map_path.clone()), p.bool("discard")?)
        .map_err(super::scenario::refused)?;
    super::scenario::open(app)?;
    let mut layers = app.layers.clone();
    layers.apply(Preset::Art);
    if layers != app.layers {
        app.perform(Action::SetLayers(layers), false).map_err(super::scenario::refused)?;
    }
    if app.lighting != lighting {
        app.perform(Action::SetLighting(lighting), false).map_err(super::scenario::refused)?;
    }
    let orbit = camera.orbit();
    let mut cam = *app.session.camera();
    cam.target = orbit.target;
    cam.yaw = orbit.yaw;
    cam.pitch = orbit.pitch;
    cam.distance = orbit.distance;
    cam.fov_y = orbit.fov_y;
    cam.exact = None;
    let (width, height) = draw(gpu, app, &cam, size, &out, false)?;
    let mut reply = json!({
        "path": out,
        "width": width,
        "height": height,
        "level": level,
        "kind": kind_name(kind),
        "map": map_path,
        "camera": camera_json(&camera),
    });
    if let Some(e) = native_errors(app) {
        reply["native_errors"] = e;
    }
    Ok(reply)
}

/// The BSPs whose native world did not load, when any did not: a card
/// drawn without them is named, not passed off as the level.
fn native_errors(app: &App) -> Option<Value> {
    let errors = app.session.native_errors();
    (!errors.is_empty()).then(|| {
        errors
            .iter()
            .map(|(i, why)| json!({ "bsp": i, "why": why }))
            .collect()
    })
}
