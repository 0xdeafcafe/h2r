//! The Jackal shield in the left hand (docs/extensions/game/vr-head-look.md,
//! "Jackal shield"): the pure part. A dead Jackal's shield section becomes
//! one salvage item with the section's charge; a left grip takes it into the
//! left weapon slot beside a one-handed primary; the worn shield blocks the
//! shots that meet its outline at the accepted wrist pose, and its energy
//! depletes and recharges by the section's values.
//!
//! Everything here is a function of the admitted inputs
//! ([`input_hands::hand_admit::Admitted`]) and a [`Scene`] the game's glue reads
//! from the sim: no clock, no renderer, integers for the energy. The hold is
//! `input_hands::hand_command::Owner::Shield`, which the grip and a lost hand do
//! not end (a drop does).
//!
//! The tag's numbers: the Jackal's `shield` damage section authors no
//! vitality, delay or recharge ([`Section`]), and the outline and which side
//! blocks are not in any tag. [`Values`] and [`Outline`] come from the
//! scene, and a scene without them salvages nothing and names the gap
//! ([`Out::gap`]).

use std::collections::{BTreeMap, BTreeSet};

use input_hands::hand_admit::Admitted;
use input_hands::hand_command::{
    Authority, Cause, Commands, Outcome, Owner, QPose, Reach, Record, Side, Target, World,
};
use serde::{Deserialize, Serialize};

/// The local seat.
pub const SEAT: u8 = 0;
/// How near the left grip is to the item to take it, metres.
pub const GRAB_M: f32 = 0.15;
/// How near it is for the prompt to show, metres.
pub const FOCUS_M: f32 = 0.30;

/// The section's numbers, in whole milli-units and ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Values {
    /// The full charge, milli-units of the section's vitality.
    pub capacity: u32,
    /// Ticks after a hit before the charge recharges.
    pub hit_delay: u32,
    /// Ticks after a depletion before it recharges.
    pub depleted_delay: u32,
    /// Ticks a recharge takes from empty to full.
    pub recharge_ticks: u32,
}

impl Values {
    fn rate(&self) -> u32 {
        self.capacity.div_ceil(self.recharge_ticks.max(1)).max(1)
    }
}

/// The bytes of one damage section in a model's damage info (`hlmt +0x60`,
/// the section block at `+0xbc`, stride [`SECTION_BYTES`]; the engine's
/// `info + 0xbc` count and `+0xc0` list).
pub const SECTION_BYTES: usize = 0x38;
/// The section's name on the Jackal's model.
pub const SHIELD_SECTION: &str = "shield";

/// What a damage section authors, read from its element bytes. Offsets
/// (checked on the grunt and elite models too): `+0` name (string ID),
/// `+4` flags, `+8` a word (not a float: the Jackal's sections read
/// `0x100`, `0x180`, `1`), `+0xc` the vitality percentage (elite body 1.0,
/// grunt head 0.1); `+0x10` on is the instant-response block, zero on the
/// Jackal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub flags: u32,
    pub word: u32,
    pub vitality: f32,
}

impl Section {
    /// Reads an element; `None` if it is shorter than a section.
    pub fn parse(element: &[u8]) -> Option<Self> {
        let at = |o: usize| element.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        Some(Self {
            flags: at(4)?,
            word: at(8)?,
            vitality: f32::from_bits(at(0xc)?),
        })
    }

    /// The full charge the tag authors, in milli-units of vitality, or why
    /// there is none. The Jackal's shield section authors no vitality, so
    /// the charge, the delays and the recharge time are the owner's to set
    /// (docs/extensions/game/vr-head-look.md, "Jackal shield").
    pub fn capacity(&self) -> Result<u32, &'static str> {
        if self.vitality.is_finite() && self.vitality > 0.0 {
            Ok((self.vitality * 1000.0).round() as u32)
        } else {
            Err("the jackal shield section authors no vitality (+0xc is 0)")
        }
    }
}

/// One shield's charge; it persists with the item across a drop and a
/// pickup, and every item's charge advances each tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Charge {
    pub energy: u32,
    pub depleted: bool,
    /// Ticks until the recharge starts.
    pub wait: u32,
}

impl Charge {
    pub fn full(v: &Values) -> Self {
        Self {
            energy: v.capacity,
            depleted: false,
            wait: 0,
        }
    }

    /// Takes `damage` (milli-units) and returns what the field could not
    /// hold: the overflow that reaches the wearer. A depleted shield holds
    /// nothing.
    pub fn absorb(&mut self, damage: u32, v: &Values) -> u32 {
        if self.depleted {
            return damage;
        }
        let held = damage.min(self.energy);
        self.energy -= held;
        self.wait = v.hit_delay;
        if self.energy == 0 {
            self.depleted = true;
            self.wait = v.depleted_delay;
        }
        damage - held
    }

