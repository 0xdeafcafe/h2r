//! The rest of the projectile step's callees as typed entries
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile tree"), over
//! `sim_objects::projectile_sync`: the replica settle `b9b90` and the
//! component sync `1c4b00` and, over `sim_objects::projectile_collide`, the collision test `fc030`,
//! and over `sim_objects::trail_spawn` the contrail point spawn `17c0e0`. Each is also what the lifted callers reach
//! through the hook.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `b9b90` | `dl` keep byte; stack: object | none |
//! | `1c4b00` | `eax` object, `ebx` vector; stack: position vector, release byte | none |
//! | `fc030` | `ecx` object, `edi` position; stack: record | `al` hit |
//! | `17c0e0` | `eax` effect; stack: count, force byte | none |
//!
//! The guest callees they run are the element helpers `1d1c60`, `1d1c10`,
//! `1d0c00`, `1d0dd0`, `1d0e50`, a part's virtual `+18`, the changed mark
//! `b7360` and the update-flag setter `b58c0`.

use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::projectile_collide as collision;
use sim_objects::projectile_detonate as detonate;
use sim_objects::projectile_hit as strike;
use sim_objects::projectile_sync as sync;
use sim_objects::projectile_target as target;
use sim_objects::trail_spawn as trail;
use sim_objects::x80::f32_from_f80;

use crate::sim_damage_appliers::callees::Rt;

/// The label of the entries.
pub const LABEL: &str = "projectile tree: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 9] = [
    &points::CREATURE_PROBE_REPLICA_PHYSICS,
    &points::PROJECTILE_COMPONENT_SYNC,
    &points::PROJECTILE_COLLIDE,
    &points::TRAIL_SPAWN_POINTS,
    &points::PROJECTILE_TARGET_POINT,
    &points::PROJECTILE_DETONATE,
    &points::PROJECTILE_SPAWN_EFFECT,
    &points::PROJECTILE_SPAWN_SOUNDS,
    &points::PROJECTILE_IMPACT,
];

pub(crate) const ELEMENT_RELEASE: u32 = 0x001d_1c60;
pub(crate) const ELEMENT_WANTS: u32 = 0x001d_1c10;
pub(crate) const PART_SKIPPED: u32 = 0x001d_0c00;
pub(crate) const SYNC_VECTOR: u32 = 0x001d_0dd0;
pub(crate) const SYNC_POSITION: u32 = 0x001d_0e50;
pub(crate) const MARK_CHANGED: u32 = 0x000b_7360;
pub(crate) const UPDATE_FLAG: u32 = 0x000b_58c0;
pub(crate) const SWEEP: u32 = 0x0016_97c0;
pub(crate) const NORMALIZE: u32 = 0x0003_0bf0;
pub(crate) const MARKERS: u32 = 0x000b_8d30;
pub(crate) const RANDOM: u32 = 0x0017_bef0;
pub(crate) const ALLOCATE: u32 = 0x0016_b840;
pub(crate) const CONE: u32 = 0x0014_6320;
pub(crate) const LOCATE: u32 = 0x0014_a280;
pub(crate) const RELOCATE: u32 = 0x0011_bed0;
pub(crate) const OBJECT_VECTOR: u32 = 0x000b_a1d0;
pub(crate) const SEAT_POINT: u32 = 0x000f_86f0;
pub(crate) const NOISE: u32 = 0x0017_c900;
/// The collision world's pointer, `14a280`'s `ecx`.
const WORLD_POINTER: u32 = 0x004e_033c;

