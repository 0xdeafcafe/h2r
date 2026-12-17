//! The projectile step `f8eb0` as typed Rust over typed guest callouts
//! (docs/engine/sim-objects/object-update.md, "Typed guest callouts"): the kernel is
//! `sim_objects::projectile_step::step`, `async` over [`StepHost`];
//! [`StepCalls`] is the live host. It reads the body and the definition
//! through the entry's [`Cx`], writes the kernel's copy of the body to the
//! guest before a callout that may read it and adopts the guest's after
//! (the callee writes the body), and makes each callee one awaited guest
//! call ([`crate::callouts`]) with the registers it reads.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `fd410` attachment | `eax` object | `eax` handle, all ones for none |
//! | `17c880` stop | `eax` handle | |
//! | `16ba40` free | `eax` handle, `edx` `[4ea944]` | |
//! | `fd460` set | `eax` object, stack: handle | |
//! | `badc0` lookup | `eax` target, stack: all ones | `eax` body or 0 |
//! | `1e9700` engine scale | stack: `0x13` | `xmm0` |
//! | `f87f0` target point | `ebx` `&out`, stack: object | out triple |
//! | `30bf0` normalise | `eax` `&v` | `v`, `xmm0` length |
//! | `b75a0` transform | `eax` `&position` or 0, `ecx` `&forward`, `edx` `&up`, stack: object, `&location` or 0, 0 | |
//! | `faa30` raise state | `eax` object, `ecx` state, `xmm0` | `xmm0` |
//! | `24590` length | `eax` `&v` | `st(0)` |
//! | `fc030` collide | `ecx` object, `edi` `&to`, stack: `&record` | `al` |
//! | `1ca9f0` hit surface | stack: object, record word `+0x40` | |
//! | `faa60` hit | `eax` `&velocity`, stack: object, `&record`, `&position`, velocity argument, count | velocity, position, record |
//! | `1ca690` hit effect | stack: object, `&record+8`, 2, effect, 1 | |
//! | `1897c0` flyby | `edi` `&displacement`, `ebx` `&body+0x64`, stack: player, body word, definition word, `&record+0x1c` | `al` |
//! | `11d000` perpendicular | `eax` `&out`, `ecx` `&from` | out |
//! | `b7740` velocity | `eax` object, `ecx` `&velocity`, `edi` 0, stack: 0 | |
//! | `1c4b00` component sync | `eax` object, `ebx` `&velocity`, stack: 0, 1 | |
//! | `b9b90` moved | `dl` 0, stack: object | |
//! | `b7360`, `bba20` wake | `eax` object | |
//! | `17bbd0` attachment update | `esi` handle, stack: 0, elapsed | |
//! | `fc330` detonate | stack: object, flag, time left | |
//! | `b9d20` | `eax` object | `al` |
//! | `bef30` refresh | stack: object, 1, 0, 0, 0 | |
//! | `b8b70` | none | |
//! | `b8540` delete | stack: object | |
//!
//! The scratch the vectors and the collision record sit in lies below the
//! entry's `ESP` and below `below` bytes a caller keeps there (the update's
//! copy of the velocity). The x87 is empty at every callout.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use sim_objects::projectile_step::{
    self as kernel, COLLISION_LEN, Collision, Constants, DEF_LEN, StepDef, StepHost, Target, Vec3,
};
use sim_objects::projectile_part::BODY_LEN;
use guest_layout::Datum;
use sim_objects::ObjectRecord;
use sim_objects::object_core::ObjectCore;
use sim_objects::projectile_steps::{self, Contact, ProjectileStep, ProjectileStepHost, Unported};
use sim_tags::generated::Proj;
use std::sync::Arc;

use crate::callouts::{Scratch, call};

const ONE: u32 = 0x0045_dbc0;
const ZERO: u32 = 0x0045_dbd8;
const EPSILON: u32 = 0x0045_dbdc;
const HALF: u32 = 0x0045_dbbc;
const SURFACE_LIMIT: u32 = 0x0044_ae90;
/// `[51e9c4]` points at the physics constants; gravity is their first.
const GRAVITY_OWNER: u32 = 0x0051_e9c4;
/// `[4ea944]`: the owner `16ba40` is passed in `edx`.
const EFFECT_OWNER: u32 = 0x004e_a944;

