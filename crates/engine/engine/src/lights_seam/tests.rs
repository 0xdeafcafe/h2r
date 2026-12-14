use std::sync::{Arc, Mutex};

use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::points;
use guest_layout::testing::FakeGuest;
use sim_objects::store::{LightsStore, ObjectStore};
use sim_objects::lights;
use sim_objects::{LightRecord, LightTable, ObjectTable};
use sim_world::StoreId;

use super::*;
use crate::sim_tick::{Run, callout_rows};

const STACK: u32 = 0x0030_0000;
const ARRAY: u32 = 0x0066_0000;
const DATA: u32 = 0x0066_1000;
const BITMAP: u32 = 0x0066_2000;
const TIME: u32 = 0x0066_3000;
const TAGS: u32 = 0x0066_4000;
const DEF: u32 = 0x0066_5000;

/// The lights array header, the game time, the tag table with one light
/// definition (all zero but what a test sets), and the image's constants.
fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000).map(0x0045_d000, 0x1000).map(DEF, 0x1000);
    g.put_u32(guest_layout::global::LIGHTS.base, ARRAY);
    g.put_u32(ARRAY + 0x24, lights::STRIDE).put_u32(ARRAY + 0x44, DATA).put_u32(ARRAY + 0x48, BITMAP);
    g.map(DATA, 0x1000).map(BITMAP, 0x1000);
    g.put_u32(points::GAME_TIME.base, TIME).put_u16(TIME + 2, 30).put_f32(TIME + 4, 1.0 / 30.0).put_u32(TIME + 8, 100);
    g.put_u32(points::TAG_ENTRIES.base, TAGS).put_u32(TAGS + 16 + 8, DEF);
    g.put_f32(0x0045_dbc0, 1.0).put_f32(0x0045_dc0c, 1.5).put_f32(0x0045_dc10, 6.0);
    g
}

/// `step` over a world holding `lights` and an empty object table; the
/// guest's calls and the guest after.
fn run(g: FakeGuest, lights: &SharedLights, step: WorldRow) -> (Vec<u32>, FakeGuest) {
    let shared = Arc::clone(lights);
    let f = move |cx: Cx| -> EntryFuture {
        let lights = Arc::clone(&shared);
        Box::pin(async move {
            let objects: SharedObjects = Arc::new(Mutex::new(ObjectTable::default()));
            let mut world = World::new(1);
            world.attach(Box::new(LightsStore(Arc::clone(&lights)))).unwrap();
            world.attach(Box::new(ObjectStore(Arc::clone(&objects)))).unwrap();
            run_row(&cx, &mut world, &lights, &objects, step, &Tick::new(1, 30)).await?;
            Ok(Ret::new(0, 0))
        })
    };
    let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    (run.calls.iter().map(|c| c.target).collect(), run.guest)
}

#[test]
fn the_walk_is_a_world_row_that_declares_every_callee() {
    let r = row();
    assert!(matches!(r.run, Run::World(_)), "{}", r.name);
    let callees = r.callees();
    assert_eq!(callees.iter().map(|c| c.entry).collect::<Vec<_>>(), GUEST_CALLS);
    let mut seen = std::collections::BTreeSet::new();
    for c in callees {
        assert!(seen.insert(c.entry), "{} is declared twice", c.name);
        for store in c.reads.union(c.writes).iter() {
            assert!(r.reads.union(r.writes).contains(store), "{} touches {}", c.name, store.name());
        }
    }
    assert_eq!((callout_rows(SYSTEMS, StoreId::Lights), callout_rows(SYSTEMS, StoreId::Objects)), (5, 399), "seam-ledger.toml's callout_rows: lights 5, objects 404 less the envelope's five");
}

#[test]
fn an_empty_table_makes_no_call_and_reads_no_clock() {
    let lights = SharedLights::default();
    let (calls, _) = run(FakeGuest::new().map(STACK - 0x8000, 0x10000).clone(), &lights, rows::WALK);
    assert!(calls.is_empty());
    assert!(lights.lock().unwrap().is_empty());
}

#[test]
fn a_light_with_no_function_is_updated_in_the_store_and_scattered_without_a_call() {
    let lights = SharedLights::new(Mutex::new(LightTable::new(8, 0x696c)));
    let mut light = LightRecord::default();
    // The definition is tag 1; no function name; the base weight is a half.
    light.set_u32(lights::field::DEFINITION, 1);
    light.set_u32(lights::field::OWNER, u32::MAX);
    light.set_u32(lights::field::PARENT, u32::MAX);
    light.bytes[0x54] = 0xff;
    light.bytes[0x55] = 0xff;
    light.set_u32(0xcc, 0.5f32.to_bits());
    let second = lights.lock().unwrap().alloc(light.clone()).unwrap();
    let h = lights.lock().unwrap().alloc(light).unwrap();
    let (calls, g) = run(guest(), &lights, rows::WALK);
    assert!(calls.is_empty(), "{calls:x?}");
    let table = lights.lock().unwrap();
    assert_eq!(table.get(h).unwrap().u32(0xd0), 0.5f32.to_bits(), "the weight is the base");
    assert_eq!(table.get(second).unwrap().u32(0xd0), 0.5f32.to_bits());
    assert!(!table.is_dirty(), "scattered and clean");
    let at = DATA + u32::from(h.index()) * lights::STRIDE;
    assert_eq!(g.u32(at + 0xd0), Ok(0.5f32.to_bits()), "the guest's element has it");
}
