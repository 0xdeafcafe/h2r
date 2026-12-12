//! Halo 3 effects (`effe`) as Halo 2 effects: the parts Halo 2 can play
//! from Halo 3's own data, every other part named (docs/games/h3/weapons.md,
//! "Effects and sounds").
//!
//! | Halo 3 `effe` (`h3_map` `defs/effe.txt`) | Halo 2 `effe` (`tags::defs` `effe.txt`) |
//! |---|---|
//! | `loop_start_event_index` | `loop_start_event` |
//! | `looping_sound` (an `lsnd`, offered to the part closure) | `looping_sound` naming the converted `lsnd` |
//! | `locations` marker names | `locations` `marker` |
//! | event skip fraction, delay and duration bounds | the same |
//! | a part naming a `snd!` | a part of type `snd!` naming the stored sound ([`Part::Kept`]) |
//! | a part naming a `jpt!` | a part of type `jpt!` naming the converted damage effect |
//! | part environment, location, velocity, cone, angular velocity, radius modifier, scale bits | the same fields |
//! | a part naming a `lens` | a part of type `lens` naming the converted lens flare ([`lens`]) |
//! | a part naming a `ligh` | a part of type `ligh` naming the converted light ([`light`]) |
//! | a part naming a `decs` | a part of type `deca` naming the converted decal ([`decal`]) |
//! | a part naming a `proj` | a part of type `obje` naming the converted projectile (a firebomb's sibling projectiles) |
//! | a part naming a `sefc` (area screen effect) | a part of type `sefc` naming the converted screen effect ([`screen_effect`]), which the native post pass plays |
//! | a part naming a `rwrd` (water ripple; [`convert_in`] with `beams`) | a part of type `deca` naming Halo 2's retail water ripple decal ([`RIPPLE_DECAL`]) |
//! | a part naming a `beam` ([`convert_in`] with `beams`) | a part of type `obje` naming a projectile that carries the beam's contrails ([`beam_projectile`], [`contrail`]) |
//!
//! A planned particle system ([`convert_with`], [`crate::particles`]) is
//! written as a Halo 2 particle system of the event.
//!
//! A beam is drawn as Halo 2's contrail because Halo 2's effect parts play
//! none (the part switch handles damage, object, sound, decal, light, lens
//! flare and character parts): the part makes a projectile with no model, and
//! the projectile trails the contrail ([`BEAM_LOSS`] names what it loses).
//!
//! Left out, named: parts of other kinds (contrails,
//! particles' objects, light volumes, beams when the caller does not offer
//! them, screen effects (other than area screen effects), shield
//! impacts, water ripples when the caller does not offer them), particle systems when none are
//! planned (Halo 3's `prt3` is not Halo 2's), accelerations (they move particles only), the
//! conical distribution and Halo 3's part flags. An effect
//! with no part Halo 2 plays is not written ([`Effect::parts`] is 0): the
//! slot that names it stays empty.

use h3_map::tag::Struct;
use h3_map::{FourCc, TagId as H3Id};
use h1_objects::rebuild::{AttachmentSpec, object_effects};
use h1_store::Refs;
use map::build::Block;
use map::{FourCC, TagId};
use frame_scene::decal::ADDITIVE_LAYER;
use tags::defs::{self, Defs, Record, StructDef, Val};
use tags::repo::TagKey;

use crate::arsenal::{self, Num};
use crate::{Result, invalid, particles};

/// What became of one part's tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Kept: the Halo 2 group and the converted tag's key.
    Kept(FourCC, TagKey),
    /// Left out, and why.
    Lost(String),
}

/// A converted effect.
#[derive(Debug, Clone)]
pub struct Effect {
    pub root: Block,
    pub refs: Refs,
    /// The parts written, over every event.
    pub parts: usize,
    /// What the effect does not carry.
    pub losses: Vec<String>,
}

/// The Halo 3 groups a part may keep: a sound, a damage effect, a light, a
/// lens flare ([`lens`]), a decal system (written as a part of type `deca`,
/// [`decal`]), an area screen effect (a part of type `sefc`,
/// [`screen_effect`]) and a projectile (a part of type `obje`, [`type_group`]).
/// Every other kind is a named loss ([`lost_kind`]).
pub const KEPT_GROUPS: [&str; 7] = ["snd!", "jpt!", "ligh", "lens", "decs", "proj", "sefc"];

/// Halo 2's retail water ripple decal: the stand-in of a Halo 3 render water
/// ripple part (`rwrd`), whose ripple the engine's water draws where an
/// effect makes a decal at the surface (`water::ripple::note_contact`).
pub const RIPPLE_DECAL: &str = "effects\\decals\\ripples\\water_ripples";

/// The loss line of a ripple part given [`RIPPLE_DECAL`].
pub const RIPPLE_STAND_IN: &str = "a render water ripple is Halo 2's own water ripple decal (by design: Halo 2 has no ripple definition, so the ripple's size, rate and sweeteners are Halo 2's retail decal's)";

/// A Halo 2 part's `type_group` for the kept group `g`: an object (a
/// projectile) is `obje` with its own group in the reference; every other
/// part names its group (docs/formats/tags/effects.md, part `+8`).
pub fn type_group(g: FourCC) -> FourCC {
    if g.0 == *b"proj" { FourCC(*b"obje") } else { g }
}

/// Why a Halo 3 part of `group` is left out.
pub fn lost_kind(group: &str) -> String {
    let what = match group {
        "ligh" => "a light",
        "decs" => "a decal system",
        "cntl" => "a contrail system: drawn only as the contrail of a projectile that attaches the effect",
        "ltvl" => "a light volume system",
        "beam" => "a beam system",
        "sefc" => "an area screen effect",
        "shit" => "a shield impact",
        "rwrd" => "a render water ripple",
        "lens" => "a lens flare",
        "char" => "a character",
        _ => "an object or a kind Halo 2's effect parts do not take",
    };
    format!("part {group} left out: {what}")
}

fn h2_def() -> &'static StructDef {
    Defs::builtin().group(FourCC(*b"effe")).expect("a Halo 2 effe definition")
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| invalid(format!("effe {path}: {e}")))
}

fn floats2(s: &Struct, name: &str) -> [f32; 2] {
    let f = s.floats(name).unwrap_or(&[]);
    [f.first().copied().unwrap_or(0.0), f.get(1).copied().unwrap_or(0.0)]
}

/// Converts the Halo 3 effect `s` (its typed root). `markers` are its
/// locations' marker names, in order (string ids resolved by the caller);
/// `part` converts the tag a part names, by group, or says why not.
pub fn convert(s: &Struct, markers: &[String], part: &mut dyn FnMut(FourCc, H3Id) -> Part) -> Result<Effect> {
    convert_with(s, markers, part, None)
}