const ATTACHMENT: u32 = 0x000f_d410;
const ATTACHMENT_STOP: u32 = 0x0017_c880;
const ATTACHMENT_FREE: u32 = 0x0016_ba40;
const ATTACHMENT_SET: u32 = 0x000f_d460;
const ATTACHMENT_UPDATE: u32 = 0x0017_bbd0;
const OBJECT_LOOKUP: u32 = 0x000b_adc0;
const ENGINE_SCALE: u32 = 0x001e_9700;
const TARGET_POINT: u32 = 0x000f_87f0;
const NORMALIZE: u32 = 0x0003_0bf0;
const OBJECT_SET_TRANSFORM: u32 = 0x000b_75a0;
const RAISE_STATE: u32 = 0x000f_aa30;
const COLLIDE: u32 = 0x000f_c030;
const HIT_SURFACE: u32 = 0x001c_a9f0;
const HIT: u32 = 0x000f_aa60;
const HIT_EFFECT: u32 = 0x001c_a690;
const FLYBY: u32 = 0x0018_97c0;
const PERPENDICULAR: u32 = 0x0011_d000;
const OBJECT_SET_VELOCITY: u32 = 0x000b_7740;
const COMPONENT_SYNC: u32 = 0x001c_4b00;
const OBJECT_MOVED: u32 = 0x000b_9b90;
const NEEDS_REFRESH: u32 = 0x000b_9d20;
const ATTACHMENT_REFRESH: u32 = 0x000b_ef30;
const REFRESH_DONE: u32 = 0x000b_8b70;
const DETONATE: u32 = 0x000f_c330;
const DELETE: u32 = points::OBJECT_DELETE.base;

/// The scratch's layout: two vectors, the position, the collision record
/// and the target's point.
const SCRATCH: u32 = 0x100;
const VEC_A: u32 = 0x00;
const VEC_B: u32 = 0x10;
const POSITION: u32 = 0x20;
const RECORD: u32 = 0x30;
const POINT: u32 = RECORD + COLLISION_LEN as u32 + 4;
/// The record's location, `+0x1c`, and the hit effect's pointer, `+8`.
const RECORD_LOCATION: u32 = 0x1c;
const RECORD_EFFECT: u32 = 0x8;

/// The live host: the guest read and written through the entry's `Cx`.
pub struct StepCalls {
    pub cx: Cx,
    /// Bytes below the entry's `ESP` the caller keeps.
    pub below: u32,
    /// The projectile's handle.
    pub object: u32,
}

/// An 80-bit register's value as the `f64` a 53-bit-precision x87 holds.
pub fn f80_to_f64(b: [u8; 10]) -> f64 {
    let sig = u64::from_le_bytes(b[..8].try_into().expect("eight bytes"));
    let se = u16::from_le_bytes([b[8], b[9]]);
    let sign = if se >> 15 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from(se & 0x7fff);
    if exp == 0x7fff {
        return if sig << 1 == 0 { sign * f64::INFINITY } else { f64::NAN };
    }
    if sig == 0 {
        return sign * 0.0;
    }
    // `sig` has its integer bit at 63: the value is sig * 2^(exp - 16445).
    let e = exp - 16383 - 63;
    sign * (sig as f64) * 2f64.powi(e / 2) * 2f64.powi(e - e / 2)
}

impl StepCalls {
    fn scratch(&self) -> Scratch {
        Scratch::new(&self.cx, self.below + SCRATCH)
    }

    /// The scratch's own part: the bytes below what the caller keeps.
    fn at(&self, off: u32) -> u32 {
        self.scratch().at(off)
    }

