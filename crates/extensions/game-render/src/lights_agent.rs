//! `sim.lights` (docs/extensions/agent/agent-api-checks.md, "sim.lights"):
//! the live dynamic lights, read now from the guest's lights array
//! (`[0x4e030c]`, `0x110` bytes an element) and from the sim's own light
//! table (`sim_objects::store::LIGHTS`, through `sim_bridge::world::lights`).
//!
//! Each guest light gives the fields the light walk and the frame's light
//! pass read: its flags, definition, creation tick, owner and marker
//! parent, world position, bounds, radius, intensity, weight and colours.
//! `in_store` says whether the sim's table holds the same handle: the two
//! copies agree at every tick boundary, so a light in one and not the
//! other is a seam that lost a write. The answer takes no parameters.

use agent_proto::{RpcError, code};
use engine::render::light::{self, LightRecord, RECORD_SIZE};
use engine::render::light_gather::history::{self, HistoryRow};
use engine::render::light_gather::visible;
use guest_layout::datum::DatumArray;
use guest_layout::GuestMemory;
use serde_json::{Value, json};

/// The agent method.
pub const METHOD: &str = agent_proto::method::SIM_LIGHTS;

/// Offsets the sim's record update writes (`sim_objects::lights::record::at`).
const INTENSITY: usize = 0xc4;
const WEIGHT: usize = 0xd0;
const RADIUS: usize = 0xec;
/// The visible-light gather's inputs (`0x00132a30`, `0x000c3140`): the
/// pass stamp, the first cluster reference word.
const STAMP: usize = 0x0c;
const CLUSTER: usize = 0x48;
/// The sphere the frame's light fields measure the camera's distance to
/// (`0x000c12d0`): centre `+0x28`, radius `+0x34`, written by the link.
const VIEW_CENTRE: usize = 0x28;
const VIEW_RADIUS: usize = 0x34;
/// Flag bits (`sim_objects::lights::flag`).
const ACTIVE: u16 = 2;
const LINKED: u16 = 8;
/// The scenario placement index the placement constructor writes
/// (`0x000c05b2`); the other two constructors write -1.
const PLACEMENT: usize = 0x08;

/// Which constructor made a light, from what each leaves in the record:
/// `placed` (`0x000c0520`, a scenario light placement, flag 4), `object`
/// (`0x000c0230`, an object's attachment: the owner `+0x4c`) or `effect`
/// (`0x000c0350`, an effect's light part, no owner; a marker parent when
/// the effect is on an object).
fn source(r: &LightRecord) -> &'static str {
    if r.flags & light::flags::PLACED != 0 {
        "placed"
    } else if !r.driver_object.is_none() {
        "object"
    } else {
        "effect"
    }
}

fn f(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(b[off..off + 4].try_into().expect("four bytes"))
}

fn handle(v: u32) -> Value {
    if v == u32::MAX { Value::Null } else { json!(format!("{v:#010x}")) }
}

/// The main view's light ranking as it last left a light: its row of the
/// view's history (`0x005234e8`, `0x0004ac30`'s order, the draw order),
/// the faded weight, and whether that weight is above the draw threshold
/// (`[0x0045dc58]`, `native_lights::view`'s filter).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ranked {
    pub row: usize,
    pub weight: f32,
    pub priority: f32,
    pub root_owner: u32,
    /// Definition bit 20: a row the one-per-owner cut keeps.
    pub keep: bool,
    pub drawn: bool,
}

/// One guest light and what the gather made of it.
#[derive(Clone, Debug)]
pub struct GuestLight {
    pub handle: u32,
    pub record: LightRecord,
    /// Whether the light reference list of its cluster (`+0x48`) names it,
    /// the list the visible-light gather walks (`None`: no cluster, or the
    /// lists did not read).
    pub listed: Option<bool>,
    /// `0x00031590`'s verdict (`visible::candidate_verdict`): `candidate`,
    /// or the test that drops it (`active` left out: its `+0x100` is the
    /// frame's); `None` when it did not read.
    pub candidate: Option<&'static str>,
    /// Its row of the main view's history, `None` when it holds none.
    pub ranked: Option<Ranked>,
}

