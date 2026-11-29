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
//! | `131d60` | `eax` colour function (`def+34`), `ecx` `&out`, `ebx` `&staging`, `xmm7` weight, stack: two staging pointers | out triple |
//! | `17ca10` | `eax` function (`def+b6`), `xmm0` t, `xmm1` denominator | `xmm0` curve |
//! | `131c20` | `eax` function, `ecx` `&a`, `esi` `&b`, `edi` `&out`, `xmm5` weight | out triple |
//! | `13b390` | `edi` function `+8`/`+10`, stack: phase, input | `xmm0` |
//! | `13bc00` | `ecx` function `+10`, stack: value | `eax` packed colour |
//! | `13bb90` | `eax` source, stack: phase, input | `xmm0` |
//! | `c2d00` | stack: light | the element's list |
//! | `1cae40` | `edi` `LIGHT_LISTS`, stack: light, `&element[+10]` | the element's list |
//!
//! The owner's root `baf80`, tests `b9ce0` and `b9d20` and colour source
//! `bad50` are `sim_effects::tree` over the objects store.
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_*.c`.
//!
//! The kernel holds the light table across a callout; the store holds it
//! the rest of the time. A callout that reads or writes the lights hands the
//! table to the store first and takes it back after, so the seam scatters
//! what the kernel changed and imports what the callee wrote.

use std::sync::Arc;

use guest_layout::entry::{GuestCall, Regs};
use guest_layout::points;
use sim_objects::LightTable;
use sim_objects::lights::record::{self, Animated, Constants, DEFINITION_LEN, Evaluated, GameTime, RecordHost};
use sim_objects::lights::{self, LightHost, LightRecord};
use sim_effects::tree;
use sim_objects::store::{SharedLights, SharedObjectAccess, SharedObjects, lock_lights, lock_objects};
use sim_world::Handle;

use super::rows;
use crate::sim_tick::{Callee, Callouts};

/// The light-list owner `1cae40` takes in `edi`.
const LIGHT_LISTS: u32 = 0x004e_0310;
/// The object globals; `c0c80` links a light that turns on only when
/// their first byte is set.
const PHASE: u32 = 0x004d_e2f4;
const ONE: u32 = 0x0045_dbc0;
const RADIUS_SCALE: u32 = 0x0045_dc0c;
const RADIUS_MAX: u32 = 0x0045_dc10;
const BYTE_SCALE: u32 = 0x0045_dbb4;
const COLOR_ORIGIN: u32 = 0x0046_8710;

/// The scratch the animated path builds its structures in: the staging
/// block (`sp + 28 .. sp + 100` in the body), the weight cell, the two
/// colour outputs, and the interpolation's three triples.
const SCRATCH: u32 = 0x100;
const STAGING: u32 = 0;
const WEIGHT: u32 = 0x70;
const OUT_A: u32 = 0x74;
const OUT_B: u32 = 0x80;
const LERP: u32 = 0x8c;

fn dw(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes"))
}

/// The live host: guest calls through the row's callouts, the tables
/// through the world's stores.
pub struct RowHost<'a> {
    c: &'a Callouts<'a>,
    lights: SharedLights,
    objects: SharedObjects,
}

impl<'a> RowHost<'a> {
    pub fn new(c: &'a Callouts<'a>, lights: SharedLights, objects: SharedObjects) -> Self {
        Self { c, lights, objects }
    }

    /// Hand the kernel's table to the store: the seam sees it.
    pub fn publish(&self, lights: &mut LightTable) {
        *lock_lights(&self.lights) = std::mem::take(lights);
    }

    /// Take the table back from the store, as the seam left it.
    pub fn adopt(&self, lights: &mut LightTable) {
        *lights = std::mem::take(&mut *lock_lights(&self.lights));
    }

    async fn go(&self, callee: &Callee, call: GuestCall) -> Regs {
        self.c.call_shared(callee, call).await.unwrap_or_else(|e| panic!("lights: {}: the guest call failed: {e}", callee.name))
    }

    fn u32_at(&self, addr: u32) -> u32 {
        self.c.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("lights: read {addr:#x}: {e:?}"))
    }

    fn put(&self, addr: u32, words: &[u32]) {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.c.write(|m| m.write(addr, &bytes)).unwrap_or_else(|e| panic!("lights: write {addr:#x}: {e:?}"));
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

    /// The element's address in the guest array.
    fn element(&self, light: Handle) -> u32 {
        let array = self.u32_at(guest_layout::global::LIGHTS.base);
        self.u32_at(array + 0x44) + u32::from(light.index()) * lights::STRIDE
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

    async fn list_remove(&mut self, lights: &mut LightTable, light: Handle, record: u32) {
        let _ = record;
        self.publish(lights);
        let at = self.element(light) + lights::field::LIST as u32;
        self.go(&rows::LIST_REMOVE, self.c.guest_call(&rows::LIST_REMOVE).edi(LIGHT_LISTS).args([light.raw(), at])).await;
        self.adopt(lights);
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
        Constants {
            one: self.u32_at(ONE),
            radius_scale: self.u32_at(RADIUS_SCALE),
            radius_max: self.u32_at(RADIUS_MAX),
            byte_scale: self.u32_at(BYTE_SCALE),
        }
    }

    fn link_enabled(&self) -> bool {
        let p = self.u32_at(PHASE);
        p != 0 && self.c.read(|m| m.u8(p)).expect("object globals") != 0
    }

    async fn animate(&mut self, light: &LightRecord, definition: &[u8], owner: u32) -> Animated {
        // Staging, as the body builds it: four colour keys of a triple and
        // a weight of one each; `bad50` fills the first triple.
        // `[468710]` points at the default colour triple.
        let origin = self.triple_at(self.u32_at(COLOR_ORIGIN));
        let one = self.u32_at(ONE);
        let triple = |at: usize| [dw(definition, at), dw(definition, at + 4), dw(definition, at + 8)];
        let put = |off: u32, v: [u32; 3]| self.put(self.at(STAGING + off), &v);
        put(28, origin);
        put(60, triple(88));
        put(44, triple(100));
        put(92, triple(64));
        put(76, triple(76));
        for off in [40, 56, 72, 88] {
            self.put(self.at(STAGING + off), &[one]);
        }
        let weight = self.at(WEIGHT);
        let function_arg = light.u32(record::at::FUNCTION_ARG);
        self.go(&rows::FUNCTION_VALUE, self.below(&rows::FUNCTION_VALUE).args([owner, function_arg, weight])).await;
        let source =
            i32::from(i16::from_le_bytes([light.bytes[record::at::SOURCE], light.bytes[record::at::SOURCE + 1]]));
        // `bad50`, in Rust (`sim_effects::tree::change_colour`): a source
        // outside the owner's table writes nothing, and the staging keeps
        // the default colour.
        let colour = tree::change_colour(&lock_objects(&self.objects), owner, source);
        if let Some(words) = colour {
            self.put(self.at(STAGING + 28), &words);
        }
        let w = self.u32_at(weight);
        let function = dw(definition, 0x34);
        for (out, first, second) in [(OUT_A, 40, 56), (OUT_B, 72, 88)] {
            self.go(
                &rows::COLOUR_CURVE,
                self.below(&rows::COLOUR_CURVE)
                    .eax(function)
                    .ecx(self.at(out))
                    .ebx(self.at(STAGING + 28))
                    .xmm(7, u128::from(w))
                    .args([self.at(STAGING + second), self.at(STAGING + first)]),
            )
            .await;
        }
        Animated { weight: w, colour_a: self.triple_at(self.at(OUT_A)), colour_b: self.triple_at(self.at(OUT_B)) }
    }

    async fn fade_curve(&mut self, function: u16, t: u32, denominator: u32) -> u32 {
        let r = self
            .go(
                &rows::FADE,
                self.c.guest_call(&rows::FADE).eax(u32::from(function)).xmm0(u128::from(t)).xmm1(u128::from(denominator)),
            )
            .await;
        r.xmm0 as u32
    }

    async fn interpolate(&mut self, function: u32, a: [u32; 3], b: [u32; 3], weight: u32) -> [u32; 3] {
        self.put(self.at(LERP), &a);
        self.put(self.at(LERP + 12), &b);
        self.go(
            &rows::INTERPOLATE,
            self.below(&rows::INTERPOLATE)
                .eax(function)
                .ecx(self.at(LERP))
                .esi(self.at(LERP + 12))
                .edi(self.at(LERP + 24))
                .xmm(5, u128::from(weight)),
        )
        .await;
        self.triple_at(self.at(LERP + 24))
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

    async fn evaluate(&mut self, block: &[u8], at: usize, phase: u32, input: u32) -> Evaluated {
        let function = dw(block, at);
        let r = self
            .go(&rows::EVALUATE, self.c.guest_call(&rows::EVALUATE).edi(function).args([phase, input]))
            .await;
        // The evaluator's data: `[function + 4]`, flags byte `+1`, range `+4`, `+8`.
        let data = self.u32_at(function + 4);
        Evaluated {
            value: r.xmm0 as u32,
            flags: self.c.read(|m| m.u8(data + 1)).expect("function data"),
            low: self.u32_at(data + 4),
            high: self.u32_at(data + 8),
        }
    }

    async fn colour(&mut self, block: &[u8], value: u32) -> u32 {
        self.go(&rows::PACK_COLOUR, self.c.guest_call(&rows::PACK_COLOUR).ecx(dw(block, 0x10)).args([value]))
            .await
            .eax
    }

    async fn source(&mut self, block: &[u8], at: usize, phase: u32, input: u32) -> u32 {
        // The second source is the first's struct `+8`.
        let source = dw(block, 0x18).wrapping_add((at - 0x18) as u32);
        self.go(&rows::SOURCE, self.c.guest_call(&rows::SOURCE).eax(source).args([phase, input])).await.xmm0 as u32
    }
}
