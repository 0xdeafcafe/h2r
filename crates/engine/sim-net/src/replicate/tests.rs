use super::*;
use crate::tags::read_entity_id;

/// Eight bits of body for any entity, and the mask it wrote is the dirty one.
struct Fixed;

impl Bodies for Fixed {
    fn create_body(&mut self, _id: u32, dirty: u32, _context: u32, w: &mut Stream, _reserve: i32, written: &mut u32) -> bool {
        w.write_bits(0xa5, 8);
        *written = dirty;
        true
    }

    fn update_body(&mut self, _id: u32, dirty: u32, _context: u32, w: &mut Stream, _reserve: i32, written: &mut u32) -> bool {
        w.write_bits(0x5a, 8);
        *written = dirty;
        true
    }

    fn estimate(&self, _id: u32, _update: bool) -> u32 {
        8
    }
}

fn layer() -> Replicator {
    let mut r = Replicator::new(NetLimits::RETAIL, NetTuning::RETAIL, HostSettings::RETAIL);
    let m = r.add_machine();
    r.set_players(m, vec![ViewerPlayer { unit: 0xdead, position: [0.0; 3], forward: [0.0, 0.0, 1.0], zoom: 0xff }]);
    r
}

fn unit_at(x: f32) -> Target {
    Target { handle: 0, place: Some(Place { position: [x, 0.0, 0.0], aimable: true }) }
}

fn ack(sequence: u16, ack: u16) -> Header {
    Header { sequence, ack, ack_mask: 0, tick: 5, input: 3 }
}

#[test]
fn a_new_entity_is_created_on_the_machine_then_acknowledged_live() {
    let mut r = layer();
    let id = r.create_entity(9, None, unit_at(10.0), false);
    let packets = r.step(1, 500, &mut Fixed);
    assert_eq!(packets.len(), 1);
    let p = &packets[0];
    assert_eq!((p.machine, p.header.sequence, p.header.tick), (0, 0, 1));
    let mut rd = Stream::reader(&p.body);
    assert_eq!(rd.read_bits(3), 1, "a create");
    assert_eq!(read_entity_id(&mut rd), id);
    assert_eq!(rd.read_bits(8), 0xa5);
    assert_eq!(rd.read_bits(3), TAG_END);
    assert_eq!(r.machine(0).row(0), RowState::Creating);
    assert_eq!(r.machine(0).dirty(0), 0, "the creation body carried every dirty field");
    r.receive(0, &ack(0, 0));
    assert_eq!(r.machine(0).row(0), RowState::Live);
    assert_eq!((r.machine(0).peer_tick, r.machine(0).peer_input), (5, 3));
    assert_eq!(r.machine(0).in_flight(), 0);
}

#[test]
fn a_dirty_live_entity_is_updated_and_a_deleted_one_is_deleted() {
    let mut r = layer();
    let id = r.create_entity(9, None, unit_at(10.0), false);
    r.step(1, 500, &mut Fixed);
    r.receive(0, &ack(0, 0));
    r.mark_dirty(id, 0b10);
    let p = r.step(2, 600, &mut Fixed).remove(0);
    let mut rd = Stream::reader(&p.body);
    assert_eq!(rd.read_bits(3), 5, "an update");
    assert_eq!(read_entity_id(&mut rd), id);
    assert_eq!(r.machine(0).dirty(0), 0);
    r.receive(0, &ack(1, 1));
    r.delete_entity(id);
    let p = r.step(3, 700, &mut Fixed).remove(0);
    assert_eq!(Stream::reader(&p.body).read_bits(3), 2, "a delete");
    assert_eq!(r.machine(0).row(0), RowState::Deleting);
    r.receive(0, &ack(2, 2));
    assert_eq!(r.machine(0).row(0), RowState::Absent);
    r.step(4, 800, &mut Fixed);
    assert!(r.entry(0).is_none(), "the row is freed once no machine holds it");
}

#[test]
fn a_packet_the_machine_passed_over_is_taken_as_lost_and_resent() {
    let mut r = layer();
    r.create_entity(9, None, unit_at(10.0), false);
    r.step(1, 500, &mut Fixed);
    // The machine's packet acknowledges sequence 3 and not 0.
    r.receive(0, &ack(0, 3));
    assert_eq!(r.machine(0).row(0), RowState::Absent);
    let p = r.step(2, 600, &mut Fixed);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].header.sequence, 1);
}

#[test]
fn a_tight_packet_takes_what_fits_and_passes_over_the_rest() {
    let mut r = layer();
    r.create_entity(9, None, unit_at(10.0), false);
    r.create_entity(9, None, unit_at(20.0), false);
    // 48 bits less the end tag: one create (14 + 3 + 8 = 25 bits) fits, not two.
    r.machine_mut(0).packet_bytes = 6;
    r.step(1, 500, &mut Fixed);
    let creating = (0..2).filter(|&s| r.machine(0).row(s) == RowState::Creating).count();
    assert_eq!(creating, 1);
}

