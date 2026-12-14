//! The row's host: what the light kernels ask of the game and the guest
//! (`sim_objects::lights::{LightHost, record::RecordHost}`), answered over the
//! driver's [`Callouts`]. The data the kernels read from guest memory no
//! store holds (the light definitions in the tag table, the image's
//! constants, the game clock) is read through [`Callouts::read`]; every
//! guest function is one declared callout ([`super::rows`]).
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `bab40` OBJECT_FUNCTION_VALUE | stack: owner, function argument `+50`, `&weight` | weight cell |
//! | `c2d00` | stack: light | the element's list |
//!
//! The list removal `1cae40` is [`super::lists::remove`]. The owner's root `baf80`, tests `b9ce0` and `b9d20` and colour source
//! `bad50` are `sim_effects::tree` over the objects store; the evaluator
//! `13b390`, source `13bb90`, packed colour `13bc00` and fade curve `17ca10`
//! are [`super::leaves`]; the colour curve `131d60` and blend `131c20` are
//! `sim_objects::lights::colour`.
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_*.c`.
//!
//! The kernel holds the light table across a callout; the store holds it
//! the rest of the time. A callout that reads or writes the lights hands the
//! table to the store first and takes it back after, so the seam scatters
//! what the kernel changed and imports what the callee wrote.

use std::sync::Arc;

use guest_layout::entry::{GuestCall, Regs};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use sim_objects::LightTable;
use sim_objects::lights::record::{self, Animated, Constants, DEFINITION_LEN, Evaluated, GameTime, RecordHost};
use sim_objects::lights::{self, LightHost, LightRecord, colour};
use sim_effects::tree;
use sim_objects::store::{SharedLights, SharedObjectAccess, SharedObjects, lock_lights, lock_objects};
use sim_world::Handle;

use super::leaves;
use super::lists;
use super::rows;
use crate::light_constants::Error;
use crate::sim_tick::{Callee, Callouts};

/// The object globals; `c0c80` links a light that turns on only when
/// their first byte is set.
const PHASE: u32 = 0x004d_e2f4;
const ONE: u32 = 0x0045_dbc0;
const RADIUS_SCALE: u32 = 0x0045_dc0c;
const RADIUS_MAX: u32 = 0x0045_dc10;
const BYTE_SCALE: u32 = 0x0045_dbb4;
const COLOR_ORIGIN: u32 = 0x0046_8710;
/// The colour blend's floats beside `ONE`; its hue offsets are
/// `RADIUS_SCALE` and `RADIUS_MAX`, the same words.
const COLOUR_ZERO: u32 = 0x0045_dbd8;
const COLOUR_SMALL: u32 = 0x0045_dbdc;
const COLOUR_HALF: u32 = 0x0045_dbbc;
const COLOUR_SIX: u32 = 0x0045_dbfc;
const COLOUR_SIXTH: u32 = 0x0045_dca8;

/// The scratch the animated path leaves `OBJECT_FUNCTION_VALUE`'s weight
/// cell in, with its frame below.
const SCRATCH: u32 = 0x100;
const WEIGHT: u32 = 0x70;

fn dw(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes"))
}

/// The live host: guest calls through the row's callouts, the tables
/// through the world's stores.
pub struct RowHost<'a> {
    c: &'a Callouts<'a>,
    lights: SharedLights,
    objects: SharedObjects,
    constants: std::sync::OnceLock<Constants>,
    colours: std::sync::OnceLock<colour::Consts>,
}

impl<'a> RowHost<'a> {
    pub fn new(c: &'a Callouts<'a>, lights: SharedLights, objects: SharedObjects) -> Self {
        Self { c, lights, objects, constants: Default::default(), colours: Default::default() }
    }

    /// Hand the kernel's table to the store: the seam sees it.
    pub fn publish(&self, lights: &mut LightTable) {
        *lock_lights(&self.lights) = std::mem::take(lights);
    }

    /// Take the table back from the store, as the seam left it.
    pub fn adopt(&self, lights: &mut LightTable) {
        *lights = std::mem::take(&mut *lock_lights(&self.lights));
    }

    /// The image floats the colour curve and blend read.
    fn colour_consts(&self) -> colour::Consts {
        let load = || colour::Consts {
            one: self.u32_at(ONE),
            zero: self.u32_at(COLOUR_ZERO),
            small: self.u32_at(COLOUR_SMALL),
            half: self.u32_at(COLOUR_HALF),
            six: self.u32_at(COLOUR_SIX),
            green: self.u32_at(RADIUS_SCALE),
            blue: self.u32_at(RADIUS_MAX),
            sixth: self.u32_at(COLOUR_SIXTH),
        };
        if sim_players::REUSE_VIEW_INPUTS.load(std::sync::atomic::Ordering::Relaxed) {
            *self.colours.get_or_init(load)
        } else {
            load()
        }
    }

    /// A Rust leaf over the guest's constants and tag data ([`leaves`]). A
    /// fault or an inexact SSE operation is a bug named here.
    fn run<T>(&self, what: &str, f: impl FnOnce(&dyn GuestMemory) -> Result<T, Error>) -> T {
        self.c.read(f).unwrap_or_else(|e| panic!("lights: {what}: {e:?}"))
    }

    async fn go(&self, callee: &Callee, call: GuestCall) -> Regs {
        self.c.call_shared(callee, call).await.unwrap_or_else(|e| panic!("lights: {}: the guest call failed: {e}", callee.name))
    }

    fn u32_at(&self, addr: u32) -> u32 {
        self.c.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("lights: read {addr:#x}: {e:?}"))
    }

    fn triple_at(&self, addr: u32) -> [u32; 3] {
        [0, 4, 8].map(|o| self.u32_at(addr + o))
    }

    /// An address in the scratch block.
    fn at(&self, offset: u32) -> u32 {
        self.c.scratch(SCRATCH).wrapping_add(offset)
    }

    /// `callee` with its frame below the scratch block.
    fn below(&self, callee: &Callee) -> GuestCall {
        self.c.guest_call_below(callee, SCRATCH)
    }
}

impl LightHost for RowHost<'_> {
    async fn record_update(&mut self, lights: &mut LightTable, light: Handle) {
        let objects = SharedObjectAccess(Arc::clone(&self.objects));
        record::update(lights, &objects, self, light).await;
    }

    async fn link(&mut self, lights: &mut LightTable, light: Handle) {
        self.publish(lights);
        self.go(&rows::LINK, self.c.guest_call(&rows::LINK).args([light.raw()])).await;
        self.adopt(lights);
    }

    /// `1cae40`, in Rust ([`lists::remove`]): the light's cells and elements
    /// leave the lists in guest memory, and its list cell is none.
    async fn list_remove(&mut self, lights: &mut LightTable, light: Handle, record: u32) {
        self.c
            .write(|m| lists::remove(m, lists::LIGHT_LISTS, light.raw(), record))
            .unwrap_or_else(|e| panic!("lights: removing light {:#x} from the lists: {e:?}", light.raw()));
        let r = lights.get_mut(light).expect("a light the kernel removes is live");
        r.set_u32(lights::field::LIST, u32::MAX);
    }

    fn lifetime(&self, definition: u32) -> u32 {
        let entries = self.u32_at(points::TAG_ENTRIES.base);
        let def = self.u32_at(entries + 16 * (definition & 0xffff) + 8);
        self.u32_at(def + lights::DEFINITION_LIFETIME)
    }
}

impl RecordHost for RowHost<'_> {
    fn definition(&self, datum: u32) -> Vec<u8> {
        let entries = self.u32_at(points::TAG_ENTRIES.base);
        let def = self.u32_at(entries + 16 * (datum & 0xffff) + 8);
        self.c
            .read(|m| m.bytes(def, DEFINITION_LEN))
            .unwrap_or_else(|e| panic!("lights: definition {def:#x}: {e:?}"))
    }

    fn time(&self) -> GameTime {
        let t = self.u32_at(points::GAME_TIME.base);
        GameTime {
            tick: self.u32_at(t + 8) as i32,
            ticks_per_second: self.c.read(|m| m.u16(t + 2)).expect("game time") as i16,
            scale: self.u32_at(t + 4),
        }
    }

    fn constants(&self) -> Constants {
        let load = || Constants {
            one: self.u32_at(ONE),
            radius_scale: self.u32_at(RADIUS_SCALE),
            radius_max: self.u32_at(RADIUS_MAX),
            byte_scale: self.u32_at(BYTE_SCALE),
        };
        if sim_players::REUSE_VIEW_INPUTS.load(std::sync::atomic::Ordering::Relaxed) {
            *self.constants.get_or_init(load)
        } else {
            load()
        }
    }

    fn link_enabled(&self) -> bool {
        let p = self.u32_at(PHASE);
        p != 0 && self.c.read(|m| m.u8(p)).expect("object globals") != 0
    }

    /// The animated path (`c0c80`'s staging block): the weight from
    /// `OBJECT_FUNCTION_VALUE` (the one guest callee left here), the owner's
    /// colour (`bad50`, in Rust) or the default `[468710]` points at, then
    /// the two colour curves `131d60`, in Rust ([`colour::curve`]). The
    /// staging's four leading weights are one.
    async fn animate(&mut self, light: &LightRecord, definition: &[u8], owner: u32) -> Animated {
        let k = self.colour_consts();
        let weight = self.at(WEIGHT);
        let function_arg = light.u32(record::at::FUNCTION_ARG);
        self.go(&rows::FUNCTION_VALUE, self.below(&rows::FUNCTION_VALUE).args([owner, function_arg, weight])).await;
        let source =
            i32::from(i16::from_le_bytes([light.bytes[record::at::SOURCE], light.bytes[record::at::SOURCE + 1]]));
        // `bad50`, in Rust (`sim_effects::tree::change_colour`): a source
        // outside the owner's table writes nothing, and the staging keeps
        // the default colour.
        let owner_colour = tree::change_colour(&lock_objects(&self.objects), owner, source)
            .unwrap_or_else(|| self.triple_at(self.u32_at(COLOR_ORIGIN)));
        let w = self.u32_at(weight);
        let function = dw(definition, 0x34);
        let triple = |at: usize| [dw(definition, at), dw(definition, at + 4), dw(definition, at + 8)];
        let curve = |first: [u32; 3], second: [u32; 3]| {
            colour::curve(&k, function, w, (k.one, first), (k.one, second), Some(owner_colour))
        };
        Animated { weight: w, colour_a: curve(triple(88), triple(100)), colour_b: curve(triple(64), triple(76)) }
    }

    /// `17ca10`, in Rust ([`leaves::fade`]).
    async fn fade_curve(&mut self, function: u16, t: u32, _denominator: u32) -> u32 {
        self.run("the fade curve", |m| leaves::fade(m, function, t))
    }

    /// `131c20`, in Rust ([`colour::blend`]).
    async fn interpolate(&mut self, function: u32, a: [u32; 3], b: [u32; 3], weight: u32) -> [u32; 3] {
        let k = self.colour_consts();
        colour::blend(&k, function, a, b, weight)
    }

    /// `baf80`, in Rust (`sim_effects::tree::root`).
    async fn root(&mut self, owner: u32) -> u32 {
        tree::root(&lock_objects(&self.objects), owner)
    }

    /// `b9ce0`, in Rust (`sim_effects::tree::marked`).
    async fn owner_test(&mut self, owner: u32) -> bool {
        tree::marked(&lock_objects(&self.objects), owner)
    }

    /// `b9d20`, in Rust (`sim_effects::tree::root_attached`).
    async fn owner_test_2(&mut self, owner: u32) -> bool {
        tree::root_attached(&lock_objects(&self.objects), owner)
    }

    /// `13b390`, in Rust ([`leaves::evaluate`]): the tag function at `phase`,
    /// with `input` as the range input.
    async fn evaluate(&mut self, block: &[u8], at: usize, phase: u32, input: u32) -> Evaluated {
        let function = dw(block, at);
        self.run("the function evaluator", |m| leaves::evaluate(m, function, phase, input))
    }

    /// `13bc00`, in Rust ([`leaves::colour`]): the packed colour of the
    /// function at block offset `10`.
    async fn colour(&mut self, block: &[u8], value: u32) -> u32 {
        let function = dw(block, 0x10);
        self.run("the packed colour", |m| leaves::colour(m, function, value))
    }

    /// `13bb90`, in Rust ([`leaves::source`]).
    async fn source(&mut self, block: &[u8], at: usize, phase: u32, input: u32) -> u32 {
        // The second source is the first's struct `+8`.
        let source = dw(block, 0x18).wrapping_add((at - 0x18) as u32);
        self.run("the source function", |m| leaves::source(m, source, phase, input))
    }
}
