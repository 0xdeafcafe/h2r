//! Compare crossings using a real object pool, including stores made before
//! a callback reports failure. The shell holds no object borrows between calls.
use super::*;
use crate::effects_seam::tests::{STACK, guest};
use ::sim_objects::{ObjectTable, store, synth};
use guest_layout::entry::{self, EntryFuture};
use guest_layout::{Object, ObjectHeader, ObjectType, object::header};
use std::sync::Arc;

struct Crossing {
    grouped: bool,
    objects: Mutex<ObjectTable>,
}

fn import(m: &dyn GuestMemory) -> ObjectTable {
    ObjectTable::import(m).unwrap().unwrap()
}

impl Seam for Crossing {
    fn group_havok_calls(&self) -> bool {
        self.grouped
    }

    fn before(&self, _: &System, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        store::scatter_objects_at(m, &self.objects, "havok test")
    }

    fn after(&self, _: &System, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        *self.objects.lock().unwrap() = import(m);
        Ok(())
    }
}

const CALLBACK: Callee = Callee {
    writes: set(&[S::Objects]),
    ..CALLEE
};

fn body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        for _ in 0..2 {
            // The fake guest returns a failure status after writing its output.
            if c.call(a, &CALLBACK, c.guest_call(&CALLBACK)).await?.eax == 0 {
                return Err(EntryError::IsolatedCall("callback failed".into()));
            }
        }
        Ok(())
    })
}

fn drive(grouped: bool, fail: bool) -> Vec<u8> {
    let mut pool = synth::Pool::new();
    pool.add(0, 0xef62, ObjectType::Biped, header::ACTIVE);
    pool.header(0)
        .set(&mut pool.ram, ObjectHeader::BODY_SIZE, 0x130)
        .unwrap();
    let mut bytes = vec![0; 0x80000];
    guest_layout::Mem::read_bytes(&pool.ram, synth::BASE, &mut bytes).unwrap();
    let mut g = guest();
    g.put(synth::BASE, &bytes);
    let mut objects = import(&g);
    let old = objects.handle_at(0).unwrap();
    objects
        .get_mut(old)
        .unwrap()
        .set_field(Object::HEALTH, 0.75);
    let seam = Arc::new(Crossing {
        grouped,
        objects: Mutex::new(objects),
    });
    let crossing = seam.clone();
    let f = move |cx: Cx| -> EntryFuture {
        let crossing = crossing.clone();
        Box::pin(async move {
            let lend = Lend(Mutex::new(Some(World::new(1))));
            let rows = Rows {
                seam: crossing.as_ref(),
                world: Some(&lend),
                ..Rows::TESTS
            };
            let ledger = Mutex::new(Ledger::new());
            let phase = SYSTEMS.iter().find(|s| s.entry == HAVOK_STEP).unwrap();
            let row = WorldRow {
                body,
                callees: &[CALLBACK],
            };
            let result = run_world_row(&cx, &rows, &ledger, 0, phase, row, &Tick::new(1, 30)).await;
            assert!(lend.0.lock().unwrap().is_some());
            result.map(|()| Ret::new(0, 0))
        })
    };
    let mut calls = 0;
    let run = entry::testing::run(
        &f,
        g,
        Regs {
            esp: STACK,
            ..Default::default()
        },
        |call, m| {
            assert_eq!(call.target, CALLBACK.entry);
            calls += 1;
            let mut nested = import(m);
            let h = nested.handle_at(0).unwrap();
            let record = nested.get_mut(h).unwrap();
            if calls == 1 {
                assert_eq!(h, old);
                assert_eq!(record.field(Object::HEALTH), 0.75);
                record.set_field(Object::HEALTH, 0.5);
                nested.scatter_dirty_at(m, "nested write").unwrap();
                // A delete and immediate reallocation at the same address.
                pool.header(0).set(m, ObjectHeader::SALT, 0xef63).unwrap();
                m.write(synth::POOL + 0x40, &0xef64u16.to_le_bytes())
                    .unwrap();
            } else {
                assert_eq!(h.salt(), 0xef63);
                assert_eq!(record.field(Object::HEALTH), 0.5);
                record.set_field(Object::HEALTH, 0.25);
                nested.scatter_dirty_at(m, "callback output").unwrap();
            }
            Regs {
                eax: u32::from(!fail || calls == 1),
                ..Default::default()
            }
        },
    );
    assert_eq!(calls, 2);
    if fail {
        assert_eq!(
            run.result,
            Err(EntryError::IsolatedCall("callback failed".into()))
        );
    } else {
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
    }
    let objects = seam.objects.lock().unwrap();
    assert!(objects.get(old).is_none());
    assert_eq!(
        objects
            .get(objects.handle_at(0).unwrap())
            .unwrap()
            .field(Object::HEALTH),
        0.25
    );
    assert_eq!(objects.encode(), import(&run.guest).encode());
    objects.encode()
}

#[test]
fn grouped_and_individual_crossings_observe_the_same_nested_writes() {
    for fail in [false, true] {
        assert_eq!(drive(true, fail), drive(false, fail));
    }
}
