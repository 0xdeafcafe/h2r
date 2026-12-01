//! The main view's effects (docs/rewrites/native-render/objects/native-particles.md, "The
//! per-view update" and "From the update to the walk"): what the guest's
//! visibility pass `0x00040e90` does for the effects at
//! `0x00040ec0`..`0x00040ed8` (the list resets) and `0x00040f18`..`0x00040f2a`
//! (the update), which the native views no longer run, and the particle
//! entries of the sorted dispatch `0x0001e370`, which the native views do
//! not run either.
//!
//! A system's per-view update `0x00174420` draws nothing itself: for each
//! location it keeps, it queues the location. A definition whose shader
//! has layer 15 (bit `0x8000`) takes a sorted entry (`0x0001e4e0` at
//! `0x001748cc`, handler `0x00173c90`, payload the system and the
//! location); any other layer, an item of scene list 0 (`0x00040e30` at
//! `0x00174902`, draw `0x00173d80`). The sorted dispatch calls the handler,
//! which draws the location through `0x00174f80` and its definition's
//! singleton (`[vtable + 0x2c]`, `prt3` `0x002242b0` to `0x002243c0`), the
//! only caller of the particle walk `0x00175610`. Without [`draw`] no walk
//! runs and no particle is published.
//!
//! A stop (a system the selection does not read) is a gap, logged once;
//! the systems after it are not updated this view.

use std::sync::atomic::{AtomicU64, Ordering};

use engine::render::light_gather::first_person_effects::{self as fx, Stop};
use engine::render::light_gather::first_person_items as lists;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

static VIEWS: AtomicU64 = AtomicU64::new(0);
static UPDATES: AtomicU64 = AtomicU64::new(0);
static STOPPED: AtomicU64 = AtomicU64::new(0);
static SYSTEMS: AtomicU64 = AtomicU64::new(0);
static UNSEEN: AtomicU64 = AtomicU64::new(0);
static SORTED_DRAWS: AtomicU64 = AtomicU64::new(0);
static LAYER_ITEMS: AtomicU64 = AtomicU64::new(0);

/// The sorted handler `0x00174420` queues a location under (`0x001748be`).
pub const SORTED_PARTICLES: u32 = 0x0017_3c90;
/// The scene-list-0 draw it queues one under otherwise (`0x001748ec`).
pub const LAYER_PARTICLES: u32 = 0x0017_3d80;
/// `0x00137bd0` (EDX a `prt3` or `PRTM` tag): the group's singleton
/// definition object, the tag set in it (`[vtable + 0x50]`); 0 for another
/// group.
pub const DEFINITION_OBJECT: u32 = 0x0013_7bd0;
/// The `prt3` singleton's draw at `[vtable + 0x2c]` (`0x00174fc6`),
/// thiscall `(system, location, layer, 0)`, `ret 0x10`: to `0x002243c0`,
/// the walk with callback `0x00224550`.
pub const DRAW: u32 = 0x0022_42b0;
/// The `PRTM` singleton's draw (to `0x00224db0`, the walk with callback
/// `0x00224fd0`), thiscall like [`DRAW`]. Not called: its prologue sets
/// device constants through `0x3f7330`, which has no native answer. Its
/// walk (`native_particle_walk`) is ready for the model stage that
/// replaces this caller.
pub const MODEL_DRAW: u32 = 0x0022_4d90;
/// The layer `0x00173c90` draws in (`0x00173c9c`).
const LAYER: u32 = 0xf;
/// A scene list's item (`0x0003ba44`..`0x0003ba53`): the draw at `+4`.
const ITEM: u32 = 0x18;

/// Image entries [`draw`] calls, besides the definition `0x001751d0`
/// ([`fx::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[DEFINITION_OBJECT, DRAW];

