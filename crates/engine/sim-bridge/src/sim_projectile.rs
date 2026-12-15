//! The projectile update `f8de0` as typed Rust over typed guest callouts
//! (docs/engine/sim-objects/object-update.md, "Typed guest callouts"), replacing the
//! register-level body of `engine::sim_objects::projectile`.
//!
//! The kernel is `sim_objects::projectile::update`, `async` over
//! [`ProjectileHost`]. [`ProjectileCalls`] is the live host: it reads the
//! body through the entry's [`Cx`] and makes each callout one awaited
//! guest call ([`crate::callouts`]).
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `109a00` early mover's displacement | `ebx` `&copy`, stack: object, `&displacement`, flag dword | `al`; the displacement; the copy rewritten |
//! | `f8eb0` PROJECTILE_STEP | stack: object, `&copy` | the body (the typed step, `step`, run in this entry) |
//!
//! The copy of the velocity and the displacement sit in a [`Scratch`]
//! block below the entry's `ESP`, as in retail's frame. The step is a
//! body of the object table, entered through its point like any caller's.
//! The entry answers `al` = 1.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::projectile::{self, Body, ProjectileHost, Vec3};

use crate::callouts::{Scratch, call};

pub mod step;

#[cfg(test)]
mod step_tests;

/// The label of the entry.
pub const LABEL: &str = "projectile: typed";

/// The early-mover reader (docs/engine/sim-objects/object-update.md, "Who reads it,
/// and when").
const MOVER_DISPLACEMENT: u32 = 0x0010_9a00;

/// The copy of the velocity at `+0`, the displacement at `+c`.
const SCRATCH: u32 = 0x20;
const COPY: u32 = 0;
const DISPLACEMENT: u32 = 0xc;

/// The live host: the body read and written through the entry's `Cx`.
pub struct ProjectileCalls {
    pub cx: Cx,
    pub body: Body,
}

impl ProjectileCalls {
    fn triple(&self, addr: u32) -> Vec3 {
        [0, 4, 8].map(|o| {
            let bits = self
                .cx
                .read(|m| m.u32(addr + o))
                .unwrap_or_else(|e| panic!("projectile: read {:#x}: {e:?}", addr + o));
            f32::from_bits(bits)
        })
    }

    fn put(&self, addr: u32, v: Vec3) {
        let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_bits().to_le_bytes()).collect();
        self.cx
            .write(|m| m.write(addr, &bytes))
            .unwrap_or_else(|e| panic!("projectile: write {addr:#x}: {e:?}"));
    }

    fn scratch(&self) -> Scratch {
        Scratch::new(&self.cx, SCRATCH)
    }
}

impl ProjectileHost for ProjectileCalls {
    fn velocity(&self) -> Vec3 {
        self.triple(self.body.addr_of(Body::VELOCITY))
    }

    fn set_velocity(&mut self, v: Vec3) {
        self.put(self.body.addr_of(Body::VELOCITY), v);
    }

    fn latch(&self) -> u8 {
        let body = self.body;
        self.cx.read(|m| body.latch(m)).unwrap_or_else(|e| panic!("projectile: latch: {e:?}"))
    }

    fn flags(&self) -> u32 {
        let body = self.body;
        self.cx.read(|m| body.flags(m)).unwrap_or_else(|e| panic!("projectile: flags: {e:?}"))
    }

    async fn mover(&mut self, object: u32, flag: u32, velocity: &mut Vec3) -> Option<Vec3> {
        let s = self.scratch();
        self.put(s.at(COPY), *velocity);
        let r = call(
            &self.cx,
            "early mover displacement 109a00",
            s.below(
                GuestCall::new(MOVER_DISPLACEMENT).ebx(s.at(COPY)).args([object, s.at(DISPLACEMENT), flag]),
            ),
        )
        .await;
        *velocity = self.triple(s.at(COPY));
        (r.eax as u8 != 0).then(|| self.triple(s.at(DISPLACEMENT)))
    }

    async fn step(&mut self, object: u32, velocity: Vec3) {
        let s = self.scratch();
        self.put(s.at(COPY), velocity);
        // The step is the typed kernel, run in this entry below the copy.
        step::run(&self.cx, object, s.at(COPY), SCRATCH).await;
    }
}