/// The guest callees of the entries here.
pub(crate) const CALLS: &[u32] = &[
    detonate::callee::RANDOM,
    detonate::callee::WORLD_POSITION,
    detonate::callee::WORLD_BASIS,
    detonate::callee::DETACH,
    detonate::callee::PLACE,
    detonate::callee::CLEAR_PATH,
    detonate::callee::COPY_DAMAGE_OWNER,
    detonate::callee::SOUND_SCALE,
    detonate::callee::PLAY_SOUND_AT,
    detonate::callee::ATTACHED_EFFECT,
    detonate::callee::UPDATE_EFFECT,
    detonate::callee::NEW_DAMAGE_PACKET,
    detonate::callee::DAMAGE_OBJECT,
    detonate::callee::DAMAGE_AREA,
    detonate::callee::GROUND_SWEEP,
    detonate::callee::NOTICE,
    detonate::callee::ROOT_LOCATION,
    detonate::callee::END_OBJECT,
    detonate::callee::AI_NOISE,
    detonate::callee::LOCATION,
    detonate::callee::MATERIAL_SLOTS,
    detonate::callee::CHAIN_POINT,
    detonate::callee::SPAWN,
    detonate::callee::SOUND_PLAY,
    strike::callee::MATERIAL_RESPONSE,
    strike::callee::MATERIAL_KNOWN,
    strike::callee::ANGLE,
    strike::callee::EFFECT_SET,
    strike::callee::FLIP,
    strike::callee::CLOSE,
    strike::callee::SURFACE_DAMAGE,
    strike::callee::FACE,
    strike::callee::NOTICE,
    strike::callee::NORMALIZE,
    strike::callee::CONE,
    strike::callee::REPLICA,
    strike::callee::RAISE_STATE,
    strike::callee::NEW_DAMAGE_PACKET,
    strike::callee::DAMAGE_OBJECT,
    strike::callee::COPY_DAMAGE_OWNER,
    strike::callee::SOUND_SCALE,
    strike::callee::SPAWN,
    strike::callee::SOUND_PLAY,
    strike::callee::CHAIN_POINT,
    ELEMENT_RELEASE, ELEMENT_WANTS, PART_SKIPPED, SYNC_VECTOR, SYNC_POSITION, MARK_CHANGED, UPDATE_FLAG, SWEEP, NORMALIZE, MARKERS, RANDOM, ALLOCATE, CONE, LOCATE, RELOCATE, OBJECT_VECTOR, SEAT_POINT, NOISE];

impl sync::ReplicaHost for Rt {
    async fn release(&mut self, element: u32) {
        self.go("element release 1d1c60", GuestCall::new(ELEMENT_RELEASE).esi(element)).await;
    }

    async fn mark_changed(&mut self, object: Datum) {
        self.go("mark changed b7360", GuestCall::new(MARK_CHANGED).eax(object.raw())).await;
    }

    async fn set_update_flag(&mut self, replica: u32, flag: u32) {
        self.go("update flag b58c0", GuestCall::new(UPDATE_FLAG).args([replica, flag])).await;
    }
}

impl sync::SyncHost for Rt {
    async fn wants_sync(&mut self, element: u32) -> bool {
        self.go("element wants sync 1d1c10", GuestCall::new(ELEMENT_WANTS).esi(element)).await.eax & 0xff != 0
    }

    async fn part_skipped(&mut self, index: u32, element: u32) -> bool {
        self.go("part skipped 1d0c00", GuestCall::new(PART_SKIPPED).eax(index).ecx(element)).await.eax & 0xff != 0
    }

    async fn part_kind(&mut self, part: u32) -> u32 {
        let table = self.read_u32(part);
        let target = self.read_u32(table.wrapping_add(0x18));
        self.go("part kind (virtual 18)", GuestCall::new(target).ecx(part)).await.eax
    }

    async fn sync_vector(&mut self, vector: u32, index: u32, element: u32) {
        self.go("sync vector 1d0dd0", GuestCall::new(SYNC_VECTOR).eax(vector).ecx(index).args([element])).await;
    }

    async fn sync_position(&mut self, index: u32, vector: u32, element: u32) {
        self.go("sync position 1d0e50", GuestCall::new(SYNC_POSITION).eax(index).ecx(vector).args([element])).await;
    }

    async fn release_element(&mut self, element: u32) {
        self.go("element release 1d1c60", GuestCall::new(ELEMENT_RELEASE).esi(element)).await;
    }
}

impl collision::CollideHost for Rt {
    async fn sweep(&mut self, args: [u32; 6]) -> bool {
        self.go("collision sweep 1697c0", GuestCall::new(SWEEP).args(args)).await.eax & 0xff != 0
    }

    async fn normalize(&mut self, vector: u32) -> f32 {
        f32::from_bits(self.go("normalise 30bf0", GuestCall::new(NORMALIZE).eax(vector)).await.xmm0 as u32)
    }
}