/// The main view's list resets (`0x00040ec0`..`0x00040ed8`, the view kind
/// `[vis + 0x2a78]` 0): scene list 0's count, layers and first item, and
/// the sorted list's end and mark. The frame makes them before the first
/// person's effects, which in the game queue after them (`0x0003fdf0`
/// runs after the main view's pass).
pub(super) fn reset_lists(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    for at in [
        lists::LIST + 4,
        lists::LIST + 0xc,
        lists::LIST + 8,
        lists::SORTED_COUNT,
        lists::SORTED_MARK,
    ] {
        m.set_u32(at, 0)?;
    }
    Ok(())
}

/// The sorted list's end (`[0x004b6280]`): after the first person's
/// effects, where the main view's rows start.
pub(super) fn sorted_end(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    m.u32(lists::SORTED_COUNT)
}

/// Updates the effects for the view being drawn, after its visibility has
/// marked the clusters.
pub(super) async fn update(cx: &Cx) -> Result<(), EntryError> {
    VIEWS.fetch_add(1, Ordering::Relaxed);
    match fx::main_view(cx, cx.entry().esp).await {
        Ok(walked) => {
            SYSTEMS.fetch_add(u64::from(walked.systems), Ordering::Relaxed);
            UNSEEN.fetch_add(u64::from(walked.unseen), Ordering::Relaxed);
            UPDATES.fetch_add(u64::from(walked.updates), Ordering::Relaxed);
            Ok(())
        }
        Err(Stop::Entry(e)) => Err(e),
        Err(Stop::Refused(why)) => {
            STOPPED.fetch_add(1, Ordering::Relaxed);
            crate::gap::once(format_args!("one_frame: effects update: {why:?}"));
            Ok(())
        }
    }
}

/// The sorted dispatch's particle entries (`0x0001e370`, its loop
/// `0x0001e3d0`..`0x0001e404`): the main view's rows
/// (`first_person..end`, the dispatch at `0x0002c19a`), then the first
/// person's (`0..first_person`, at `0x00040870`), each range in the
/// comparator's order. Every row whose handler is [`SORTED_PARTICLES`]
/// is drawn as `0x00173c90` draws it ([`draw_location`]); the other
/// handlers are not this pass's. Scene list 0's particle items are
/// counted: no layer draw takes them, a gap.
pub(super) async fn draw(cx: &Cx, view: u8, first_person: u32) -> Result<(), EntryError> {
    let end = cx.read(sorted_end)?.min(lists::SORTED_CAPACITY);
    let first_person = first_person.min(end);
    let mut drawn = 0;
    for (first, end, owner) in [(first_person, end, None), (0, first_person, Some(view))] {
        // The first person's rows are the weapon's own effects: their
        // particles are placed from this view's camera and ride with the gun.
        crate::native_particle_walk::set_origin(owner);
        let rows = draw_rows(cx, first, end).await;
        crate::native_particle_walk::set_origin(None);
        drawn += rows?;
    }
    SORTED_DRAWS.fetch_add(drawn, Ordering::Relaxed);
    let items = cx.read(layer_items)?;
    if items != 0 {
        LAYER_ITEMS.fetch_add(items, Ordering::Relaxed);
        crate::gap::once(
            "one_frame: particle items of scene list 0 (draw 0x00173d80) have no layer draw",
        );
    }
    Ok(())
}

async fn draw_rows(cx: &Cx, first: u32, end: u32) -> Result<u64, EntryError> {
    if first >= end {
        return Ok(0);
    }
    let Some(order) = cx.read(|m| crate::native_scene_lists::dispatch_order(m, first, end)) else {
        crate::gap::once(format_args!(
            "one_frame: sorted particle rows {first}..{end} do not sort"
        ));
        return Ok(0);
    };
    let mut drawn = 0;
    for row in order {
        if let Some((system, location)) = cx.read(|m| particle_row(m, u32::from(row)))? {
            drawn += u64::from(draw_location(cx, system, location).await?);
        }
    }
    Ok(drawn)
}

