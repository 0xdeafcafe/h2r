//! The interior sites where lifted code takes a level hit's surface word
//! from J's result record (`guest_layout::points::hit_sites`), each a hook
//! that acts only on a wide hit ([`super::record_hit`]): on a retail map,
//! or a hit that is not wide, the lifted code runs on.
//!
//! | Site | Reads | Does on a wide hit |
//! |---|---|---|
//! | `ITEM_REST_WRITE` `0x10bd78` in `0x10b850` (an observer) | the item's handle `[esp+0x140]`, J's record `esp+0x58`, the body `ebp` | holds the hit for the item's handle (`WideHits::hold`); any other copy releases it |
//! | `PLACE_SECTOR` `0x26d1a9` in `0x26d100` | J's record `esi`, the point `esp+0x10` | `eax` the sector ([`super::sector::wide_sector`]), on at `0x26d1c1` |
//! | `GROUND_SECTOR` `0xdfebf` in `0xdfdb0` | the body `ebx`, its surface word `[ebp]` (`+0x354`), instance `+0x35c` and object `+0x360`, J's record `esp-0xc8`, the point `esp+0x10` | copies the point to `+0x368`, stores the sector at `+0x358`, on at `0xdfeed` (which keeps a sector that is not none) |
//! | `VEHICLE_SECTOR` `0xf11bc` in `0xf1070` | the surface `eax`, the object `ecx`, the key `[esp+0x6c]`, the instance `[esp+0x60]`, J's record `esp+0x24`, the point `esp+0x2c` | the stores at `+0x3bc`, `+0x3c8`, `+0x3cc` as the lifted code makes them, the sector at `+0x3c0`, `eax` the sector, on at `0xf11f9` |
//!
//! A sector site acts only when the hit is on no object and no instance
//! (`0x1fa3a0` takes either before the surface) and its surface word is
//! none. A target that is not an entry of the image leaves the lifted code
//! to run, logged once.

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use guest_layout::points::hit_sites::{
    GROUND_SECTOR, GROUND_SECTOR_DONE, ITEM_REST_WRITE, PLACE_SECTOR, PLACE_SECTOR_DONE, VEHICLE_SECTOR,
    VEHICLE_SECTOR_DONE,
};
use hooks::{Builder, Flow};
use runtime::TransferAbi;
use sim_collision::wide_level;

use super::sector::{level_refs, wide_sector};
use super::{NONE, game_tick, record_hit};

/// The label of the sites' hooks.
pub const LABEL: &str = "wide hit readers";

/// `0x10b850`'s frame at the rest write: J's record and the item's handle.
const REST_RECORD: u32 = 0x58;
const REST_HANDLE: u32 = 0x140;
/// `0x26d100`'s point.
const PLACE_POINT: u32 = 0x10;
/// `0xdfdb0`: J's record below `ESP` (in `0xdf880`'s frame, which
/// `0xdfba0` called), the point, and the body's ground words.
const GROUND_RECORD_BELOW: u32 = 0xc8;
const GROUND_POINT: u32 = 0x10;
const GROUND_SECTOR_WORD: u32 = 0x358;
const GROUND_INSTANCE: u32 = 0x35c;
const GROUND_OBJECT: u32 = 0x360;
const GROUND_POINT_COPY: u32 = 0x368;
/// `0xf1070`: J's record, its instance and key words, the point, and the
/// body's words.
const VEHICLE_RECORD: u32 = 0x24;
const VEHICLE_INSTANCE: u32 = 0x60;
const VEHICLE_KEY: u32 = 0x6c;
const VEHICLE_POINT: u32 = 0x2c;
const VEHICLE_SURFACE: u32 = 0x3bc;
const VEHICLE_SECTOR_WORD: u32 = 0x3c0;
const VEHICLE_OBJECT: u32 = 0x3c8;
const VEHICLE_KEY_WORD: u32 = 0x3cc;

/// The body of the object `handle` names.
fn body(m: &dyn GuestMemory, handle: u32) -> Option<u32> {
    let headers = m.u32(m.u32(0x004e_0300).ok()?.wrapping_add(0x44)).ok()?;
    m.u32(headers.wrapping_add((handle & 0xffff) * 12 + 8)).ok()
}

/// At the rest write: the hit J wrote to the record is held for the item,
/// or what the item held is released.
pub fn rest_write(m: &dyn GuestMemory, esp: u32, ebp: u32) {
    if !wide_level::installed() {
        return;
    }
    let Ok(handle) = m.u32(esp.wrapping_add(REST_HANDLE)) else { return };
    if body(m, handle) != Some(ebp) {
        logging::gap!((), "wide hit: the rest write's handle {handle:#x} does not name its body; nothing is held");
        return;
    }
    let record = esp.wrapping_add(REST_RECORD);
    if record_hit(m, record).is_some() {
        wide_level::hits().hold(record, game_tick(m), handle);
    } else {
        wide_level::release_held(handle);
    }
}

/// The sector of the wide hit at `record`, if the words the caller passes
/// `0x1fa3a0` name it by its surface alone: no object, no instance, a
/// surface word of none.
pub fn record_sector(m: &dyn GuestMemory, record: u32, words: [u32; 3], point: u32) -> Option<u32> {
    if words.iter().any(|&w| w != NONE) {
        return None;
    }
    let hit = record_hit(m, record)?;
    let Some(plane) = wide_level::plane_of_hit(&hit) else {
        return Some(logging::gap!(NONE, "wide hit: the hit's plane {} is not in its BSP; no sector", hit.plane.get()));
    };
    Some(
        wide_sector(m, &hit, &plane, level_refs(), point)
            .unwrap_or_else(|f| logging::gap!(NONE, "wide hit: the sector read faulted ({f:?}); no sector")),
    )
}