/// [`convert`], with each event's particle systems planned
/// ([`particles::Planned`], per event, per system, in the effect's order):
/// a planned system is written as a Halo 2 particle system, one left out
/// is named. With `None` every particle system is left out, counted.
pub fn convert_with(
    s: &Struct,
    markers: &[String],
    part: &mut dyn FnMut(FourCc, H3Id) -> Part,
    planned: Option<&particles::Planned>,
) -> Result<Effect> {
    convert_in(s, markers, &mut |group, datum, _| part(group, datum), planned, false)
}

/// What a part's closure may need to know of the event it is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartCx {
    /// The event's duration, seconds (the middle of its bounds, at least
    /// one tick): how long a beam of that event lives.
    pub lifetime: f32,
}

/// A part's `camera_mode` for the first person alone (`effe.txt`).
const FIRST_PERSON_ONLY: i64 = 1;

/// [`convert_with`], giving `part` the event's [`PartCx`]. With `beams` the
/// closure is also offered each `beam` part (Halo 3's beam systems,
/// [`contrail`]), which it answers with the Halo 2 projectile that carries
/// the contrails ([`beam_projectile`]), by the group `proj`; a beam part
/// for the first person alone is left out, its third-person twin drawing
/// the same beam from the world marker.
pub fn convert_in(
    s: &Struct,
    markers: &[String],
    part: &mut dyn FnMut(FourCc, H3Id, PartCx) -> Part,
    planned: Option<&particles::Planned>,
    beams: bool,
) -> Result<Effect> {
    let d = h2_def();
    let mut r = defs::default_record(d);
    let mut losses = Vec::new();
    let mut refs = Refs::new();
    set(&mut r, "loop_start_event", Val::Int(s.int("loop_start_event_index").unwrap_or(-1)))?;
    let ld = d.child("locations").expect("effe locations");
    let mut locations = Vec::new();
    for m in markers {
        let mut x = defs::default_record(ld);
        set(&mut x, "marker", Val::text(m))?;
        locations.push(x);
    }
    set(&mut r, "locations", Val::Block(locations))?;
    let ed = d.child("events").expect("effe events");
    let pd = d.child("events.parts").expect("effe parts");
    let mut events = Vec::new();
    let mut kept = 0;
    let mut particles = 0;
    let mut lost_systems: Vec<Vec<String>> = Vec::new();
    for (i, e) in s.block("events").unwrap_or_default().iter().enumerate() {
        let mut x = defs::default_record(ed);
        set(&mut x, "skip_fraction", Val::Float(e.float("skip_fraction").unwrap_or(0.0)))?;
        set(&mut x, "delay_bounds", Val::floats(&floats2(e, "delay_bounds")))?;
        set(&mut x, "duration_bounds", Val::floats(&floats2(e, "duration_bounds")))?;
        let mut parts = Vec::new();
        for p in e.block("parts").unwrap_or_default() {
            let Some(t) = p.tag_ref("type").filter(|t| !t.datum.is_none()) else { continue };
            let group = t.group.to_string();
            let is_beam = beams && group == "beam";
            // A water ripple (`rwrd`) is offered with the beams: the caller answers with Halo 2's own
            // ripple decal ([`RIPPLE_DECAL`]).
            let is_ripple = beams && group == "rwrd";
            if !is_beam && !is_ripple && !KEPT_GROUPS.contains(&group.as_str()) {
                losses.push(format!("event {i}: {}", lost_kind(&group)));
                continue;
            }
            if is_beam && p.int("camera_mode") == Some(FIRST_PERSON_ONLY) {
                // The beam of a first-person-only part is the same beam its
                // third-person twin draws; left out with no twin it is a loss.
                let twin = e.block("parts").unwrap_or_default().iter().any(|q| {
                    q.int("camera_mode") != Some(FIRST_PERSON_ONLY) && q.tag_ref("type").is_some_and(|t| !t.datum.is_none() && t.group.to_string() == "beam")
                });
                losses.push(if twin {
                    format!("event {i}: part beam left out: first person only (by design: its third-person twin draws the same beam from the world marker, so Halo 2's first-person view shows it too)")
                } else {
                    format!("event {i}: part beam left out: first person only, and the event has no third-person beam to draw it")
                });
                continue;
            }
            let lifetime = middle(floats2(e, "duration_bounds")).max(h1_objects::particles::TICK);
            let (g, key) = match part(t.group, t.datum, PartCx { lifetime }) {
                Part::Kept(g, k) => (g, k),
                Part::Lost(why) => {
                    losses.push(format!("event {i}: part {group}: {why}"));
                    continue;
                }
            };
            if is_ripple {
                losses.push(format!("event {i}: part rwrd: {RIPPLE_STAND_IN}"));
            }
            let mut y = defs::default_record(pd);
            set(&mut y, "create_in", Val::Int(p.int("create_in").unwrap_or(0)))?;
            set(&mut y, "location", Val::Int(p.int("location_index").unwrap_or(0)))?;
            set(&mut y, "type_group", Val::Int(u32::from_be_bytes(type_group(g).0).into()))?;
            set(&mut y, "reference", Val::tag(g, refs.id(&key)))?;
            set(&mut y, "velocity_bounds", Val::floats(&floats2(p, "velocity_bounds")))?;
            set(&mut y, "velocity_cone_angle", Val::Float(p.float("velocity_cone_angle").unwrap_or(0.0)))?;
            set(&mut y, "angular_velocity_bounds", Val::floats(&floats2(p, "angular_velocity_bounds")))?;
            set(&mut y, "radius_modifier_bounds", Val::floats(&floats2(p, "radius_modifier_bounds")))?;
            // Bits 0 to 5 name the same scaled values in both games.
            set(&mut y, "a_scales", Val::Int(p.int("a_scales_values").unwrap_or(0) & 0x3f))?;
            set(&mut y, "b_scales", Val::Int(p.int("b_scales_values").unwrap_or(0) & 0x3f))?;
            parts.push(y);
        }
        kept += parts.len();
        let count = e.block("particle_systems").map_or(0, <[Struct]>::len);
        let mut systems = Vec::new();
        match planned.and_then(|p| p.get(i)) {
            None => particles += count,
            Some(plan) => {
                let duration = (floats2(e, "duration_bounds")[0] + floats2(e, "duration_bounds")[1]) * 0.5;
                for (j, one) in plan.iter().enumerate() {
                    match one {
                        Ok(spec) => {
                            lost_systems.push(spec.lost.clone());
                            let id = refs.id(&spec.prt3);
                            let movement = spec.movement.as_ref().map(|k| refs.id(k));
                            systems.push(particles::system_record(spec, id, movement, duration).map_err(|e| invalid(format!("effe particle system: {e}")))?);
                        }
                        Err(why) => losses.push(format!("event {i}: particle system {j} left out: {why}")),
                    }
                }
            }
        }
        if !systems.is_empty() {
            if floats2(e, "duration_bounds")[1] < h1_objects::particles::TICK {
                set(&mut x, "duration_bounds", Val::floats(&[h1_objects::particles::TICK; 2]))?;
            }
            kept += systems.len();
            set(&mut x, "particle_systems", Val::Block(systems))?;
        }
        set(&mut x, "parts", Val::Block(parts))?;
        events.push(x);
    }
    if let Some(l) = particles::losses_of(&lost_systems) {
        losses.push(l);
    }
    if let Some(l) = particles::design_losses_of(&lost_systems) {
        losses.push(l);
    }
    if particles > 0 {
        losses.push(format!("{particles} particle systems left out: no Halo 2 particle stems were given to convert Halo 3's prt3 on (no smoke, sparks or flash sprites)"));
    }
    if let Some(t) = s.tag_ref("looping_sound").filter(|t| !t.datum.is_none()) {
        // The `lsnd` is offered to the closure like any part's tag; Halo 2's `effe` names it at
        // `looping_sound`.
        match part(t.group, t.datum, PartCx { lifetime: 0.0 }) {
            Part::Kept(g, key) if g == FourCC(*b"lsnd") => {
                set(&mut r, "looping_sound", Val::tag(g, refs.id(&key)))?;
                // An effect that is only a looping sound is still one Halo 2 plays.
                kept += 1;
            }
            Part::Kept(g, _) => losses.push(format!("looping sound left out: the closure answered a {g:?}")),
            Part::Lost(why) => losses.push(format!("looping sound left out: {why}")),
        }
    }
    if s.block("conical_distribution").is_some_and(|b| !b.is_empty()) {
        losses.push("conical distribution left out".into());
    }
    set(&mut r, "events", Val::Block(events))?;
    let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok(Effect { root, refs, parts: kept, losses })
}