    /// One tick of the recharge.
    pub fn step(&mut self, v: &Values) {
        if self.wait > 0 {
            self.wait -= 1;
        } else if self.energy < v.capacity {
            self.energy = (self.energy + v.rate()).min(v.capacity);
        }
        if self.depleted && self.energy >= v.capacity {
            self.depleted = false;
        }
    }

    /// Whether the field stands (not depleted).
    pub fn up(&self) -> bool {
        !self.depleted && self.energy > 0
    }
}

/// The field's shape in the wrist frame, metres: an ellipse in the local xy
/// plane at `centre` (from the grip), a rim of `rim` inside its edge, and a
/// rectangular notch cut from it. The front faces local -z. Calibrated in
/// Studio from the Jackal model's `shield` permutation (`target_shield`
/// marker); the numbers are the scene's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub centre: [f32; 3],
    pub half: [f32; 2],
    pub rim: f32,
    /// `[x0, y0, x1, y1]` of the notch.
    pub notch: [f32; 4],
    /// Whether a shot from behind the field is blocked too.
    pub rear_blocks: bool,
}

/// Where a shot met the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Zone {
    Centre,
    Rim,
    Notch,
    /// Off the outline.
    Miss,
    /// From behind, where the rear does not block.
    Rear,
}

/// A shot in the recentred frame, metres; `dir` is a unit vector.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub origin: [f32; 3],
    pub dir: [f32; 3],
    /// The shot's reach before anything else stops it.
    pub length: f32,
    /// Milli-units of the section's vitality.
    pub damage: u32,
}

/// What the field did to a shot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub zone: Zone,
    /// Distance along the shot to the field; the glue takes the nearer of
    /// this and the world's own hit.
    pub at: f32,
    pub point: [f32; 3],
    /// Whether the field stopped it (up, in a blocking zone).
    pub blocked: bool,
    /// What reaches the wearer: all of it unblocked, the overflow blocked.
    pub passed: u32,
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let t = cross([q[0], q[1], q[2]], v).map(|c| 2.0 * c);
    let w = cross([q[0], q[1], q[2]], t);
    [0, 1, 2].map(|i| v[i] + q[3] * t[i] + w[i])
}

fn inverse(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

/// Where `shot` meets the field at the wrist `pose`: the zone, the distance
/// along the shot and the point; `None` if it never reaches the plane.
pub fn zone_of(outline: &Outline, pose: QPose, shot: &Shot) -> Option<(Zone, f32, [f32; 3])> {
    let q = pose.rotation();
    let offset = rotate(q, outline.centre);
    let c = [0, 1, 2].map(|i| pose.metres()[i] + offset[i]);
    let n = rotate(q, [0.0, 0.0, -1.0]);
    let den: f32 = (0..3).map(|i| shot.dir[i] * n[i]).sum();
    if den.abs() < 1e-6 {
        return None;
    }
    let t: f32 = (0..3).map(|i| (c[i] - shot.origin[i]) * n[i]).sum::<f32>() / den;
    if !(0.0..=shot.length).contains(&t) {
        return None;
    }
    let point = [0, 1, 2].map(|i| shot.origin[i] + shot.dir[i] * t);
    let local = rotate(inverse(q), [0, 1, 2].map(|i| point[i] - c[i]));
    let (x, y) = (local[0], local[1]);
    let [a, b] = outline.half;
    let ring = |k: f32| (x / (a - k).max(1e-4)).powi(2) + (y / (b - k).max(1e-4)).powi(2);
    let zone = if ring(0.0) > 1.0 {
        Zone::Miss
    } else if x >= outline.notch[0]
        && x <= outline.notch[2]
        && y >= outline.notch[1]
        && y <= outline.notch[3]
    {
        Zone::Notch
    } else if den > 0.0 && !outline.rear_blocks {
        // The shot travels along the front normal: it comes from behind.
        Zone::Rear
    } else if ring(outline.rim) > 1.0 {
        Zone::Rim
    } else {
        Zone::Centre
    };
    Some((zone, t, point))
}

/// What the left hand shows for an item in focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Prompt {
    Take,
    SidearmNeeded,
    LeftHandOccupied,
}

/// The right hand's gun.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Primary {
    #[default]
    None,
    OneHanded,
    TwoHanded,
}