#[test]
fn a_child_is_created_with_the_parent_the_machine_lacks() {
    let mut r = layer();
    let parent = r.create_entity(12, None, unit_at(10.0), false);
    let child = r.create_entity(9, Some(parent), unit_at(10.0), false);
    let p = r.step(1, 500, &mut Fixed).remove(0);
    assert_eq!(r.machine(0).row(0), RowState::Creating);
    assert_eq!(r.machine(0).row(1), RowState::Creating);
    // However the two candidates were ordered, the parent is on the wire once.
    let mut rd = Stream::reader(&p.body);
    let mut created = Vec::new();
    loop {
        match rd.read_bits(3) {
            1 => {
                created.push(read_entity_id(&mut rd));
                rd.read_bits(8);
            }
            3 => {
                let n = rd.read_bits(2) + 2;
                for _ in 0..n {
                    created.push(read_entity_id(&mut rd));
                    rd.read_bits(8);
                }
            }
            _ => break,
        }
    }
    created.sort_unstable();
    let mut want = vec![parent, child];
    want.sort_unstable();
    assert_eq!(created, want);
}

#[test]
fn an_event_goes_in_a_packet_and_is_done_when_acknowledged() {
    let mut r = layer();
    r.queue_event(&NetEvent::new(0, vec![], vec![0xff, 0x01], 9), 0);
    let p = r.step(1, 10, &mut Fixed).remove(0);
    let mut rd = Stream::reader(&p.body);
    assert_eq!(rd.read_bits(3), TAG_EVENT);
    assert_eq!(rd.read_bits(EVENT_KIND_BITS), 0);
    assert_eq!(rd.read_bits(9), 0x1ff);
    assert_eq!(r.machine(0).events.waiting().count(), 0);
    r.receive(0, &ack(0, 0));
    assert!(r.machine(0).events.is_empty());
}

#[test]
fn the_wire_form_round_trips() {
    let mut r = layer();
    r.create_entity(9, None, unit_at(10.0), false);
    let p = r.step(1, 500, &mut Fixed).remove(0);
    let (h, body) = Packet::from_wire(&p.to_wire()).unwrap();
    assert_eq!(h, p.header);
    assert_eq!(body[..], p.body[..(p.bits as usize).div_ceil(8)]);
}

#[test]
fn the_machines_acknowledgements_go_back_in_our_header() {
    let mut r = layer();
    r.receive(0, &ack(7, 0));
    r.receive(0, &ack(9, 0));
    r.create_entity(9, None, unit_at(10.0), false);
    let h = r.step(1, 500, &mut Fixed).remove(0).header;
    assert_eq!(h.ack, 9);
    assert!(h.acks(9) && h.acks(7) && !h.acks(8));
}

#[test]
#[should_panic(expected = "is full")]
fn a_session_past_the_limit_panics() {
    let mut r = Replicator::new(NetLimits { machines: 1, ..NetLimits::RETAIL }, NetTuning::RETAIL, HostSettings::RETAIL);
    r.add_machine();
    r.add_machine();
}

#[test]
#[should_panic(expected = "an entity id names")]
fn a_table_wider_than_an_id_panics_by_name() {
    Replicator::new(NetLimits { entities: ID_ROWS + 1, ..NetLimits::RETAIL }, NetTuning::RETAIL, HostSettings::RETAIL);
}

#[test]
fn a_wide_table_writes_a_wider_id_and_the_retail_table_keeps_ten_bits() {
    let mut wide = Replicator::new(NetLimits { entities: 4096, ..NetLimits::RETAIL }, NetTuning::RETAIL, HostSettings::RETAIL);
    let m = wide.add_machine();
    wide.set_players(m, vec![ViewerPlayer { unit: 0xdead, position: [0.0; 3], forward: [0.0, 0.0, 1.0], zoom: 0xff }]);
    let id = wide.create_entity(9, None, unit_at(10.0), false);
    let p = wide.step(1, 500, &mut Fixed).remove(0);
    let mut rd = Stream::reader(&p.body);
    assert_eq!(rd.read_bits(3), 1);
    assert_eq!(crate::tags::read_id(&mut rd, IdWire { index_bits: 12 }), id);
    assert_eq!(rd.read_bits(8), 0xa5, "the body follows a 12 + 4 bit id");
    let mut retail = layer();
    let id = retail.create_entity(9, None, unit_at(10.0), false);
    let p = retail.step(1, 500, &mut Fixed).remove(0);
    assert_eq!(p.bits, 3 + 14 + 8 + 3, "retail's id is 14 bits");
    let mut rd = Stream::reader(&p.body);
    assert_eq!(rd.read_bits(3), 1);
    assert_eq!(read_entity_id(&mut rd), id);
}

#[test]
#[should_panic(expected = "does not fit the 10-bit index")]
fn a_row_past_retails_wire_in_a_retail_codec_is_a_named_gap() {
    let mut w = Stream::writer(8);
    crate::tags::write_entity_id(&mut w, 1024);
}

fn group_layer() -> (Replicator, Vec<u32>) {
    let mut r = layer();
    let ids = r.create_group(&[(9, unit_at(10.0), false), (14, unit_at(10.0), false)]);
    (r, ids)
}