impl trail::TrailHost for Rt {
    async fn markers(&mut self, object: u32, marker: u32, buffer: u32) -> i16 {
        let c = GuestCall::new(MARKERS).ecx(object & !0xff).ebx(buffer).args([object, marker, 4]);
        self.go("trail markers b8d30", c).await.eax as u16 as i16
    }

    async fn random(&mut self, flags: u32, base: f32, scale: f32, bound: u32) -> f32 {
        let c = GuestCall::new(RANDOM).edx(flags).xmm1(u128::from(base.to_bits())).xmm2(u128::from(scale.to_bits())).args([bound, 1]);
        let r = self.go("trail random 17bef0", c).await;
        f32_from_f80(r.st0.unwrap_or_else(|| panic!("trail spawn: 17bef0 left nothing in st(0)")))
    }

    async fn allocate(&mut self, array: u32) -> u32 {
        self.go("trail point allocate 16b840", GuestCall::new(ALLOCATE).edx(array)).await.eax
    }

    async fn cone(&mut self, out: u32, axis: u32, seed: u32, hi: u32) {
        self.go("trail cone 146320", GuestCall::new(CONE).eax(out).ecx(axis).edi(seed).args([0, hi])).await;
    }

    async fn locate(&mut self, position: u32) -> u32 {
        let world = self.read_u32(WORLD_POINTER);
        self.go("trail locate 14a280", GuestCall::new(LOCATE).eax(0).ecx(world).edx(position)).await.eax
    }

    async fn relocate(&mut self, location: u32, position: u32) {
        self.go("trail relocate 11bed0", GuestCall::new(RELOCATE).esi(location).edx(position)).await;
    }

    async fn object_vector(&mut self, object: u32, out: u32) {
        self.go("trail object vector ba1d0", GuestCall::new(OBJECT_VECTOR).eax(object).ecx(out).args([0])).await;
    }
}

impl target::TargetHost for Rt {
    async fn seat_point(&mut self, seat: u32, out: u32) {
        self.go("target seat point f86f0", GuestCall::new(SEAT_POINT).ecx(seat).edi(out)).await;
    }

    async fn object_vector(&mut self, object: u32, out: u32) {
        self.go("target object vector ba1d0", GuestCall::new(OBJECT_VECTOR).eax(object).ecx(out).args([0])).await;
    }

    async fn normalize(&mut self, vector: u32) -> f32 {
        f32::from_bits(self.go("target normalise 30bf0", GuestCall::new(NORMALIZE).eax(vector)).await.xmm0 as u32)
    }

    async fn noise(&mut self, channel: u32, x: f32) -> f32 {
        // f8c9b..f8ceb: ECX points at the clock, ESI holds the first
        // phase index. f8cf8 overwrites the object argument before the
        // second draw, which takes both registers from the first return.
        let (ecx, esi) = self.noise_regs.unwrap_or_else(|| {
            let clock = self.read_u32(target::CLOCK);
            let count = self.read_u32(clock.wrapping_add(8));
            let object = self.read_u32(self.cx().entry().esp.wrapping_add(4));
            let salt = (object as i32 >> 16) as u32;
            (clock, count.wrapping_add(salt.wrapping_mul(3)) & 0xffff)
        });
        let c = GuestCall::new(NOISE).eax(channel).ecx(ecx).esi(esi).args([x.to_bits()]);
        let r = self.go("target noise 17c900", c).await;
        self.noise_regs = Some((r.ecx, r.esi));
        f32::from_bits(r.xmm0 as u32)
    }
}

use sim_objects::damage::guest::GuestMem;

impl Callout for Rt {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        self.go(what, c).await
    }

    fn offhand_aim(&self, _player: u32, unit: u32, weapon: u32) -> Option<[f32; 3]> {
        crate::sim_weapon_fire::offhand_aim_for(unit, weapon)
    }

    fn damage_cheats(&self) -> sim_objects::callout::DamageCheats {
        crate::sim_damage_appliers::callees::live_damage_cheats()
    }
}

/// `b9b90 (dl: keep; stack: object)`; `ret 4`. `eax` is whatever the last
/// callee left, which no caller reads.
pub async fn replica_physics(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    sync::replica_physics(&mut rt, Datum(object), e.edx as u8).await;
    Ok(Ret::new(e.eax, 4))
}