/// A Jackal that died this tick.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Death {
    pub jackal: Target,
    /// Where it fell, world units.
    pub at: [f32; 3],
    /// Its shield section was present (not the `shieldless` variant, not
    /// already detached).
    pub had_shield: bool,
    /// The section's charge, read from the Jackal.
    pub charge: Charge,
}

/// A shield item the sim holds (on the ground, or worn: the worn one stays
/// listed so the state can tell it is gone).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub target: Target,
    pub world: [f32; 3],
}

/// What the sim shows at a tick.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub values: Option<Values>,
    pub outline: Option<Outline>,
    pub deaths: Vec<Death>,
    pub items: Vec<Item>,
    pub primary: Primary,
    /// A weapon is in the left (dual) slot.
    pub left_slot_taken: bool,
    /// The left Y edge of this tick.
    pub drop: bool,
    /// A cast from the eye meets a wall before the nearest item.
    pub blocked: bool,
    /// The retail camera, the rig heading and the metres in a world unit.
    pub camera: [f32; 3],
    pub rig: f32,
    pub unit_m: f32,
}

impl Scene {
    fn hand_world(&self, hand: [f32; 3]) -> [f32; 3] {
        let (offset, _, _) = input_hands::hand_aim::gun_frame_at_scale(
            self.rig,
            hand,
            [0.0, 0.0, 0.0, 1.0],
            self.unit_m.max(1e-6),
        );
        [0, 1, 2].map(|i| self.camera[i] + offset[i])
    }

    fn metres_from(&self, hand: [f32; 3], item: &Item) -> f32 {
        let at = self.hand_world(hand);
        let d2: f32 = (0..3).map(|i| (at[i] - item.world[i]).powi(2)).sum();
        d2.sqrt() * self.unit_m
    }

    /// Why a take is refused, if it is.
    pub fn refusal(&self, left: Owner) -> Option<Prompt> {
        if self.left_slot_taken || left != Owner::Free {
            Some(Prompt::LeftHandOccupied)
        } else if self.primary != Primary::OneHanded {
            Some(Prompt::SidearmNeeded)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ItemState {
    generation: u16,
    charge: Charge,
}

struct Ask<'a> {
    scene: &'a Scene,
    live: &'a BTreeMap<u32, ItemState>,
    allowed: bool,
}

impl World for Ask<'_> {
    fn generation(&self, datum: u32) -> Option<u16> {
        self.live.get(&datum).map(|i| i.generation)
    }
    fn legal(&self, seat: u8, side: Side, _: Target) -> Option<Owner> {
        (seat == SEAT && side == Side::Left && self.allowed).then_some(Owner::Shield)
    }
    fn reach(&self, _: u8, hand: [f32; 3], target: Target) -> Reach {
        let Some(item) = self.scene.items.iter().find(|i| i.target == target) else {
            return Reach::TooFar;
        };
        if self.scene.metres_from(hand, item) > GRAB_M {
            Reach::TooFar
        } else if self.scene.blocked {
            Reach::Obstructed
        } else {
            Reach::Clear
        }
    }
}

/// A spawn the glue makes: one shield item at `at` with `charge`, then
/// calls [`State::spawned`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spawn {
    pub jackal: Target,
    pub at: [f32; 3],
    pub charge: Charge,
}

/// What one step asks of the game.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Out {
    pub spawn: Vec<Spawn>,
    /// Put this item in the left weapon slot.
    pub equip: Option<Target>,
    /// Drop the worn item: the item and the hand's place, world units.
    pub drop: Option<(Target, [f32; 3])>,
    /// What the item in focus says.
    pub prompt: Option<(Target, Prompt)>,
    /// Whether the field stands this tick (worn, tracked within the grace,
    /// charged).
    pub field_up: bool,
    pub records: Vec<Record>,
    /// A value the glue could not read: nothing is salvaged.
    pub gap: Option<&'static str>,
}

/// The feature's state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    commands: Commands,
    authority: Authority,
    /// Jackals already salvaged, by datum handle (salt included).
    salvaged: BTreeSet<u32>,
    /// Spawns asked and not yet seen.
    pending: BTreeMap<u32, Charge>,
    items: BTreeMap<u32, ItemState>,
    /// The worn item.
    worn: Option<Target>,
    /// The left grip's last valid pose: the wrist the field stands at.
    wrist: Option<QPose>,
    tick: Option<u64>,
}

impl State {
    /// The glue made the item for `jackal` (a [`Spawn`]).
    pub fn spawned(&mut self, jackal: Target, item: Target) {
        if let Some(charge) = self.pending.remove(&jackal.datum) {
            self.items.insert(
                item.datum,
                ItemState {
                    generation: item.generation,
                    charge,
                },
            );
        }
    }