/// A converted decal.
#[derive(Debug, Clone)]
pub struct Decal {
    pub root: Block,
    /// The stand-in of the bitmap's key and of the next decal's.
    pub refs: Refs,
    pub losses: Vec<String>,
}

/// A decal a system with no lifespan lives for, seconds (Halo 2's usual).
pub const DECAL_LIFETIME: f32 = 30.0;
/// How many decals of one kind overlap when the system says none.
pub const DECAL_OVERLAP: i32 = 4;

fn middle(f: [f32; 2]) -> f32 {
    0.5 * (f[0] + f[1])
}

/// What one `decal_system` element's render method gives its Halo 2 `deca`:
/// the stored bitmap, the picks, the tint and what Halo 2's `deca` has no
/// field for.
#[derive(Clone, Debug, PartialEq)]
pub struct DecalLook {
    /// The stored `halo3\<path>.bitm` (`base_map`, else `alpha_map`).
    pub bitmap: TagKey,
    /// The render method's picks (`blend_mode`, `albedo`, `tinting`, ...).
    pub picks: Vec<(String, String)>,
    /// The colour the albedo is multiplied by (`albedo_color`, or `tint_color`
    /// when `tinting=fully_modulated`); `None` is white.
    pub tint: Option<[f32; 3]>,
    /// `clamp_angle` and `cull_angle`, degrees (clamp 0 and cull 90 restrict
    /// nothing).
    pub clamp: f32,
    pub cull: f32,
    /// `distance_fade_range`.
    pub fade: [f32; 2],
}

/// Halo 2 `deca.layer` of a Halo 3 `blend_mode` pick, and the loss when the
/// layer draws something else than the pick. The layers are the decal modes
/// the native pass draws (docs/engine/native-render/objects/native-decals.md,
/// "Effective render state"): 1 alpha blend, 2 double multiply, 3 multiply,
/// 4 max, 5 pre-multiplied, and [`ADDITIVE_LAYER`] (6), the host's additive
/// mode: a layer no retail `deca` carries (the disc's layers run 1 to 5), so
/// no retail decal changes. The layer-to-mode order is **S** (as the modes 1
/// to 5 are the five blends).
pub fn decal_layer(blend: &str) -> (u16, Option<&'static str>) {
    match blend {
        "double_multiply" => (2, None),
        "multiply" => (3, None),
        "pre_multiplied_alpha" => (5, None),
        "additive" => (ADDITIVE_LAYER, None),
        "opaque" => (1, Some("blend_mode=opaque: drawn alpha blended (Halo 2's deca has no opaque layer)")),
        _ => (1, None),
    }
}