/// One guest light as JSON.
fn light_json(l: &GuestLight, in_store: Option<bool>) -> Value {
    let (h, r, listed) = (l.handle, &l.record, l.listed);
    let b = &r.raw[..];
    json!({
        "handle": format!("{h:#010x}"),
        "slot": h & 0xffff,
        "flags": r.flags,
        "active": r.flags & ACTIVE != 0,
        "linked": r.flags & LINKED != 0,
        "timed": r.flags & light::flags::TIMED != 0,
        "source": source(r),
        "placement": (r.flags & light::flags::PLACED != 0)
            .then(|| i32::from_le_bytes(b[PLACEMENT..PLACEMENT + 4].try_into().expect("four bytes"))),
        "definition": handle(r.definition.0),
        "created_tick": r.created_tick,
        "owner": handle(r.driver_object.0),
        "parent": handle(r.parent_object.0),
        "marker": r.parent_marker,
        "position": r.position,
        "forward": r.forward,
        "bounds_centre": r.bounds_centre,
        "bounds_radius": r.bounds_radius,
        "radius": f(b, RADIUS),
        "intensity": f(b, INTENSITY),
        "weight": f(b, WEIGHT),
        "colour_a": r.colour_a,
        "colour_b": r.colour_b,
        "shadow": r.shadow_scalar,
        "visible_weight": r.visible_weight,
        "stamp": u32::from_le_bytes(b[STAMP..STAMP + 4].try_into().expect("four bytes")),
        "cluster": u16::from_le_bytes(b[CLUSTER..CLUSTER + 2].try_into().expect("two bytes")),
        "listed": listed,
        "view_centre": [f(b, VIEW_CENTRE), f(b, VIEW_CENTRE + 4), f(b, VIEW_CENTRE + 8)],
        "view_radius": f(b, VIEW_RADIUS),
        "in_store": in_store,
        "host": host_json(h),
        "candidate": l.candidate,
        "ranked": l.ranked.map(|k| json!({
            "row": k.row,
            "weight": k.weight,
            "priority": k.priority,
            "root_owner": handle(k.root_owner),
            "keep": k.keep,
            "drawn": k.drawn,
        })),
    })
}

/// The draw threshold the ranked weights are compared with (`[0x0045dc58]`).
const DRAW_THRESHOLD: u32 = 0x0045_dc58;

/// The main view's history rows (view 0), and the draw threshold.
fn ranking(m: &dyn GuestMemory) -> Option<(Vec<HistoryRow>, f32)> {
    let history = history::History::decode(m, history::LIGHTS).ok()?;
    Some((history.rows().to_vec(), m.f32(DRAW_THRESHOLD).ok()?))
}

fn ranked(rows: &[HistoryRow], threshold: f32, handle: u32) -> Option<Ranked> {
    let (row, r) = rows.iter().enumerate().find(|(_, r)| r.visible.light == handle)?;
    let weight = f32::from_bits(r.weight);
    Some(Ranked {
        row,
        weight,
        priority: f32::from_bits(r.visible.priority),
        root_owner: r.visible.root_owner,
        keep: r.visible.keep != 0,
        drawn: weight > threshold,
    })
}

/// The guest's live lights, by slot. `None` with no map (no array) or an
/// array that is not the lights'.
pub fn guest_lights(m: &dyn GuestMemory) -> Option<Vec<GuestLight>> {
    let ranking = ranking(m);
    let ptr = m.u32(light::ARRAY_POINTER).ok().filter(|&p| p != 0)?;
    let array = DatumArray::at(ptr);
    let header = array.header(m).ok()?;
    if header.element_size != RECORD_SIZE as i32 {
        return None;
    }
    let mut out = Vec::new();
    for index in 0..header.high_water.max(0) {
        let Ok(Some(h)) = array.handle_of(m, index) else { continue };
        let Ok(addr) = array.element_addr(m, index) else { continue };
        let mut bytes = [0u8; RECORD_SIZE];
        if m.read(addr, &mut bytes).is_err() {
            continue;
        }
        // A free slot keeps its bytes; its salt word is zero.
        if h.0 >> 16 == 0 {
            continue;
        }
        let record = LightRecord::parse(&bytes);
        let cluster = u16::from_le_bytes([bytes[CLUSTER], bytes[CLUSTER + 1]]);
        let listed = (cluster != u16::MAX)
            .then(|| scene_extract::lights::gather::read_world_why(m, &[cluster]).ok())
            .flatten()
            .and_then(|w| w.refs.get(&cluster).map(|refs| refs.contains(&h.0)));
        let candidate = visible::candidate_verdict(m, addr).ok();
        let ranked = ranking.as_ref().and_then(|(rows, threshold)| ranked(rows, *threshold, h.0));
        out.push(GuestLight { handle: h.0, record, listed, candidate, ranked });
    }
    Some(out)
}