    fn u32_at(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("projectile step: read {addr:#x}: {e:?}"))
    }

    fn f32_at(&self, addr: u32) -> f32 {
        f32::from_bits(self.u32_at(addr))
    }

    fn bytes_at(&self, addr: u32, len: usize) -> Vec<u8> {
        self.cx.read(|m| m.bytes(addr, len)).unwrap_or_else(|e| panic!("projectile step: read {addr:#x}: {e:?}"))
    }

    fn put_bytes(&self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("projectile step: write {addr:#x}: {e:?}"));
    }

    fn put(&self, addr: u32, v: Vec3) {
        let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_bits().to_le_bytes()).collect();
        self.put_bytes(addr, &bytes);
    }

    fn get(&self, addr: u32) -> Vec3 {
        [0, 4, 8].map(|o| self.f32_at(addr + o))
    }

    /// The body of `object` in the guest's objects array.
    fn body_addr(&self, object: u32) -> u32 {
        let array = self.u32_at(points::OBJECTS.base);
        let data = self.u32_at(array.wrapping_add(DATA));
        self.u32_at(data.wrapping_add((object & 0xffff) * 12 + 8))
    }

    /// Whether `object`, a hit object, is a unit a player drives that is
    /// still under Halo 2's spawn protection: the player's spawn grace
    /// (`Player::SPAWN_GRACE`, set to the tick rate at each spawn, `14f68e`,
    /// and run down by the player update, `15bb4f`) is above zero. A level
    /// hit, a non-unit and a unit with no player are not protected.
    fn protected_player(&self, object: Option<u32>) -> bool {
        use guest_layout::{ObjectType, Player};
        use sim_objects::UnitPart;
        let Some(object) = object else { return false };
        let body = self.body_addr(object);
        let kind = self.cx.read(|m| m.u8(body + ObjectCore::BODY_KIND.offset)).unwrap_or(u8::MAX);
        if !matches!(ObjectType::from_u8(kind), Some(ObjectType::Biped | ObjectType::Vehicle)) {
            return false;
        }
        let player = self.u32_at(body + sim_objects::unit_part::BODY_OFFSET as u32 + UnitPart::PLAYER.offset);
        if player == u32::MAX {
            return false;
        }
        let array = self.u32_at(points::PLAYERS.base);
        let data = self.u32_at(array.wrapping_add(0x44));
        let record = data.wrapping_add((player & 0xffff).wrapping_mul(0x21c));
        let grace = self.cx.read(|m| m.u16(record + Player::SPAWN_GRACE.offset)).unwrap_or(0) as i16;
        spawn_protected(grace)
    }

    /// Writes the kernel's copy to the guest.
    fn publish(&self, b: &ObjectRecord) {
        self.put_bytes(self.body_addr(self.object), &b.body);
    }

    /// Reads the guest's body into the kernel's copy.
    fn adopt(&self, b: &mut ObjectRecord) {
        b.body = self.bytes_at(self.body_addr(self.object), BODY_LEN);
    }

    /// A callout that may read or write the body.
    async fn call_body(&self, what: &str, b: &mut ObjectRecord, call_: GuestCall) -> guest_layout::entry::Regs {
        self.publish(b);
        let r = call(&self.cx, what, self.scratch().below(call_)).await;
        self.adopt(b);
        r
    }

    /// A callout that touches no object.
    async fn call_pure(&self, what: &str, call_: GuestCall) -> guest_layout::entry::Regs {
        call(&self.cx, what, self.scratch().below(call_)).await
    }

    fn put_record(&self, rec: &Collision) {
        self.put_bytes(self.at(RECORD), &rec.0);
    }

    fn get_record(&self, rec: &mut Collision) {
        rec.0.copy_from_slice(&self.bytes_at(self.at(RECORD), COLLISION_LEN));
    }
}

/// The `proj` records the game's step reads, from the typed tag store, and
/// the world's stores it keeps per-projectile state in (taken on first use,
/// put back when the host drops).
struct ProjTags {
    cx: Cx,
    stores: Option<sim_objects::steps::HeldStores>,
}

impl ProjTags {
    fn new(cx: Cx) -> Self {
        ProjTags { cx, stores: None }
    }
}

