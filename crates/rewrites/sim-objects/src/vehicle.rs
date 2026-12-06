//! The vehicle update `efde0`, its gate `f1320` and its contact reset
//! `f06c0` as typed Rust (docs/rewrites/sim-world/sim-world-design.md, slice K4; the
//! contract is docs/rewrites/sim-objects/object-update-bodies-units.md, "Slice 10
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
        /// Body `+350`: the ramp kind (`f42f0`): 0 none, 1 and 2 hold for
        /// the short limit, 3 for the long one.
        ramp_kind @ (0x350 - 0x12c): u8,
        /// Body `+351`: the ticks the ramp has run.
        ramp_age @ (0x351 - 0x12c): u8,
        /// Body `+354`: the speed the state test reads.
        speed @ (0x354 - 0x12c): f32,
        /// Body `+358`, `+370`, `+374` and `+378`: input values
        /// [`decay_inputs`] runs down to zero, as it does [`Self::SPEED`]
        /// and [`Self::STEER`].
        input_358 @ (0x358 - 0x12c): f32,
        input_370 @ (0x370 - 0x12c): f32,
        input_374 @ (0x374 - 0x12c): f32,
        input_378 @ (0x378 - 0x12c): f32,
        /// Body `+38b`: a byte [`decay_inputs`] sets to all ones.
        hold @ (0x38b - 0x12c): u8,
        /// Body `+35c`: the pose channel weights of `f0760`.
        steer @ (0x35c - 0x12c): f32,
        thrust @ (0x360 - 0x12c): f32,
        brake @ (0x364 - 0x12c): f32,
        /// Body `+398`: a byte over 255.
        analog @ (0x398 - 0x12c): u8,
        /// Body `+3bc`, `+3c4`, `+3c8`, `+3cc`: four handles the update
        /// clears each tick.
        link_a @ (0x3bc - 0x12c): u32,
        link_b @ (0x3c4 - 0x12c): u32,
        link_c @ (0x3c8 - 0x12c): u32,
        link_d @ (0x3cc - 0x12c): u32,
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
    /// The block at `+2f4`, `+2f0` elements.
    pub blocks: Vec<Block>,
    /// The `h1mv` entry the mark at `+a4` names (`+a8`), for a converted
    /// Halo 1 vehicle ([`crate::h1`]); `None` for every Halo 2 vehicle.
    pub h1mv: Option<u32>,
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
    fn ef870(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    fn efb60(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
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
    fn f6670(&mut self, body: &mut ObjectRecord, object: u32, flag: u32) -> impl Future<Output = ()> + Send;
    fn ba3d0(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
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
    fn f6010(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    fn f6bd0(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// The `vehi` engine extension's Halo 3 behaviours after the type's
    /// physics ([`crate::vehicle_physics::h3_extension::step`]), for a
    /// definition in Halo 3's format (`sim_tags::formats`). Not a retail
    /// call: the default does nothing, as for every retail vehicle.
    fn h3_extension(
        &mut self,
        _body: &mut ObjectRecord,
        _object: u32,
        _def: &Definition,
    ) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }
    /// `cc380(object) -> al`: [`carrier_word_set`] over the body and the
    /// carrier's word `+12c`. The live host calls the kernel; no guest call.
    fn cc380(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    /// `372d48`: `base` to the power `exponent`, rounded to `f32`.
    fn pow(&mut self, base: f64, exponent: f32) -> impl Future<Output = f32> + Send;
    /// `b77d0(object, &vector)`.
    fn pull(&mut self, body: &mut ObjectRecord, object: u32, vector: &[f32; 3]) -> impl Future<Output = ()> + Send;
    /// `d6660(&record, link)`: the child's record is the host's.
    fn child_record(&mut self, body: &mut ObjectRecord, link: u32) -> impl Future<Output = ()> + Send;
    /// `d7b80(&record, child, -1, -1, -1, 0)`.
    fn child_apply(&mut self, body: &mut ObjectRecord, child: Datum) -> impl Future<Output = ()> + Send;
    fn ba7f0(&mut self, body: &mut ObjectRecord, object: u32, mask: u32) -> impl Future<Output = ()> + Send;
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
    fn b9ef0(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = u32> + Send;

    /// The Halo 1 vehicle step (`sim_h1::vehicle::step`, Halo 1's
    /// `0x39450`) for a vehicle whose definition names the `h1mv` entry
    /// `entry`. A host with no `H1` store answers [`crate::h1::NO_STORE`].
    fn h1_step(&mut self, body: &mut ObjectRecord, object: u32, entry: u32) -> crate::h1::Step {
        let _ = (body, object, entry);
        crate::h1::Step::Unported(crate::h1::NO_STORE)
    }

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
    body.set_part_field(VehiclePart::HOLD, 0xff);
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

/// `efde0 (object) -> al`, and the high bytes of the `b9ef0` call's
/// `eax` the register-level body returned with: the function's `eax`.
pub async fn update<H: VehicleHost>(host: &mut H, body: &mut ObjectRecord, object: u32) -> u32 {
    let k = host.constants();
    let def = host.definition(body.field(ObjectCore::DEFINITION));
    // A converted Halo 1 vehicle moves by Halo 1's step, which answers
    // `true` for the update (**S**: what `0x39450` returns is read by the
    // slice that ports its tail).
    // (the shared dispatch, docs/rewrites/h1-physics.md, "Which objects").
    let datum = body.field(ObjectCore::DEFINITION).raw();
    let model = host.movement_model();
    let steps = host.movement_steps();
    let claim = steps.claim(model, crate::movement::Kind::Vehicle, sim_tags::formats::of(datum));
    match crate::movement::route(model, crate::movement::Kind::Vehicle, crate::movement::Data { h1: def.h1mv.is_some(), claim }) {
        crate::movement::Route::Halo1 => {
            let entry = def.h1mv.expect("the route has the mark");
            if crate::h1::ran(host.h1_step(body, object, entry), "vehicle", entry) {
                return 1;
            }
        }
        crate::movement::Route::Gap(model) => crate::movement::note_gap(model, crate::movement::Kind::Vehicle, datum),
        crate::movement::Route::Registered(model) => {
            if crate::steps::ran(steps.step(model, crate::movement::Kind::Vehicle, object, &mut crate::steps::NoHost), model, "vehicle", datum) {
                return 1;
            }
        }
        crate::movement::Route::Halo2 => {}
    }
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
        changed |= host.ef870(body, object).await;
        let ground = body.field(LATCH) & 1 == 0 || host.efb60(body, object).await;
        if ground {
            ground_path(host, body, object, &def, &k, cell, &mut changed).await;
        } else if body.part_field(VehiclePart::MOVER) & 1 != 0 {
            let component = body.field(ObjectCore::PHYSICS);
            if component != NONE {
                let record = host.component(component & 0xffff);
                let mut vector = [0.0f32; 3];
                if host.mover(body, record, def.address.wrapping_add(0x2ac), &mut vector).await {
                    let matrix = host.node_matrix(body, object).await;
                    host.mover_apply(body, record, &vector, &matrix).await;
                    host.f6670(body, object, 0).await;
                    host.ba3d0(body, object).await;
                }
            }
        }
        children(host, body, object, &def).await;
        ramp(host, body, &def, &k, &mut changed);
        state(host, body, object, &def).await;
    }

    // `f05c7`: whether the vehicle is its own root, and the wake.
    let isolated = body.field(ObjectCore::PARENT).is_none()
        && (body.field(ObjectCore::PHYSICS) == NONE || body.field(LATCH) & 1 == 0);
    let posted = host.post_state(body, object).await;
    let wake = if posted { animation_wake(body, &k, isolated) } else { isolated };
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
    let eax = host.b9ef0(body, object).await;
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
    host.f6010(body, object).await;
    host.f6670(body, object, 1).await;
    host.f6bd0(body, object).await;
    host.h3_extension(body, object, def).await;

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
    if host.cc380(body, object).await || body.field(ObjectCore::DAMAGE_FLAGS) >> 2 & 1 != 0 {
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
    host.ba7f0(body, object, mask).await;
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

#[cfg(test)]
mod tests;