#[test]
fn a_group_is_created_by_tag_3_and_deleted_by_tag_4_with_every_member() {
    let (mut r, ids) = group_layer();
    let p = r.step(1, 500, &mut Fixed).remove(0);
    let mut rd = Stream::reader(&p.body);
    assert_eq!(rd.read_bits(3), 3, "the head's creation is a chain");
    assert_eq!(rd.read_bits(2), 0, "two members");
    assert_eq!(read_entity_id(&mut rd), ids[0]);
    assert_eq!(rd.read_bits(8), 0xa5);
    assert_eq!(read_entity_id(&mut rd), ids[1]);
    r.receive(0, &ack(0, 0));
    assert_eq!((r.machine(0).row(0), r.machine(0).row(1)), (RowState::Live, RowState::Live));
    r.delete_entity(ids[0]);
    let p = r.step(2, 600, &mut Fixed).remove(0);
    let mut rd = Stream::reader(&p.body);
    assert_eq!(rd.read_bits(3), 4, "the head's deletion is a chain");
    assert_eq!(rd.read_bits(2), 0);
    assert_eq!((read_entity_id(&mut rd), read_entity_id(&mut rd)), (ids[0], ids[1]));
    assert_eq!(rd.read_bits(3), TAG_END);
    assert_eq!((r.machine(0).row(0), r.machine(0).row(1)), (RowState::Deleting, RowState::Deleting));
    r.receive(0, &ack(1, 1));
    r.step(3, 700, &mut Fixed);
    assert!(r.entry(0).is_none() && r.entry(1).is_none(), "both rows are freed");
}

#[test]
fn an_entity_with_no_group_is_deleted_by_tag_2() {
    let mut r = layer();
    let id = r.create_entity(9, None, unit_at(10.0), false);
    r.step(1, 500, &mut Fixed);
    r.receive(0, &ack(0, 0));
    r.delete_entity(id);
    let p = r.step(2, 600, &mut Fixed).remove(0);
    assert_eq!(Stream::reader(&p.body).read_bits(3), 2);
}

#[test]
#[should_panic(expected = "the group goes by its head")]
fn deleting_a_member_alone_is_a_named_gap() {
    let (mut r, ids) = group_layer();
    r.delete_entity(ids[1]);
}

#[test]
#[should_panic(expected = "server rewind is a seam")]
fn an_unbuilt_setting_panics_by_name() {
    Replicator::new(NetLimits::RETAIL, NetTuning::RETAIL, HostSettings { rewind: true, ..HostSettings::RETAIL });
}

#[test]
fn a_parent_id_is_gated_until_the_parent_is_live_on_the_machine() {
    let mut r = layer();
    let id = r.create_entity(9, None, unit_at(10.0), false);
    let gate = |r: &Replicator| row_gate(&r.entries, &r.machines[0].state)(id);
    assert!(!gate(&r), "absent: retail's state 1");
    r.step(1, 500, &mut Fixed);
    assert!(!gate(&r), "creating: state 2");
    r.receive(0, &ack(0, 0));
    assert!(gate(&r), "live: state 3");
    r.delete_entity(id);
    assert!(!gate(&r), "marked for deletion: flag 2");
    assert!(!row_gate(&r.entries, &r.machines[0].state)(0x1234_5678), "a row that holds another id");
}

/// Bodies with a position grid and no entities to write.
struct Grid;

static NO_NODES: [[u8; 8]; 0] = [];
static NO_PLANES: [[f32; 4]; 0] = [];
static GRID: Space<'static> = Space {
    bounds: [[-100.0, 100.0], [-100.0, 100.0], [-100.0, 100.0]],
    bsp: crate::space::Bsp { nodes: &NO_NODES, planes: &NO_PLANES },
};

impl Bodies for Grid {
    fn create_body(&mut self, _id: u32, _dirty: u32, _context: u32, _w: &mut Stream, _reserve: i32, _written: &mut u32) -> bool {
        false
    }

    fn update_body(&mut self, _id: u32, _dirty: u32, _context: u32, _w: &mut Stream, _reserve: i32, _written: &mut u32) -> bool {
        false
    }

    fn estimate(&self, _id: u32, _update: bool) -> u32 {
        0
    }

    fn space(&self) -> Option<&Space<'_>> {
        Some(&GRID)
    }
}

#[test]
fn a_control_slot_goes_in_a_packet_and_reads_back_with_the_slot_reader() {
    let mut r = layer();
    let rec = control::ControlRecord { yaw: 1.0, axes: [1.0, -1.0], counts: [3, 1, 2, 1], ..Default::default() };
    r.machine_mut(0).control.queue_control(4, rec);
    let packets = r.step(1, 500, &mut Grid);
    assert_eq!(packets.len(), 1);
    let mut rd = Stream::reader(&packets[0].body);
    assert_eq!(rd.read_bits(3), TAG_CONTROL);
    let (got, status) = control::read_slots(&mut rd, 32, &GRID);
    assert_eq!(status, control::Status::Done);
    assert_eq!((got.len(), got[0].slot), (1, 4));
    assert!(!r.machine(0).control.control_pending(4), "the write cleared the pending bit");
    assert_eq!(r.machine(0).control.sent_at(4), 500);
}
