//! Placed water in the game (docs/engine/native-render/water.md, "Placed
//! water"): the loader's side of a package's `water` items
//! (`level_packs::water_authored`).
//!
//! The BSP load reads the package stack for the map ([`lay`]) and lays each
//! surface into the level's water pack, before the pack is bound: the
//! Halo 3 pack read from the data root, or the pack lifted from a Halo 2
//! BSP's water shaders (`native_water_h2`). So the surfaces draw as the
//! level's own water does, under its looks, and a load with no `water`
//! item is the level as it was, under every lighting: whose water a level's
//! own is drawn as is a style in the map's `water` item.
//!
//! Water with a mesh of its own (`level_packs::water_sheets`) is laid after
//! the rectangles (`level_water::sheets`), each body under a look made from its
//! document's numbers.
//!
//! `water.reload` rereads nothing itself: the load does, so asking for one
//! is a reload of the active BSP's world that keeps the old world drawing
//! until the new one is ready (`native_map_work::reload_bsp_swap`). It
//! answers [`state`], which `water.state` also answers: the looks the
//! level's own water has (what an author may name), what the last load laid
//! and what it left out.
pub(crate) mod inlets;
pub(crate) mod interaction;

pub(crate) use level_water::surfaces::water_maps;
use level_water::Pictures;
use level_water::light::{self, Baked};
use level_water::sea::Open;
use level_water::shore::Ground;
use level_water::styles;
use level_water::surfaces;
use std::sync::{Arc, Mutex};
use level_packs::texture_pack::Texture;

use level_packs::water_authored::{self as authored, Appended};
use level_packs::water_pack::{Look, Pack};
use serde_json::{Value, json};

/// What the last load of a BSP did with the package's water.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The map the load was for, bare.
    pub map: String,
    /// The looks the level's own water has, by name.
    pub looks: Vec<String>,
    built_in: Arc<[surfaces::BuiltIn]>,
    /// The surfaces the packages gave.
    pub placed: usize,
    /// The surfaces laid into the level's water.
    pub added: usize,
    /// The surfaces left out, each with why.
    pub skipped: Vec<String>,
    /// `<package>:<source>` of each item read.
    pub from: Vec<String>,
    /// Why a package or an item did not read.
    pub problems: Vec<String>,
    /// Which of Halo 3's maps were made in code for its water here, and why.
    pub stood_in: Option<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The placed water of `map`: the package stack under the data root, or
/// nothing with no data root.
pub fn read(map: &str) -> authored::Resolved {
    match crate::native_map::data_root() {
        Some(root) => authored::resolve_under(&root, map),
        None => authored::Resolved::default(),
    }
}

/// Lays the placed water of `map` into `pack` (which may have no looks or
/// surfaces: a level with no water of its own), `plain` making the look
/// every level offers. Records [`state`] and logs what was left out and
/// what did not read, once a load. Water with no painted shore gets one from
/// `ground`.
pub fn lay(map: &str, pack: &mut Pack, plain: &dyn Fn() -> Look, ground: &Ground) -> (Appended, Vec<Texture>) {
    let (done, extra, ..) = lay_with_mesh(map, pack, plain, ground, None);
    (done, extra)
}

/// Keep the same immutable triangles for Studio picking and for contacts
/// with this particular BSP. A background reload can replace STATE early.
/// `baked` samples the level's baked light, where some of the water asks for it.
/// `built.sea` stays only where the pack has the level's open sea: the guest
/// draws it everywhere else.
pub(crate) fn lay_h2(
    map: &str,
    built: &mut crate::native_water_h2::Built,
    ground: &Ground,
    baked: &dyn Fn() -> Baked,
) -> Option<interaction::Interactions> {
    let (_, extra, rows, by_its_sky) = lay_with_mesh(map, &mut built.pack, &crate::native_water_h2::plain_look, ground, built.sea.as_ref());
    if !rows.iter().any(surfaces::BuiltIn::is_sea_replaced) {
        built.sea = None;
    }
    built.textures.textures.extend(extra);
    if light::is_wanted(built, by_its_sky) {
        light::lay(built, &baked(), by_its_sky);
    }
    interaction::Interactions::bind(built, rows)
}

