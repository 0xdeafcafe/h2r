//! Emitted lights (docs/engine/native-render/lighting/emitted-lights.md):
//! under Lighting Evolved and Dynamic a plasma projectile in flight casts a
//! live sphere light of its colour, and a shielded unit's shield flashes
//! a short light when it is hit and when it pops. They are drawn as host
//! lights beside the glow lights (layer 12 through the materials' own
//! passes, so bump maps light per pixel; no colour B, no shadow). Retail
//! makes none.
//!
//! - **Which projectiles.** Those whose tag is in [`BOLTS`], by the last
//!   part of the tag's path. Each takes the colour of a light retail fires
//!   with it (the weapon's muzzle-flash `ligh`, or the effect light of the
//!   same family), held at a brightest channel of 1. A projectile that
//!   owns or carries a lit light of its own (the plasma pistol's charged
//!   bolt, the Wraith's mortar, the Banshee's bomb) is left out: its `ligh`
//!   already lights.
//! - **Which shields.** A biped whose tag path is a Spartan's
//!   (`masterchief`) or an Elite's (`elite`, `dervish`), see [`shield_of`].
//!   A fall of its shield vitality (`object +0xf0`) between two ticks is a
//!   hit ([`HIT_TICKS`] long); a fall from above zero to zero is a pop
//!   ([`POP_TICKS`]). The light sits at the unit's bounding-sphere centre,
//!   follows it, and fades out linearly over its life.
//! - **How many.** Per view the [`BOLT_CAP`] nearest bolts and the
//!   [`FLASH_CAP`] nearest flashes within [`MAX_DISTANCE`] of the camera.
//!
//! The pure parts are here with the object walk; the tag paths come from
//! the caller (`game_render::native_glow_lights`).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use frame_scene::Light;
use guest_layout::datum::DatumArray;
use guest_layout::memory::GuestMemory;

/// What an emitted light is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A plasma projectile in flight.
    Plasma,
    /// A shield taking a hit.
    ShieldHit,
    /// A shield popping (its vitality reaching zero).
    ShieldPop,
}

impl Kind {
    /// `sim.lights`' `source` of the row.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Plasma => "plasma",
            Kind::ShieldHit => "shield_hit",
            Kind::ShieldPop => "shield_pop",
        }
    }
}

/// One emitted light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitted {
    pub kind: Kind,
    /// The object's handle: the projectile, or the shielded unit.
    pub handle: u32,
    /// Its definition's tag datum.
    pub definition: u32,
    pub origin: [f32; 3],
    pub radius: f32,
    /// Linear RGB at full weight.
    pub colour: [f32; 3],
    /// The fade weight the light draws at, `0..=1`.
    pub weight: f32,
}

impl Emitted {
    /// The light the passes draw: a host light of the faded colour.
    pub fn light(&self) -> Light {
        Light::host_light(0, self.origin, self.colour.map(|c| c * self.weight), self.radius)
    }
}

/// A plasma projectile's light: colour (linear, each channel at most 1), how
/// far it reaches, and the retail `ligh` its colour is taken from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bolt {
    pub colour: [f32; 3],
    pub radius: f32,
    pub source: &'static str,
}

const fn bolt(colour: [f32; 3], radius: f32, source: &'static str) -> Bolt {
    Bolt { colour, radius, source }
}

