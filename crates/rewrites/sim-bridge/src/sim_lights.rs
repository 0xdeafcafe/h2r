//! The lights as typed Rust over typed guest callouts
//! (docs/engine/object-update.md, "Typed guest callouts"): the tick's walk
//! `c1400` and the record update `c0c80`, replacing the register-level
//! bodies of `engine::sim_objects::lights`.
//!
//! The kernels are `sim_objects::lights::{walk, record::update}`, `async`
//! over [`LightHost`]/[`RecordHost`]. [`LightCalls`] is the live host: it
//! reads the game's data through the entry's [`Cx`] and makes each
//! callout one awaited guest call ([`crate::callouts`]).
//!
//! The lights array in guest memory is the truth between callouts that
//! read it. The entry imports it into a local [`LightTable`], runs the
//! kernel on that, and writes it back ([`LightTable::scatter`]) before a
//! callout that reads an element (the link `c2d00`, the list removal
//! `1cae40`) and once at the end; after such a callout it imports again,
//! since those callees write the elements and their lists.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `bab40` OBJECT_FUNCTION_VALUE | stack: owner, function argument `+50`, `&weight` | weight cell |
//! | `bad50` | `eax` owner, `edi` source `+56`, `esi` `&staging` | the first triple of staging |
//! | `131d60` | `eax` colour function (`def+34`), `ecx` `&out`, `ebx` `&staging`, `xmm7` weight, stack: two staging pointers | out triple |
//! | `17ca10` | `eax` function (`def+b6`), `xmm0` t, `xmm1` denominator | `xmm0` curve |
//! | `131c20` | `eax` function, `ecx` `&a`, `esi` `&b`, `edi` `&out`, `xmm5` weight | out triple |
//! | `baf80` | `ecx` owner | `eax` root |
//! | `b9ce0` | `ecx` owner | `al` |
//! | `b9d20` | `eax` owner | `al` |
//! | `13b390` | `edi` function `+8`/`+10`, stack: phase, input | `xmm0` |
//! | `13bc00` | `ecx` function `+10`, stack: value | `eax` packed colour |
//! | `13bb90` | `eax` source, stack: phase, input | `xmm0` |
//! | `c2d00` | stack: light | the element's list |
//! | `1cae40` | `edi` `LIGHT_LISTS`, stack: light, `&element[+10]` | the element's list |
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_*.c`; the
//! register-level bodies the table replaces state the same list in their
//! comments, and `tests` runs both on one input.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::Builder;
use sim_objects::lights::record::{self, Animated, Constants, DEFINITION_LEN, Evaluated, GameTime, RecordHost};
use sim_objects::lights::{self, Clock, GuestObjects, LightHost, LightRecord, LightTable, ObjectAccess};
use sim_world::Handle;

use crate::callouts::{Scratch, call};
use crate::world::{LIGHT_TABLE, import_lights};

/// The label of the entries.
pub const LABEL: &str = "lights: typed";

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

const FUNCTION_VALUE: u32 = points::OBJECT_FUNCTION_VALUE.base;
const SOURCE_LOOKUP: u32 = 0x000b_ad50;
const COLOUR_CURVE: u32 = 0x0013_1d60;
const FADE: u32 = 0x0017_ca10;
const INTERPOLATE: u32 = 0x0013_1c20;
const ROOT: u32 = points::OBJECT_ROOT.base;
const OWNER_TEST: u32 = 0x000b_9ce0;
const OWNER_TEST_2: u32 = 0x000b_9d20;
const EVALUATE: u32 = 0x0013_b390;
const PACK_COLOUR: u32 = 0x0013_bc00;
const SOURCE: u32 = 0x0013_bb90;
const LINK: u32 = points::LIGHT_LINK.base;
const LIST_REMOVE: u32 = 0x001c_ae40;

/// The scratch the animated path builds its structures in: the staging
/// block (`sp + 28 .. sp + 100` in the body), the weight cell, the two
/// colour outputs, and the interpolation's three triples.
const SCRATCH: u32 = 0x100;
const STAGING: u32 = 0;
const WEIGHT: u32 = 0x70;
const OUT_A: u32 = 0x74;
const OUT_B: u32 = 0x80;
const LERP: u32 = 0x8c;

/// [`ObjectAccess`] over the guest's objects array through the entry.
pub struct CxObjects(pub Cx);

impl CxObjects {
    fn with<T>(&self, f: impl FnOnce(&mut GuestObjects<'_, dyn GuestMemory + '_>) -> T) -> T {
        self.0.write(|m| f(&mut GuestObjects { mem: m }))
    }
}

impl ObjectAccess for CxObjects {
    fn flags(&self, slot: u16) -> Option<u8> {
        self.with(|o| o.flags(slot))
    }
    fn body_u8(&self, slot: u16, at: usize) -> Option<u8> {
        self.with(|o| o.body_u8(slot, at))
    }
    fn body_u32(&self, slot: u16, at: usize) -> Option<u32> {
        self.with(|o| o.body_u32(slot, at))
    }
    fn set_body_u32(&mut self, slot: u16, at: usize, v: u32) -> bool {
        self.with(|o| o.set_body_u32(slot, at, v))
    }
}

/// The live host: guest calls through the entry's `Cx`.
pub struct LightCalls {
    pub cx: Cx,
}

fn dw(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes"))
}

impl LightCalls {
    fn u32_at(&self, addr: u32) -> u32 {
        self.cx
            .read(|m| m.u32(addr))
            .unwrap_or_else(|e| panic!("lights: read {addr:#x}: {e:?}"))
    }

    fn put(&self, addr: u32, words: &[u32]) {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.cx
            .write(|m| m.write(addr, &bytes))
            .unwrap_or_else(|e| panic!("lights: write {addr:#x}: {e:?}"));
    }

    fn triple_at(&self, addr: u32) -> [u32; 3] {
        [0, 4, 8].map(|o| self.u32_at(addr + o))
    }

    fn scratch(&self) -> Scratch {
        Scratch::new(&self.cx, SCRATCH)
    }

    /// The element's address in the guest array and the global's value.
    fn element(&self, light: Handle) -> u32 {
        let array = self.u32_at(guest_layout::global::LIGHTS.base);
        self.u32_at(array + 0x44) + u32::from(light.index()) * lights::STRIDE
    }

    /// Write `lights` to the guest array: the callee reads its elements.
    fn publish(&self, lights: &LightTable) {
        self.cx
            .write(|m| lights.scatter(m))
            .unwrap_or_else(|e| panic!("lights: scatter: {e:?}"));
    }

    /// Read the guest array back after a callee wrote its elements.
    fn adopt(&self, lights: &mut LightTable) {
        match self.cx.read(|m| LightTable::import(m)) {
            Ok(Some(t)) => *lights = t,
            Ok(None) => panic!("lights: the array is gone after a callout"),
            Err(e) => panic!("lights: the array after a callout: {e:?}"),
        }
    }
}

impl LightHost for LightCalls {
    async fn record_update(&mut self, lights: &mut LightTable, light: Handle) {
        let objects = CxObjects(self.cx.clone());
        record::update(lights, &objects, self, light).await;
    }

    async fn link(&mut self, lights: &mut LightTable, light: Handle) {
        self.publish(lights);
        call(&self.cx, "light link c2d00", GuestCall::new(LINK).args([light.raw()])).await;
        self.adopt(lights);
    }

    async fn list_remove(&mut self, lights: &mut LightTable, light: Handle, record: u32) {
        let _ = record;
        self.publish(lights);
        let at = self.element(light) + lights::field::LIST as u32;
        call(
            &self.cx,
            "light list removal 1cae40",
            GuestCall::new(LIST_REMOVE).edi(LIGHT_LISTS).args([light.raw(), at]),
        )
        .await;
        self.adopt(lights);
    }

    fn lifetime(&self, definition: u32) -> u32 {
        let entries = self.u32_at(points::TAG_ENTRIES.base);
        let def = self.u32_at(entries + 16 * (definition & 0xffff) + 8);
        self.u32_at(def + lights::DEFINITION_LIFETIME)
    }
}

impl RecordHost for LightCalls {
    fn definition(&self, datum: u32) -> Vec<u8> {
        let entries = self.u32_at(points::TAG_ENTRIES.base);
        let def = self.u32_at(entries + 16 * (datum & 0xffff) + 8);
        self.cx
            .read(|m| m.bytes(def, DEFINITION_LEN))
            .unwrap_or_else(|e| panic!("lights: definition {def:#x}: {e:?}"))
    }

    fn time(&self) -> GameTime {
        let t = self.u32_at(points::GAME_TIME.base);
        GameTime {
            tick: self.u32_at(t + 8) as i32,
            ticks_per_second: self.cx.read(|m| m.u16(t + 2)).expect("game time") as i16,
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
        p != 0 && self.cx.read(|m| m.u8(p)).expect("object globals") != 0
    }

    async fn animate(&mut self, light: &LightRecord, definition: &[u8], owner: u32) -> Animated {
        let s = self.scratch();
        // Staging, as the body builds it: four colour keys of a triple and
        // a weight of one each; `bad50` fills the first triple.
        // `[468710]` points at the default colour triple.
        let origin = self.triple_at(self.u32_at(COLOR_ORIGIN));
        let one = self.u32_at(ONE);
        let triple = |at: usize| [dw(definition, at), dw(definition, at + 4), dw(definition, at + 8)];
        let put = |off: u32, v: [u32; 3]| self.put(s.at(STAGING + off), &v);
        put(28, origin);
        put(60, triple(88));
        put(44, triple(100));
        put(92, triple(64));
        put(76, triple(76));
        for off in [40, 56, 72, 88] {
            self.put(s.at(STAGING + off), &[one]);
        }
        let weight = s.at(WEIGHT);
        let function_arg = light.u32(record::at::FUNCTION_ARG);
        call(
            &self.cx,
            "object function value bab40",
            s.below(GuestCall::new(FUNCTION_VALUE).args([owner, function_arg, weight])),
        )
        .await;
        let source = i32::from(i16::from_le_bytes([light.bytes[record::at::SOURCE], light.bytes[record::at::SOURCE + 1]]));
        call(
            &self.cx,
            "source lookup bad50",
            s.below(GuestCall::new(SOURCE_LOOKUP).eax(owner).edi(source as u32).esi(s.at(STAGING + 28))),
        )
        .await;
        let w = self.u32_at(weight);
        let function = dw(definition, 0x34);
        for (out, first, second) in [(OUT_A, 40, 56), (OUT_B, 72, 88)] {
            call(
                &self.cx,
                "colour curve 131d60",
                s.below(
                    GuestCall::new(COLOUR_CURVE)
                        .eax(function)
                        .ecx(s.at(out))
                        .ebx(s.at(STAGING + 28))
                        .xmm(7, u128::from(w))
                        .args([s.at(STAGING + second), s.at(STAGING + first)]),
                ),
            )
            .await;
        }
        Animated { weight: w, colour_a: self.triple_at(s.at(OUT_A)), colour_b: self.triple_at(s.at(OUT_B)) }
    }

    async fn fade_curve(&mut self, function: u16, t: u32, denominator: u32) -> u32 {
        let r = call(
            &self.cx,
            "fade curve 17ca10",
            GuestCall::new(FADE).eax(u32::from(function)).xmm0(u128::from(t)).xmm1(u128::from(denominator)),
        )
        .await;
        r.xmm0 as u32
    }

    async fn interpolate(&mut self, function: u32, a: [u32; 3], b: [u32; 3], weight: u32) -> [u32; 3] {
        let s = self.scratch();
        self.put(s.at(LERP), &a);
        self.put(s.at(LERP + 12), &b);
        call(
            &self.cx,
            "colour interpolation 131c20",
            s.below(
                GuestCall::new(INTERPOLATE)
                    .eax(function)
                    .ecx(s.at(LERP))
                    .esi(s.at(LERP + 12))
                    .edi(s.at(LERP + 24))
                    .xmm(5, u128::from(weight)),
            ),
        )
        .await;
        self.triple_at(s.at(LERP + 24))
    }

    async fn root(&mut self, owner: u32) -> u32 {
        call(&self.cx, "object root baf80", GuestCall::new(ROOT).ecx(owner)).await.eax
    }

    async fn owner_test(&mut self, owner: u32) -> bool {
        call(&self.cx, "owner test b9ce0", GuestCall::new(OWNER_TEST).ecx(owner)).await.eax as u8 != 0
    }

    async fn owner_test_2(&mut self, owner: u32) -> bool {
        call(&self.cx, "owner test b9d20", GuestCall::new(OWNER_TEST_2).eax(owner)).await.eax as u8 != 0
    }

    async fn evaluate(&mut self, block: &[u8], at: usize, phase: u32, input: u32) -> Evaluated {
        let function = dw(block, at);
        let r = call(
            &self.cx,
            "function evaluator 13b390",
            GuestCall::new(EVALUATE).edi(function).args([phase, input]),
        )
        .await;
        // The evaluator's data: `[function + 4]`, flags byte `+1`, range `+4`, `+8`.
        let data = self.u32_at(function + 4);
        Evaluated {
            value: r.xmm0 as u32,
            flags: self.cx.read(|m| m.u8(data + 1)).expect("function data"),
            low: self.u32_at(data + 4),
            high: self.u32_at(data + 8),
        }
    }

    async fn colour(&mut self, block: &[u8], value: u32) -> u32 {
        call(
            &self.cx,
            "colour function 13bc00",
            GuestCall::new(PACK_COLOUR).ecx(dw(block, 0x10)).args([value]),
        )
        .await
        .eax
    }

    async fn source(&mut self, block: &[u8], at: usize, phase: u32, input: u32) -> u32 {
        // The second source is the first's struct `+8`.
        let source = dw(block, 0x18).wrapping_add((at - 0x18) as u32);
        call(
            &self.cx,
            "source function 13bb90",
            GuestCall::new(SOURCE).eax(source).args([phase, input]),
        )
        .await
        .xmm0 as u32
    }
}

/// Why an entry would not run the typed kernel: no map, so nothing to do.
fn array_present(cx: &Cx) -> bool {
    cx.read(|m| guest_layout::global::LIGHTS.pointer(m)).ok().flatten().is_some()
}

/// `c1400`: every live light.
pub async fn walk_entry(cx: Cx) -> EntryResult {
    if !array_present(&cx) {
        return Ok(Ret::new(0, 0));
    }
    let Some(mut table) = cx.read(|m| LightTable::import(m).ok().flatten()) else {
        return Ok(Ret::new(0, 0));
    };
    let clock = {
        let t = cx.read(|m| m.u32(points::GAME_TIME.base))?;
        Clock { tick: cx.read(|m| m.u32(t + 8))? as i32, ticks_per_second: cx.read(|m| m.u16(t + 2))? as i16 }
    };
    let mut host = LightCalls { cx: cx.clone() };
    let mut objects = CxObjects(cx.clone());
    lights::walk(&mut table, &mut objects, &mut host, clock).await;
    cx.write(|m| table.scatter(m))?;
    cx.read(|m| import_lights(m, &LIGHT_TABLE));
    Ok(Ret::new(0, 0))
}

/// `c0c80 (light: stack 0)`; `ret 4`.
pub async fn record_entry(cx: Cx) -> EntryResult {
    let handle = Handle::from_raw(cx.arg(0)?);
    let Some(mut table) = cx.read(|m| LightTable::import(m).ok().flatten()) else {
        return Ok(Ret::new(0, 4));
    };
    let mut host = LightCalls { cx: cx.clone() };
    let objects = CxObjects(cx.clone());
    record::update(&mut table, &objects, &mut host, handle).await;
    cx.write(|m| table.scatter(m))?;
    cx.read(|m| import_lights(m, &LIGHT_TABLE));
    Ok(Ret::new(0, 4))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 2] = [&points::LIGHTS_UPDATE, &points::LIGHT_RECORD_UPDATE];

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::LIGHTS_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(walk_entry(cx)) });
    b.raw().implement_async(&points::LIGHT_RECORD_UPDATE, LABEL, |cx| -> EntryFuture {
        Box::pin(record_entry(cx))
    });
}

#[cfg(test)]
mod tests;