/// Converts the Halo 3 decal system `s` (its typed root) to Halo 2 `deca`s,
/// one per `decal_system` element that has a look (`looks[i]` is element
/// `i`'s, `None` when its render method names no bitmap), chained by
/// `next_decal` in element order: `key_of(n)` is the key the `n`th deca of
/// the chain is written at (the first at the `decs` path). Each element's
/// radius, lifespan and decay ranges are the radius, lifetime and decay
/// bounds, `maximum_overlapping` the overlap, the `blend_mode` pick the
/// `layer` ([`decal_layer`]) and the tint both colour bounds. What the
/// `deca` has no field for (the other render method options, the clamp and
/// cull angles, the distance fade) is a named loss, `(by design: ...)`
/// where Halo 2's decal has no such thing. Halo 3 draws every element of a
/// system, so the chain does. The first deca carries the losses of the
/// system; an empty list means no element has a look.
pub fn decal(s: &Struct, looks: &[Option<DecalLook>], key_of: &dyn Fn(usize) -> TagKey) -> Result<Vec<Decal>> {
    let d = Defs::builtin().group(FourCC(*b"deca")).expect("a Halo 2 deca definition");
    let systems = s.block("decal_system").unwrap_or_default();
    if systems.is_empty() {
        return Err(invalid("decs: no decal_system element"));
    }
    let drawn: Vec<usize> = (0..systems.len()).filter(|&i| looks.get(i).is_some_and(Option::is_some)).collect();
    let mut out = Vec::new();
    for (n, &i) in drawn.iter().enumerate() {
        let (first, look) = (&systems[i], looks[i].as_ref().expect("a drawn element has a look"));
        let mut r = defs::default_record(d);
        let mut refs = Refs::new();
        let mut losses = Vec::new();
        let radius = floats2(first, "radius");
        let lifespan = floats2(first, "lifespan");
        let decay = floats2(first, "decay_time");
        let lifespan = if lifespan[1] > 0.0 { lifespan } else { [DECAL_LIFETIME; 2] };
        let overlap = s.int("maximum_overlapping").unwrap_or(0);
        let blend = look.picks.iter().find(|(c, _)| c == "blend_mode").map_or("alpha_blend", |(_, o)| o.as_str());
        let (layer, approx) = decal_layer(blend);
        let tint = look.tint.map_or([1.0; 3], |c| c.map(|x| x.clamp(0.0, 1.0)));
        set(&mut r, "layer", Val::Int(layer.into()))?;
        set(&mut r, "max_overlapping", Val::Int(if overlap > 0 { overlap } else { i64::from(DECAL_OVERLAP) }))?;
        set(&mut r, "radius", Val::floats(&radius))?;
        set(&mut r, "colour_lower", Val::floats(&tint))?;
        set(&mut r, "colour_upper", Val::floats(&tint))?;
        set(&mut r, "lifetime_bounds", Val::floats(&lifespan))?;
        set(&mut r, "decay_time_bounds", Val::floats(&decay))?;
        set(&mut r, "maximum_sprite_extent", Val::Float(16.0))?;
        set(&mut r, "bitmap", Val::tag(FourCC(*b"bitm"), refs.id(&look.bitmap)))?;
        if n + 1 < drawn.len() {
            set(&mut r, "next_decal", Val::tag(FourCC(*b"deca"), refs.id(&key_of(n + 1))))?;
        }
        if middle(radius) <= 0.0 {
            losses.push("radius 0: the decal is not visible".into());
        }
        losses.extend(approx.map(str::to_owned));
        if look.tint.is_some_and(|c| c.iter().any(|x| !(0.0..=1.0).contains(x))) {
            losses.push("tint above 1 or below 0: clamped (Halo 2's colour bounds are 0 to 1)".into());
        }
        for (category, option) in &look.picks {
            let carried = matches!(category.as_str(), "blend_mode" | "tinting");
            let plain = matches!(option.as_str(), "" | "none" | "off" | "leave" | "diffuse_only" | "default" | "pre_lighting");
            if !carried && !plain {
                losses.push(format!("{category}={option} (by design: Halo 2's deca draws its bitmap with a layer and colour bounds, not a shader with options)"));
            }
        }
        if look.clamp > 0.0 || look.cull < 90.0 {
            losses.push(format!("clamp angle {} and cull angle {} (by design: Halo 2's deca has no angle fields; its builder clips surfaces by its own angle test)", look.clamp, look.cull));
        }
        if look.fade[1] > 0.0 {
            losses.push(format!("distance fade {}..{} (by design: Halo 2's deca has no distance fade; it fades by its decay time)", look.fade[0], look.fade[1]));
        }
        let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
        out.push(Decal { root, refs, losses });
    }
    for i in (0..systems.len()).filter(|i| !drawn.contains(i)) {
        if let Some(first) = out.first_mut() {
            first.losses.push(format!("decal_system element {i}: its render method names no base_map or alpha_map bitmap, so it is not drawn"));
        }
    }
    Ok(out)
}

/// Halo 3 colour function bytes as a colour: the function's first colour
/// word (`+4`, alpha red green blue), or `None` when it is absent or black.
/// Not verified against a retail light (docs/games/h3/weapons.md, "Not verified").
pub fn function_colour(bytes: &[u8]) -> Option<[f32; 3]> {
    let w = bytes.get(4..8)?;
    let c = [w[1], w[2], w[3]];
    (c != [0, 0, 0]).then(|| c.map(|x| f32::from(x) / 255.0))
}

/// The colour a light with no readable colour function takes: a warm white.
pub const DEFAULT_LIGHT_COLOUR: [f32; 3] = [1.0, 0.85, 0.6];

/// A converted area screen effect.
#[derive(Debug, Clone)]
pub struct ScreenEffect {
    pub root: Block,
    pub losses: Vec<String>,
}

/// Converts the Halo 3 area screen effect `s` (`sefc`, its typed root) to
/// Halo 2's native `sefc` (`tag-defs-data` `sefc.txt`): every element with
/// its flags, reach, lifetime and grade numbers, and its three falloff
/// functions as Halo 2 mapping function blobs (the damage effect's player
/// response functions' kind). `strings` resolves a string id. A function of
/// a kind or length the blob does not convert is left empty (the effect
/// falls off by nothing there) and named.
pub fn screen_effect(s: &Struct, strings: &dyn Fn(u32) -> String) -> Result<ScreenEffect> {
    let d = Defs::builtin().group(FourCC(*b"sefc")).expect("a sefc definition");
    let ed = d.child("screen_effects").expect("sefc screen effects");
    let mut r = defs::default_record(d);
    let mut losses = Vec::new();
    let mut elements = Vec::new();
    for (k, e) in s.block("screen_effects").unwrap_or_default().iter().enumerate() {
        let mut x = defs::default_record(ed);
        let put = |x: &mut Record, name: &str, v: Val| x.set(name, v).map_err(|e| invalid(format!("sefc {name}: {e}")));
        let sid = e.int("name").unwrap_or(0) as u32;
        put(&mut x, "name", Val::text(&if sid == 0 { String::new() } else { strings(sid) }))?;
        put(&mut x, "flags", Val::Flags(e.int("flags").unwrap_or(0) as u32 & 0xf))?;
        for name in [
            "maximum_distance",
            "lifetime",
            "exposure_boost",
            "hue_left",
            "hue_right",
            "saturation",
            "desaturation",
            "contrast_enhance",
            "gamma_enhance",
            "gamma_reduce",
        ] {
            put(&mut x, name, Val::Float(e.float(name).unwrap_or(0.0)))?;
        }
        for name in ["color_filter", "color_floor"] {
            let c = e.floats(name).unwrap_or(&[]);
            put(&mut x, name, Val::floats(&[c.first().copied().unwrap_or(1.0), c.get(1).copied().unwrap_or(1.0), c.get(2).copied().unwrap_or(1.0)]))?;
        }
        for name in ["distance_falloff_function", "time_falloff_function", "angle_falloff_function"] {
            let bytes = e.data(name).map(|d| d.data.clone()).unwrap_or_default();
            if bytes.is_empty() {
                continue;
            }
            match crate::vehicle_functions::blob(&bytes) {
                Some(blob) => put(&mut x, name, Val::Data(blob))?,
                None => losses.push(format!(
                    "screen effect {k}: {name} is a Halo 3 mapping function of a kind or length this does not convert (identity, constant, transition, periodic or one linear piece are): left empty, the effect does not fall off by it"
                )),
            }
        }
        elements.push(x);
    }
    r.set("screen_effects", Val::Block(elements)).map_err(|e| invalid(format!("sefc screen_effects: {e}")))?;
    let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok(ScreenEffect { root, losses })
}