impl Drop for ProjTags {
    fn drop(&mut self) {
        if let Some(stores) = self.stores.take() {
            sim_objects::steps::put_stores(stores);
        }
    }
}

impl ProjectileStepHost for ProjTags {
    fn projectile(&mut self, definition: u32) -> Option<Arc<Proj>> {
        crate::tag_store::record::<Proj>(&self.cx, Datum(definition))
    }

    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.stores.get_or_insert_with(sim_objects::steps::take_stores).get(kind)
    }

    fn object_frame(&mut self, object: u32) -> Option<projectile_steps::Frame> {
        let (cx, base) = (&self.cx, points::OBJECTS.base);
        let word = |a: u32| cx.read(|m| m.u32(a)).ok();
        let triple = |a: u32| Some([word(a)?, word(a + 4)?, word(a + 8)?].map(f32::from_bits));
        let array = word(base)?;
        // The index below the high-water mark, and the salt live.
        if (object & 0xffff) as i32 >= word(array.wrapping_add(0x38))? as i32 {
            return None;
        }
        let data = word(array.wrapping_add(DATA))?;
        let header = data.wrapping_add((object & 0xffff) * 12);
        let salt = word(header)? & 0xffff;
        if salt == 0 || salt != object >> 16 {
            return None;
        }
        let body = word(header.wrapping_add(8))?;
        Some(projectile_steps::Frame { position: triple(body + 0x64)?, forward: triple(body + 0x70)?, up: triple(body + 0x7c)? })
    }
}

/// Whether the response row for `material` (its own row, else the default
/// row, material `-1`) says attach (`3`, the tag's response word).
fn attaches(p: &Proj, material: u16) -> bool {
    const ATTACH: u16 = 3;
    let rows = &p.material_responses;
    rows.iter()
        .find(|r| r.material as u16 == material)
        .or_else(|| rows.iter().find(|r| r.material == -1))
        .is_some_and(|r| r.response == ATTACH)
}

impl StepCalls {
    /// The game's step for the projectile's definition, when its data and
    /// the match's movement model are the game's (the projectile seam,
    /// `sim_objects::projectile_steps`); `None` leaves Halo 2's step. An
    /// unported answer is a named gap, logged, and Halo 2's runs.
    fn game_step<R>(
        &self,
        body: &ObjectRecord,
        ask: impl FnOnce(&dyn ProjectileStep, u32, &mut dyn ProjectileStepHost) -> Result<Option<R>, Unported>,
    ) -> Option<R> {
        let definition = body.field(ObjectCore::DEFINITION).raw();
        let steps = projectile_steps::registered();
        let (_, step) = projectile_steps::step_for(&steps, sim_objects::movement::model(), definition)?;
        match ask(step, definition, &mut ProjTags::new(self.cx.clone())) {
            Ok(r) => r,
            Err(e) => logging::gap!(None, "projectile step: {e}"),
        }
    }

    /// `read` over the `proj` record when the game's step claims the
    /// definition.
    fn game_step_data<R>(&self, body: &ObjectRecord, read: impl FnOnce(&Proj) -> R) -> Option<R> {
        let definition = body.field(ObjectCore::DEFINITION).raw();
        let steps = projectile_steps::registered();
        projectile_steps::step_for(&steps, sim_objects::movement::model(), definition)?;
        ProjTags::new(self.cx.clone()).projectile(definition).map(|p| read(&p))
    }
}

impl StepHost for StepCalls {
    fn load(&mut self, object: u32) -> (ObjectRecord, StepDef) {
        let addr = self.body_addr(object);
        let body = self.bytes_at(addr, BODY_LEN);
        let datum = u32::from_le_bytes(body[..4].try_into().expect("four bytes"));
        let entries = self.u32_at(points::TAG_ENTRIES.base);
        let def = self.u32_at(entries + 16 * (datum & 0xffff) + 8);
        let rec = ObjectRecord {
            flags: 0,
            kind: guest_layout::ObjectType::Projectile as u8,
            cluster: 0,
            body_size: BODY_LEN as u16,
            body_addr: addr,
            body,
        };
        (rec, StepDef(self.bytes_at(def, DEF_LEN)))
    }