/// `f8de0 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let body = cx.read(|m| -> Result<u32, guest_layout::memory::MemFault> {
        let array = m.u32(points::OBJECTS.base)?;
        let data = m.u32(array.wrapping_add(DATA))?;
        m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
    })?;
    let mut host = ProjectileCalls { cx: cx.clone(), body: Body::at(body) };
    projectile::update(&mut host, object).await;
    Ok(Ret::new(1, 4))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 2] = [&points::PROJECTILE_UPDATE, &points::PROJECTILE_STEP];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[&[MOVER_DISPLACEMENT], step::GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::PROJECTILE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_STEP, LABEL, step::entry_future).replaces_guest();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{Regs, testing};
    use guest_layout::memory::GuestMemory;
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0070_0800;
    const ARRAY: u32 = 0x0071_0000;
    const BODY: u32 = 0x0072_0000;
    const TIME: u32 = 0x0073_0000;
    const TAGS: u32 = 0x0074_0000;
    const OBJECT: u32 = 0xe200_0001;

    fn put(m: &mut dyn GuestMemory, at: u32, v: Vec3) {
        for (i, f) in v.iter().enumerate() {
            m.set_u32(at + 4 * i as u32, f.to_bits()).unwrap();
        }
    }

    fn get(m: &dyn GuestMemory, at: u32) -> Vec3 {
        [0, 4, 8].map(|o| f32::from_bits(m.u32(at + o).unwrap()))
    }

    /// A guest with one projectile at slot 1, a tick of no length (so the
    /// step has no sub-step to run) and its definition: the step the
    /// update calls in this entry loads, runs its timers and ends, with
    /// no callout of its own.
    fn world() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(points::OBJECTS.base, 4)
            .map(points::TAG_ENTRIES.base, 4)
            .map(points::GAME_TIME.base, 4)
            .map(STACK - 0x800, 0x1000)
            .map(ARRAY, 0x1000)
            .map(BODY, 0x1000)
            .map(TIME, 0x10)
            .map(TAGS, 0x1000)
            .map(0x0045_db00, 0x100)
            .map(0x0044_ae90, 4);
        g.set_u32(points::OBJECTS.base, ARRAY).unwrap();
        g.set_u32(ARRAY + DATA, ARRAY + 0x100).unwrap();
        g.set_u32(ARRAY + 0x100 + 12 + 8, BODY).unwrap();
        g.set_u32(points::TAG_ENTRIES.base, TAGS).unwrap();
        g.set_u32(TAGS + 16 * 2 + 8, TAGS + 0x400).unwrap();
        g.set_u32(BODY, 2).unwrap();
        g.set_u32(points::GAME_TIME.base, TIME).unwrap();
        g.set_u32(0x0045_dbc0, 1.0f32.to_bits()).unwrap();
        g.set_u32(STACK + 4, OBJECT).unwrap();
        // The step's attachment was handled, and a tick of no length.
        g.set_u32(BODY + 0x12c, 2).unwrap();
        put(&mut g, BODY + 0x88, [1.0, 2.0, 3.0]);
        g
    }

    /// The entry over a fake mover: the mover gets the copy in `ebx` and
    /// rewrites it, the step runs in the entry on the rewritten copy
    /// (and leaves the body's velocity alone), and the displacement lands
    /// on the velocity the step left.
    #[test]
    fn the_entry_asks_the_mover_steps_and_adds_the_displacement() {
        let g = world();
        let f = |cx: Cx| -> EntryFuture { Box::pin(update_entry(cx)) };
        let mut copy = 0;
        let run = testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, m| match c.target {
            MOVER_DISPLACEMENT => {
                copy = c.ebx.unwrap();
                assert_eq!(&c.args[..1], &[OBJECT]);
                // Body `+12c` bit 15 is clear: the flag is 0 over the
                // object's low byte.
                assert_eq!(c.args[2], OBJECT & !0xff);
                assert_eq!(get(m, copy), [1.0, 2.0, 3.0]);
                put(m, copy, [5.0, 2.0, 3.0]);
                put(m, c.args[1], [0.5, 0.25, -1.0]);
                Regs { eax: 0x1234_5601, ..Default::default() }
            }
            t => panic!("an unexpected callout {t:#x}"),
        });
        assert_eq!(run.result, Ok(Ret::new(1, 4)));
        assert_eq!(run.calls.len(), 1);
        assert_eq!(get(&run.guest, BODY + 0x88), [1.5, 2.25, 2.0]);
    }

    /// Latched, with bit 14 clear: no mover, the step only.
    #[test]
    fn a_latched_projectile_only_steps() {
        let mut g = world();
        g.set_u8(BODY + 0xc1, 1).unwrap();
        let f = |cx: Cx| -> EntryFuture { Box::pin(update_entry(cx)) };
        let run = testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, _| {
            panic!("an unexpected callout {:#x}", c.target)
        });
        assert_eq!(run.result, Ok(Ret::new(1, 4)));
        assert!(run.calls.is_empty());
        assert_eq!(get(&run.guest, BODY + 0x88), [1.0, 2.0, 3.0]);
    }
}