/// A converted light.
#[derive(Debug, Clone)]
pub struct Light {
    pub root: Block,
    /// The stand-in of the lens flare's key.
    pub refs: Refs,
    pub losses: Vec<String>,
}

/// Converts the Halo 3 light `s` (its typed root) to a Halo 2 `ligh`: its
/// shape (sphere, or a frustum as Halo 2's projected cone), reach as the
/// radius, the colour function's colour as both diffuse colours and the
/// specular ones, and the destroy-after time as the duration. The lens
/// flare is `lens`, the Halo 2 `lens` the lens converter wrote for it, in
/// the light's `lens_flare` (a flare that did not convert is a named loss).
/// The gel and the intensity function are named losses.
pub fn light(s: &Struct, lens: Option<&TagKey>) -> Result<Light> {
    let d = Defs::builtin().group(FourCC(*b"ligh")).expect("a Halo 2 ligh definition");
    let mut r = defs::default_record(d);
    let mut losses = Vec::new();
    let mut refs = Refs::new();
    let reach = s.float("maximum_distance").unwrap_or(0.0);
    let frustum = s.int("type").unwrap_or(0) == 1;
    let kind = if frustum { 2 } else { 0 };
    let kind = match r.at("kind") {
        Some(Val::Enum(_)) => Val::Enum(kind),
        _ => Val::Int(kind.into()),
    };
    set(&mut r, "kind", kind)?;
    set(&mut r, "radius", Val::Float(reach))?;
    set(&mut r, "specular_radius", Val::Float(reach))?;
    if frustum {
        set(&mut r, "near_width", Val::Float(s.float("frustum_near_width").unwrap_or(0.0)))?;
        set(&mut r, "height_stretch", Val::Float(s.float("frustum_height_scale").unwrap_or(0.0)))?;
        set(&mut r, "field_of_view", Val::Float(s.float("frustum_field_of_view").unwrap_or(0.0)))?;
        set(&mut r, "cutoff_distance", Val::Float(reach))?;
    }
    let colour = s.data("function").and_then(|f| function_colour(&f.data));
    if colour.is_none() {
        losses.push("light colour function not readable: a warm white".to_owned());
    }
    let c = colour.unwrap_or(DEFAULT_LIGHT_COLOUR);
    for name in ["diffuse_colour_lower", "diffuse_colour_upper", "specular_colour_lower", "specular_colour_upper"] {
        set(&mut r, name, Val::floats(&c))?;
    }
    set(&mut r, "brightness", Val::floats(&[1.0, 1.0]))?;
    set(&mut r, "duration", Val::Float(s.float("destroy_light_after").unwrap_or(0.0)))?;
    if s.tag_ref("gel_bitmap").is_some_and(|t| !t.datum.is_none()) {
        losses.push("gel bitmap left out".into());
    }
    if s.tag_ref("lens_flare").is_some_and(|t| !t.datum.is_none()) {
        match lens {
            Some(k) => set(&mut r, "lens_flare", Val::tag(FourCC(*b"lens"), refs.id(k)))?,
            None => losses.push("lens flare left out: it did not convert".into()),
        }
    }
    if let Some(f) = s.data("intensity_function").filter(|f| !f.data.is_empty()) {
        // The record's intensity is Halo 2's `intensity_bounds` blended by
        // the light's weight (1 at its start, falling to 0 over its
        // duration; `sim_objects::lights::record`), and the renderers scale
        // the light's colours by it: the function's value at its input 0 is
        // the upper bound, at 1 the lower.
        match particles::value_ends(&f.data) {
            Some([start, end]) => {
                set(&mut r, "intensity_bounds", Val::floats(&[end, start]))?;
                if s.int("intensity_input_variable").unwrap_or(0) != 0 {
                    losses.push(format!("intensity function of an input variable: its value over 0 to 1 ({start} to {end}) is the intensity bounds, blended by the light's weight"));
                } else if (start - end).abs() > f32::EPSILON {
                    losses.push(format!("{}the intensity function's shape over the light's life ({start} falling to {end}): Halo 2 blends the bounds by the light's duration fade", particles::BY_DESIGN));
                }
            }
            None => losses.push("intensity function of a kind not read (periodic, transition or linear): constant intensity 1".into()),
        }
    }
    let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok(Light { root, refs, losses })
}

// ---- lens flares ----------------------------------------------------------

/// A converted lens flare.
#[derive(Debug, Clone)]
pub struct Lens {
    pub root: Block,
    /// The stand-in of the bitmap's key.
    pub refs: Refs,
    pub losses: Vec<String>,
}

/// Halo 2 `lens` reflection flags Halo 3's reflection flags share (bits 0
/// to 3: align rotation with the screen centre, radius not scaled by
/// distance, radius scaled by the occlusion factor, occluded by solid
/// objects).
const LENS_REFLECTION_FLAGS: i64 = 0xf;