/// The plasma projectiles, by the last part of their tag path, and their
/// lights. Colours are the retail lights' diffuse colours (`ligh +0x58`),
/// read with `h2 lights <map>` (docs/formats/tags/effects.md, "ligh").
pub const BOLTS: &[(&str, Bolt)] = &[
    // The plasma pistol's muzzle flash, green.
    ("plasma_pistol_bolt", bolt([0.08, 1.00, 0.06], 1.5, r"effects\objects\weapons\pistol\plasma_pistol\muzzle_flash")),
    // Its charged bolt carries `effects\generic_lights\charged_bolt` in
    // retail; listed for a map whose bolt does not.
    ("plasma_pistol_charged_bolt", bolt([0.27, 0.83, 0.28], 2.5, r"effects\generic_lights\charged_bolt")),
    ("plasma_rifle_bolt", bolt([0.48, 0.69, 0.94], 1.5, r"objects\weapons\rifle\plasma_rifle\plasma_rifle_muzzle_flash")),
    ("brute_plasma_rifle_bolt", bolt([0.95, 0.48, 0.48], 1.5, r"objects\weapons\rifle\brute_plasma_rifle\brute_plasma_rifle_muzzle_flash")),
    // The needler's muzzle flash (attached at its primary trigger).
    ("needler_shard", bolt([0.97, 0.53, 1.00], 1.0, r"objects\weapons\rifle\plasma_rifle\muzzle_flash")),
    ("carbine_slug", bolt([0.62, 0.93, 0.21], 1.2, r"effects\objects\weapons\rifle\covenant_carbine\firing")),
    // The beam rifle's and the Spectre's fire effects carry this light.
    ("beam_rifle_beam", bolt([0.00, 1.00, 1.00], 1.5, r"effects\objects\weapons\fixed\plasma_cannon\plasma_cannon_fire")),
    ("plasma_cannon_bolt", bolt([0.00, 1.00, 1.00], 2.0, r"effects\objects\weapons\fixed\plasma_cannon\plasma_cannon_fire")),
    ("plasma_turret_beam", bolt([0.00, 1.00, 1.00], 2.0, r"effects\objects\weapons\fixed\plasma_cannon\plasma_cannon_fire")),
    ("ghost_bolt", bolt([0.00, 1.00, 1.00], 2.0, r"effects\objects\weapons\fixed\plasma_cannon\plasma_cannon_fire")),
    ("banshee_bolt", bolt([0.00, 1.00, 1.00], 2.0, r"effects\objects\weapons\fixed\plasma_cannon\plasma_cannon_fire")),
    ("wraith_minigun_bolt", bolt([0.00, 1.00, 1.00], 2.0, r"effects\objects\weapons\fixed\plasma_cannon\plasma_cannon_fire")),
    // The Phantom's and the Covenant turret's bolt carries
    // `phantom_bolt` in retail, of radius 0 (its lens flare alone).
    ("plasma_turret_bolt", bolt([1.00, 0.40, 0.88], 2.0, r"objects\vehicles\phantom\plasma_turret\weapons\effects\phantom_bolt")),
    ("phantom_turret", bolt([1.00, 0.40, 0.88], 2.5, r"objects\vehicles\phantom\plasma_turret\weapons\effects\phantom_bolt")),
    ("sentinel_aggressor_beam", bolt([0.06, 1.00, 0.88], 1.5, r"effects\objects\characters\sentinel\weapons\charged_bolt\sentinel_charged_bolt_charge")),
    ("sentinel_aggressor_welder", bolt([0.06, 1.00, 0.88], 1.5, r"effects\objects\characters\sentinel\weapons\charged_bolt\sentinel_charged_bolt_charge")),
    // The fuel rod's explosion light; the Hunter's cannon is the same green.
    ("flak_bolt", bolt([0.44, 0.98, 0.51], 2.5, r"effects\objects\weapons\support_high\flak_cannon\flak_cannon_explosion")),
    ("particle_cannon_component", bolt([0.44, 0.98, 0.51], 2.5, r"effects\objects\weapons\support_high\flak_cannon\flak_cannon_explosion")),
];

/// The light of the projectile whose tag path is `path`, when it is a
/// plasma one.
pub fn bolt_of(path: &str) -> Option<Bolt> {
    let name = path.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    BOLTS.iter().find(|(n, _)| *n == name).map(|(_, b)| *b)
}

/// Whose shield a unit has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shield {
    Spartan,
    Elite,
}

/// The Spartan's flash: the colour of retail's
/// `effects\objects\characters\masterchief\shield_flash` (a part of
/// `masterchief_shield_depletion`), gold-white.
pub const SPARTAN_COLOUR: [f32; 3] = [1.00, 0.82, 0.42];
/// The Elite's flash: the colour of retail's Covenant plasma vents
/// (`effects\objects\vehicles\ghost\ghost_plasma_vent`), blue.
pub const ELITE_COLOUR: [f32; 3] = [0.42, 0.62, 1.00];

impl Shield {
    pub fn colour(self) -> [f32; 3] {
        match self {
            Shield::Spartan => SPARTAN_COLOUR,
            Shield::Elite => ELITE_COLOUR,
        }
    }
}