    /// The datums the next step needs live.
    pub fn watch(&self) -> Vec<u32> {
        self.items.keys().copied().collect()
    }

    pub fn worn(&self) -> Option<Target> {
        self.worn
    }

    pub fn charge(&self, item: u32) -> Option<Charge> {
        self.items.get(&item).map(|i| i.charge)
    }

    pub fn owner(&self) -> Owner {
        self.authority.owner(SEAT, Side::Left)
    }

    /// The hands whose gestures a hold silences, left first.
    pub fn owned(&self) -> [bool; 2] {
        self.authority.owned(SEAT)
    }

    /// Whether the worn field stands now.
    pub fn field_up(&self) -> bool {
        self.authority.lost_ticks(SEAT, Side::Left) <= input_hands::hand_command::FREEZE_TICKS
            && self
                .worn
                .and_then(|w| self.items.get(&w.datum))
                .is_some_and(|i| i.charge.up())
    }

    /// Releases every hold (death, a vehicle, a level transfer); the worn
    /// item stays in the sim where retail leaves it.
    pub fn clear(&mut self, tick: u64, cause: Cause) {
        match cause {
            Cause::Level => {
                self.authority.clear_all(tick, cause);
                self.tick = None;
                self.items.clear();
                self.pending.clear();
                self.salvaged.clear();
            }
            _ => self.authority.clear_seat(tick, SEAT, cause),
        }
        self.worn = None;
        self.wrist = None;
        self.commands.clear();
    }