    fn store(&mut self, body: &ObjectRecord) {
        self.publish(body);
    }

    fn constants(&self) -> Constants {
        Constants {
            one: self.f32_at(ONE),
            zero: self.f32_at(ZERO),
            epsilon: self.f32_at(EPSILON),
            half: self.f32_at(HALF),
            surface_limit: self.f32_at(SURFACE_LIMIT),
        }
    }

    fn tick_length(&self) -> f32 {
        let t = self.u32_at(points::GAME_TIME.base);
        self.f32_at(t + 4)
    }

    fn gravity(&self) -> f32 {
        let owner = self.u32_at(GRAVITY_OWNER);
        self.f32_at(owner)
    }

    fn network_mode(&self) -> u8 {
        let globals = self.u32_at(points::GAME_GLOBALS.base);
        self.cx.read(|m| m.u8(globals + 0xc)).unwrap_or_else(|e| panic!("projectile step: network mode: {e:?}"))
    }

    fn drag(&mut self, body: &ObjectRecord, flight: &kernel::Flight) -> Option<kernel::Drag> {
        self.game_step(body, |step, definition, host| step.drag(definition, flight, host))
    }

    fn stick(&mut self, body: &ObjectRecord, velocity: Vec3, record: &Collision) -> Option<kernel::Stick> {
        // The surface's response row says `attach` (3); a hit player still
        // under Halo 2's spawn protection (`protected_player`) blocks it.
        let surface_attaches = self.game_step_data(body, |p| attaches(p, record.material()));
        let contact = Contact {
            handle: self.object,
            velocity,
            forward: body.field(ObjectCore::FORWARD),
            position: body.field(ObjectCore::POSITION),
            object: record.hit_object(),
            normal: record.normal(),
            surface_attaches: surface_attaches.unwrap_or(false),
            protected: self.protected_player(record.hit_object()),
        };
        self.game_step(body, |step, definition, host| step.stick(definition, &contact, host))
    }

    fn detonation(&mut self, body: &ObjectRecord, record: &Collision) -> Option<kernel::Detonation> {
        let (position, velocity) = (body.field(ObjectCore::POSITION), body.field(ObjectCore::VELOCITY));
        let normal = Some(record.normal());
        self.game_step(body, |step, definition, host| step.detonation(definition, position, velocity, normal, host))
    }

    fn fuse(&mut self, body: &ObjectRecord, tick: &kernel::Tick) -> kernel::Fuse {
        self.game_step(body, |step, definition, host| step.fuse(tick.handle, definition, tick, host).map(Some))
            .unwrap_or(kernel::Fuse::Run)
    }

    fn follow(&mut self, body: &ObjectRecord) -> Option<Vec3> {
        let handle = self.object;
        self.game_step(body, |step, definition, host| step.follow(handle, definition, host))
    }

    fn settle(&mut self, body: &ObjectRecord, time: f32) -> Option<kernel::Settle> {
        let (handle, forward) = (self.object, body.field(ObjectCore::FORWARD));
        self.game_step(body, |step, definition, host| step.settle(handle, definition, time, forward, host))
    }

    async fn attachment(&mut self, b: &mut ObjectRecord) -> u32 {
        let object = self.object;
        self.call_body("attachment fd410", b, GuestCall::new(ATTACHMENT).eax(object)).await.eax
    }

    async fn attachment_stop(&mut self, b: &mut ObjectRecord, handle: u32) {
        self.call_body("attachment stop 17c880", b, GuestCall::new(ATTACHMENT_STOP).eax(handle)).await;
    }

    async fn attachment_free(&mut self, b: &mut ObjectRecord, handle: u32) {
        let owner = self.u32_at(EFFECT_OWNER);
        self.call_body("attachment free 16ba40", b, GuestCall::new(ATTACHMENT_FREE).eax(handle).edx(owner)).await;
    }