/// Converts the Halo 3 lens flare `s` (its typed root, `h3_map`
/// `defs/lens.txt`) to a Halo 2 `lens`, its bitmap named by `bitmap` (the
/// stored `halo3\<path>.bitm`). Carried: the angles (with their cosines;
/// both 0, Halo 3's "no angle test", are written as pi, Halo 2's omni), the
/// occlusion radius and offset direction, the fade distances, the bitmap and
/// each reflection's flags (bits 0 to 3), bitmap index, rotation offset,
/// radius and brightness bounds and tint (position 0: at the light, scales
/// 1). Named: the lens flags, a reflection's modulation and its last word
/// (no Halo 2 field is known for either); the flare's functions are not read.
pub fn lens(s: &Struct, bitmap: Option<&TagKey>) -> Result<Lens> {
    let d = Defs::builtin().group(FourCC(*b"lens")).expect("a Halo 2 lens definition");
    let rd = d.child("reflections").expect("lens reflections");
    let mut r = defs::default_record(d);
    let mut refs = Refs::new();
    let mut losses = Vec::new();
    let angles = [s.float("falloff_angle").unwrap_or(0.0), s.float("cutoff_angle").unwrap_or(0.0)];
    let angles = if angles == [0.0, 0.0] { [std::f32::consts::PI; 2] } else { angles };
    set(&mut r, "falloff_angle", Val::Float(angles[0]))?;
    set(&mut r, "cutoff_angle", Val::Float(angles[1]))?;
    set(&mut r, "falloff_cosine", Val::Float(angles[0].cos()))?;
    set(&mut r, "cutoff_cosine", Val::Float(angles[1].cos()))?;
    set(&mut r, "occlusion_radius", Val::Float(s.float("occlusion_radius").unwrap_or(0.0)))?;
    set(&mut r, "kind_14", Val::Int(s.int("occlusion_offset_direction").unwrap_or(0)))?;
    set(&mut r, "near_fade_distance", Val::Float(s.float("near_fade_distance").unwrap_or(0.0)))?;
    set(&mut r, "far_fade_distance", Val::Float(s.float("far_fade_distance").unwrap_or(0.0)))?;
    set(&mut r, "scale_34", Val::Float(1.0))?;
    set(&mut r, "scale_38", Val::Float(1.0))?;
    if let Some(k) = bitmap {
        set(&mut r, "bitmap", Val::tag(FourCC(*b"bitm"), refs.id(k)))?;
    } else {
        losses.push("its bitmap is not stored: the flare draws no reflection".into());
    }
    let flags = [s.int("flags").unwrap_or(0), s.int("flags_32").unwrap_or(0)];
    if flags != [0, 0] {
        losses.push(format!("lens flags {:#x} and {:#x} left out (Halo 2's lens flags would drop the flare)", flags[0], flags[1]));
    }
    let (mut modulation, mut last, mut flag_bits) = (0, 0, 0);
    let mut reflections = Vec::new();
    for x in s.block("reflections").unwrap_or_default() {
        let mut y = defs::default_record(rd);
        let f = x.int("flags").unwrap_or(0);
        flag_bits += usize::from(f & !LENS_REFLECTION_FLAGS != 0);
        set(&mut y, "flags", Val::Int(f & LENS_REFLECTION_FLAGS))?;
        set(&mut y, "bitmap_index", Val::Int(x.int("bitmap_index").unwrap_or(0)))?;
        set(&mut y, "rotation_offset", Val::Float(x.float("rotation_offset").unwrap_or(0.0)))?;
        set(&mut y, "radius_bounds", Val::floats(&floats2(x, "radius_bounds")))?;
        set(&mut y, "brightness_bounds", Val::floats(&floats2(x, "brightness_bounds")))?;
        set(&mut y, "tint_colour", Val::floats(x.floats("tint_colour").unwrap_or(&[1.0; 3])))?;
        modulation += usize::from(x.float("modulation").is_some_and(|m| m != 0.0));
        last += usize::from(x.float("unknown_2c").is_some_and(|m| m != 0.0));
        reflections.push(y);
    }
    if flag_bits > 0 {
        losses.push(format!("{flag_bits} reflections' flag bits above bit 3 left out"));
    }
    if modulation > 0 {
        losses.push(format!("{modulation} reflections' modulation left out (Halo 2's reflection has no field for it)"));
    }
    if last > 0 {
        losses.push(format!("{last} reflections' last word left out (its meaning is not known)"));
    }
    set(&mut r, "reflections", Val::Block(reflections))?;
    let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok(Lens { root, refs, losses })
}

// ---- beams ----------------------------------------------------------------

/// Seconds a beam's projectile takes to fly its length: Halo 3's beam is
/// there at once, and Halo 2's contrail is drawn behind a flying object, so
/// the carrier flies the length in two ticks and its contrail points hold
/// the beam's shape for the event's duration.
pub const BEAM_FLIGHT: f32 = 1.0 / 15.0;
/// Contrail points a second (two a tick).
pub const BEAM_POINT_RATE: f32 = 60.0;
/// The length of a beam system whose length function is not readable, world
/// units: the Spartan laser's range, which every Guardian beam has.
pub const BEAM_LENGTH: f32 = 120.0;
/// The path of the one point physics every beam contrail names, under the
/// converter's prefix.
pub const POINT_PHYSICS_PATH: &str = "fx\\beam_point_physics";
/// Halo 2 `cont` render type 4, viewer facing.
const VIEWER_FACING: u16 = 4;

/// What a Halo 2 contrail leaves out of a Halo 3 beam system: named once on
/// the beam's tag.
pub const BEAM_LOSS: &str = "beam drawn as contrails behind a projectile that flies its length in two ticks and holds for the event's duration (Halo 2's effect parts play no contrail): the beam's offset, rotation, profile density and offset, intensity and black point, and every function of its age or position, are not followed; it ends where its projectile hits (or at its length), not at the effect's second location (by design: Halo 2's contrail has none of those profile fields, and its effect part names one location and a projectile to trail, not a line between two markers)";

/// Why a thickness or alpha that changes along a beam is drawn at one value
/// and loses nothing Halo 2 can show (`cont` points are states of a point's
/// age, which the beam's two-tick flight makes equal along its length).
pub const ALONG_BY_DESIGN: &str =
    "by design: a Halo 2 contrail point's width and alpha follow its age, not its place along the beam";

/// Why a cross or n-gon profile is drawn as a ribbon and loses nothing:
/// a ribbon that faces the viewer shows the same from every side.
pub const RIBBON_BY_DESIGN: &str = "by design: a viewer-facing ribbon shows the same from every side";

/// A Halo 3 beam system (one element of a `beam` tag), read: what a Halo 2
/// contrail can carry (`h3_map` `defs/beam.txt`).
#[derive(Clone, Debug, PartialEq)]
pub struct Beam {
    /// World units: the length function's greater output.
    pub length: f32,
    /// Profiles a world unit.
    pub density: f32,
    /// World units: the thickness function's output range.
    pub thickness: [f32; 2],
    /// The alpha function's output range.
    pub alpha: [f32; 2],
    /// The colour function's first colour, when it has one.
    pub colour: Option<[f32; 3]>,
    /// 0 aligned ribbon, 1 cross, 2 n-gon.
    pub shape: i64,
    pub tiling: [f32; 2],
    pub scrolling: [f32; 2],
}

/// The output range of function `name` of the beam system `s`: the two
/// floats at `+4` and `+8` of its bytes (a constant repeats its value, a
/// curve gives its minimum and maximum), else its runtime constant.
fn beam_range(s: &Struct, name: &str) -> [f32; 2] {
    let bytes = s.data(&format!("{name}_function")).map_or(&[][..], |d| d.data.as_slice());
    if bytes.len() >= 12 {
        let f = |at: usize| f32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let (lo, hi) = (f(4), f(8));
        if lo.is_finite() && hi.is_finite() {
            return [lo.min(hi), lo.max(hi)];
        }
    }
    let c = s.float(&format!("{name}_runtime_m_constant_value")).unwrap_or(0.0);
    [c, c]
}