/// The shield of the biped whose tag path is `path`: a Spartan's
/// (`objects\characters\masterchief\...`) or an Elite's (`elite`, and the
/// Arbiter's `dervish`); `None` for every other biped.
pub fn shield_of(path: &str) -> Option<Shield> {
    let p = path.to_ascii_lowercase().replace('/', "\\");
    let has = |part: &str| p.split('\\').any(|s| s == part || s.starts_with(&format!("{part}_")));
    if has("masterchief") {
        Some(Shield::Spartan)
    } else if has("elite") || has("dervish") {
        Some(Shield::Elite)
    } else {
        None
    }
}

/// What a definition is to the emitted lights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Class {
    Bolt(Bolt),
    Shield(Shield),
    Neither,
}

/// A hit's flash lasts this many ticks (about 0.17 s at 30 ticks a second).
pub const HIT_TICKS: u32 = 5;
/// A pop's flash lasts this many ticks (about 0.33 s).
pub const POP_TICKS: u32 = 10;
/// A hit's reach past the unit's sphere, and its brightness.
pub const HIT_REACH: f32 = 1.5;
pub const HIT_BRIGHTNESS: f32 = 0.6;
/// A pop's reach past the unit's sphere (retail's Spartan flash reaches
/// 2), and its brightness.
pub const POP_REACH: f32 = 3.0;
pub const POP_BRIGHTNESS: f32 = 1.0;
/// A shield fall smaller than this is no hit (recharge noise).
pub const HIT_EPSILON: f32 = 0.005;
/// Bolts and flashes a view draws at most.
pub const BOLT_CAP: usize = 8;
pub const FLASH_CAP: usize = 4;
/// No emitted light farther than this from the camera, world units.
pub const MAX_DISTANCE: f32 = 60.0;

/// An object the walk saw: a biped or a projectile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub handle: u32,
    pub definition: u32,
    /// The header's type byte (`guest_layout::object::ObjectType`).
    pub kind: u8,
    pub centre: [f32; 3],
    pub radius: f32,
    /// Shield vitality (`object +0xf0`).
    pub shield: f32,
}

const BIPED: u8 = 0;
const PROJECTILE: u8 = 5;

/// One running flash.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Flash {
    kind: Kind,
    handle: u32,
    definition: u32,
    colour: [f32; 3],
    centre: [f32; 3],
    radius: f32,
    start: u32,
}

impl Flash {
    fn life(&self) -> u32 {
        if self.kind == Kind::ShieldPop { POP_TICKS } else { HIT_TICKS }
    }

    /// Its weight at `tick`: 1 on its first tick down to 0 at its end.
    fn weight(&self, tick: u32) -> f32 {
        let age = tick.saturating_sub(self.start) as f32;
        (1.0 - age / self.life() as f32).max(0.0)
    }
}

/// The shields' last vitalities and their running flashes, across frames.
#[derive(Default)]
pub struct Shields {
    generation: u64,
    stepped: Option<u32>,
    last: HashMap<u32, f32>,
    flashes: Vec<Flash>,
}

impl Shields {
    /// Forgets everything when the map's generation changes.
    pub fn for_generation(&mut self, generation: u64) {
        if self.generation != generation {
            *self = Self { generation, ..Self::default() };
        }
    }

    /// Steps the shields to game tick `tick` from the shielded units seen
    /// now: once a tick (a later call at the same tick, another view's,
    /// does nothing). A tick that goes back (a revert, a new round)
    /// forgets the flashes.
    pub fn step(&mut self, tick: u32, units: &[(Seen, Shield)]) {
        if self.stepped == Some(tick) {
            return;
        }
        if self.stepped.is_some_and(|t| tick < t) {
            self.last.clear();
            self.flashes.clear();
        }
        self.stepped = Some(tick);
        self.flashes.retain(|f| tick < f.start.saturating_add(f.life()));
        let mut now = HashMap::with_capacity(units.len());
        for (u, shield) in units {
            let v = if u.shield.is_finite() { u.shield } else { 0.0 };
            now.insert(u.handle, v);
            for f in self.flashes.iter_mut().filter(|f| f.handle == u.handle) {
                f.centre = u.centre;
            }
            let Some(&before) = self.last.get(&u.handle) else { continue };
            let kind = if before > 0.0 && v <= 0.0 {
                Kind::ShieldPop
            } else if v < before - HIT_EPSILON && v > 0.0 {
                Kind::ShieldHit
            } else {
                continue;
            };
            // A unit has one flash at a time: a pop replaces a hit, a hit
            // restarts a hit and leaves a pop running.
            if let Some(f) = self.flashes.iter_mut().find(|f| f.handle == u.handle) {
                if f.kind == Kind::ShieldPop && kind == Kind::ShieldHit {
                    continue;
                }
                *f = Flash { kind, start: tick, ..*f };
                continue;
            }
            self.flashes.push(Flash {
                kind,
                handle: u.handle,
                definition: u.definition,
                colour: shield.colour(),
                centre: u.centre,
                radius: u.radius.max(0.0),
                start: tick,
            });
        }
        self.last = now;
    }

