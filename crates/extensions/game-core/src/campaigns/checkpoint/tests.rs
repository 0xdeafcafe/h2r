use super::*;
use guest_layout::testing::FakeGuest;

const BASE: u32 = 0x8100_0000;

// A tiny encoded VM with one sleeping script and one objective global.
fn script() -> Vec<u8> {
    let mut bytes = vec![1, 0, 0, 0, 0, 2, 0]; // enabled, scan start, next salt
    bytes.extend(1u32.to_le_bytes()); // one thread slot
    bytes.extend([1, 1, 0, 0, 0, 1, 0, 0]); // present, salt, category, flags, script 0
    bytes.extend(123i32.to_le_bytes()); // wake tick
    bytes.extend(0i32.to_le_bytes()); // saved wake
    bytes.extend(1u32.to_le_bytes()); // one frame
    bytes.extend(0x1234_0000u32.to_le_bytes());
    bytes.extend([0; 11]); // frame bytes, destination, locals
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(42u32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes()); // no host strings
    let vm = hs::vm::VmState::decode(&bytes).unwrap();
    assert_eq!(vm.thread_count(), 1);
    assert_eq!(vm.globals()[0], hs::vm::Cell(42));
    vm.encode()
}

fn fixture() -> (FakeGuest, ext::State, Vec<u8>) {
    let mut mem = FakeGuest::new();
    mem.map(BASE, ARENA as u32)
        .put_u32(guest_layout::global::GAME_STATE_BASE.base, BASE)
        .put_u32(SOURCE, BASE)
        .put_u32(SIZE, ARENA as u32)
        .put_u16(sim_ext::CHECKPOINT_SLOT, 1)
        .put_u32(BASE + 1234, 0x1234);
    let mut state = ext::State::new();
    let script = script();
    state.ext.set(&HS, script.clone()).unwrap();
    state.ext.set(&ext::RULES, vec![7]).unwrap();
    state.checkpoint_saved(1).unwrap();
    (mem, state, script)
}

#[test]
fn paired_restore_reinstates_script_and_saved_records_without_stale_slots() {
    let (mem, mut state, script) = fixture();
    let requests = Checkpoints::default();
    let ticket = requests.capture_next().unwrap();
    assert!(ticket.result().is_none());
    state.ext.set(&ext::RULES, vec![9]).unwrap();
    state.checkpoint_saved(0).unwrap();
    requests.write(|| capture(&mem, 1, &state, &script));
    let image = ticket.result().unwrap().unwrap();
    assert_eq!(image.slot, 1);
    let restore = requests
        .supply_full_restore(&image.arena, &image.records)
        .unwrap();
    assert!(requests.capture_next().is_err());
    state.full_restore();
    requests.finish(|prepared| {
        state.ext = prepared.apply(&mem, |_, bytes| {
            assert_eq!(bytes, script);
            Ok(())
        })?;
        Ok(())
    });
    assert_eq!(restore.result(), Some(Ok(&())));
    assert_eq!(state.ext.get(&HS), Some(script.as_slice()));
    assert_eq!(state.ext.get(&ext::RULES), Some([7].as_slice()));
    assert!(state.slot(0).is_none() && state.slot(1).is_none());
    requests.finish(|_| panic!("a second restore must not reuse the payload"));
}

#[test]
fn capture_rejects_wrong_slot_stale_script_or_partial_write() {
    let (mut mem, state, script) = fixture();
    assert!(capture(&mem, 0, &state, &script).is_err());
    assert!(capture(&mem, 1, &state, &[]).is_err());
    assert!(capture(&mem, 1, &state, &[1]).is_err());
    mem.put_u32(SIZE, ARENA as u32 - 1);
    assert!(capture(&mem, 1, &state, &script).is_err());
}

#[test]
fn corrupt_or_mismatched_records_never_arm_a_restore() {
    let (mem, state, script) = fixture();
    let Captured {
        mut arena,
        mut records,
        ..
    } = capture(&mem, 1, &state, &script).unwrap();
    let requests = Checkpoints::default();
    for index in [0, HEADER.len() - 1, HEADER.len(), records.len() - 1] {
        records[index] ^= 1;
        assert!(requests.supply_full_restore(&arena, &records).is_err());
        records[index] ^= 1;
    }
    assert!(requests.supply_full_restore(&arena[..1], &records).is_err());
    assert!(requests.supply_full_restore(&arena, HEADER).is_err());
    arena[1234] ^= 1;
    assert!(requests.supply_full_restore(&arena, &records).is_err());
    assert!(!requests.pending());
}

#[test]
fn loaded_arena_is_checked_again_before_any_script_import() {
    let (mut mem, mut state, script) = fixture();
    let image = capture(&mem, 1, &state, &script).unwrap();
    let requests = Checkpoints::default();
    let restore = requests
        .supply_full_restore(&image.arena, &image.records)
        .unwrap();
    mem.put_u32(BASE + 1234, 0);
    state.full_restore();
    requests.finish(|prepared| {
        state.ext = prepared.apply(&mem, |_, _| panic!("wrong arena"))?;
        Ok(())
    });
    assert!(restore.result().unwrap().is_err());
    assert!(state.ext.is_empty());
    assert!(!requests.pending());
}

#[test]
fn ordinary_and_cancelled_requests_skip_both_operations() {
    let selection = super::super::Selection::default();
    let requests = &selection.checkpoints;
    requests.write(|| panic!("ordinary save"));
    requests.finish(|_| panic!("ordinary restore"));
    let ticket = requests.capture_next().unwrap();
    assert!(selection.snapshot_live().is_some());
    drop(ticket);
    assert!(selection.snapshot_live().is_none());
    requests.write(|| panic!("cancelled capture"));
    let ticket = requests.capture_next().unwrap();
    requests.finish(|_| panic!("no paired restore"));
    assert!(ticket.result().unwrap().is_err());
    requests.write(|| panic!("interrupted capture"));
}

#[test]
fn failed_native_read_or_dropped_ticket_cannot_affect_another_load() {
    let (mem, state, script) = fixture();
    let image = capture(&mem, 1, &state, &script).unwrap();
    let requests = Checkpoints::default();
    let arm = || {
        requests
            .supply_full_restore(&image.arena, &image.records)
            .unwrap()
    };
    let ticket = arm();
    requests.finish(|_| Err("native checkpoint read failed".into()));
    assert_eq!(ticket.result(), Some(Err("native checkpoint read failed")));
    requests.finish(|_| panic!("retry after failed native read"));
    drop(arm());
    requests.finish(|_| panic!("cancelled full restore"));
}