/// Reads the beam system `s`.
pub fn read_beam(s: &Struct) -> Beam {
    let length = beam_range(s, "length")[1];
    Beam {
        length: if length > 0.0 { length } else { BEAM_LENGTH },
        density: beam_range(s, "profile_density")[1],
        thickness: beam_range(s, "profile_thickness"),
        alpha: beam_range(s, "profile_alpha"),
        colour: s.data("profile_color_function").and_then(|f| function_colour(&f.data)),
        shape: s.int("profile_shape").unwrap_or(0),
        tiling: floats2(s, "uv_tiling"),
        scrolling: floats2(s, "uv_scrolling"),
    }
}

/// A Halo 3 contrail system (one element of a `cntl` tag), read
/// (`h3_map` `defs/cntl.txt`): the look a Halo 2 contrail carries, in a
/// [`Beam`] (thickness is the profile size; the length and density are 0),
/// with the emission rate and the profile lifespan.
#[derive(Clone, Debug, PartialEq)]
pub struct ContrailSystem {
    pub look: Beam,
    /// Profiles a second: the emission rate function's greater output.
    pub rate: f32,
    /// Seconds a profile lives: the lifespan function's greater output.
    pub lifespan: f32,
}

/// What a Halo 2 contrail leaves out of a Halo 3 contrail system: named once
/// on the contrail system's tag.
pub const CONTRAIL_LOSS: &str = "contrail drawn as a Halo 2 contrail attached to the projectile: the profiles' self acceleration, offset, rotation, secondary alpha, black point, palette gradient over age, intensity, the origin and edge fades, the level of detail and every function of a profile's age, speed or the effect's scales, are not followed (by design: Halo 2's contrail has no such fields)";

/// Points a second a contrail system with no readable emission rate makes.
pub const CONTRAIL_RATE: f32 = 30.0;

/// Reads the contrail system `s`.
pub fn read_contrail_system(s: &Struct) -> ContrailSystem {
    let rate = beam_range(s, "emission_rate")[1];
    let lifespan = beam_range(s, "profile_lifespan")[1];
    ContrailSystem {
        look: Beam {
            length: 0.0,
            density: 0.0,
            thickness: beam_range(s, "profile_size"),
            alpha: beam_range(s, "profile_alpha"),
            colour: s.data("profile_color_function").and_then(|f| function_colour(&f.data)),
            shape: s.int("profile_shape").unwrap_or(0),
            tiling: floats2(s, "uv_tiling"),
            scrolling: floats2(s, "uv_scrolling"),
        },
        rate: if rate > 0.0 { rate } else { CONTRAIL_RATE },
        lifespan: lifespan.max(h1_objects::particles::TICK),
    }
}

/// Why a blend Halo 2's contrail lacks is drawn as the nearest one it has.
pub const BLEND_BY_DESIGN: &str =
    "by design: Halo 2's contrail framebuffer blends are alpha blend, multiply, double multiply, add, subtract, component min, component max and alpha-multiply add, with no destination-alpha or pre-multiplied form";

/// Halo 2's `framebuffer_blend_function` for the `blend_mode` option
/// `option` of Halo 3's `shaders\beam`, and what it loses.
pub fn contrail_blend(option: &str) -> (u16, Option<String>) {
    match option {
        "additive" => (3, None),
        "add_src_times_srcalpha" | "multiply_add" => (7, None),
        "alpha_blend" => (0, None),
        "multiply" => (1, None),
        "double_multiply" => (2, None),
        "maximum" => (6, None),
        "opaque" => (10, None),
        "add_src_times_dstalpha" => (3, Some(format!("blend add_src_times_dstalpha: added ({BLEND_BY_DESIGN})"))),
        "inv_alpha_blend" | "pre_multiplied_alpha" => (0, Some(format!("blend {option}: alpha blended ({BLEND_BY_DESIGN})"))),
        other => (3, Some(format!("blend {other:?}: Halo 2 has no such blend; added ({BLEND_BY_DESIGN})"))),
    }
}

fn span_f32(buf: &mut [u8], base: usize, at: usize, v: f32) {
    buf[at - base..at - base + 4].copy_from_slice(&v.to_le_bytes());
}

fn span_u16(buf: &mut [u8], base: usize, at: usize, v: u16) {
    buf[at - base..at - base + 2].copy_from_slice(&v.to_le_bytes());
}

/// How a beam is drawn: what the render method and the bitmaps decide.
#[derive(Clone, Copy, Debug)]
pub struct ContrailPicture<'a> {
    /// The stored `halo3\<path>.bitm`, when the render method names one.
    pub bitmap: Option<&'a TagKey>,
    /// The point physics every point names ([`point_physics`]).
    pub physics: &'a TagKey,
    /// Red, green, blue, 0 to 1.
    pub colour: [f32; 3],
    /// Halo 2's `framebuffer_blend_function` ([`contrail_blend`]).
    pub blend: u16,
    /// Seconds the beam lives (a contrail system's profile lifespan): how
    /// long its points hold and fade.
    pub lifetime: f32,
    /// Points a second ([`BEAM_POINT_RATE`] for a beam, the emission rate of
    /// a contrail system).
    pub rate: f32,
}

/// A converted contrail.
#[derive(Debug, Clone)]
pub struct Contrail {
    pub root: Block,
    pub refs: Refs,
    pub losses: Vec<String>,
}