    /// The running flashes' lights at `tick`.
    pub fn lights(&self, tick: u32) -> Vec<Emitted> {
        self.flashes
            .iter()
            .filter_map(|f| {
                let weight = f.weight(tick);
                if weight <= 0.0 {
                    return None;
                }
                let (reach, brightness) = if f.kind == Kind::ShieldPop {
                    (POP_REACH, POP_BRIGHTNESS)
                } else {
                    (HIT_REACH, HIT_BRIGHTNESS)
                };
                Some(Emitted {
                    kind: f.kind,
                    handle: f.handle,
                    definition: f.definition,
                    origin: f.centre,
                    radius: f.radius + reach,
                    colour: f.colour.map(|c| c * brightness),
                    weight,
                })
            })
            .collect()
    }
}

/// The light of each plasma bolt in `seen`, less the objects in `skip`.
pub fn bolts(seen: &[Seen], class: &mut dyn FnMut(u32) -> Class, skip: &HashSet<u32>) -> Vec<Emitted> {
    seen.iter()
        .filter(|s| s.kind == PROJECTILE && !skip.contains(&s.handle))
        .filter(|s| s.centre.iter().all(|c| c.is_finite()))
        .filter_map(|s| match class(s.definition) {
            Class::Bolt(b) => Some(Emitted {
                kind: Kind::Plasma,
                handle: s.handle,
                definition: s.definition,
                origin: s.centre,
                radius: b.radius,
                colour: b.colour,
                weight: 1.0,
            }),
            _ => None,
        })
        .collect()
}

/// The shielded units in `seen`.
pub fn shielded(seen: &[Seen], class: &mut dyn FnMut(u32) -> Class) -> Vec<(Seen, Shield)> {
    seen.iter()
        .filter(|s| s.kind == BIPED)
        .filter_map(|s| match class(s.definition) {
            Class::Shield(k) => Some((*s, k)),
            _ => None,
        })
        .collect()
}

/// Of `lights`, the `cap` nearest `camera` within [`MAX_DISTANCE`],
/// nearest first (ties by handle, so the choice holds frame to frame).
pub fn nearest(mut lights: Vec<Emitted>, camera: [f32; 3], cap: usize) -> Vec<Emitted> {
    let d = |e: &Emitted| (0..3).map(|k| (e.origin[k] - camera[k]).powi(2)).sum::<f32>().sqrt();
    lights.retain(|e| d(e) <= MAX_DISTANCE);
    lights.sort_by(|a, b| d(a).total_cmp(&d(b)).then(a.handle.cmp(&b.handle)));
    lights.truncate(cap);
    lights
}