    async fn attachment_set(&mut self, b: &mut ObjectRecord, handle: u32) {
        let object = self.object;
        self.call_body("attachment set fd460", b, GuestCall::new(ATTACHMENT_SET).eax(object).args([handle])).await;
    }

    async fn lookup(&mut self, b: &mut ObjectRecord, target: u32) -> Option<Target> {
        let r = self.call_body("object lookup badc0", b, GuestCall::new(OBJECT_LOOKUP).eax(target).args([u32::MAX])).await;
        (r.eax != 0).then(|| {
            let body = self.body_addr(target);
            Target {
                kind: self.cx.read(|m| m.u8(body + 0xaa)).unwrap_or_else(|e| panic!("projectile step: target kind: {e:?}")),
                seat: self.u32_at(body + 0x13c),
            }
        })
    }

    async fn engine_scale(&mut self, argument: u32) -> f32 {
        f32::from_bits(self.call_pure("engine scale 1e9700", GuestCall::new(ENGINE_SCALE).args([argument])).await.xmm0 as u32)
    }

    async fn target_point(&mut self, b: &mut ObjectRecord, object: u32) -> Vec3 {
        let out = self.at(POINT);
        self.call_body("target point f87f0", b, GuestCall::new(TARGET_POINT).ebx(out).args([object])).await;
        self.get(out)
    }

    async fn normalize(&mut self, v: Vec3) -> (Vec3, f32) {
        let a = self.at(VEC_A);
        self.put(a, v);
        let r = self.call_pure("normalise 30bf0", GuestCall::new(NORMALIZE).eax(a)).await;
        (self.get(a), f32::from_bits(r.xmm0 as u32))
    }

    async fn set_transform(
        &mut self,
        b: &mut ObjectRecord,
        position: Option<Vec3>,
        forward: Vec3,
        up: Vec3,
        location: Option<&mut Collision>,
    ) {
        let (fwd, upv, pos) = (self.at(VEC_A), self.at(VEC_B), self.at(POSITION));
        self.put(fwd, forward);
        self.put(upv, up);
        if let Some(p) = position {
            self.put(pos, p);
        }
        let loc = match &location {
            Some(rec) => {
                self.put_record(rec);
                self.at(RECORD) + RECORD_LOCATION
            }
            None => 0,
        };
        let object = self.object;
        self.call_body(
            "object transform b75a0",
            b,
            GuestCall::new(OBJECT_SET_TRANSFORM)
                .eax(if position.is_some() { pos } else { 0 })
                .ecx(fwd)
                .edx(upv)
                .args([object, loc, 0]),
        )
        .await;
        if let Some(rec) = location {
            self.get_record(rec);
        }
    }

    async fn raise_state(&mut self, b: &mut ObjectRecord, state: u32, argument: f32) -> f32 {
        let object = self.object;
        let r = self
            .call_body(
                "raise state faa30",
                b,
                GuestCall::new(RAISE_STATE).eax(object).ecx(state).xmm0(u128::from(argument.to_bits())),
            )
            .await;
        f32::from_bits(r.xmm0 as u32)
    }

    async fn vector_length(&mut self, v: Vec3) -> f64 {
        let a = self.at(VEC_A);
        self.put(a, v);
        let r = self.call_pure("vector length 24590", GuestCall::new(points::VECTOR_LENGTH_3D.base).eax(a)).await;
        f80_to_f64(r.st0.expect("projectile step: 24590 left no st(0)"))
    }

    async fn collide(&mut self, b: &mut ObjectRecord, to: Vec3, record: &mut Collision) -> bool {
        let (pos, rec) = (self.at(POSITION), self.at(RECORD));
        self.put(pos, to);
        self.put_record(record);
        let object = self.object;
        // f90a0 and f982e..48 keep the velocity address and object
        // across the segment query. fc030 saves both registers.
        let velocity = self.body_addr(object).wrapping_add(0x88);
        let query = GuestCall::new(COLLIDE).ecx(object).ebx(object).esi(velocity).edi(pos).args([rec]);
        let r = self
            .call_body("collision fc030", b, query)
            .await;
        self.get_record(record);
        r.eax as u8 != 0
    }