/// Row `row`'s system and location when its handler is
/// [`SORTED_PARTICLES`] (`0x0001e3e3`): the payload `0x00173c90` reads,
/// `+0x24` and `+0x28`.
fn particle_row(m: &dyn GuestMemory, row: u32) -> Result<Option<(u32, u32)>, MemFault> {
    let entry = m
        .u32(lists::SORTED_ENTRIES)?
        .wrapping_add(row * lists::SORTED_ENTRY);
    if m.u32(entry.wrapping_add(0x20))? != SORTED_PARTICLES {
        return Ok(None);
    }
    Ok(Some((
        m.u32(entry.wrapping_add(0x24))?,
        m.u32(entry.wrapping_add(0x28))?,
    )))
}

/// `0x00173c90` for `system` and `location`: `0x00174f80` (ESI the system)
/// with the location, layer 15 and 0. The definition (`0x001751d0`), its
/// singleton (`0x00137bd0` of the definition's `+4`), and the singleton's
/// draw. The draw's `c[15]` around it (`0x0016e210`, `0x00025ca0`,
/// `0x00175056`) is device state no stage reads
/// (docs/rewrites/native-render/world/native-world.md, "Per-view constants"), so it is not made.
/// Whether the draw was made; a singleton or draw not known is a gap.
async fn draw_location(cx: &Cx, system: u32, location: u32) -> Result<bool, EntryError> {
    let definition = cx
        .call(
            GuestCall::new(fx::DEFINITION)
                .ecx(system)
                .reserve(fx::RESERVE),
        )
        .await?
        .eax;
    let tag = cx.read(|m| m.u32(definition.wrapping_add(4)))?;
    let object = cx
        .call(
            GuestCall::new(DEFINITION_OBJECT)
                .edx(tag)
                .reserve(fx::RESERVE),
        )
        .await?
        .eax;
    if object == 0 {
        crate::gap::once(format_args!(
            "one_frame: sorted particle tag {tag:#x} has no singleton"
        ));
        return Ok(false);
    }
    let draw = cx.read(|m| m.u32(m.u32(object)?.wrapping_add(0x2c)))?;
    if draw == MODEL_DRAW {
        // Not walked: the guest draw's prologue sets device constants
        // (0x3f7330), and the native walk over guest stack scratch
        // (`native_particle_walk::walk_model`) is held until the model stage
        // draws its instances; no stage draws them yet.
        crate::gap::once("one_frame: sorted particle model (PRTM draw 0x00224d90) has no stage");
        return Ok(false);
    }
    if draw != DRAW {
        crate::gap::once(format_args!(
            "one_frame: sorted particle draw {draw:#x} not known"
        ));
        return Ok(false);
    }
    let call = GuestCall::new(draw)
        .ecx(object)
        .args([system, location, LAYER, 0])
        .reserve(fx::RESERVE);
    cx.call(call).await?;
    Ok(true)
}

/// The game's SSE and x87 control words, which the model walk runs under.
const MXCSR: u32 = 0x1f80;
const X87_CONTROL: u16 = 0x027f;

/// The model's data does not read: the draw `0x00224d90` loads it first.
fn model_fault() -> ! {
    panic!("one_frame: particle model draw: the singleton's model data (+8) does not read");
}

/// Scene list 0's particle items (`[0x004c1a48]`, from its first `+0xc`
/// to its count `+4`, the draw [`LAYER_PARTICLES`]).
fn layer_items(m: &dyn GuestMemory) -> Result<u64, MemFault> {
    let (count, first, items) = (
        m.u32(lists::LIST + 4)?,
        m.u32(lists::LIST + 0xc)?,
        m.u32(lists::LIST + 0x14)?,
    );
    let mut n = 0;
    for i in first..count {
        if m.u32(items.wrapping_add(i * ITEM + 4))? == LAYER_PARTICLES {
            n += 1;
        }
    }
    Ok(n)
}