/// The guest's active lights as `world.pick` names them: each one's handle,
/// origin, what made it (`placed`, `object`, `effect`), its placement,
/// owner and marker, and its `ligh` tag's name by tag index (`name`). Only
/// the records are read, not the gather's verdicts `sim.lights` adds.
pub fn picked_lights(m: &dyn GuestMemory, name: &dyn Fn(u32) -> Option<String>) -> Vec<agent_proto_render::PickedLight> {
    let Some(ptr) = m.u32(light::ARRAY_POINTER).ok().filter(|&p| p != 0) else {
        return Vec::new();
    };
    let array = DatumArray::at(ptr);
    let Ok(header) = array.header(m) else {
        return Vec::new();
    };
    if header.element_size != RECORD_SIZE as i32 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for index in 0..header.high_water.max(0) {
        let Ok(Some(h)) = array.handle_of(m, index) else { continue };
        let Ok(addr) = array.element_addr(m, index) else { continue };
        let mut bytes = [0u8; RECORD_SIZE];
        // A free slot keeps its bytes; its salt word is zero.
        if h.0 >> 16 == 0 || m.read(addr, &mut bytes).is_err() {
            continue;
        }
        let r = LightRecord::parse(&bytes);
        if r.flags & ACTIVE == 0 {
            continue;
        }
        let placed = r.flags & light::flags::PLACED != 0;
        out.push(agent_proto_render::PickedLight {
            handle: h.0,
            position: r.position,
            definition: (!r.definition.is_none()).then(|| name(r.definition.0 & 0xffff)).flatten(),
            source: source(&r),
            placement: placed.then(|| i32::from_le_bytes(bytes[PLACEMENT..PLACEMENT + 4].try_into().expect("four bytes"))),
            owner: (!r.driver_object.is_none()).then_some(r.driver_object.0)
                .or_else(|| (!r.parent_object.is_none()).then_some(r.parent_object.0)),
            marker: r.parent_marker.map(u32::from),
        });
    }
    out
}

/// One glow light as `sim.lights`' `glow` row: source `glow`, the object
/// that glows and which of its model's glowing regions, where the light
/// is, how far it reaches, the region's area, its colour at full weight and
/// its fade weight (docs/engine/native-render/lighting/glow-lights.md).
#[cfg(feature = "desktop-runtime")]
fn glow_json(view: u8, g: &render_bridge::native_lights::glow::Glow) -> Value {
    if g.handle == u32::MAX {
        return json!({
            "source": "structure", "view": view, "bsp": handle(g.definition), "shader": handle(g.model),
            "region": g.region, "position": g.origin, "radius": g.radius, "area": g.area,
            "colour": g.colour, "strength": g.strength, "weight": g.weight,
        });
    }
    json!({
        "source": "glow",
        "view": view,
        "object": format!("{:#010x}", g.handle),
        "definition": handle(g.definition),
        "model": handle(g.model),
        "region": g.region,
        "position": g.origin,
        "radius": g.radius,
        "area": g.area,
        "colour": g.colour,
        "strength": g.strength,
        "weight": g.weight,
    })
}

/// One emitted light as a `sim.lights` `glow` row: source `plasma`,
/// `shield_hit` or `shield_pop`, the object (the bolt or the shielded
/// unit), where the light is, its reach, colour at full weight and fade
/// weight (docs/engine/native-render/lighting/emitted-lights.md).
#[cfg(feature = "desktop-runtime")]
fn emitted_json(view: u8, e: &render_bridge::native_lights::emitters::Emitted) -> Value {
    json!({
        "source": e.kind.name(),
        "view": view,
        "object": format!("{:#010x}", e.handle),
        "definition": handle(e.definition),
        "position": e.origin,
        "radius": e.radius,
        "colour": e.colour,
        "weight": e.weight,
    })
}