/// The bipeds and projectiles of the objects array (`[0x004e0300]`, `0xc`
/// bytes a header: type byte `+3`, body `+8`; the body's definition `+0`,
/// bounding sphere `+0x30`/`+0x3c`, shield vitality `+0xf0`,
/// `guest_layout::object`).
pub fn walk(mem: &dyn GuestMemory) -> Vec<Seen> {
    const HEADER_BYTES: i32 = 0xc;
    let mut out = Vec::new();
    let Some(ptr) = mem.u32(guest_layout::global::OBJECTS.base).ok().filter(|&p| p != 0) else { return out };
    let array = DatumArray::at(ptr);
    let Ok(header) = array.header(mem) else { return out };
    if header.element_size != HEADER_BYTES {
        return out;
    }
    for index in 0..header.high_water.max(0) {
        let Ok(Some(h)) = array.handle_of(mem, index) else { continue };
        let Ok(at) = array.element_addr(mem, index) else { continue };
        let Ok(kind) = mem.u8(at.wrapping_add(3)) else { continue };
        if kind != BIPED && kind != PROJECTILE {
            continue;
        }
        let Some(body) = mem.u32(at.wrapping_add(8)).ok().filter(|&b| b != 0) else { continue };
        let f = |off: u32| mem.f32(body.wrapping_add(off)).unwrap_or(f32::NAN);
        let Ok(definition) = mem.u32(body) else { continue };
        out.push(Seen {
            handle: h.0,
            definition,
            kind,
            centre: [f(0x30), f(0x34), f(0x38)],
            radius: f(0x3c),
            shield: f(0xf0),
        });
    }
    out
}

/// The emitted lights last drawn, by view (`sim.lights`' `glow` rows).
static PUBLISHED: Mutex<Vec<(u8, Emitted)>> = Mutex::new(Vec::new());

/// Sets view `view`'s emitted lights as the last drawn.
pub fn publish(view: u8, lights: &[Emitted]) {
    let mut p = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    p.retain(|(v, _)| *v != view);
    p.extend(lights.iter().map(|e| (view, *e)));
}