/// What was laid, its maps, the level's own water as it is listed, and whether
/// the level has a sky of its own that its sheets are lit by. `sea` is its
/// open sea as the tags have it.
fn lay_with_mesh(
    map: &str,
    pack: &mut Pack,
    plain: &dyn Fn() -> Look,
    ground: &Ground,
    sea: Option<&Open>,
) -> (Appended, Vec<Texture>, Arc<[surfaces::BuiltIn]>, bool) {
    let found = read(map);
    let looks: Vec<String> = pack.looks.iter().map(|l| l.name.clone()).collect();
    let mut pictures = crate::native_map::data_root().map_or_else(Pictures::none, |root| Pictures::imported(&root));
    let (done, built_in, extra) = surfaces::apply_from(pack, &found.doc, plain, Some(ground), sea, &mut pictures);
    level_water::split(pack);
    let stood_in = pictures.why();
    if let Some(why) = &stood_in {
        logging::warn!(target: "native_world", "the water of {map}: {why}");
    }
    for why in found.problems.iter().chain(&done.skipped) {
        logging::warn!(target: "native_world", "placed water of {map}: {why}");
    }
    if done.added > 0 {
        logging::info!(target: "native_world", "placed water of {map}: {} surfaces laid into the level's water", done.added);
    }
    let built_in: Arc<[_]> = built_in.into();
    *held() = Some(State {
        map: level_packs::lightmap_recipe::level_key(map),
        looks,
        built_in: Arc::clone(&built_in),
        placed: found.doc.surfaces.len() + found.doc.sheets.len(),
        added: done.added,
        skipped: done.skipped.clone(),
        from: found.from,
        problems: found.problems,
        stood_in,
    });
    (done, extra, built_in, found.doc.sky.is_some())
}

/// Records a load that has no water pack to lay into (the level's world
/// does not draw water at all): nothing is laid, the looks are none.
pub fn none(map: &str) {
    let found = read(map);
    *held() = Some(State {
        map: level_packs::lightmap_recipe::level_key(map),
        looks: Vec::new(),
        built_in: Arc::default(),
        placed: found.doc.surfaces.len() + found.doc.sheets.len(),
        added: 0,
        skipped: Vec::new(),
        from: found.from,
        problems: found.problems,
        stood_in: None,
    });
}

/// What the last load did, as the methods answer it. `loaded` is false
/// before any BSP loaded.
pub fn state() -> Value {
    describe(held().as_ref())
}

fn describe(current: Option<&State>) -> Value {
    match current {
        Some(s) => json!({
            "loaded": true,
            "map": s.map,
            "looks": s.looks,
            "built_in": s.built_in.iter().map(|row| row.json()).collect::<Vec<_>>(),
            "plain": authored::PLAIN,
            "placed": s.placed,
            "added": s.added,
            "skipped": s.skipped,
            "from": s.from,
            "problems": s.problems,
            "stood_in": s.stood_in,
        }),
        None => json!({"loaded": false, "built_in": [], "plain": authored::PLAIN, "looks": [], "placed": 0, "added": 0, "skipped": [], "from": [], "problems": [], "stood_in": null}),
    }
}