/// `render.scene`: views whose effects were updated
/// (`scene_effect_views`), the active particle systems their selection
/// walked (`scene_effect_systems`) and of those the ones its cluster test
/// passed by (`scene_effect_unseen`), particle systems given their per-view
/// update (`scene_effect_system_updates`), views that stopped at a
/// system they do not read (`scene_effect_stopped`), sorted particle
/// locations drawn through their definition's draw
/// (`scene_effect_sorted_draws`) and scene list 0's particle items left
/// undrawn (`scene_effect_layer_items`).
pub fn counters() -> Vec<(String, u64)> {
    [
        ("scene_effect_views", &VIEWS),
        ("scene_effect_systems", &SYSTEMS),
        ("scene_effect_unseen", &UNSEEN),
        ("scene_effect_system_updates", &UPDATES),
        ("scene_effect_stopped", &STOPPED),
        ("scene_effect_sorted_draws", &SORTED_DRAWS),
        ("scene_effect_layer_items", &LAYER_ITEMS),
    ]
    .into_iter()
    .map(|(name, n)| (name.to_owned(), n.load(Ordering::Relaxed)))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const ROWS: u32 = 0x0060_0000;
    const ITEMS: u32 = 0x0061_0000;
    const DEFINITION: u32 = 0x0062_0000;
    const OBJECT: u32 = 0x0063_0000;
    const VTABLE: u32 = 0x0063_0100;
    const TAG: u32 = 0xe123_0007;
    const CAMERA: u32 = 0x004b_9da0;

    /// Four rows: 0 a geometry entry, 1 and 3 the main view's particles
    /// (row 3 farther), 2 the first person's (the first person's rows are
    /// `0..1`, so row 0 is its, not drawn).
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x1000, 0x2000)
            .map(0x004b_0000, 0x0002_0000)
            .map(ROWS, 0x1000)
            .map(ITEMS, 0x100);
        g.map(DEFINITION, 0x100).map(OBJECT, 0x200);
        g.put_u32(lists::SORTED_ENTRIES, ROWS)
            .put_u32(lists::SORTED_COUNT, 4);
        let row = |g: &mut FakeGuest, i: u32, handler: u32, depth: f32| {
            let e = ROWS + i * lists::SORTED_ENTRY;
            g.put_u32(e, 3)
                .put_f32(e + 4, depth)
                .put_u32(e + 0x20, handler);
            g.put_u32(e + 0x24, 0x0070_0000 + i)
                .put_u32(e + 0x28, 0x0080_0000 + i);
        };
        row(&mut g, 0, SORTED_PARTICLES, 1.0);
        row(&mut g, 1, SORTED_PARTICLES, -1.0);
        row(&mut g, 2, 0x0004_1020, -3.0);
        row(&mut g, 3, SORTED_PARTICLES, -2.0);
        g.put_f32(CAMERA, 0.0);
        g.put_u32(DEFINITION + 4, TAG)
            .put_u32(OBJECT, VTABLE)
            .put_u32(VTABLE + 0x2c, DRAW);
        // Scene list 0: one particle item among two.
        g.put_u32(lists::LIST + 4, 2)
            .put_u32(lists::LIST + 0xc, 0)
            .put_u32(lists::LIST + 0x14, ITEMS);
        g.put_u32(ITEMS + 4, 0x0004_d0b0)
            .put_u32(ITEMS + ITEM + 4, LAYER_PARTICLES);
        g
    }

    fn body(cx: Cx) -> EntryFuture {
        Box::pin(async move {
            draw(&cx, 0, 1).await?;
            Ok(Ret::new(0, 0))
        })
    }

    thread_local! {
        /// The walk origin at each particle draw.
        static ORIGINS: std::cell::RefCell<Vec<Option<u8>>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn callee(c: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
        if c.target == DRAW {
            ORIGINS.with(|o| o.borrow_mut().push(crate::native_particle_walk::origin()));
        }
        let eax = match c.target {
            fx::DEFINITION => DEFINITION,
            DEFINITION_OBJECT => OBJECT,
            _ => 0,
        };
        Regs {
            eax,
            ..Default::default()
        }
    }

    /// The first person's rows are its weapon's effects: their walks are
    /// answered under the view's origin, the main view's under none, and the
    /// origin is cleared after.
    #[test]
    fn the_first_persons_particle_walks_are_marked_with_their_view() {
        ORIGINS.with(|o| o.borrow_mut().clear());
        let regs = Regs { esp: STACK, ..Default::default() };
        let body = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                draw(&cx, 3, 1).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, guest(), regs, callee);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(ORIGINS.with(|o| o.borrow().clone()), [None, None, Some(3)]);
        assert_eq!(crate::native_particle_walk::origin(), None);
    }

    #[test]
    fn the_main_views_sorted_particles_draw_in_order_before_the_first_persons() {
        let run = entry::testing::run(
            &body,
            guest(),
            Regs {
                esp: STACK,
                ..Default::default()
            },
            callee,
        );
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        let draws: Vec<_> = run
            .calls
            .iter()
            .filter(|c| c.target == DRAW)
            .map(|c| (c.ecx, c.args.clone()))
            .collect();
        assert_eq!(
            draws,
            [
                (Some(OBJECT), vec![0x0070_0003, 0x0080_0003, LAYER, 0]),
                (Some(OBJECT), vec![0x0070_0001, 0x0080_0001, LAYER, 0]),
                (Some(OBJECT), vec![0x0070_0000, 0x0080_0000, LAYER, 0]),
            ],
            "the main view's rows farthest first, then the first person's; the geometry row is not this pass's"
        );
        let first = &run.calls[..2];
        assert_eq!(
            (first[0].target, first[0].ecx),
            (fx::DEFINITION, Some(0x0070_0003))
        );
        assert_eq!(
            (first[1].target, first[1].edx),
            (DEFINITION_OBJECT, Some(TAG))
        );
        assert_eq!(
            run.guest.u32(lists::SORTED_COUNT).unwrap(),
            4,
            "the dispatch leaves the list"
        );
    }

    #[test]
    fn a_singleton_draw_not_known_is_not_called() {
        let mut g = guest();
        g.put_u32(VTABLE + 0x2c, 0x0012_3456);
        let run = entry::testing::run(
            &body,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            callee,
        );
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert!(run.calls.iter().all(|c| c.target != 0x0012_3456));
    }

    /// The draw is never called and its walk is held until the model stage
    /// draws (the guest's prologue would run device code first).
    #[test]
    fn a_particle_models_draw_is_a_gap_and_not_called() {
        let mut g = guest();
        g.put_u32(VTABLE + 0x2c, MODEL_DRAW);
        let run = entry::testing::run(
            &body,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            callee,
        );
        assert!(run.calls.iter().all(|c| c.target != MODEL_DRAW && c.target != DRAW));
    }

    #[test]
    fn scene_list_zeros_particle_items_are_counted() {
        assert_eq!(layer_items(&guest()).unwrap(), 1);
    }

    #[test]
    fn the_views_list_resets_clear_both_lists() {
        let mut g = guest();
        g.put_u32(lists::SORTED_MARK, 2)
            .put_u32(lists::LIST + 8, 0x8000);
        reset_lists(&mut g).unwrap();
        for at in [
            lists::LIST + 4,
            lists::LIST + 8,
            lists::LIST + 0xc,
            lists::SORTED_COUNT,
            lists::SORTED_MARK,
        ] {
            assert_eq!(g.u32(at).unwrap(), 0, "{at:#x}");
        }
        assert_eq!(g.u32(lists::LIST + 0x14).unwrap(), ITEMS, "the items stay");
    }
}