/// Forgets every view's emitted lights.
pub fn clear_published() {
    PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The emitted lights last drawn, with their views.
pub fn published() -> Vec<(u8, Emitted)> {
    PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(handle: u32, kind: u8, definition: u32, shield: f32) -> Seen {
        Seen { handle, definition, kind, centre: [1.0, 2.0, 3.0], radius: 0.5, shield }
    }

    #[test]
    fn the_plasma_bolts_take_their_weapons_light_colours() {
        let pp = bolt_of(r"objects\weapons\pistol\plasma_pistol\projectiles\plasma_pistol_bolt").unwrap();
        assert_eq!(pp.colour, [0.08, 1.00, 0.06]);
        let pr = bolt_of(r"objects\weapons\rifle\plasma_rifle\projectiles\plasma_rifle_bolt").unwrap();
        assert_eq!(pr.colour, [0.48, 0.69, 0.94]);
        assert!(bolt_of(r"objects\weapons\pistol\needler\projectiles\needler_shard\needler_shard").is_some());
        assert!(bolt_of(r"objects\vehicles\banshee\weapon\banshee_bolt").is_some());
        assert!(bolt_of(r"objects\vehicles\ghost\weapon\ghost_bolt").is_some());
        assert!(bolt_of(r"objects\characters\sentinel_aggressor\weapons\beam\sentinel_aggressor_beam").is_some());
        assert!(bolt_of(r"objects\weapons\rifle\battle_rifle\projectiles\battle_rifle_bullet").is_none(), "a bullet");
        assert!(bolt_of(r"objects\weapons\support_high\rocket_launcher\projectiles\rocket").is_none(), "lit in retail");
        for (name, b) in BOLTS {
            let brightest = b.colour.iter().copied().fold(0.0f32, f32::max);
            assert!(brightest > 0.0 && brightest <= 1.0, "{name}: a retail colour, each channel at most 1");
            assert!(b.radius > 0.0 && b.radius <= 3.0, "{name}: a short reach");
        }
    }

    #[test]
    fn spartans_flash_gold_and_elites_blue() {
        assert_eq!(shield_of(r"objects\characters\masterchief\masterchief"), Some(Shield::Spartan));
        assert_eq!(shield_of(r"objects\characters\masterchief\masterchief_mp"), Some(Shield::Spartan));
        assert_eq!(shield_of(r"objects\characters\elite\elite_mp"), Some(Shield::Elite));
        assert_eq!(shield_of(r"objects\characters\dervish\dervish"), Some(Shield::Elite));
        assert_eq!(shield_of(r"objects\characters\grunt\grunt"), None);
        assert_eq!(shield_of(r"objects\characters\elitist\x"), None, "a whole path part only");
        assert_eq!(Shield::Spartan.colour(), [1.00, 0.82, 0.42], "retail's shield_flash");
        assert!(Shield::Elite.colour()[2] > Shield::Elite.colour()[0], "blue");
    }

    #[test]
    fn a_projectile_with_its_own_light_or_no_bolt_makes_none() {
        let pp = bolt_of("plasma_pistol_bolt").unwrap();
        let objects = [seen(1, PROJECTILE, 10, 0.0), seen(2, PROJECTILE, 11, 0.0), seen(3, PROJECTILE, 10, 0.0), seen(4, BIPED, 10, 1.0)];
        let mut class = |d: u32| if d == 10 { Class::Bolt(pp) } else { Class::Neither };
        let skip = HashSet::from([3]);
        let lit = bolts(&objects, &mut class, &skip);
        assert_eq!(lit.len(), 1, "the bullet, the lit bolt and the biped are left out");
        assert_eq!((lit[0].handle, lit[0].kind, lit[0].colour, lit[0].radius), (1, Kind::Plasma, pp.colour, pp.radius));
        assert_eq!(lit[0].light().candidate.unwrap().colour_a, pp.colour);
    }

    #[test]
    fn a_shield_hit_flashes_briefly_and_a_pop_longer() {
        let mut s = Shields::default();
        let unit = |shield| (seen(7, BIPED, 20, shield), Shield::Elite);
        s.step(100, &[unit(1.0)]);
        assert!(s.lights(100).is_empty(), "first sight: no flash");
        s.step(101, &[unit(0.6)]);
        let hit = s.lights(101);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].kind, Kind::ShieldHit);
        assert_eq!(hit[0].weight, 1.0);
        assert_eq!(hit[0].colour, ELITE_COLOUR.map(|c| c * HIT_BRIGHTNESS));
        assert_eq!(hit[0].radius, 0.5 + HIT_REACH);
        // Another view at the same tick steps nothing.
        s.step(101, &[unit(0.6)]);
        assert_eq!(s.lights(101).len(), 1);
        // It fades and ends after its life.
        s.step(103, &[unit(0.6)]);
        assert!(s.lights(103)[0].weight < 1.0);
        s.step(101 + HIT_TICKS, &[unit(0.6)]);
        assert!(s.lights(101 + HIT_TICKS).is_empty());
        // A pop.
        s.step(120, &[unit(0.0)]);
        let pop = s.lights(120);
        assert_eq!((pop[0].kind, pop[0].radius), (Kind::ShieldPop, 0.5 + POP_REACH));
        // A hit on an empty shield, and a recharge, flash nothing more.
        s.step(121, &[unit(0.0)]);
        s.step(122, &[unit(0.2)]);
        assert_eq!(s.lights(122).iter().filter(|l| l.kind == Kind::ShieldHit).count(), 0);
        s.step(120 + POP_TICKS, &[unit(0.2)]);
        assert!(s.lights(120 + POP_TICKS).is_empty());
    }

    #[test]
    fn a_flash_follows_its_unit_and_a_revert_forgets_it() {
        let mut s = Shields::default();
        let mut u = seen(7, BIPED, 20, 1.0);
        s.step(10, &[(u, Shield::Spartan)]);
        u.shield = 0.5;
        s.step(11, &[(u, Shield::Spartan)]);
        u.centre = [9.0, 9.0, 9.0];
        s.step(12, &[(u, Shield::Spartan)]);
        assert_eq!(s.lights(12)[0].origin, [9.0, 9.0, 9.0]);
        assert_eq!(s.lights(12)[0].colour, SPARTAN_COLOUR.map(|c| c * HIT_BRIGHTNESS));
        s.step(5, &[(u, Shield::Spartan)]);
        assert!(s.lights(5).is_empty(), "the tick went back");
    }

    #[test]
    fn a_view_takes_the_nearest_within_reach_up_to_its_cap() {
        let at = |handle, x| Emitted { kind: Kind::Plasma, handle, definition: 0, origin: [x, 0.0, 0.0], radius: 1.0, colour: [1.0; 3], weight: 1.0 };
        let lights = vec![at(1, 30.0), at(2, 5.0), at(3, MAX_DISTANCE + 1.0), at(4, 10.0)];
        let near = nearest(lights, [0.0; 3], 2);
        assert_eq!(near.iter().map(|e| e.handle).collect::<Vec<_>>(), [2, 4]);
    }
}