/// `water.state` (docs/extensions/agent/agent-api.md, "water"): [`state`].
pub fn state_method(params: Value) -> Result<Value, agent_proto::RpcError> {
    if params.is_null() || params.as_object().is_some_and(|o| o.is_empty()) {
        return Ok(state());
    }
    let bad = || agent_proto::RpcError::new(agent_proto::code::INVALID_PARAMS,
        "water.state takes a ray with origin and nonzero dir, each three finite numbers");
    let ray = params.get("ray").filter(|_| params.as_object().is_some_and(|o| o.len() == 1)).ok_or_else(bad)?;
    let point = |field: &str| serde_json::from_value::<[f32;3]>(ray[field].clone()).ok()
        .filter(|v| v.iter().all(|n| n.is_finite())).ok_or_else(bad);
    let origin = point("origin")?;
    let dir = point("dir")?;
    if dir == [0.;3] { return Err(bad()); }
    let guard = held();
    let mut out = describe(guard.as_ref());
    out["hit"] = guard.as_ref().map_or(Value::Null, |s| surfaces::pick(&s.built_in,origin,dir));
    Ok(out)
}

/// `water.reload`: the active BSP's world is loaded again, so the water the
/// packages hold now is the level's, and the world drawn now stays until
/// the new one is complete. Answers [`state`] as it was when asked, with
/// `reloading` true. Refuses with no BSP loaded.
pub fn reload(params: Value) -> Result<Value, agent_proto::RpcError> {
    use agent_proto::{RpcError, code};
    no_params("water.reload", &params)?;
    if held().is_none() {
        return Err(RpcError::new(code::UNAVAILABLE, "no BSP is loaded: start a level first"));
    }
    render_bridge::native_map_work::reload_bsp_swap();
    logging::info!(target: "native_world", "water.reload: reloading the world for its placed water");
    let mut v = state();
    v["reloading"] = json!(true);
    Ok(v)
}

fn no_params(method: &str, params: &Value) -> Result<(), agent_proto::RpcError> {
    if params.as_object().is_some_and(|o| !o.is_empty()) {
        return Err(agent_proto::RpcError::new(agent_proto::code::INVALID_PARAMS, format!("{method} takes no params")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use level_packs::water_pack::{MAPS, MapRef, Options, param};

    fn look(name: &str) -> Look {
        Look {
            name: name.into(),
            options: Options { global_shape: 0, foam: 0, reflection: 0, refraction: 0, bank_alpha: 0, watercolor: 0, no_dynamic_lights: false, cube_reflection: false },
            params: [0.0; param::COUNT],
            maps: [MapRef::default(); MAPS],
        }
    }

    /// With no data root (a test process boots none) a load lays nothing
    /// and records the level's looks.
    #[test]
    fn a_load_with_no_packages_lays_nothing_and_records_the_looks() {
        let mut pack = Pack { structure_checksum: 1, looks: vec![look("lake")], surfaces: Vec::new(), underwater: Vec::new(), ripples: None };
        let (done, _) = lay("maps\\Coagulation.map", &mut pack, &|| look(authored::PLAIN), &Ground::default());
        assert_eq!(done, Appended::default());
        let s = state();
        assert_eq!((s["loaded"].clone(), s["map"].clone(), s["looks"].clone()), (json!(true), json!("coagulation"), json!(["lake"])));
    }

    #[test]
    fn the_methods_validate_parameters_and_are_registered() {
        assert!(state_method(json!({"ray":{"origin":[0,0,1],"dir":[0,0,0]}})).is_err());
        assert!(state_method(json!({"ray":{"origin":[0,0,1],"dir":[0,0,-1]}})).is_ok());
        assert!(state_method(json!({"x": 1})).is_err());
        assert!(reload(json!({"x": 1})).is_err());
        assert_eq!(agent_proto::method::WATER_STATE, "water.state");
        assert_eq!(agent_proto::method::WATER_RELOAD, "water.reload");
        let methods = include_str!("../../game/src/agent_methods.rs");
        assert!(methods.contains("agent.add_method(method::WATER_STATE, Access::Read, crate::native_water_authored::state_method)"), "water.state is registered");
        assert!(methods.contains("agent.add_method(method::WATER_RELOAD, Access::Act, crate::native_water_authored::reload)"), "water.reload is registered");
    }
}