/// The renderer-made lights the last frames drew, as `sim.lights`' `glow`
/// rows: the glow lights, then the emitted lights. None under Retail;
/// none of a kind with its param (`glow.lights`, `emitted.lights`) off.
#[cfg(feature = "desktop-runtime")]
pub fn glow_rows() -> Vec<Value> {
    let glow = render_bridge::native_lights::glow::published();
    let emitted = render_bridge::native_lights::emitters::published();
    glow.iter()
        .map(|(view, g)| glow_json(*view, g))
        .chain(emitted.iter().map(|(view, e)| emitted_json(*view, e)))
        .collect()
}

/// No renderer, no glow lights.
#[cfg(not(feature = "desktop-runtime"))]
pub fn glow_rows() -> Vec<Value> {
    Vec::new()
}

/// What the light host made of light `handle` the last frame it was
/// handed one (`render_bridge::native_lights::outcome`), as `sim.lights`'
/// `host`: `null` for a light the host was never handed (not drawn by the
/// ranking, or no native renderer).
#[cfg(feature = "desktop-runtime")]
pub fn host_json(handle: u32) -> Value {
    let Some(o) = render_bridge::native_lights::outcome::of(handle) else {
        return Value::Null;
    };
    let stages: Vec<Value> = o
        .stages
        .iter()
        .map(|s| {
            json!({
                "draws": s.draws,
                "origin": s.origin,
                "radius": s.radius,
                "implementation": s.implementation,
                "gel": s.gel.map(|g| format!("{g:#010x}")),
                "result": s.result,
                "passes": s.passes,
                "parts": s.parts.map(|p| json!({
                    "met": p.met,
                    "planned": p.planned,
                    "refused": p.refused,
                    "pending": p.pending,
                    "objects": p.objects,
                })),
                "record": s.record,
            })
        })
        .collect();
    json!({
        "view": o.view,
        "branch": o.branch,
        "why": o.why,
        "flags": o.flags,
        "definition_byte": o.definition_byte,
        "vehicle": o.vehicle,
        "stages": stages,
    })
}

/// No renderer, no host.
#[cfg(not(feature = "desktop-runtime"))]
pub fn host_json(_: u32) -> Value {
    Value::Null
}

/// `sim.lights`' answer from the guest's lights, the handles the sim's
/// table holds (`None` when it was not read) and the glow lights' rows
/// ([`glow_rows`]).
pub fn answer(
    params: &Value,
    guest: Option<Vec<GuestLight>>,
    store: Option<Vec<u32>>,
    tick: Option<u32>,
    glow: Vec<Value>,
) -> Result<Value, RpcError> {
    if !params.is_null() && !params.as_object().is_some_and(|p| p.is_empty()) {
        return Err(RpcError::new(code::INVALID_PARAMS, format!("{METHOD} takes no parameters")));
    }
    let Some(guest) = guest else {
        return Err(RpcError::new(code::UNAVAILABLE, "no lights array (no map loaded)"));
    };
    let lights: Vec<Value> = guest
        .iter()
        .map(|l| light_json(l, store.as_ref().map(|s| s.contains(&l.handle))))
        .collect();
    let store_only: Option<Vec<String>> = store.as_ref().map(|s| {
        s.iter().filter(|h| !guest.iter().any(|l| l.handle == **h)).map(|h| format!("{h:#010x}")).collect()
    });
    Ok(json!({
        "tick": tick,
        "count": lights.len(),
        "lights": lights,
        "store_count": store.as_ref().map(Vec::len),
        "store_only": store_only,
        "glow_count": glow.len(),
        "glow": glow,
    }))
}