/// `1c4b00 (eax: object, ebx: vector; stack: position, release byte)`;
/// `ret 8`.
pub async fn component_sync(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (position, release) = (cx.arg(0)?, cx.arg(1)? as u8);
    let mut rt = Rt::new(&cx, e.esp);
    sync::component_sync(&mut rt, Datum(e.eax), e.ebx, position, release).await;
    Ok(Ret::new(e.eax, 8))
}

/// `fc030 (ecx: object, edi: to; stack: record) -> al`; `ret 4`.
pub async fn collide(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let record = cx.arg(0)?;
    let f = e.esp.wrapping_sub(collision::FRAME_BYTES);
    let mut rt = Rt::new(&cx, f);
    let hit = collision::collide(&mut rt, f, Datum(e.ecx), e.edi, record).await;
    Ok(Ret::new(u32::from(hit), 4))
}

/// `17c0e0 (eax: effect; stack: count, force byte)`; `ret 8`.
pub async fn spawn_points(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (count, force) = (cx.arg(0)?, cx.arg(1)? as u8);
    let f = e.esp.wrapping_sub(trail::FRAME_BYTES);
    let mut rt = Rt::new(&cx, f);
    trail::spawn_points(&mut rt, f, e.eax, count, force).await;
    Ok(Ret::new(e.eax, 8))
}

/// `f87f0 (ebx: out; stack: object)`; `ret 4`; `eax` is whatever the last
/// callee left, which no caller reads.
pub async fn target_point(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let f = e.esp.wrapping_sub(target::FRAME_BYTES);
    let mut rt = Rt::new(&cx, f);
    target::target_point(&mut rt, f, object, e.ebx).await;
    Ok(Ret::new(e.eax, 4))
}

/// `fc330 (stack: object, flag byte, time left)`; `ret 0c`; `eax` is
/// whatever the last callee left, which no caller reads.
pub async fn detonation(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, flag, time_left) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    detonate::detonate(&mut rt, e.esp, object, flag, time_left).await;
    Ok(Ret::new(e.eax, 12))
}

/// `fcbc0 (eax: position, ecx: forward, edx: tag, esi: vector; stack:
/// flag, flag)`; `ret 8`.
pub async fn spawn_effect(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (a, b) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    detonate::spawn_effect(&mut rt, e.esp, e.eax, e.ecx, e.edx, e.ebx, e.esi, a, b).await;
    Ok(Ret::new(e.eax, 8))
}

/// `fcea0 (eax: tag; stack: position, forward, vector, marker, extra)`;
/// `ret 14`.
pub async fn spawn_sounds(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (position, forward, vector, marker, extra) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?, cx.arg(4)?);
    let mut rt = Rt::new(&cx, e.esp);
    detonate::material_effects(&mut rt, e.esp, e.eax, position, forward, vector, marker, extra).await;
    Ok(Ret::new(e.eax, 20))
}

/// `faa60 (eax: velocity; stack: object, record, position, velocity
/// argument, count)`; `ret 14`; `eax` is whatever the last callee left,
/// which no caller reads.
pub async fn projectile_hit(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, record, position, vel_arg, count) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?, cx.arg(4)?);
    let mut rt = Rt::new(&cx, e.esp);
    strike::hit(&mut rt, e.esp, e.eax, object, record, position, vel_arg, count).await;
    Ok(Ret::new(e.eax, 20))
}

macro_rules! boxed {
    ($f:path) => {
        |cx: Cx| -> EntryFuture { Box::pin($f(cx)) }
    };
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::CREATURE_PROBE_REPLICA_PHYSICS, LABEL, boxed!(replica_physics)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_COMPONENT_SYNC, LABEL, boxed!(component_sync)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_COLLIDE, LABEL, boxed!(collide)).replaces_guest();
    b.raw().implement_async(&points::TRAIL_SPAWN_POINTS, LABEL, boxed!(spawn_points)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_TARGET_POINT, LABEL, boxed!(target_point)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_DETONATE, LABEL, boxed!(detonation)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_SPAWN_EFFECT, LABEL, boxed!(spawn_effect)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_SPAWN_SOUNDS, LABEL, boxed!(spawn_sounds)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_IMPACT, LABEL, boxed!(projectile_hit)).replaces_guest();
}

#[cfg(test)]
mod tests;