/// The Halo 2 `cont` of beam `b` drawn as `pic` says. The contrail's spans
/// are written by their offsets in `cont.txt` (the spans stay unknown there:
/// the Halo 1 conversion writes them whole):
///
/// | `cont` | From |
/// |---|---|
/// | `+0x4` point generation rate | `pic.rate`: [`BEAM_POINT_RATE`], or a contrail system's emission rate |
/// | `+0x8` to `+0x14` point velocity, cone angle, inherited velocity | 0: the points stay where the projectile left them |
/// | `+0x18` render type | viewer facing |
/// | `+0x1c`, `+0x20` texture repeats | the beam's `uv_tiling` |
/// | `+0x24`, `+0x28` texture animation | the beam's `uv_scrolling` |
/// | `+0x30` bitmap | `pic.bitmap` |
/// | `+0x38`, `+0x3a` first sequence index and count | 0, 0: the whole bitmap |
/// | `+0x66` framebuffer blend function | `pic.blend` |
/// | points | two states: the thickness function's greater output as the width, `pic.colour` with the alpha function's greater output, held half of `pic.lifetime` and faded to alpha 0 over the other half |
pub fn contrail(b: &Beam, pic: &ContrailPicture<'_>) -> Result<Contrail> {
    let d = Defs::builtin().group(FourCC(*b"cont")).expect("a Halo 2 cont definition");
    let mut r = defs::default_record(d);
    let mut refs = Refs::new();
    let mut losses = Vec::new();

    let mut head = vec![0u8; 0x2c];
    span_f32(&mut head, 0x4, 0x4, pic.rate);
    span_u16(&mut head, 0x4, 0x18, VIEWER_FACING);
    let one = |v: f32| if v > 0.0 { v } else { 1.0 };
    span_f32(&mut head, 0x4, 0x1c, one(b.tiling[0]));
    span_f32(&mut head, 0x4, 0x20, one(b.tiling[1]));
    span_f32(&mut head, 0x4, 0x24, b.scrolling[0]);
    span_f32(&mut head, 0x4, 0x28, b.scrolling[1]);
    set(&mut r, "unknown_4", Val::Bytes(head))?;
    set(&mut r, "unknown_38", Val::Bytes(vec![0; 4]))?;
    let mut shader = vec![0u8; 0x28];
    // +0x60 is 1 on the retail contrails the survey read (`cont.txt`).
    shader[..4].copy_from_slice(&1u32.to_le_bytes());
    span_u16(&mut shader, 0x60, 0x66, pic.blend);
    set(&mut r, "unknown_60", Val::Bytes(shader))?;
    if let Some(k) = pic.bitmap {
        set(&mut r, "bitmap", Val::tag(FourCC(*b"bitm"), refs.id(k)))?;
    }

    let width = b.thickness[1];
    let hold = pic.lifetime * 0.5;
    let pd = d.child("points").expect("cont points");
    let mut points = Vec::new();
    for (live, seconds) in [(true, hold), (false, 0.0)] {
        let mut x = defs::default_record(pd);
        set(&mut x, "physics", Val::tag(FourCC(*b"pphy"), refs.id(pic.physics)))?;
        let mut timing = vec![0u8; 0x10];
        for at in [0x0, 0x4, 0x8, 0xc] {
            span_f32(&mut timing, 0, at, seconds);
        }
        set(&mut x, "unknown_0", Val::Bytes(timing))?;
        let mut state = vec![0u8; 0x28];
        span_f32(&mut state, 0x18, 0x18, width);
        let alpha = if live { b.alpha[1] } else { 0.0 };
        for lane in [0x1c, 0x2c] {
            span_f32(&mut state, 0x18, lane, alpha);
            for (k, c) in pic.colour.iter().enumerate() {
                span_f32(&mut state, 0x18, lane + 4 + 4 * k, *c);
            }
        }
        set(&mut x, "unknown_18", Val::Bytes(state))?;
        points.push(x);
    }
    set(&mut r, "points", Val::Block(points))?;

    if b.thickness[0] != b.thickness[1] {
        losses.push(format!(
            "thickness {} to {} along the contrail: drawn at {} everywhere ({ALONG_BY_DESIGN})",
            b.thickness[0], b.thickness[1], b.thickness[1]
        ));
    }
    if b.alpha[0] != b.alpha[1] {
        losses.push(format!(
            "alpha {} to {} along the contrail: drawn at {} until it fades ({ALONG_BY_DESIGN})",
            b.alpha[0], b.alpha[1], b.alpha[1]
        ));
    }
    if b.shape != 0 {
        let name = if b.shape == 1 { "cross" } else { "n-gon" };
        losses.push(format!("profile shape {name}: drawn as a viewer-facing ribbon ({RIBBON_BY_DESIGN})"));
    }
    let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok(Contrail { root, refs, losses })
}

/// The point physics every beam contrail names (`pphy`): mass and density
/// 1, no buoyancy, drag, friction or restitution, so a point stays where it
/// is made.
pub fn point_physics() -> Result<Block> {
    let d = Defs::builtin().group(FourCC(*b"pphy")).expect("a Halo 2 pphy definition");
    let mut r = defs::default_record(d);
    set(&mut r, "mass", Val::Float(1.0))?;
    set(&mut r, "density", Val::Float(1.0))?;
    defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))
}

/// The Halo 2 projectile that carries the contrails `conts` of a beam of
/// `length`: no model, no damage, the contrails attached at its origin,
/// flying `length` in [`BEAM_FLIGHT`] and detonating there. Halo 2's effect
/// parts play no contrail, but they create an object, and the object trails
/// one.
pub fn beam_projectile(conts: &[TagKey], length: f32) -> Result<(Block, Refs)> {
    let d = Defs::builtin().group(FourCC(*b"proj")).expect("a Halo 2 proj definition");
    let mut r = defs::default_record(d);
    let mut refs = Refs::new();
    set(&mut r, "object.object_type", Val::Enum(arsenal::PROJECTILE_TYPE))?;
    set(&mut r, "object.model", Val::tag(FourCC(*b"hlmt"), TagId::NULL))?;
    let specs: Vec<AttachmentSpec> = conts
        .iter()
        .map(|k| AttachmentSpec {
            group: *b"cont",
            tag: refs.id(k),
            marker: String::new(),
            primary_scale: String::new(),
            secondary_scale: String::new(),
            change_colour: -1,
        })
        .collect();
    object_effects(b"proj", &mut r, "object", &specs, None).map_err(|e| invalid(e.to_string()))?;
    let speed = length / BEAM_FLIGHT;
    let (distance, inverse) = arsenal::velocity_change(speed, speed, [0.0, 0.0]);
    arsenal::put(&mut r, "flags", Num::Int(1))?;
    arsenal::put(&mut r, "collision_radius", Num::Float(0.01))?;
    arsenal::put(&mut r, "timer", Num::Floats(vec![2.0 * BEAM_FLIGHT; 2]))?;
    arsenal::put(&mut r, "maximum_range", Num::Float(length))?;
    arsenal::put(&mut r, "initial_velocity", Num::Float(speed))?;
    arsenal::put(&mut r, "final_velocity", Num::Float(speed))?;
    arsenal::put(&mut r, "velocity_change_distance", Num::Floats(distance.to_vec()))?;
    arsenal::put(&mut r, "inverse_velocity_change_distance", Num::Float(inverse))?;
    let root = defs::to_built_as(d, &r, tags::repo::TagFormat::Halo3, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok((root, refs))
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;