/// The jump to `to` if the image has it as an entry.
fn jump(rt: &runtime::Runtime, to: u32) -> Option<TransferAbi> {
    let ok = rt.read_dispatch(|d| d.has_generated(to));
    if !ok {
        logging::gap!((), "wide hit: {to:#010x} is not an entry of this image; the lifted reader runs");
    }
    ok.then(|| TransferAbi::jump(to))
}

/// Writes `(address, word)` pairs, as the lifted code would have; a fault
/// is logged once (a body or stack word the site just read).
fn put_all(m: &mut dyn GuestMemory, words: &[(u32, u32)]) {
    for &(at, w) in words {
        if let Err(f) = m.set_u32(at, w) {
            logging::gap!((), "wide hit: a sector site's write at {at:#x} faulted ({f:?})");
        }
    }
}

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .observe_before(&ITEM_REST_WRITE, LABEL, |o| {
            let mem = o.guest();
            rest_write(&*mem, o.cpu.esp, o.cpu.ebp);
        })
        .optional();

    b.raw()
        .before(&PLACE_SECTOR, LABEL, |c| {
            if !wide_level::installed() {
                return Ok(Flow::Continue);
            }
            let rt = Arc::clone(c.ctx.runtime());
            let (esp, record) = (c.cpu.esp, c.cpu.esi);
            let sector = {
                let mem = rt.memory();
                let m: &dyn GuestMemory = &*mem;
                let words = [0x40, 0x3c, 0x50].map(|o| m.u32(record.wrapping_add(o)).unwrap_or(0));
                record_sector(m, record, words, esp.wrapping_add(PLACE_POINT))
            };
            let Some(sector) = sector else { return Ok(Flow::Continue) };
            let Some(to) = jump(&rt, PLACE_SECTOR_DONE) else { return Ok(Flow::Continue) };
            c.cpu.eax = sector;
            Ok(Flow::Return(to))
        })
        .optional();

    b.raw()
        .before(&GROUND_SECTOR, LABEL, |c| {
            if !wide_level::installed() {
                return Ok(Flow::Continue);
            }
            let rt = Arc::clone(c.ctx.runtime());
            let (esp, ebx, ebp) = (c.cpu.esp, c.cpu.ebx, c.cpu.ebp);
            let found = {
                let mem = rt.memory();
                let m: &dyn GuestMemory = &*mem;
                let words = [ebx.wrapping_add(GROUND_OBJECT), ebx.wrapping_add(GROUND_INSTANCE), ebp]
                    .map(|at| m.u32(at).unwrap_or(0));
                record_sector(m, esp.wrapping_sub(GROUND_RECORD_BELOW), words, esp.wrapping_add(GROUND_POINT))
                    .map(|s| (s, [0, 4, 8].map(|k| m.u32(esp.wrapping_add(GROUND_POINT + k)).unwrap_or(0))))
            };
            let Some((sector, point)) = found else { return Ok(Flow::Continue) };
            let Some(to) = jump(&rt, GROUND_SECTOR_DONE) else { return Ok(Flow::Continue) };
            // As the lifted code leaves it for a hit with a surface: the
            // point copied, the sector stored (the cache test at the target
            // keeps a sector that is not none, and stores none for none).
            put_all(
                &mut *rt.memory(),
                &[
                    (ebx.wrapping_add(GROUND_POINT_COPY), point[0]),
                    (ebx.wrapping_add(GROUND_POINT_COPY + 4), point[1]),
                    (ebx.wrapping_add(GROUND_POINT_COPY + 8), point[2]),
                    (ebx.wrapping_add(GROUND_SECTOR_WORD), sector),
                ],
            );
            Ok(Flow::Return(to))
        })
        .optional();

    b.raw()
        .before(&VEHICLE_SECTOR, LABEL, |c| {
            if !wide_level::installed() {
                return Ok(Flow::Continue);
            }
            let rt = Arc::clone(c.ctx.runtime());
            let (esp, edi, surface, object) = (c.cpu.esp, c.cpu.edi, c.cpu.eax, c.cpu.ecx);
            let (sector, key) = {
                let mem = rt.memory();
                let m: &dyn GuestMemory = &*mem;
                let instance = m.u32(esp.wrapping_add(VEHICLE_INSTANCE)).unwrap_or(0);
                let key = m.u32(esp.wrapping_add(VEHICLE_KEY)).unwrap_or(0);
                let point = esp.wrapping_add(VEHICLE_POINT);
                (record_sector(m, esp.wrapping_add(VEHICLE_RECORD), [object, instance, surface], point), key)
            };
            let Some(sector) = sector else { return Ok(Flow::Continue) };
            let Some(to) = jump(&rt, VEHICLE_SECTOR_DONE) else { return Ok(Flow::Continue) };
            // The lifted code's three stores, then the sector where its
            // call's answer goes.
            put_all(
                &mut *rt.memory(),
                &[
                    (edi.wrapping_add(VEHICLE_SURFACE), surface),
                    (edi.wrapping_add(VEHICLE_OBJECT), object),
                    (edi.wrapping_add(VEHICLE_KEY_WORD), key),
                    (edi.wrapping_add(VEHICLE_SECTOR_WORD), sector),
                ],
            );
            c.cpu.edx = key;
            c.cpu.eax = sector;
            Ok(Flow::Return(to))
        })
        .optional();
}