    async fn hit_surface(&mut self, b: &mut ObjectRecord, word: u32) {
        let object = self.object;
        self.call_body("hit surface 1ca9f0", b, GuestCall::new(HIT_SURFACE).args([object, word])).await;
    }

    async fn hit(
        &mut self,
        b: &mut ObjectRecord,
        velocity: &mut Vec3,
        record: &mut Collision,
        position: &mut Vec3,
        velocity_argument: u32,
        count: i16,
    ) {
        let (vel, pos, rec) = (self.at(VEC_A), self.at(POSITION), self.at(RECORD));
        self.put(vel, *velocity);
        self.put(pos, *position);
        self.put_record(record);
        let object = self.object;
        self.call_body(
            "hit faa60",
            b,
            GuestCall::new(HIT).eax(vel).args([object, rec, pos, velocity_argument, i32::from(count) as u32]),
        )
        .await;
        *velocity = self.get(vel);
        *position = self.get(pos);
        self.get_record(record);
    }

    async fn hit_effect(&mut self, b: &mut ObjectRecord, record: &mut Collision, effect: u16) {
        let rec = self.at(RECORD);
        self.put_record(record);
        let object = self.object;
        self.call_body(
            "hit effect 1ca690",
            b,
            GuestCall::new(HIT_EFFECT).args([object, rec + RECORD_EFFECT, 2, u32::from(effect), 1]),
        )
        .await;
        self.get_record(record);
    }

    async fn flyby(
        &mut self,
        b: &mut ObjectRecord,
        player: u32,
        displacement: Vec3,
        word: u32,
        definition_word: u32,
        location: &mut Collision,
    ) -> bool {
        let (disp, rec) = (self.at(VEC_A), self.at(RECORD));
        self.put(disp, displacement);
        self.put_record(location);
        let position = self.body_addr(self.object) + 0x64;
        let r = self
            .call_body(
                "flyby 1897c0",
                b,
                GuestCall::new(FLYBY).edi(disp).ebx(position).args([player, word, definition_word, rec + RECORD_LOCATION]),
            )
            .await;
        self.get_record(location);
        r.eax as u8 != 0
    }

    async fn perpendicular(&mut self, from: Vec3) -> Vec3 {
        let (out, a) = (self.at(VEC_B), self.at(VEC_A));
        self.put(a, from);
        self.call_pure("perpendicular 11d000", GuestCall::new(PERPENDICULAR).eax(out).ecx(a)).await;
        self.get(out)
    }

    async fn set_velocity(&mut self, b: &mut ObjectRecord, velocity: &mut Vec3) {
        let a = self.at(VEC_A);
        self.put(a, *velocity);
        let object = self.object;
        self.call_body("object velocity b7740", b, GuestCall::new(OBJECT_SET_VELOCITY).eax(object).ecx(a).edi(0).args([0])).await;
        *velocity = self.get(a);
    }

    async fn component_sync(&mut self, b: &mut ObjectRecord, velocity: &mut Vec3) {
        let a = self.at(VEC_A);
        self.put(a, *velocity);
        let object = self.object;
        self.call_body("component sync 1c4b00", b, GuestCall::new(COMPONENT_SYNC).eax(object).ebx(a).args([0, 1])).await;
        *velocity = self.get(a);
    }

    async fn moved(&mut self, b: &mut ObjectRecord) {
        let object = self.object;
        self.call_body("object moved b9b90", b, GuestCall::new(OBJECT_MOVED).edx(0).args([object])).await;
        self.call_body("object wake b7360", b, GuestCall::new(points::OBJECT_WAKE.base).eax(object)).await;
        self.call_body("object wake for post bba20", b, GuestCall::new(points::OBJECT_WAKE_FOR_POST.base).eax(object))
            .await;
    }