/// The handles the sim's light table holds now.
pub fn store_handles() -> Vec<u32> {
    let shared = sim_bridge::world::lights();
    let t = sim_bridge::world::lock_lights(&shared);
    t.iter().map(|(h, _)| h.raw()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::render::light::layout as at;

    fn record(flags: u16, x: f32) -> LightRecord {
        let mut b = [0u8; RECORD_SIZE];
        b[at::SALT..at::SALT + 2].copy_from_slice(&0xe97du16.to_le_bytes());
        b[at::FLAGS..at::FLAGS + 2].copy_from_slice(&flags.to_le_bytes());
        b[at::DRIVER_OBJECT..at::DRIVER_OBJECT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        b[at::POSITION..at::POSITION + 4].copy_from_slice(&x.to_le_bytes());
        b[RADIUS..RADIUS + 4].copy_from_slice(&2.5f32.to_le_bytes());
        b[at::VISIBLE_WEIGHT..at::VISIBLE_WEIGHT + 4].copy_from_slice(&0.75f32.to_le_bytes());
        LightRecord::parse(&b)
    }

    #[test]
    fn a_light_reads_its_fields_and_whether_the_sims_table_holds_it() {
        let ranked = Ranked { row: 1, weight: 0.0, priority: 2.0, root_owner: 0xe100_0003, keep: false, drawn: false };
        let guest = vec![
            GuestLight { handle: 0xe97d_0001, record: record(1 | ACTIVE | LINKED, 3.0), listed: Some(true), candidate: Some("candidate"), ranked: Some(ranked) },
            GuestLight { handle: 0xe97e_0002, record: record(1, 4.0), listed: None, candidate: Some("owner"), ranked: None },
        ];
        let v = answer(&Value::Null, Some(guest), Some(vec![0xe97d_0001, 0xe980_0005]), Some(9), Vec::new()).unwrap();
        assert_eq!(v["count"], 2);
        assert_eq!(v["lights"][0]["handle"], "0xe97d0001");
        assert_eq!(v["lights"][0]["active"], true);
        assert_eq!(v["lights"][0]["linked"], true);
        assert_eq!(v["lights"][0]["owner"], Value::Null);
        assert_eq!(v["lights"][0]["position"][0], 3.0);
        assert_eq!(v["lights"][0]["radius"], 2.5);
        assert_eq!(v["lights"][0]["in_store"], true);
        assert_eq!(v["lights"][0]["visible_weight"], 0.75);
        assert_eq!(v["lights"][0]["listed"], true);
        assert_eq!(v["lights"][1]["listed"], Value::Null);
        assert_eq!(v["lights"][1]["in_store"], false);
        assert_eq!(v["store_only"], json!(["0xe9800005"]));
        assert_eq!((v["lights"][0]["candidate"].as_str(), v["lights"][1]["candidate"].as_str()), (Some("candidate"), Some("owner")));
        assert_eq!(
            v["lights"][0]["ranked"],
            json!({"row": 1, "weight": 0.0, "priority": 2.0, "root_owner": "0xe1000003", "keep": false, "drawn": false})
        );
        assert_eq!(v["lights"][1]["ranked"], Value::Null);
        assert!(answer(&json!({"x": 1}), None, None, None, Vec::new()).is_err());
        assert!(answer(&Value::Null, None, None, None, Vec::new()).is_err());
    }

    #[test]
    fn a_light_names_the_constructor_that_made_it() {
        // Coagulation's one placed dynamic light: placement 12, the
        // underwater frustum (live, active, placed, linked).
        let mut placed = *record(1 | ACTIVE | light::flags::PLACED | LINKED, 105.4).raw;
        placed[PLACEMENT..PLACEMENT + 4].copy_from_slice(&12i32.to_le_bytes());
        // A weapon's muzzle-flash attachment, dark: live only, an owner.
        let mut attached = *record(1, 0.0).raw;
        attached[at::DRIVER_OBJECT..at::DRIVER_OBJECT + 4].copy_from_slice(&0xe170_0004u32.to_le_bytes());
        let guest = vec![
            GuestLight { handle: 0xe96c_0000, record: LightRecord::parse(&placed), listed: Some(true), candidate: Some("candidate"), ranked: None },
            GuestLight { handle: 0xe96d_0001, record: LightRecord::parse(&attached), listed: None, candidate: Some("candidate"), ranked: None },
            GuestLight { handle: 0xe96e_0002, record: record(1, 0.0), listed: None, candidate: Some("candidate"), ranked: None },
        ];
        let v = answer(&Value::Null, Some(guest), None, None, Vec::new()).unwrap();
        assert_eq!(v["lights"][0]["source"], "placed");
        assert_eq!(v["lights"][0]["placement"], 12);
        assert_eq!(v["lights"][1]["source"], "object");
        assert_eq!(v["lights"][1]["placement"], Value::Null);
        assert_eq!(v["lights"][1]["owner"], "0xe1700004");
        assert_eq!(v["lights"][1]["active"], false);
        assert_eq!(v["lights"][2]["source"], "effect");
    }

    #[cfg(feature = "desktop-runtime")]
    #[test]
    fn a_glow_light_lists_with_source_glow() {
        use render_bridge::native_lights::glow::Glow;
        let camo = Glow {
            handle: 0xe1a0_0012,
            definition: 0xe200_0100,
            model: 0xe300_0200,
            region: 0,
            origin: [106.0, -108.0, 2.0],
            radius: 1.8,
            area: 0.12,
            colour: [0.2, 0.45, 1.0],
            strength: 0.4,
            weight: 1.0,
        };
        let v = answer(&Value::Null, Some(Vec::new()), None, None, vec![glow_json(0, &camo)]).unwrap();
        assert_eq!(v["glow_count"], 1);
        let row = &v["glow"][0];
        assert_eq!(row["source"], "glow");
        assert_eq!(row["object"], "0xe1a00012");
        let patch = glow_json(0, &Glow { handle: u32::MAX, ..camo });
        assert_eq!(patch["source"], "structure");
        assert!(patch.get("object").is_none());
        assert_eq!(patch["shader"], row["model"]);
        assert_eq!(row["position"], json!([106.0, -108.0, 2.0]));
        assert_eq!(row["colour"][2], 1.0);
        assert_eq!((row["region"].as_u64(), row["area"].as_f64().map(|a| (a * 100.0).round())), (Some(0), Some(12.0)));
    }

    #[cfg(feature = "desktop-runtime")]
    #[test]
    fn an_emitted_light_lists_with_its_kind_as_source() {
        use render_bridge::native_lights::emitters::{Emitted, Kind};
        let bolt = Emitted {
            kind: Kind::Plasma,
            handle: 0xe1b0_0040,
            definition: 0xe200_0300,
            origin: [1.0, 2.0, 3.0],
            radius: 1.5,
            colour: [0.08, 1.0, 0.06],
            weight: 1.0,
        };
        let pop = Emitted { kind: Kind::ShieldPop, weight: 0.5, ..bolt };
        let v = answer(&Value::Null, Some(Vec::new()), None, None, vec![emitted_json(0, &bolt), emitted_json(1, &pop)]).unwrap();
        assert_eq!(v["glow_count"], 2);
        assert_eq!(v["glow"][0]["source"], "plasma");
        assert_eq!(v["glow"][0]["object"], "0xe1b00040");
        assert_eq!(v["glow"][1]["source"], "shield_pop");
        assert_eq!(v["glow"][1]["view"], 1);
        assert_eq!(v["glow"][1]["weight"], 0.5);
    }

    /// A light the host was handed lists the branch it took and each stage
    /// it tried, with the parts met and the GPU record.
    #[cfg(feature = "desktop-runtime")]
    #[test]
    fn a_light_lists_what_the_host_made_of_it() {
        use render_bridge::native_lights::outcome::{self, Outcome, Parts, Stage};
        let handle = 0xe9b7_7f4b;
        let stage = Stage {
            draws: "spot",
            origin: [1.0, 2.0, 3.0],
            radius: 9.5,
            implementation: Some(3),
            gel: Some(0xfffe_fffe),
            result: "drawn".into(),
            parts: Some(Parts { met: 4, planned: 2, refused: 1, pending: 0, objects: 3 }),
            passes: 3,
            record: None,
        };
        outcome::record(handle, Outcome {
            view: 0,
            branch: "headlight",
            why: None,
            flags: 0,
            definition_byte: 0,
            vehicle: Some(true),
            stages: vec![stage],
        });
        outcome::record_gpu(handle, "spot", "drawn 6".into());
        let guest = vec![GuestLight { handle, record: record(1 | ACTIVE, 0.0), listed: None, candidate: Some("candidate"), ranked: None }];
        let v = answer(&Value::Null, Some(guest), None, None, Vec::new()).unwrap();
        let host = &v["lights"][0]["host"];
        assert_eq!(host["branch"], "headlight");
        assert_eq!(host["vehicle"], true);
        assert_eq!(host["stages"][0]["gel"], "0xfffefffe");
        assert_eq!(host["stages"][0]["parts"]["met"], 4);
        assert_eq!(host["stages"][0]["passes"], 3);
        assert_eq!(host["stages"][0]["record"], "drawn 6");
        outcome::clear();
    }
}
