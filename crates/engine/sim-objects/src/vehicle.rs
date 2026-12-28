//! The vehicle update `efde0`, its gate `f1320` and its contact reset
//! `f06c0` as typed Rust (docs/engine/sim-world/sim-world-design.md, slice K4; the
//! contract is docs/engine/sim-objects/object-update-bodies-units.md, "Slice 10
//! body"). The kind part of a vehicle's body is [`VehiclePart`], a
//! `record!` beside [`ObjectCore`]; the update is `async` over
//! [`VehicleHost`], which answers the reads of the game's data and makes
//! each guest callee one awaited guest call (`sim_bridge::sim_vehicle`).
//!
//! The body is a working copy ([`ObjectRecord`]): the update reads and
//! writes it through the core's and the part's field names, and every
//! callout is handed it so the live host can write it out before the call
//! and read it back after (a callee reads and writes the body). No
//! register, no `runtime`.
//!
//! Float arithmetic is `f32` in retail's operand order (scalar SSE on
//! every host this runs on). The x87 sequences are `fabs` and a compare
//! (exact in `f32`), `fsqrt` stored as `f32` (correctly rounded: the
//! extended square root rounds the same as the `f32` one) and the CRT's
//! `pow` `372d48`, a callout with its operands on the x87 stack.
//!
//! `xmm2` holds zero from the mean of the contacts' floats to the end of
//! `efde0` (the callees of that stretch compile with retail's
//! whole-program knowledge and leave it); the code below uses `0.0` there.
//!
//! | Callee | Registers in | Stack | Out |
//! |---|---|---|---|
//! | `1d24a0` | | component, rate | |
//! | `1d2460` | `ecx` component | | |
//! | `efc30` | `eax` object | | ([`decay_inputs`]: no guest call) |
//! | `b9b90` | `dl` 1 | object | |
//! | `ef4f0` | | object, `&cell` | the cell |
//! | `ef870` | `eax` object | | `al` |
//! | `efb60` | `eax` object | | `al` |
//! | `205510` | `ecx` `&vector`, `edx` definition `+2ac`, `esi` component | | `al`, the vector |
//! | `ba160` | `eax` object | `&matrix` | the matrix |
//! | `1cfb90` | `eax` `&vector`, `ecx` `&matrix`, `esi` the component's record (still in esi from `205510`; `1cfb90` reads its `+0x9c` first) | | |
//! | `f6670` | | object, flag | |
//! | `ba3d0` | `eax` object | | |
//! | `ba1d0` | `eax` object, `ecx` `&vector` | 0 | the vector |
//! | `205be0` | | `&contacts`, object | `al` |
//! | the type physics | by definition `+1f0` | | |
//! | `f6010` | `ecx` object | | |
//! | `f6bd0` | `eax` object | `&contacts` | |
//! | `cc380` | `eax` object | | `al` ([`carrier_word_set`]: no guest call) |
//! | `372d48` | `st(1)` base, `st(0)` exponent | | `st(0)` |
//! | `b77d0` | `esi` object, `eax` 0 | `&vector` | |
//! | `d6660` | `edx` `&record` | matg `+28` | `edx` (`sim_effects::damage::initial_record`: no guest call) |
//! | `d7b80` | | `&record`, child, -1, -1, -1, 0 | |
//! | `ba7f0` | | object, -1, 0, mask | |
//! | `113e40` | `eax` object | | `al` |
//! | `bba20` | `eax` object | | |
//! | `e6830` | | object | `al` |
//! | `111650` | | object, `&words` | `al` |
//! | `b9dd0` | `eax` object, `esi` body `+3d0` | | | (`b9ef0` is [`crate::object_position`]; only a root with no model node calls it) |
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_000ef.c`.

use guest_layout::{Datum, Fault, MemMut, Off};
use std::future::Future;

use crate::object_core::ObjectCore;
use crate::steps::{Marker, StepEvent, StepSound};
use crate::table::ObjectRecord;

/// The body size the part reaches: the channel slots end at `+428`.
pub const BODY_END: usize = 0x428;

guest_layout::record! {
    /// A vehicle body's kind part: the bytes from `+12c` to `+428`.
    /// Offsets count from the start of the part
    /// ([`ObjectRecord::part_field`]); the comment on each gives the
    /// body's.
    pub struct VehiclePart: 0x2fc, storage = bytes {
        /// Body `+12c`: the word `cc380` tests against none, of this
        /// body or of the one [`Self::CARRIER`] names.
        first_word @ 0: u32,
        /// Body `+134`. Bit 23 follows [`Self::MODE`] bit 0.
        flags @ (0x134 - 0x12c): u32,
        /// Body `+148`. Bit 0 steers [`Self::FLAGS`] bit 23; byte `+149`
        /// bit 5 raises the component's rate.
        mode @ (0x148 - 0x12c): u32,
        /// Body `+352`: the damage states' bits for a vehicle (the states'
        /// flags 10 to 15 or into it).
        damage_state_bits @ (0x352 - 0x12c): u16,
        /// Body `+248`: a handle `cc380` follows, none when this body
        /// is the one it tests.
        carrier @ (0x248 - 0x12c): u32,
        /// Body `+25c`: positive, it arms the pull toward the structure
        /// (types 3 and 5).
        pull @ (0x25c - 0x12c): f32,
        /// Body `+2c4`: the ramp [`Self::FLAGS`] bit 23 runs up and down
        /// between 0 and 1.
        ramp @ (0x2c4 - 0x12c): f32,
        /// Body `+348`: bit 0 and bit 1 follow the speed test; bit 2
        /// skips the type physics; bit 5 selects which of the two bits.
        state @ (0x348 - 0x12c): u8,
        /// Body `+349`: bit 0 lets the early mover run.
        mover @ (0x349 - 0x12c): u8,
        /// Body `+34c`: a count `f7156` of the function import scales by
        /// `BLEND_SCALE` into the weight that mixes two ratios.
        blend_count @ (0x34c - 0x12c): u8,
        /// Body `+34f`: the function import `f74f8` answers zero while it is
        /// zero.
        import_active @ (0x34f - 0x12c): u8,
        /// Body `+350`: the trick mode (`f42f0`; type 5's roll and loop): 0 none, 1 and 2 hold for
        /// the short limit, 3 for the long one.
        trick_mode @ (0x350 - 0x12c): u8,
        /// Body `+351`: the ticks the trick has run.
        trick_ticks @ (0x351 - 0x12c): u8,
        /// Body `+354`: the speed the state test reads.
        speed @ (0x354 - 0x12c): f32,
        /// Body `+358`, `+370`, `+374` and `+378`: input values
        /// [`decay_inputs`] runs down to zero, as it does [`Self::SPEED`]
        /// and [`Self::STEER`].
        input_358 @ (0x358 - 0x12c): f32,
        input_370 @ (0x370 - 0x12c): f32,
        input_374 @ (0x374 - 0x12c): f32,
        input_378 @ (0x378 - 0x12c): f32,
        /// Body `+384`: a count the jeep update (`f1f80`) multiplies by the
        /// step; the wheels coast while that is under half a second (or
        /// [`Self::MODE`] bit 1 is set).
        engine_ticks @ (0x384 - 0x12c): u8,
        /// Body `+38b`: the gear (`f1950` shifts it; `fe` and `ff` none), a
        /// byte [`decay_inputs`] sets to all ones.
        gear @ (0x38b - 0x12c): u8,
        /// Body `+38e`: one bit per friction contact, clear for a contact
        /// that pressed without sliding (the contact solver `2056e0` sets
        /// it).
        contact_mask @ (0x38e - 0x12c): u16,
        /// Body `+35c`: the pose channel weights of `f0760`.
        steer @ (0x35c - 0x12c): f32,
        /// Body `+360` and `+364`: the front and back wheels' travel
        /// within the definition's wheel circumference `+20c` (the jeep
        /// update `f1f80` moves them, the back one not while `+348` bit 5
        /// holds it); `f0760`'s `ground_speed` and `ground_speed_rear`
        /// and the tyre exports of `f6d10` divide them by `+20c`.
        front_wheel_travel @ (0x360 - 0x12c): f32,
        back_wheel_travel @ (0x364 - 0x12c): f32,
        /// Body `+368` and `+36c`: the left and right treads' travel, which
        /// the tank update `f1cd0` moves and `f6d10`'s tread exports divide
        /// by `+20c`.
        treads @ (0x368 - 0x12c): [f32; 2],
        /// Body `+390`: per contact point, the level the contact sound last
        /// sampled, a byte over 255 (`0xff` is one); the contact iterator's
        /// index picks the byte (`vehicle_contact_sound`).
        sampled_levels @ (0x390 - 0x12c): [u8; 8],
        /// Body `+398`: per contact point, the contact sound's smoothed
        /// level, a byte over 255; the pose channels weigh their list
        /// entries by it (`vehicle_pose`).
        analog @ (0x398 - 0x12c): [u8; 8],
        /// Body `+3bc`, `+3c4`, `+3c8`, `+3cc`: four handles the update
        /// clears each tick.
        link_a @ (0x3bc - 0x12c): u32,
        link_b @ (0x3c4 - 0x12c): u32,
        link_c @ (0x3c8 - 0x12c): u32,
        link_d @ (0x3cc - 0x12c): u32,
        /// Body `+3dc`: the float `f70e1` of the function import reads in
        /// place of [`Self::SPEED`] while the flag `f8070` (state bit 7) is set.
        flagged_speed @ (0x3dc - 0x12c): f32,
        /// Body `+3f0`: the vector `f70c6` of the function import takes in
        /// place of the body's velocity while that flag is set.
        flagged_vector @ (0x3f0 - 0x12c): [f32; 3],
        /// Body `+3fc`: the mean of the contact records' floats.
        contact_mean @ (0x3fc - 0x12c): f32,
        /// Body `+400`: the animation the pose channels were found for.
        animation @ (0x400 - 0x12c): u32,
        /// Body `+404..+41c`: six named channel records.
        channels @ (0x404 - 0x12c): [u32; 6],
        /// Body `+41c..+428`: three indexed channel records.
        indexed @ (0x41c - 0x12c): [u32; 3],
    }
}

/// Body `+bc`: the game tick the vehicle last woke on.
pub const WOKEN: Off<u32> = Off::new(0xbc);
/// Body `+c1`: bit 0 latches the early mover (it names the same byte as
/// `projectile::Body::LATCH`); bit 2 and bit 4 steer the component's rate.
pub const LATCH: Off<u8> = Off::new(0xc1);

const NONE: u32 = u32::MAX;
/// Contact records `f06c0` marks, their size and where they start.
const CONTACT_RECORDS: u32 = 16;
const CONTACT_SIZE: u32 = 0xd8;
const CONTACT_FIRST: u32 = 0xbc0;
/// The mean's floats: the contact buffer's `+134` (`[S+238]` from `[S+104]`)
/// and their stride.
pub const MEAN_FIRST: u32 = 0x134;
pub const MEAN_STRIDE: u32 = 0xa8;

/// The definition's fields the update reads, taken once at entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Definition {
    /// The tag's address (the callees that take a pointer into it).
    pub address: u32,
    /// `+1f0` (`i16`): the vehicle type.
    pub kind: i16,
    /// `+1ec`.
    pub flags_1ec: u32,
    /// `+214`: the speed the state test compares.
    pub speed: f32,
    /// `+218`.
    pub flier: u16,
    /// `+25c`: the ramp's rate a second.
    pub ramp_rate: f32,
    /// `+2ac` (a byte): bit 0 stops the physics.
    pub flags_2ac: u8,
    /// `+2e8` (`i32`): the contact records the mean is over.
    pub contacts: i32,
    /// `+264`: the engine's top angular velocity
    /// (`engine_maximum_angular_velocity`), which the engine word `+378`
    /// is read over.
    pub engine_top: f32,
    /// The block at `+2f4`, `+2f0` elements.
    pub blocks: Vec<Block>,
    /// Its Halo 2 vehicle body's counts ([`crate::vehicle_body`]): whether
    /// a pinning step keeps it ([`crate::steps::MovementSteps::vehicle_model`]).
    pub body: crate::vehicle_body::Halo2Body,
}

/// One element of the definition block at `+2f4` (stride `4c`): the word
/// at `+4` and the word at `+48`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub flags: u32,
    pub id: u32,
}

/// Image constants, read by the host: `45dbc0`, `45dbd8`, `45dbfc`,
/// `45dc00`, `45dc1c` (`f32`), `45e610` (`f64`), and two words the instruction stream holds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Constants {
    pub one: f32,
    pub rate_floor: f32,
    pub step_scale: f32,
    pub pow_base: f64,
    /// `45dc00`: [`decay_inputs`]' rate, which the step multiplies.
    pub decay_rate: f32,
    /// `45dc1c`: the magnitude under which [`decay_inputs`] zeroes a value.
    pub input_floor: f32,
    /// Compared with the animation manager's word `+7c`.
    pub idle_name: u32,
    /// Stored at `+24` and `+28` of the animation state's record.
    pub pair: u32,
}

/// The game time's tick (`+8`) and step (`+4`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    pub tick: u32,
    pub step: f32,
}

/// The active structure's fields: `+1c`, `+20`, `+1c0` and the point at
/// `+1c4`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Structure {
    pub top: f32,
    pub bottom: f32,
    pub radius: f32,
    pub point: [f32; 3],
}

/// The globals tag's record at `[[4e034c]+144]`: its word `+28` and float
/// `+5c`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Matg {
    pub link: u32,
    pub floor: f32,
}

/// A child object's fields: the type byte `+aa`, the damage flags `+10a`
/// and the next sibling `+c`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Child {
    pub kind: u8,
    pub damage: u16,
    pub next: Datum,
}

/// The reads and calls `efde0` makes. Each callout is handed the body: the
/// live host writes it out before the call and reads it back after.
pub trait VehicleHost {
    fn constants(&self) -> Constants;
    /// The definition tag `datum` names.
    fn definition(&self, datum: Datum) -> Definition;
    fn clock(&self) -> Clock;
    /// The network mode byte (`[game globals + c]`).
    fn network_mode(&self) -> u8;
    fn structure(&self) -> Structure;
    fn matg(&self) -> Matg;
    /// The physics component record `index` names.
    fn component(&self, index: u32) -> u32;
    fn child(&self, handle: Datum) -> Child;
    /// The contact records' floats ([`MEAN_FIRST`], [`MEAN_STRIDE`]).
    fn contact_floats(&self, count: usize) -> Vec<f32>;
    /// `f06c0` over the update's contact buffer ([`reset_contacts`]).
    fn contacts_reset(&mut self);

    fn component_rate(&mut self, component: u32, rate: f32) -> impl Future<Output = ()> + Send;
    fn component_commit(&mut self, component: u32) -> impl Future<Output = ()> + Send;
    /// `efc30(object)`: [`decay_inputs`] over the body, the step and the
    /// image's two constants. The live host calls the kernel; no guest call.
    fn gated(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    fn reattach(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `ef4f0(object, &cell)`: the cell is written.
    fn attach(&mut self, body: &mut ObjectRecord, object: u32, cell: &mut f32) -> impl Future<Output = ()> + Send;
    fn vehicle_update_flipping(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    fn vehicle_should_override_deactivation(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    /// `205510`: the early mover's displacement into `vector`.
    fn mover(
        &mut self,
        body: &mut ObjectRecord,
        component: u32,
        definition: u32,
        vector: &mut [f32; 3],
    ) -> impl Future<Output = bool> + Send;
    /// `ba160(object, &matrix)`.
    fn node_matrix(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = [u32; 13]> + Send;
    /// `1cfb90(&vector, &matrix)`, `esi` the component's record as at
    /// `0xf0005` (set for `205510` at `0xeffe4` and kept).
    fn mover_apply(
        &mut self,
        body: &mut ObjectRecord,
        record: u32,
        vector: &[f32; 3],
        matrix: &[u32; 13],
    ) -> impl Future<Output = ()> + Send;
    fn update_suspension(&mut self, body: &mut ObjectRecord, object: u32, flag: u32) -> impl Future<Output = ()> + Send;
    fn object_reset_interpolation(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `ba1d0(object, &vector, 0)`: the root's velocity change.
    fn root_velocity(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        vector: &mut [f32; 3],
    ) -> impl Future<Output = ()> + Send;
    /// `205be0(&contacts, object)`: gathers the contacts.
    fn gather(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    /// The type's physics over the contacts, `kind` a definition `+1f0`
    /// in `0..=6` (the host reads the image's jump table); `cell` is
    /// `ef4f0`'s float.
    fn physics(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        kind: u16,
        cell: f32,
    ) -> impl Future<Output = ()> + Send;
    fn create_vehicle_specific_effects(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    fn compute_airborne_ticks(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// A game's vehicle behaviours after the type's physics
    /// ([`crate::vehicle_behaviour`]): `game`'s
    /// ([`crate::movement::vehicle_game`]), for a definition whose format
    /// its behaviour claims (`sim_tags::formats`). Not a retail call: the
    /// default does nothing, as for every retail vehicle.
    fn game_behaviour(
        &mut self,
        _body: &mut ObjectRecord,
        _object: u32,
        _def: &Definition,
        _game: crate::movement::MovementModel,
    ) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }
    /// `cc380(object) -> al`: [`carrier_word_set`] over the body and the
    /// carrier's word `+12c`. The live host calls the kernel; no guest call.
    fn unit_driven_by_ai(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    /// `372d48`: `base` to the power `exponent`, rounded to `f32`.
    fn pow(&mut self, base: f64, exponent: f32) -> impl Future<Output = f32> + Send;
    /// `b77d0(object, &vector)`.
    fn pull(&mut self, body: &mut ObjectRecord, object: u32, vector: &[f32; 3]) -> impl Future<Output = ()> + Send;
    /// `d6660(&record, link)`: the child's record is the host's.
    fn child_record(&mut self, body: &mut ObjectRecord, link: u32) -> impl Future<Output = ()> + Send;
    /// `d7b80(&record, child, -1, -1, -1, 0)`.
    fn child_apply(&mut self, body: &mut ObjectRecord, child: Datum) -> impl Future<Output = ()> + Send;
    fn object_set_model_state_property_per_region(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        mask: u32,
    ) -> impl Future<Output = ()> + Send;
    fn post_state(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    fn wake_for_post(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    fn unit_actions(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    fn unit_animation(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        words: [u32; 3],
    ) -> impl Future<Output = bool> + Send;
    /// `b9ef0(object, body + 3d0)`: its `eax`, the out block. The live host runs
    /// [`crate::object_position::root_position`] and calls `b9dd0` for a root with no node.
    fn object_get_center_of_mass(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = u32> + Send;

    /// The movement steps games registered ([`crate::steps`]); the
    /// process's registry unless a host holds its own.
    fn movement_steps(&self) -> std::sync::Arc<crate::steps::MovementSteps> {
        crate::steps::registered()
    }

    /// The match's movement model; the first call of a match seals it
    /// against a rules override ([`crate::movement`]).
    fn movement_model(&mut self) -> crate::movement::MovementModel {
        crate::movement::resolve()
    }

    /// Whether the match plays the level's own game: each vehicle then
    /// runs the game of its format ([`crate::movement::vehicle_game`]).
    fn own_game(&mut self) -> bool {
        crate::movement::own_game()
    }

    /// The source format of the definition `datum` (the loaded map's
    /// table, `sim_tags::formats`).
    fn definition_format(&self, datum: u32) -> sim_tags::formats::TagFormat {
        sim_tags::formats::of(datum)
    }

    /// Runs `f` over the loaded map's tags for a registered step
    /// ([`crate::steps::StepHost::with_tags`]); `false` for a host with
    /// none.
    fn step_tags(&mut self, f: &mut dyn FnMut(&dyn sim_tags::TagBytes)) -> bool {
        let _ = f;
        false
    }

    /// Runs `f` over the level's structure for a registered step
    /// ([`crate::steps::StepHost::with_structure`]); `false` for a host
    /// with none.
    fn step_structure(&mut self, f: &mut dyn FnMut(&crate::steps::StructureView<'_>)) -> bool {
        let _ = f;
        false
    }

    /// Hands `object`'s physics root the velocities a registered step
    /// moves it at, world units and radians a second (`b77d0` with both
    /// vectors). The default does nothing.
    fn step_velocity(
        &mut self,
        _body: &mut ObjectRecord,
        _object: u32,
        _linear: [f32; 3],
        _angular: [f32; 3],
    ) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }

    /// A registered step's sound ([`StepEvent::Sound`]): the definition's
    /// suspension sound (`+288`) or crash sound (`+290`) started on the
    /// object at `scale`, as `f6670` starts the suspension sound
    /// (`189060`). The default names the gap.
    fn step_sound(
        &mut self,
        _body: &mut ObjectRecord,
        _object: u32,
        sound: StepSound,
        _scale: f32,
    ) -> impl Future<Output = ()> + Send {
        logging::gap!((), "vehicle: this host starts no registered step's {sound:?} sound (189060)");
        std::future::ready(())
    }

    /// A registered step's collision damage ([`StepEvent::CollisionDamage`]):
    /// the globals' vehicle environment collision damage (the falling damage
    /// block's `+2c`) on the object at `scale`, through the damage record
    /// `d6660` and `d7b80` as [`Self::child_record`] and
    /// [`Self::child_apply`] make them. The default names the gap.
    fn step_collision_damage(
        &mut self,
        _body: &mut ObjectRecord,
        _object: u32,
        _scale: f32,
    ) -> impl Future<Output = ()> + Send {
        logging::gap!((), "vehicle: this host applies no registered step's collision damage (d6660, d7b80)");
        std::future::ready(())
    }

    /// A registered step's surface contact ([`StepEvent::MaterialEffect`]),
    /// once a tick for each point in contact. The default names the gap.
    #[allow(clippy::too_many_arguments)]
    fn step_material_effect(
        &mut self,
        _body: &mut ObjectRecord,
        _object: u32,
        _point: u8,
        _material: Option<&'static str>,
        _position: [f32; 3],
        _direction: [f32; 3],
        _scale: f32,
        _wheel: Option<u8>,
        _slip: f32,
        _speed: f32,
        _metallic: bool,
    ) -> impl Future<Output = ()> + Send {
        logging::gap!((), "vehicle: this host spawns no registered step's material effect");
        std::future::ready(())
    }

    /// After a registered step's events: the contacts of `object` that
    /// asked for no [`Self::step_material_effect`] this tick end. The
    /// default keeps none.
    fn step_contacts_end(&mut self, _body: &mut ObjectRecord, _object: u32) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }

    /// A registered step's effect ([`StepEvent::Effect`]): the definition's
    /// effect (`+2a0`) spawned at `position` with incident `forward` and surface `normal`,
    /// as `f6060` spawns it at a hit (`1763a0`, `175fa0`). The default
    /// names the gap.
    fn step_effect(
        &mut self,
        _body: &mut ObjectRecord,
        _object: u32,
        _position: [f32; 3],
        _forward: [f32; 3],
        _normal: [f32; 3],
        _scale: f32,
    ) -> impl Future<Output = ()> + Send {
        logging::gap!((), "vehicle: this host spawns no registered step's effect (175fa0)");
        std::future::ready(())
    }

    /// The world frames of `object`'s markers `name` for a registered step
    /// ([`crate::steps::StepHost::markers`]; `b8d30`). `None` when the
    /// host cannot look markers up; the default names the gap.
    fn step_markers(&mut self, _body: &mut ObjectRecord, _object: u32, name: &str) -> Option<Vec<Marker>> {
        logging::gap!(None, "vehicle: this host looks up no marker for a registered step ({name})")
    }
}

/// The body's suspension levels (`+398`, one byte per suspension entry of
/// the animation graph) the vehicle pose `f0760` weighs the graph's list
/// entries by, and how many there are before the bytes at `+3a0`.
const SUSPENSION: usize = 0x398;
const SUSPENSION_LEVELS: usize = 8;

/// The body's angular velocity (`+94`, after the velocity at `+88`; world
/// radians a second).
const ANGULAR_VELOCITY: Off<[f32; 3]> = Off::new(0x94);

/// A registered step's view of the vehicle for one tick
/// ([`crate::steps::StepHost`]): the body's pose, the unit's control and
/// the game stores, read from the working copy; the tags and the
/// structure through the host. The body the step leaves and the events it
/// emits are kept for [`registered`] to place and apply; its marker
/// lookups go to the host at once.
struct StepView<'a, H: VehicleHost> {
    host: &'a mut H,
    body: &'a mut ObjectRecord,
    model: crate::movement::MovementModel,
    datum: u32,
    /// The definition's powered seats (`unit +0x1b8`): the seats whose
    /// power Halo 2's unit update ramps ([`crate::steps::Control::power`]).
    powered_seats: u32,
    stores: Option<crate::steps::HeldStores>,
    placed: Option<crate::steps::Body>,
    events: Vec<StepEvent>,
}

impl<H: VehicleHost> crate::steps::StepHost for StepView<'_, H> {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.stores.get_or_insert_with(crate::steps::take_stores).get(kind)
    }
    fn motion(&mut self, _: u32) -> Option<crate::steps::Motion> {
        None
    }
    fn set_motion(&mut self, _: u32, _: &crate::steps::Motion) {}
    fn biped(&mut self, _: u32) -> Option<std::sync::Arc<sim_tags::generated::Bipd>> {
        None
    }
    fn definition(&mut self, _: u32) -> Option<u32> {
        Some(self.datum)
    }
    fn with_tags(&mut self, f: &mut dyn FnMut(&dyn sim_tags::TagBytes)) -> bool {
        self.host.step_tags(f)
    }
    fn body(&mut self, _: u32) -> Option<crate::steps::Body> {
        let b = &*self.body;
        Some(crate::steps::Body {
            position: b.field(ObjectCore::POSITION),
            forward: b.field(ObjectCore::FORWARD),
            up: b.field(ObjectCore::UP),
            velocity: b.field(ObjectCore::VELOCITY),
            angular: b.field(ANGULAR_VELOCITY),
            attached: !b.field(ObjectCore::PARENT).is_none(),
        })
    }
    fn set_body(&mut self, _: u32, body: &crate::steps::Body) {
        self.placed = Some(*body);
    }
    fn right_vehicle(&mut self) -> u8 {
        if self.body.part_field(VehiclePart::STATE) & 0x40 == 0 { return 0; }
        self.body.field(Off::<u8>::new(0x34d))
    }
    fn righting_started(&mut self) {
        let state = self.body.part_field(VehiclePart::STATE);
        self.body.set_part_field(VehiclePart::STATE, state & !0x40);
        self.body.set_field(Off::<u8>::new(0x34d), 0);
        self.body.set_field(Off::<u8>::new(0x34e), 0);
    }
    fn control(&mut self, _: u32) -> Option<crate::steps::Control> {
        // A vehicle's body carries the unit part: its driver's control.
        let b = &*self.body;
        if b.body.len() < crate::unit_part::BODY_OFFSET + crate::UnitPart::SIZE {
            return None;
        }
        Some(crate::steps::Control {
            throttle: b.unit_field(crate::UnitPart::THROTTLE),
            facing: b.unit_field(crate::UnitPart::DESIRED_FACING),
            aim: b.unit_field(crate::UnitPart::DESIRED_AIM),
            crouch: b.unit_field(crate::UnitPart::CONTROL_FLAGS) & CROUCH_REQUEST != 0,
            jump: b.unit_field(crate::UnitPart::CONTROL_FLAGS) & JUMP_REQUEST != 0,
            ai: !b.unit_field(crate::UnitPart::ACTOR).is_none(),
            hover: b.part_field(VehiclePart::STATE) & HOVER != 0,
            power: seat_power(
                b.unit_field(crate::UnitPart::SEAT_POWER),
                [!b.unit_field(crate::UnitPart::DRIVER).is_none(), !b.unit_field(crate::UnitPart::GUNNER).is_none()],
                self.powered_seats,
            ),
        })
    }
    fn with_structure(&mut self, f: &mut dyn FnMut(&crate::steps::StructureView<'_>)) -> bool {
        self.host.step_structure(f)
    }
    fn note_gap(&mut self, why: &'static str) {
        crate::steps::note_unported(self.model, "vehicle", why);
        let (model, datum) = (self.model, self.datum);
        logging::gap!((), "{model} vehicle (definition {datum:#010x}): {why}")
    }
    fn event(&mut self, _: u32, event: &StepEvent) {
        self.events.push(event.clone());
    }
    fn markers(&mut self, object: u32, name: &str) -> Option<Vec<Marker>> {
        self.host.step_markers(&mut *self.body, object, name)
    }
}

/// Each seat's power for a step (driver, gunner): Halo 2's ramped
/// `power` (unit part `+0x130`, body `+0x25c`, raised by the unit update
/// `0xc5f85` while the seat is held) for a seat the definition has a powered
/// seat for, else 1 while the seat is `held` and 0 while it is empty.
pub fn seat_power(power: [f32; 2], held: [bool; 2], powered_seats: u32) -> [f32; 2] {
    std::array::from_fn(|i| if (i as u32) < powered_seats { power[i] } else { f32::from(u8::from(held[i])) })
}

/// Vehicle inputs come from the control packet (+0x148), including
/// playback and the driver's forwarded low half-word. A biped's crouch
/// state (+0x134 bit 23) is never set by a vehicle recording.
const CROUCH_REQUEST: u32 = 1;
const JUMP_REQUEST: u32 = 1 << 1;
/// [`VehiclePart::STATE`] bit 2: the hover hold ([`crate::steps::Control::hover`]).
const HOVER: u8 = 1 << 2;

/// A recording owns the vehicle's controls from 0x1fb48d until 0x1fb696
/// (unit +0x134 bit 22). A scripted hover can outlive that playback.
/// Both depend on the placed vehicle's physics even when the match has
/// selected another movement model. The flags travel in saved game state.
pub fn scripted_motion(unit_flags: u32, state: u8) -> bool {
    unit_flags & (1 << 22) != 0 || state & HOVER != 0
}

/// Halo 2's vehicle step, registered under `halo2` like any game's
/// (docs/dev/game-capabilities.md, "Vehicle physics"): its run is Halo 2's
/// vehicle update ([`update`]), which the dispatch runs in place
/// ([`crate::movement::Route::Native`]), so it costs no call and no
/// allocation. It moves vehicles only; it claims every vehicle definition
/// (Halo 2's form is the hub every game's drive meets), and [`update`]
/// names the gap of one with no Halo 2 drive. It claims no biped format,
/// so it never makes a format's vehicles ambiguous
/// ([`crate::steps::MovementSteps::vehicle_model`]).
pub struct Halo2Step;

impl crate::steps::MovementStep for Halo2Step {
    fn model(&self) -> crate::movement::MovementModel {
        crate::movement::MovementModel::Halo2
    }
    fn serves(&self, kind: crate::movement::Kind) -> bool {
        kind == crate::movement::Kind::Vehicle
    }
    fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
        false
    }
    fn claims_vehicle(&self, _: u32, _: &mut dyn crate::steps::StepHost) -> bool {
        true
    }
    fn native(&self) -> bool {
        true
    }
    /// Not called: the dispatch runs Halo 2's update in place. A caller
    /// that asks anyway gets a named gap, and Halo 2's update runs.
    fn step(&self, _: crate::movement::Kind, _: u32, _: &mut dyn crate::steps::StepHost) -> crate::steps::Step {
        crate::steps::Step::Unported("Halo 2's vehicle step is the vehicle update, run in place (Route::Native)")
    }
}

/// Registers Halo 2's vehicle step ([`Halo2Step`]) in the process's
/// registry: the composition root, once at startup, beside the other
/// games' steps.
pub fn register() {
    crate::steps::register(std::sync::Arc::new(Halo2Step));
}

/// Runs `f` over a step's view of the vehicle (for a claim on its
/// definition, [`crate::steps::MovementSteps::vehicle_claim`]), handing
/// back any stores it took.
fn with_view<H: VehicleHost, R>(
    host: &mut H,
    body: &mut ObjectRecord,
    model: crate::movement::MovementModel,
    datum: u32,
    powered_seats: u32,
    f: impl FnOnce(&mut StepView<'_, H>) -> R,
) -> R {
    let mut view = StepView { host, body, model, datum, powered_seats, stores: None, placed: None, events: Vec::new() };
    let answer = f(&mut view);
    if let Some(held) = view.stores.take() {
        crate::steps::put_stores(held);
    }
    answer
}

/// One tick of `object` through the registered step of `model`: the
/// update's `eax` when it ran (`al` 1; Halo 2's update does not run),
/// `None` when it did not. The body the step leaves is written to the
/// working copy and its velocities handed to the physics root
/// ([`VehicleHost::step_velocity`]); then its events are applied
/// ([`step_events`]).
#[allow(clippy::too_many_arguments)]
async fn registered<H: VehicleHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    steps: &crate::steps::MovementSteps,
    model: crate::movement::MovementModel,
    object: u32,
    datum: u32,
    def: &Definition,
    k: &Constants,
) -> Option<u32> {
    let (answer, placed, events) = {
        let mut view =
            StepView {
                host: &mut *host,
                body: &mut *body,
                model,
                datum,
                powered_seats: def.body.powered_seats,
                stores: None,
                placed: None,
                events: Vec::new(),
            };
        let answer = steps.step(model, crate::movement::Kind::Vehicle, object, &mut view);
        if let Some(held) = view.stores.take() {
            crate::steps::put_stores(held);
        }
        (answer, view.placed.take(), std::mem::take(&mut view.events))
    };
    if !crate::steps::ran(answer, model, "vehicle", datum) {
        return None;
    }
    if let Some(b) = placed {
        body.set_field(ObjectCore::POSITION, b.position);
        body.set_field(ObjectCore::FORWARD, b.forward);
        body.set_field(ObjectCore::UP, b.up);
        host.step_velocity(body, object, b.velocity, b.angular).await;
    }
    Some(step_events(host, body, object, def, k, events).await)
}

/// A registered step's events, in the order it emitted them, through
/// Halo 2's own vehicle-update pieces where the update has them (the blur
/// through [`set_state`], the riders through [`riders`], the animation
/// through the update's tail [`tail`]) and the host's services for the rest
/// (docs/games/h1/physics.md, "Outputs to animation and effects"). The
/// answer is the update's `eax`: `al` 1, as the step ran, and the high
/// bytes of `b9ef0`'s `eax` when the tail ran.
async fn step_events<H: VehicleHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    object: u32,
    def: &Definition,
    k: &Constants,
    events: Vec<StepEvent>,
) -> u32 {
    let mut animate = false;
    for event in events {
        match event {
            StepEvent::Sound { sound, scale } => host.step_sound(body, object, sound, scale).await,
            StepEvent::RiderDamage => riders(host, body).await,
            StepEvent::CollisionDamage { scale } => host.step_collision_damage(body, object, scale).await,
            StepEvent::MaterialEffect { point, material, position, direction, scale, wheel, slip, speed, metallic } => {
                host.step_material_effect(body, object, point, material, position, direction, scale, wheel, slip, speed, metallic).await
            }
            StepEvent::Effect { position, forward, normal, scale } => {
                host.step_effect(body, object, position, forward, normal, scale).await
            }
            StepEvent::Blur { on } => set_state(host, body, object, def, on).await,
            StepEvent::Pose { steering, speed, slide, thrust, brake, treads, hover, flight, engine, gear, suspension } => {
                let words = PoseWords { steering, speed, slide, wheels: [thrust, brake], treads, hover, flight, engine, gear };
                pose(body, def, words, &suspension)
            }
            // The tail runs once, after every other event.
            StepEvent::Animate => animate = true,
        }
    }
    host.step_contacts_end(body, object).await;
    if animate { tail(host, body, object, k, false).await | 1 } else { 1 }
}

/// [`StepEvent::Pose`]'s words, but the suspension.
struct PoseWords {
    steering: f32,
    speed: f32,
    slide: f32,
    wheels: [f32; 2],
    treads: [f32; 2],
    hover: f32,
    flight: f32,
    engine: f32,
    gear: u8,
}

/// [`StepEvent::Pose`]: the words the vehicle pose `f0760` weighs the
/// graph's channels by ([`crate::vehicle_pose`]) and the vehicle's
/// function exports (`f6d10`) read, where Halo 2's update leaves them:
///
/// | Word | Body | Read by `f6d10` as |
/// |---|---|---|
/// | `steering` | [`VehiclePart::STEER`] `+35c` | the turn over `+204`, `+208` |
/// | `speed` | [`VehiclePart::SPEED`] `+354` | the speed over `+1f4`, `+1f8` (and `f0760`'s `throttle`) |
/// | `slide` | [`VehiclePart::INPUT_358`] `+358` | the slide over `+22c`, `+230` |
/// | `wheels` | [`VehiclePart::FRONT_WHEEL_TRAVEL`] `+360`, [`VehiclePart::BACK_WHEEL_TRAVEL`] `+364` | the tyres' travel over `+20c` (`f0760`'s `ground_speed`, `ground_speed_rear`) |
/// | `treads` | [`VehiclePart::TREADS`] `+368`, `+36c` | the treads' travel over `+20c` |
/// | `hover` | [`VehiclePart::INPUT_370`] `+370` | as is (the hover type `f4800` moves it toward its share of grounded points) |
/// | `flight` | [`VehiclePart::INPUT_374`] `+374` | as is, and times the speed (the flier's thrust) |
/// | `engine` | [`VehiclePart::INPUT_378`] `+378`, times the definition's `+264` | the engine's angular velocity over `+264` (`f1950` integrates it) |
/// | `gear` | [`VehiclePart::GEAR`] `+38b` | `fe` and `ff` (none) silence the engine's mean |
///
/// and the suspension levels at body `+398` its list entries read, one
/// byte per suspension entry (`ff` is full). A level past the eighth has
/// no byte and is a named gap.
fn pose(body: &mut ObjectRecord, def: &Definition, w: PoseWords, suspension: &[u8]) {
    body.set_part_field(VehiclePart::STEER, w.steering);
    body.set_part_field(VehiclePart::SPEED, w.speed);
    body.set_part_field(VehiclePart::INPUT_358, w.slide);
    body.set_part_field(VehiclePart::FRONT_WHEEL_TRAVEL, w.wheels[0]);
    body.set_part_field(VehiclePart::BACK_WHEEL_TRAVEL, w.wheels[1]);
    body.set_part_field(VehiclePart::TREADS, w.treads);
    body.set_part_field(VehiclePart::INPUT_370, w.hover);
    body.set_part_field(VehiclePart::INPUT_374, w.flight);
    body.set_part_field(VehiclePart::INPUT_378, w.engine * def.engine_top);
    body.set_part_field(VehiclePart::GEAR, w.gear);
    let n = suspension.len().min(SUSPENSION_LEVELS);
    let (end, len) = (SUSPENSION + n, body.body.len());
    let Some(levels) = body.body.get_mut(SUSPENSION..end) else {
        unimplemented!("vehicle: the suspension levels at body +{SUSPENSION:#x} are outside the {len}-byte body")
    };
    levels.copy_from_slice(&suspension[..n]);
    if suspension.len() > SUSPENSION_LEVELS {
        logging::gap!(
            (),
            "vehicle: a step's {} suspension levels pass the body's {SUSPENSION_LEVELS} (+398..+3a0); the rest are dropped",
            suspension.len()
        );
    }
}

/// [`StepEvent::RiderDamage`]: `f0357..f041a`'s loop without its test (the
/// step made it): each biped child not flagged at `+10a` bit 7 gets the
/// globals' falling damage record (`d6660`) and applies it (`d7b80`).
async fn riders<H: VehicleHost>(host: &mut H, body: &mut ObjectRecord) {
    let matg = host.matg();
    let mut next = body.field(ObjectCore::FIRST_CHILD);
    while !next.is_none() {
        let child = host.child(next);
        if child.kind & 31 == 0 && child.damage >> 7 & 1 == 0 {
            host.child_record(body, matg.link).await;
            host.child_apply(body, next).await;
        }
        next = host.child(next).next;
    }
}

/// `f1320 (object: eax) -> al`: whether the damage flags' bit 2 is set and
/// the type is 5, or 4 with a definition `+218` of 1.
pub fn gate(damage_flags: u16, def: &Definition) -> bool {
    damage_flags >> 2 & 1 != 0 && (def.kind == 5 || (def.kind == 4 && def.flier == 1))
}

/// `f06c0 (buffer: eax)`: the first word of each of the 16 contact records
/// (`d8` bytes from `buffer + bc0`) set to none.
pub fn reset_contacts<M: MemMut + ?Sized>(m: &mut M, buffer: u32) -> Result<(), Fault> {
    for i in 0..CONTACT_RECORDS {
        m.write_bytes(buffer.wrapping_add(CONTACT_FIRST + CONTACT_SIZE * i), &0xffffu16.to_le_bytes())?;
    }
    Ok(())
}

/// `efc30 (object: eax)`: a destroyed vehicle's inputs run down. Byte
/// `+38b` is set to all ones and bit 5 of the state byte `+348` cleared,
/// then each of the floats at `+378`, `+354`, `+35c`, `+358`, `+370` and
/// `+374`, in that order, becomes zero when its magnitude is under
/// `floor` and its value times `step * rate` otherwise. A NaN has no
/// magnitude under `floor` (`comiss` of an unordered pair), so it
/// is scaled. Scalar SSE: the product is `f32`.
pub fn decay_inputs(body: &mut ObjectRecord, step: f32, rate: f32, floor: f32) {
    let scale = step * rate;
    body.set_part_field(VehiclePart::GEAR, 0xff);
    let state = body.part_field(VehiclePart::STATE);
    body.set_part_field(VehiclePart::STATE, state & 0xdf);
    for field in [
        VehiclePart::INPUT_378,
        VehiclePart::SPEED,
        VehiclePart::STEER,
        VehiclePart::INPUT_358,
        VehiclePart::INPUT_370,
        VehiclePart::INPUT_374,
    ] {
        let v: f32 = body.part_field(field);
        let magnitude = if v >= 0.0 { v } else { 0.0 - v };
        body.set_part_field(field, if floor > magnitude { 0.0 } else { v * scale });
    }
}

/// `cc380 (object: eax) -> al`: whether a word is set. The body's
/// word `+248` names a carrier, or none; the word is the carrier's
/// `+12c`, or this body's own when there is none, and "set" is not none.
/// `carrier_word` reads the carrier's.
pub fn carrier_word_set(body: &ObjectRecord, carrier_word: impl FnOnce(Datum) -> u32) -> bool {
    let carrier = body.part_field(VehiclePart::CARRIER);
    let word = if carrier == NONE { body.part_field(VehiclePart::FIRST_WORD) } else { carrier_word(Datum(carrier)) };
    word != NONE
}

fn flag(v: u32, bit: u32) -> bool {
    v >> bit & 1 != 0
}

/// The engine that last moved each vehicle, by object datum, and the tick
/// it did: `world.object`'s `drive.moved_by`
/// (docs/extensions/agent/agent-api-world.md, `drive`).
static MOVERS: std::sync::Mutex<Option<std::collections::HashMap<u32, (u32, crate::movement::MovementModel)>>> =
    std::sync::Mutex::new(None);

/// Entries past this are dropped whole (a long session's dead datums).
const MOVERS_KEPT: usize = 4096;

fn note_mover(object: u32, tick: u32, model: crate::movement::MovementModel) {
    let mut movers = MOVERS.lock().unwrap_or_else(|e| e.into_inner());
    let map = movers.get_or_insert_with(Default::default);
    if map.len() >= MOVERS_KEPT && !map.contains_key(&object) {
        map.clear();
    }
    map.insert(object, (tick, model));
}

/// The tick `object`'s update last ran and the engine that moved it then:
/// [`MovementModel::Halo2`](crate::movement::MovementModel::Halo2) for
/// Halo 2's update, otherwise the registered step's model.
pub fn mover(object: u32) -> Option<(u32, crate::movement::MovementModel)> {
    MOVERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&object).copied()
}

/// `efde0 (object) -> al`, and the high bytes of the `b9ef0` call's
/// `eax` retail returns with: the function's `eax`.
pub async fn update<H: VehicleHost>(host: &mut H, body: &mut ObjectRecord, object: u32) -> u32 {
    let k = host.constants();
    let def = host.definition(body.field(ObjectCore::DEFINITION));
    // A registered step moves the vehicle and answers `true` for the update
    // (the shared dispatch, docs/games/h1/physics.md, "Which objects").
    // A step that pins its format's vehicles keeps those whose definition
    // has no complete Halo 2 body; otherwise Gameplay, or the definition's
    // game under Native or scripted motion, selects the vehicle's game.
    // The step claims the definition by the record it carries.
    let datum = body.field(ObjectCore::DEFINITION).raw();
    let format = host.definition_format(datum);
    let model = host.movement_model();
    let scripted = scripted_motion(body.unit_field(crate::UnitPart::FLAGS), body.part_field(VehiclePart::STATE));
    let steps = host.movement_steps();
    let required = def.kind != 6 && steps.for_model(model).is_some_and(|s| s.requires_records());
    let game = if def.kind == 6 && steps.for_model(model).is_some_and(|s| s.requires_records()) {
        crate::movement::vehicle_game(model, true, format)
    } else {
        steps.vehicle_model(model, host.own_game() || scripted, format, def.body.complete())
    };
    let (driver, mut data) = with_view(host, body, game, datum, def.body.powered_seats, |view| steps.vehicle_claim(game, datum, view));
    // Halo 2's step drives on the definition's Halo 2 drive. One with no
    // friction and no hover points that carries another game's drive
    // record has none of its own (a converted vehicle the level build refit
    // no drive onto): it lacks the step's data, a named gap. Only the types
    // that drive on points can be told this way (0 tread, 1 wheeled, 4
    // hover): a flier, plane, boat or turret has no points in Halo 2's own
    // definitions either.
    if data.native && data.claim == crate::movement::Claim::Has && matches!(def.kind, 0 | 1 | 4) && def.blocks.is_empty() && def.contacts <= 0 {
        let other = with_view(host, body, driver, datum, def.body.powered_seats, |view| steps.vehicle_record(driver, datum, view));
        if other.is_some() {
            data.claim = crate::movement::Claim::Lacks;
        }
    }
    match crate::movement::route(driver, crate::movement::Kind::Vehicle, data) {
        crate::movement::Route::Gap(model) => crate::movement::note_gap(model, crate::movement::Kind::Vehicle, datum),
        crate::movement::Route::Registered(model) => {
            if let Some(eax) = registered(host, body, &steps, model, object, datum, &def, &k).await {
                note_mover(object, host.clock().tick, model);
                return eax;
            }
        }
        // Halo 2's step: its update, below.
        crate::movement::Route::Native(_) | crate::movement::Route::Halo2 => {}
    }
    if required {
        panic!("{model} cannot drive vehicle {datum:#010x} (type {}). Rebuild the level with its movement records", def.kind);
    }
    note_mover(object, host.clock().tick, crate::movement::MovementModel::Halo2);
    let gated = gate(body.field(ObjectCore::DAMAGE_FLAGS), &def);
    let mut changed = false;
    let mut cell = 0.0f32;

    // The component's rate: the controls' two bits, the larger of the
    // two, handed to the component.
    let component = body.field(ObjectCore::PHYSICS);
    if body.field(LATCH) & 0x10 != 0 && component != NONE {
        let record = host.component(component & 0xffff);
        let up = if flag(body.part_field(VehiclePart::MODE), 13) { k.one } else { 0.0 };
        let base = if body.field(LATCH) & 4 != 0 { k.one } else { 0.0 };
        let rate = if up > base { up } else { base };
        host.component_rate(record, rate).await;
        host.component_commit(record).await;
        if rate > k.rate_floor {
            changed = true;
        }
    }
    if body.field(LATCH) & 1 == 0 {
        body.set_field(WOKEN, host.clock().tick);
        changed = true;
    }
    if gated {
        host.gated(body, object).await;
    }

    'main: {
        if def.kind == 6 || gated {
            break 'main;
        }
        if body.field(ObjectCore::PHYSICS_FLAGS) >> 6 & 1 == 0 {
            break 'main;
        }
        if !body.field(ObjectCore::PARENT).is_none() {
            host.reattach(body, object).await;
            break 'main;
        }
        if def.flags_2ac & 1 != 0 {
            break 'main;
        }
        host.attach(body, object, &mut cell).await;
        changed |= host.vehicle_update_flipping(body, object).await;
        let ground = body.field(LATCH) & 1 == 0 || host.vehicle_should_override_deactivation(body, object).await;
        if ground {
            ground_path(host, body, object, &def, game, &k, cell, &mut changed).await;
        } else if body.part_field(VehiclePart::MOVER) & 1 != 0 {
            let component = body.field(ObjectCore::PHYSICS);
            if component != NONE {
                let record = host.component(component & 0xffff);
                let mut vector = [0.0f32; 3];
                if host.mover(body, record, def.address.wrapping_add(0x2ac), &mut vector).await {
                    let matrix = host.node_matrix(body, object).await;
                    host.mover_apply(body, record, &vector, &matrix).await;
                    host.update_suspension(body, object, 0).await;
                    host.object_reset_interpolation(body, object).await;
                }
            }
        }
        children(host, body, object, &def).await;
        ramp(host, body, &def, &k, &mut changed);
        state(host, body, object, &def).await;
    }

    tail(host, body, object, &k, changed).await
}

/// `f05c7..f0663`: the post-state wake, the unit's actions and animation,
/// the four links cleared and the root position (`b9ef0`); the answer is
/// `b9ef0`'s `eax` with `al` the OR of `changed`, the wake and the two
/// unit answers.
async fn tail<H: VehicleHost>(host: &mut H, body: &mut ObjectRecord, object: u32, k: &Constants, mut changed: bool) -> u32 {
    // `f05c7`: whether the vehicle is its own root, and the wake.
    let isolated = body.field(ObjectCore::PARENT).is_none()
        && (body.field(ObjectCore::PHYSICS) == NONE || body.field(LATCH) & 1 == 0);
    let posted = host.post_state(body, object).await;
    let wake = if posted { animation_wake(body, k, isolated) } else { isolated };
    if wake {
        changed = true;
        host.wake_for_post(body, object).await;
    }
    let actions = host.unit_actions(body, object).await;
    // `f0632..f064a`: the three words are zeroed, then `[esp+24]` and
    // `[esp+28]` are written after `push ebp`: the first two get the name,
    // the third (the request's bytes `+8` and `+9`) stays zero.
    let animation = host.unit_animation(body, object, [k.pair, k.pair, 0]).await;
    for link in [VehiclePart::LINK_A, VehiclePart::LINK_B, VehiclePart::LINK_C, VehiclePart::LINK_D] {
        body.set_part_field(link, NONE);
    }
    let eax = host.object_get_center_of_mass(body, object).await;
    (eax & !0xff) | u32::from(actions | animation | changed)
}

/// `f001e`..`f0346`: the contacts, the type's physics, the mean of the
/// contacts' floats and, for types 3 and 5 moving on a surface, the drag
/// and pull toward the structure's point.
async fn ground_path<H: VehicleHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    object: u32,
    def: &Definition,
    game: crate::movement::MovementModel,
    k: &Constants,
    cell: f32,
    changed: &mut bool,
) {
    host.contacts_reset();
    *changed = true;
    let mut vector = [0.0f32; 3];
    host.root_velocity(body, object, &mut vector).await;
    if !host.gather(body, object).await {
        return;
    }
    if body.part_field(VehiclePart::STATE) >> 2 & 1 == 0 && (0..=6).contains(&def.kind) {
        host.physics(body, object, def.kind as u16, cell).await;
    }
    host.create_vehicle_specific_effects(body, object).await;
    host.update_suspension(body, object, 1).await;
    host.compute_airborne_ticks(body, object).await;
    host.game_behaviour(body, object, def, game).await;

    let mut sum = 0.0f32;
    if def.contacts > 0 {
        for v in host.contact_floats(def.contacts as usize) {
            sum += v;
        }
    }
    let mean = if def.contacts == 0 { 0.0 } else { sum / def.contacts as f32 };
    body.set_part_field(VehiclePart::CONTACT_MEAN, mean);

    let on_surface = body.field(ObjectCore::PHYSICS_FLAGS) >> 6 & 1 != 0;
    let kind = def.kind as u8;
    // `1 << (kind & 31)` against types 3 and 5.
    if !on_surface || (1u32 << (kind & 31)) & 0x28 == 0 {
        return;
    }
    if !(body.part_field(VehiclePart::PULL) > 0.0) {
        return;
    }
    if host.unit_driven_by_ai(body, object).await || body.field(ObjectCore::DAMAGE_FLAGS) >> 2 & 1 != 0 {
        return;
    }
    let structure = host.structure();
    let step = host.clock().step;
    let scale = step * k.step_scale;
    let decay = host.pow(k.pow_base, step).await;
    host.root_velocity(body, object, &mut vector).await;
    drag(&mut vector, body.field(ObjectCore::POSITION), &structure, scale, decay);
    host.pull(body, object, &vector).await;
}

/// `f0203`..`f0346`: the drag on the velocity change and the pull toward
/// the structure's point, in scalar SSE with `fsqrt` for the distance.
/// `scale` is the tick scaled, `decay` `372d48`'s answer.
pub fn drag(vector: &mut [f32; 3], position: [f32; 3], s: &Structure, scale: f32, decay: f32) {
    let z = position[2];
    let mut x4 = s.top;
    let mut skipped = true;
    // `jnp` after `ucomiss`: ordered and equal.
    if !(x4 == 0.0) && x4 > z {
        let x0 = vector[2] * decay;
        x4 = (x4 - z) * scale + x0;
        vector[2] = x4;
        skipped = false;
    }
    if skipped {
        x4 = vector[2];
    }
    let mut x0 = s.bottom;
    if !(x0 == 0.0) && z > x0 {
        x4 *= decay;
        x0 = (x0 - z) * scale + x4;
        x4 = x0;
        vector[2] = x4;
    }
    let x6 = s.radius;
    if x6 == 0.0 {
        return;
    }
    let x2 = s.point[1] - position[1];
    let x3 = s.point[2] - position[2];
    let x1 = s.point[0] - position[0];
    let distance = x3 * x3 + x2 * x2 + x1 * x1;
    if distance <= x6 * x6 || distance.is_nan() {
        return;
    }
    x4 *= decay;
    let d = distance.sqrt();
    let k = (d - x6) / d * scale;
    vector[0] += x1 * k;
    vector[1] += x2 * k;
    vector[2] = x3 * k + x4;
}

/// `f0357`..`f041a`: each biped child not flagged at `+10a` bit 7 gets
/// its record and applies it, when the vehicle falls below the globals'
/// floor and the definition asks for it.
async fn children<H: VehicleHost>(host: &mut H, body: &mut ObjectRecord, object: u32, def: &Definition) {
    if host.network_mode() == 4 || !flag(def.flags_1ec, 6) {
        return;
    }
    let matg = host.matg();
    let mut vector = [0.0f32; 3];
    host.root_velocity(body, object, &mut vector).await;
    // `xmm2` is zero: the floor is its negation.
    let floor = 0.0f32 - matg.floor;
    if floor <= vector[2] || floor.is_nan() || vector[2].is_nan() {
        return;
    }
    riders(host, body).await;
}

/// `f041a`..`f04e0`: flag 23 follows the mode, and the ramp runs to 1 or
/// back to 0 by the definition's rate.
fn ramp<H: VehicleHost>(host: &H, body: &mut ObjectRecord, def: &Definition, k: &Constants, changed: &mut bool) {
    let mut flags = body.part_field(VehiclePart::FLAGS);
    if body.part_field(VehiclePart::MODE) & 1 != 0 {
        flags |= 0x80_0000;
    } else {
        flags &= !0x80_0000;
    }
    body.set_part_field(VehiclePart::FLAGS, flags);
    let t = body.part_field(VehiclePart::RAMP);
    let step = host.clock().step;
    if flags >> 23 & 1 != 0 {
        if k.one <= t || k.one.is_nan() || t.is_nan() {
            return;
        }
        let mut x0 = def.ramp_rate * step + t;
        body.set_part_field(VehiclePart::RAMP, x0);
        if x0 > k.one {
            x0 = k.one;
        }
        body.set_part_field(VehiclePart::RAMP, x0);
    } else {
        if t <= 0.0 || t.is_nan() {
            return;
        }
        let x0 = t - def.ramp_rate * step;
        body.set_part_field(VehiclePart::RAMP, x0);
        let x0 = if x0 <= 0.0 || x0.is_nan() { 0.0 } else { x0 };
        body.set_part_field(VehiclePart::RAMP, x0);
    }
    *changed = true;
}

/// `f04e0`..`f05c0`: the speed against the definition's, and when the
/// answer differs from the state's bit, the block's flagged elements
/// (`ba7f0`) and the two state bits.
async fn state<H: VehicleHost>(host: &mut H, body: &mut ObjectRecord, object: u32, def: &Definition) {
    // `fcomip` leaves CF for below and for unordered.
    let fast = body.part_field(VehiclePart::SPEED).abs() >= def.speed;
    set_state(host, body, object, def, fast).await;
}

/// The rest of `f04e0..f05c0` after the speed test: the state's bit against `fast` and, when they differ,
/// the block's flagged elements (`ba7f0`) and the two state bits. The
/// speed test of [`state`], or a registered step's blur decision
/// ([`StepEvent::Blur`]).
async fn set_state<H: VehicleHost>(host: &mut H, body: &mut ObjectRecord, object: u32, def: &Definition, fast: bool) {
    let state = body.part_field(VehiclePart::STATE);
    let selects = state >> 5 & 1 != 0;
    let current = if selects { state >> 1 & 1 } else { state & 1 } != 0;
    if fast == current {
        return;
    }
    let mut mask = if fast { u32::MAX } else { 0 };
    if selects {
        for block in &def.blocks {
            if block.flags >> 4 & 1 != 0 && block.id != NONE {
                mask &= !(1u32 << (block.id & 31));
            }
        }
    }
    host.object_set_model_state_property_per_region(body, object, mask).await;
    let mut state = body.part_field(VehiclePart::STATE);
    if state >> 5 & 1 != 0 {
        if fast {
            state |= 2;
        } else {
            state &= !2;
        }
        state &= !1;
    } else {
        state &= !2;
        if fast {
            state |= 1;
        } else {
            state &= !1;
        }
    }
    // `f057a..f05be` writes the bits and goes to `f05c7`: the result byte
    // `[S+12]` is not touched.
    body.set_part_field(VehiclePart::STATE, state);
}

/// `f05ed`: the wake for post, from the animation manager (a record inside
/// the body at `+12a`'s offset): wake when it has no state (`+68`), no tag
/// (`+0`), no animation index (`+6`), or a name other than idle's (`+7c`);
/// otherwise when the vehicle is its own root.
fn animation_wake(body: &ObjectRecord, k: &Constants, isolated: bool) -> bool {
    let offset = body.field(ObjectCore::ANIMATION_MANAGER);
    let at = usize::try_from(offset)
        .ok()
        .filter(|&at| at + 0x80 <= body.body.len())
        .unwrap_or_else(|| {
            unimplemented!(
                "vehicle: the animation manager offset {offset:#x} is not inside the {}-byte body",
                body.body.len()
            )
        });
    let word = |o: usize| u32::from_le_bytes(body.body[at + o..at + o + 4].try_into().expect("four bytes"));
    if word(0x68) == NONE || word(0) == NONE {
        return true;
    }
    if u16::from_le_bytes([body.body[at + 6], body.body[at + 7]]) == 0xffff {
        return true;
    }
    word(0x7c) != k.idle_name || isolated
}

pub mod import;

#[cfg(test)]
mod tests;