    async fn attachment_update(&mut self, b: &mut ObjectRecord, handle: u32, elapsed: f32) {
        self.call_body(
            "attachment update 17bbd0",
            b,
            GuestCall::new(ATTACHMENT_UPDATE).esi(handle).args([0, elapsed.to_bits()]),
        )
        .await;
    }

    async fn detonate(&mut self, b: &mut ObjectRecord, flag: bool, time_left: f32) {
        let object = self.object;
        self.call_body(
            "detonate fc330",
            b,
            // f9f18..2e leaves edi clear and ebx on the velocity scratch.
            // fa0d0 reloads the projectile handle into esi.
            GuestCall::new(DETONATE).ebx(self.at(VEC_A)).esi(object).edi(0)
                .args([object, u32::from(flag), time_left.to_bits()]),
        )
        .await;
    }

    async fn needs_refresh(&mut self, b: &mut ObjectRecord) -> bool {
        let object = self.object;
        self.call_body("needs refresh b9d20", b, GuestCall::new(NEEDS_REFRESH).eax(object)).await.eax as u8 != 0
    }

    async fn attachment_refresh(&mut self, b: &mut ObjectRecord) {
        let object = self.object;
        let refresh = GuestCall::new(ATTACHMENT_REFRESH).ebx(self.at(VEC_A)).args([object, 1, 0, 0, 0]);
        self.call_body("attachment refresh bef30", b, refresh).await;
    }

    async fn refresh_done(&mut self, b: &mut ObjectRecord) {
        let object = self.object;
        self.call_body("refresh done b8b70", b, GuestCall::new(REFRESH_DONE).esi(object)).await;
    }

    async fn delete(&mut self, object: u32) {
        self.call_pure("object delete b8540", GuestCall::new(DELETE).args([object])).await;
    }
}

/// Runs the step as the update's own call: `velocity_argument` is the copy
/// the update keeps in the top `below` bytes of its scratch.
pub async fn run(cx: &Cx, object: u32, velocity_argument: u32, below: u32) {
    let mut host = StepCalls { cx: cx.clone(), below, object };
    kernel::step(&mut host, object, velocity_argument).await;
}

/// `f8eb0 (object: stack 0, velocity: stack 1)`; `ret 8`.
pub async fn entry(cx: Cx) -> EntryResult {
    let (object, velocity) = (cx.arg(0)?, cx.arg(1)?);
    run(&cx, object, velocity, 0).await;
    Ok(Ret::new(0, 8))
}

/// The guest functions the step calls out to. Declared so the lift keeps
/// them (docs/recompiler/emit/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[
    ATTACHMENT,
    ATTACHMENT_STOP,
    ATTACHMENT_FREE,
    ATTACHMENT_SET,
    ATTACHMENT_UPDATE,
    OBJECT_LOOKUP,
    ENGINE_SCALE,
    TARGET_POINT,
    NORMALIZE,
    OBJECT_SET_TRANSFORM,
    RAISE_STATE,
    COLLIDE,
    HIT_SURFACE,
    HIT,
    HIT_EFFECT,
    FLYBY,
    PERPENDICULAR,
    OBJECT_SET_VELOCITY,
    COMPONENT_SYNC,
    OBJECT_MOVED,
    NEEDS_REFRESH,
    ATTACHMENT_REFRESH,
    REFRESH_DONE,
    DETONATE,
    points::VECTOR_LENGTH_3D.base,
    points::OBJECT_WAKE.base,
    points::OBJECT_WAKE_FOR_POST.base,
    DELETE,
];

/// The entry as the builder installs it.
pub fn entry_future(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

/// Spawn protection holds while a player's grace ticks are above zero.
fn spawn_protected(grace: i16) -> bool {
    grace > 0
}

#[cfg(test)]
mod protected_tests {
    use super::spawn_protected;

    #[test]
    fn a_player_is_protected_while_the_spawn_grace_is_above_zero() {
        assert!(spawn_protected(30));
        assert!(spawn_protected(1));
        assert!(!spawn_protected(0));
        assert!(!spawn_protected(-1));
    }
}