    /// One tick.
    pub fn step(&mut self, tick: u64, adm: &Admitted, scene: &Scene) -> Out {
        if self.tick.is_some_and(|t| tick < t) {
            self.clear(tick, Cause::Level);
        }
        self.tick = Some(tick);
        let mut out = Out::default();
        let (Some(values), Some(_)) = (scene.values, scene.outline) else {
            out.gap = Some("jackal shield values or outline unread");
            return out;
        };

        // Salvage once per Jackal, in death order.
        for d in &scene.deaths {
            if d.had_shield && self.salvaged.insert(d.jackal.datum) {
                self.pending.insert(d.jackal.datum, d.charge);
                out.spawn.push(Spawn {
                    jackal: d.jackal,
                    at: d.at,
                    charge: d.charge,
                });
            }
        }
        // An item the sim no longer has is gone with its charge.
        self.items.retain(|d, i| {
            scene
                .items
                .iter()
                .any(|it| it.target.datum == *d && it.target.generation == i.generation)
        });
        if self
            .worn
            .is_some_and(|w| !self.items.contains_key(&w.datum))
        {
            self.worn = None;
            out.records
                .extend(self.authority.expire_for(&[Owner::Shield], tick, SEAT, Side::Left));
        }
        for item in self.items.values_mut() {
            item.charge.step(&values);
        }

        let left_owner = self.authority.owner(SEAT, Side::Left);
        let hand = adm.hands.map(|h| h[0].grip.p).unwrap_or_default();
        let focus = scene
            .items
            .iter()
            .filter(|i| self.items.contains_key(&i.target.datum))
            .map(|i| (scene.metres_from(hand, i), i.target))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.datum.cmp(&b.1.datum)))
            .filter(|(d, _)| *d <= FOCUS_M && left_owner == Owner::Free);
        let refusal = scene.refusal(left_owner);
        if let Some((_, t)) = focus {
            out.prompt = Some((t, refusal.unwrap_or(Prompt::Take)));
        }
        let left = self
            .commands
            .make_side(Side::Left, SEAT, tick, adm, focus.map(|(_, t)| t));
        if left.valid {
            self.wrist = Some(left.pose);
        }
        let ask = Ask {
            scene,
            live: &self.items,
            allowed: refusal.is_none(),
        };
        let records = self.authority.resolve_for(&[Owner::Shield], &[left], &ask);
        for r in &records {
            match r.outcome {
                Outcome::Accepted {
                    owner: Owner::Shield,
                    target: Some(t),
                } => {
                    self.worn = Some(t);
                    out.equip = Some(t);
                }
                Outcome::Cleared(_) => self.worn = None,
                _ => {}
            }
        }
        out.records.extend(records);

        if scene.drop
            && let Some(w) = self.worn.take()
        {
            let at = scene.hand_world(self.wrist.unwrap_or_default().metres());
            out.records
                .extend(self.authority.expire_for(&[Owner::Shield], tick, SEAT, Side::Left));
            out.drop = Some((w, at));
        }
        out.field_up = self.field_up();
        out
    }

    /// What the worn shield does to `shot` at its accepted wrist pose; a
    /// blocked shot spends the charge. `None` when no field stands or the
    /// shot never reaches it.
    pub fn block(&mut self, scene: &Scene, shot: &Shot) -> Option<Block> {
        let (values, outline) = (scene.values?, scene.outline?);
        if !self.field_up() {
            return None;
        }
        let (wrist, worn) = (self.wrist?, self.worn?);
        let (zone, at, point) = zone_of(&outline, wrist, shot)?;
        let stops = matches!(zone, Zone::Centre | Zone::Rim);
        let item = self.items.get_mut(&worn.datum)?;
        let passed = if stops {
            item.charge.absorb(shot.damage, &values)
        } else {
            shot.damage
        };
        Some(Block {
            zone,
            at,
            point,
            blocked: stops,
            passed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The Jackal model's three sections as the tag stores them
    /// (`objects\characters\jackal\jackal.hlmt`, 05a's repository copy).
    const JACKAL_SECTIONS: [&str; 3] = [
        "ffffffff0e000000000100000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
        "ffff00000c000000800100000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
        "ffff000005000000010000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    ];

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn the_jackals_shield_section_is_read_and_authors_no_vitality() {
        let shield = Section::parse(&bytes(JACKAL_SECTIONS[2])).unwrap();
        assert_eq!((shield.flags, shield.word), (5, 1));
        assert_eq!(shield.vitality, 0.0);
        assert!(shield.capacity().is_err());
        // The body's and the head's read the same way.
        assert_eq!(Section::parse(&bytes(JACKAL_SECTIONS[0])).unwrap().flags, 0xe);
        assert_eq!(Section::parse(&bytes(JACKAL_SECTIONS[1])).unwrap().word, 0x180);
        assert_eq!(JACKAL_SECTIONS[0].len() / 2, SECTION_BYTES);
    }

    #[test]
    fn an_authored_vitality_is_milli_units_and_a_short_element_is_refused() {
        let mut e = vec![0u8; SECTION_BYTES];
        e[0xc..0x10].copy_from_slice(&0.1f32.to_le_bytes());
        assert_eq!(Section::parse(&e).unwrap().capacity(), Ok(100));
        assert_eq!(Section::parse(&e[..0xc]), None);
    }

    use input_hands::hand_admit::Admission;
    use input_hands::hand_admit::Sample;
    use input_hands::hand_command::FREEZE_TICKS;
    use input_hands::hands::{Hand, Pose};

    const UNIT_M: f32 = 3.048;
    const VALUES: Values = Values {
        capacity: 1000,
        hit_delay: 4,
        depleted_delay: 10,
        recharge_ticks: 20,
    };
    const OUTLINE: Outline = Outline {
        centre: [0.0, 0.0, 0.0],
        half: [0.2, 0.3],
        rim: 0.05,
        notch: [-0.05, 0.15, 0.05, 0.3],
        rear_blocks: false,
    };
    const JACKAL: Target = Target {
        datum: 100,
        generation: 1,
    };
    const ITEM: Target = Target {
        datum: 200,
        generation: 4,
    };
    /// The left hand at rest, 0.3 m ahead of the rig origin (-z local).
    const HAND: [f32; 3] = [0.0, 0.0, -0.3];

    fn sample(id: u64, grip: bool, tracked: bool) -> Sample {
        let at = Pose {
            q: [0.0, 0.0, 0.0, 1.0],
            p: HAND,
        };
        let h = Hand {
            grip: at,
            aim: at,
            v: [0.0; 3],
            w: [0.0; 3],
            ok: 3,
        };
        Sample {
            epoch: 0,
            id,
            head: Some(([0.0, 0.0, 0.0, 1.0], [0.0, 1.6, 0.0])),
            hands: Some(if tracked {
                [h, h]
            } else {
                [Hand::untracked(); 2]
            }),
            left_grip: grip,
            right_grip: false,
            rx: Some(0.0),
        }
    }

    fn scene() -> Scene {
        // The recentred hand at (0, 0, -0.3) is 0.3 m ahead; the item
        // stands where the hand does.
        let probe = Scene {
            unit_m: UNIT_M,
            ..Scene::default()
        };
        let at = probe.hand_world(HAND);
        Scene {
            values: Some(VALUES),
            outline: Some(OUTLINE),
            items: vec![Item {
                target: ITEM,
                world: at,
            }],
            primary: Primary::OneHanded,
            unit_m: UNIT_M,
            ..probe
        }
    }

    fn death(charge: Charge) -> Death {
        Death {
            jackal: JACKAL,
            at: [1.0, 2.0, 3.0],
            had_shield: true,
            charge,
        }
    }

    /// A run: the admission, then the state, a tick at a time.
    struct Rig {
        adm: Admission,
        st: State,
        tick: u64,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                adm: Admission::default(),
                st: State::default(),
                tick: 0,
            }
        }
        fn step(&mut self, mut s: Sample, scene: &Scene) -> Out {
            self.tick += 1;
            s.id = self.tick;
            let a = self.adm.step_masked(self.tick, vec![s], self.st.owned());
            self.st.step(self.tick, &a, scene)
        }
        /// A rig that has salvaged a Jackal and has the item seen.
        fn with_item(charge: Charge) -> Self {
            let mut r = Self::new();
            let mut sc = scene();
            sc.deaths = vec![death(charge)];
            let out = r.step(sample(1, false, true), &sc);
            assert_eq!(out.spawn.len(), 1);
            r.st.spawned(JACKAL, ITEM);
            r
        }
        fn take(&mut self, sc: &Scene) -> Out {
            self.step(sample(0, false, true), sc);
            let out = self.step(sample(0, true, true), sc);
            self.step(sample(0, false, true), sc);
            out
        }
    }

    #[test]
    fn a_jackal_is_salvaged_once_with_the_charge_it_died_with() {
        let spent = Charge {
            energy: 120,
            depleted: false,
            wait: 3,
        };
        let mut r = Rig::new();
        let mut sc = scene();
        sc.deaths = vec![death(spent)];
        let out = r.step(sample(1, false, true), &sc);
        assert_eq!(out.spawn.len(), 1);
        assert_eq!(out.spawn[0].charge, spent);
        // The same death reported again, or after the item exists: nothing.
        assert!(r.step(sample(2, false, true), &sc).spawn.is_empty());
        r.st.spawned(JACKAL, ITEM);
        assert_eq!(r.st.charge(ITEM.datum).unwrap().energy, 120);
        assert!(r.step(sample(3, false, true), &sc).spawn.is_empty());
        // A shieldless Jackal and a second Jackal.
        let mut sc2 = scene();
        sc2.deaths = vec![
            Death {
                had_shield: false,
                jackal: Target {
                    datum: 101,
                    generation: 1,
                },
                ..death(spent)
            },
            Death {
                jackal: Target {
                    datum: 102,
                    generation: 1,
                },
                ..death(spent)
            },
        ];
        let out = r.step(sample(4, false, true), &sc2);
        assert_eq!(out.spawn.len(), 1);
        assert_eq!(out.spawn[0].jackal.datum, 102);
    }

    #[test]
    fn unread_values_salvage_nothing_and_name_the_gap() {
        let mut r = Rig::new();
        let mut sc = scene();
        sc.values = None;
        sc.deaths = vec![death(Charge::full(&VALUES))];
        let out = r.step(sample(1, false, true), &sc);
        assert!(out.spawn.is_empty());
        assert!(out.gap.is_some());
    }

    #[test]
    fn a_left_grip_takes_the_shield_beside_a_one_handed_gun_and_keeps_it_after_the_grip() {
        let mut r = Rig::with_item(Charge::full(&VALUES));
        let sc = scene();
        r.step(sample(5, false, true), &sc);
        let out = r.step(sample(6, true, true), &sc);
        assert_eq!(out.prompt, Some((ITEM, Prompt::Take)));
        assert_eq!(out.equip, Some(ITEM));
        assert_eq!(r.st.owner(), Owner::Shield);
        let out = r.step(sample(7, false, true), &sc);
        assert_eq!(
            r.st.worn(),
            Some(ITEM),
            "the grip is let go, the shield stays"
        );
        assert!(out.field_up);
    }

    #[test]
    fn a_take_is_refused_by_name() {
        for (primary, taken, want) in [
            (Primary::TwoHanded, false, Prompt::SidearmNeeded),
            (Primary::None, false, Prompt::SidearmNeeded),
            (Primary::OneHanded, true, Prompt::LeftHandOccupied),
            (Primary::TwoHanded, true, Prompt::LeftHandOccupied),
        ] {
            let mut r = Rig::with_item(Charge::full(&VALUES));
            let mut sc = scene();
            sc.primary = primary;
            sc.left_slot_taken = taken;
            r.step(sample(5, false, true), &sc);
            let out = r.step(sample(6, true, true), &sc);
            assert_eq!(out.prompt, Some((ITEM, want)));
            assert_eq!(out.equip, None, "{primary:?} {taken}");
            assert!(r.st.worn().is_none());
            assert!(out.records.iter().any(|x| matches!(
                x.outcome,
                Outcome::Rejected(input_hands::hand_command::Reason::Illegal)
            )));
        }
    }

    #[test]
    fn a_far_or_walled_off_item_is_not_taken() {
        let mut r = Rig::with_item(Charge::full(&VALUES));
        let mut sc = scene();
        sc.items[0].world[0] += 1.0;
        r.step(sample(5, false, true), &sc);
        assert_eq!(r.step(sample(6, true, true), &sc).equip, None);
        let mut r = Rig::with_item(Charge::full(&VALUES));
        let mut sc = scene();
        sc.blocked = true;
        r.step(sample(5, false, true), &sc);
        assert_eq!(r.step(sample(6, true, true), &sc).equip, None);
    }

    fn worn(charge: Charge) -> (Rig, Scene) {
        let mut r = Rig::with_item(charge);
        let sc = scene();
        r.take(&sc);
        assert_eq!(r.st.worn(), Some(ITEM));
        (r, sc)
    }

    /// A shot at the field from `at` (rig metres) along -z toward the hand.
    fn shot_at(x: f32, y: f32, damage: u32) -> Shot {
        Shot {
            origin: [HAND[0] + x, HAND[1] + y, HAND[2] + 1.0],
            dir: [0.0, 0.0, -1.0],
            length: 5.0,
            damage,
        }
    }

    #[test]
    fn a_shot_is_blocked_at_the_centre_and_rim_and_passes_the_notch_and_a_miss() {
        let (mut r, sc) = worn(Charge::full(&VALUES));
        // The wrist faces the shooter: local -z is the front, so a shot
        // travelling +z hits it. Aim the shots the other way round.
        let from_front = |x: f32, y: f32| Shot {
            origin: [HAND[0] + x, HAND[1] + y, HAND[2] - 1.0],
            dir: [0.0, 0.0, 1.0],
            length: 5.0,
            damage: 10,
        };
        let centre = r.st.block(&sc, &from_front(0.0, -0.1)).unwrap();
        assert_eq!(
            (centre.zone, centre.blocked, centre.passed),
            (Zone::Centre, true, 0)
        );
        assert!((centre.at - 1.0).abs() < 1e-3);
        let rim = r.st.block(&sc, &from_front(0.0, -0.28)).unwrap();
        assert_eq!((rim.zone, rim.blocked), (Zone::Rim, true));
        let notch = r.st.block(&sc, &from_front(0.0, 0.2)).unwrap();
        assert_eq!(
            (notch.zone, notch.blocked, notch.passed),
            (Zone::Notch, false, 10)
        );
        let miss = r.st.block(&sc, &from_front(0.5, 0.0)).unwrap();
        assert_eq!((miss.zone, miss.blocked), (Zone::Miss, false));
        // Short of the field: it never arrives.
        let mut short = from_front(0.0, 0.0);
        short.length = 0.5;
        assert!(r.st.block(&sc, &short).is_none());
        // From behind: passes (the rear does not block here).
        let back = r.st.block(&sc, &shot_at(0.0, -0.1, 10)).unwrap();
        assert_eq!(
            (back.zone, back.blocked, back.passed),
            (Zone::Rear, false, 10)
        );
    }

    #[test]
    fn the_wrist_pose_turns_the_field() {
        let (mut r, sc) = worn(Charge::full(&VALUES));
        // Turned a quarter about y: the front faces -x, so a shot along +z
        // runs edge on and never meets it, while one along +x does.
        r.st.wrist = Some(QPose::new(HAND, [0.0, SQ, 0.0, SQ]));
        let along_z = Shot {
            origin: [HAND[0], HAND[1], HAND[2] - 1.0],
            dir: [0.0, 0.0, 1.0],
            length: 5.0,
            damage: 10,
        };
        assert!(r.st.block(&sc, &along_z).is_none());
        let along_x = Shot {
            origin: [HAND[0] - 1.0, HAND[1], HAND[2]],
            dir: [1.0, 0.0, 0.0],
            length: 5.0,
            damage: 10,
        };
        assert_eq!(r.st.block(&sc, &along_x).unwrap().zone, Zone::Centre);
    }

    const SQ: f32 = std::f32::consts::FRAC_1_SQRT_2;

    fn front(damage: u32) -> Shot {
        Shot {
            origin: [HAND[0], HAND[1] - 0.1, HAND[2] - 1.0],
            dir: [0.0, 0.0, 1.0],
            length: 5.0,
            damage,
        }
    }

    #[test]
    fn energy_depletes_lets_the_overflow_through_and_recharges_after_its_delays() {
        let (mut r, sc) = worn(Charge::full(&VALUES));
        let b = r.st.block(&sc, &front(600)).unwrap();
        assert_eq!(b.passed, 0);
        let b = r.st.block(&sc, &front(600)).unwrap();
        assert_eq!((b.blocked, b.passed), (true, 200), "400 held, 200 overflow");
        assert!(r.st.charge(ITEM.datum).unwrap().depleted);
        // Depleted: no field, the next shot is not even seen.
        r.step(sample(50, false, true), &sc);
        assert!(r.st.block(&sc, &front(10)).is_none());
        // Delay of 10 ticks, then 50 a tick (1000 / 20): full after 20 more.
        for i in 0..9 {
            r.step(sample(60 + i, false, true), &sc);
        }
        assert_eq!(r.st.charge(ITEM.datum).unwrap().energy, 0);
        for i in 0..19 {
            r.step(sample(80 + i, false, true), &sc);
        }
        let c = r.st.charge(ITEM.datum).unwrap();
        assert!(c.depleted && c.energy == 950, "{c:?}");
        r.step(sample(120, false, true), &sc);
        let c = r.st.charge(ITEM.datum).unwrap();
        assert!(!c.depleted && c.energy == 1000);
        assert!(r.st.block(&sc, &front(10)).unwrap().blocked);
    }

    #[test]
    fn a_hit_delays_the_recharge() {
        let (mut r, sc) = worn(Charge::full(&VALUES));
        r.st.block(&sc, &front(500)).unwrap();
        for _ in 0..4 {
            r.step(sample(50, false, true), &sc);
        }
        assert_eq!(r.st.charge(ITEM.datum).unwrap().energy, 500, "waiting");
        r.step(sample(51, false, true), &sc);
        assert_eq!(r.st.charge(ITEM.datum).unwrap().energy, 550);
    }

    #[test]
    fn left_y_drops_it_and_the_depletion_persists_across_the_pickup() {
        let (mut r, mut sc) = worn(Charge::full(&VALUES));
        r.st.block(&sc, &front(1000)).unwrap();
        let spent = r.st.charge(ITEM.datum).unwrap();
        assert!(spent.depleted);
        sc.drop = true;
        let out = r.step(sample(60, false, true), &sc);
        assert_eq!(out.drop.map(|d| d.0), Some(ITEM));
        assert!(r.st.worn().is_none());
        assert_eq!(r.st.owner(), Owner::Free);
        sc.drop = false;
        // Pick it up again at once: the same item, the same depletion and
        // the wait one tick shorter per tick since.
        let out = r.take(&sc);
        assert_eq!(out.equip, Some(ITEM));
        let again = r.st.charge(ITEM.datum).unwrap();
        assert!(again.depleted && again.energy == 0);
        assert!(again.wait < spent.wait);
        assert!(!r.step(sample(90, false, true), &sc).field_up, "still down");
    }

    #[test]
    fn a_lost_hand_suspends_the_field_and_a_regained_one_raises_it() {
        let (mut r, sc) = worn(Charge::full(&VALUES));
        assert!(r.step(sample(50, false, true), &sc).field_up);
        for i in 0..FREEZE_TICKS as u64 {
            let out = r.step(sample(60 + i, false, false), &sc);
            assert!(out.field_up, "held for the grace");
        }
        let out = r.step(sample(70, false, false), &sc);
        assert!(!out.field_up);
        assert!(r.st.block(&sc, &front(10)).is_none());
        assert_eq!(r.st.worn(), Some(ITEM), "still worn");
        assert!(r.step(sample(71, false, true), &sc).field_up);
    }

    #[test]
    fn a_vanished_item_ends_the_hold_and_death_clears_it() {
        let (mut r, mut sc) = worn(Charge::full(&VALUES));
        sc.items.clear();
        r.step(sample(50, false, true), &sc);
        assert!(r.st.worn().is_none());
        assert_eq!(r.st.owner(), Owner::Free);
        let (mut r, sc) = worn(Charge::full(&VALUES));
        r.st.clear(99, Cause::Death);
        assert!(r.st.worn().is_none());
        assert!(!r.step(sample(50, false, true), &sc).field_up);
    }

    #[test]
    fn the_same_inputs_give_the_same_state_and_a_snapshot_round_trips() {
        let run = || {
            let (mut r, sc) = worn(Charge::full(&VALUES));
            r.st.block(&sc, &front(300));
            for i in 0..7 {
                r.step(sample(50 + i, false, true), &sc);
            }
            r.st
        };
        let (a, b) = (run(), run());
        assert_eq!(a, b);
        let json = serde_json::to_vec(&a).unwrap();
        assert_eq!(serde_json::from_slice::<State>(&json).unwrap(), a);
    }
}
