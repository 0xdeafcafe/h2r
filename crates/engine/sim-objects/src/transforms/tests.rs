//! The transform and bounds kernels over a flat synthetic memory and a fake
//! host that records its callouts. Synthetic values only; the image
//! constants the kernels read are written here. The differential against
//! the lifted functions is `sim_bridge::sim_transforms`'s.

use super::*;
use std::future::Future;

fn block_on<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("the test host never answers"),
    }
}

const BASE: u32 = 0x0040_0000;
const LEN: usize = 0x0030_0000;
const ARRAY: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_0100;
const BODIES: u32 = 0x0060_1000;
const IN: u32 = 0x0060_8000;
const OUT: u32 = 0x0060_8100;
const OUT2: u32 = 0x0060_8200;
const ZERO_AT: u32 = 0x0060_8300;
const COMPONENT_ARRAY: u32 = 0x0060_9000;
const COMPONENT_DATA: u32 = 0x0060_9100;
const OBJECT: u32 = 0xe100_0001;
const PARENT: u32 = 0xe200_0002;
const ROOT: u32 = 0xe300_0003;

fn body(slot: u32) -> u32 {
    BODIES + slot * 0x800
}

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Rigid(u32, u32, u32, u32),
    Dirty(u32, u32),
    Disconnect(u32),
    Connect(u32, u32),
    Notify(u32, bool, u32),
    Refresh(u32),
    Sphere(u32, u32, u32),
}

struct Fake {
    ram: Vec<u8>,
    calls: Vec<Call>,
    /// What `1d44f0` answers.
    sphere: bool,
}

impl ObjectMemory for Fake {
    fn read_bytes(&self, addr: u32, out: &mut [u8]) {
        let at = (addr - BASE) as usize;
        out.copy_from_slice(&self.ram[at..at + out.len()]);
    }
    fn write_bytes(&mut self, addr: u32, bytes: &[u8]) {
        let at = (addr - BASE) as usize;
        self.ram[at..at + bytes.len()].copy_from_slice(bytes);
    }
}

impl TransformHost for Fake {
    async fn rigid_velocity(&mut self, target: u32, index: u32, record: u32, out: u32) {
        self.calls.push(Call::Rigid(target, index, record, out));
        self.put_vector(out, [7.0f32, 8.0, 9.0].map(f32::to_bits));
    }
    async fn replication_dirty(&mut self, entity: u32, bits: u32) {
        self.calls.push(Call::Dirty(entity, bits));
    }
    async fn disconnect(&mut self, object: u32) {
        self.calls.push(Call::Disconnect(object));
    }
    async fn connect(&mut self, object: u32, flag: u32) {
        self.calls.push(Call::Connect(object, flag));
    }
    async fn notify(&mut self, object: u32, no_position: bool, value: u32) {
        self.calls.push(Call::Notify(object, no_position, value));
    }
    async fn refresh(&mut self, object: u32) {
        self.calls.push(Call::Refresh(object));
    }
    async fn component_sphere(&mut self, record: u32, centre: u32, radius: u32) -> bool {
        self.calls.push(Call::Sphere(record, centre, radius));
        if self.sphere {
            self.put_vector(centre, [1.0f32, 2.0, 3.0].map(f32::to_bits));
            self.write32(radius, 4.0f32.to_bits());
        }
        self.sphere
    }
}

fn v(x: f32, y: f32, z: f32) -> [u32; 3] {
    [x, y, z].map(f32::to_bits)
}

/// Three objects in slots 1 (the object), 2 and 3, each its own root, the
/// image constants and no components.
fn fake() -> Fake {
    let mut h = Fake { ram: vec![0; LEN], calls: Vec::new(), sphere: false };
    h.write32(points::OBJECTS.base, ARRAY);
    h.write32(ARRAY + 0x20, 0x800);
    h.write32(ARRAY + DATA, HEADERS);
    for slot in 1..4 {
        h.write32(HEADERS + 12 * slot + 8, body(slot));
    }
    for o in [OBJECT, PARENT, ROOT] {
        h.set_field(o, ObjectCore::PARENT, guest_layout::Datum(NONE));
        h.set_field(o, ObjectCore::PHYSICS, NONE);
        h.set_field(o, ObjectCore::ENTITY, NONE);
        h.set_field(o, ObjectCore::NODES_OFFSET, 0x200);
    }
    h.write32(addr::ONE, 1.0f32.to_bits());
    h.write32(addr::WORLD_LOW, (-50.0f32).to_bits());
    h.write32(addr::WORLD_HIGH, 50.0f32.to_bits());
    h.write32(addr::ZERO_VECTOR, ZERO_AT);
    h.write32(addr::COMPONENTS, COMPONENT_ARRAY);
    h.write32(COMPONENT_ARRAY + DATA, COMPONENT_DATA);
    h
}

/// The node matrix `node` of `object`: scale, a quarter turn about z, and
/// a translation.
fn matrix(h: &mut Fake, object: u32, node: i8, scale: f32) {
    let at = node_matrix_addr(h.body_addr(object), 0x200, node);
    let words = [scale, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 4.0, 5.0, 6.0];
    for (i, w) in words.iter().enumerate() {
        h.write32(at + 4 * i as u32, w.to_bits());
    }
}

#[test]
fn an_unparented_position_is_copied_and_a_child_goes_through_the_parent_node() {
    let mut h = fake();
    h.set_field(OBJECT, POSITION, v(1.0, 2.0, 3.0));
    world_position(&mut h, OBJECT, OUT);
    assert_eq!(h.vector(OUT), v(1.0, 2.0, 3.0));

    h.set_field(OBJECT, ObjectCore::PARENT, guest_layout::Datum(PARENT));
    h.set_field(OBJECT, ObjectCore::PARENT_NODE, -1);
    matrix(&mut h, PARENT, -1, 1.0);
    // x = -y + 4, y = x + 5, z = z + 6.
    assert_eq!(world_position_of(&h, OBJECT), v(2.0, 6.0, 9.0));
    matrix(&mut h, PARENT, -1, 2.0);
    // Scaled first: (2, 4, 6).
    assert_eq!(world_position_of(&h, OBJECT), v(0.0, 7.0, 12.0));
    matrix(&mut h, PARENT, -1, f32::NAN);
    // Unordered scales too.
    assert!(world_position_of(&h, OBJECT).iter().all(|w| f32::from_bits(*w).is_nan()));
}

#[test]
fn the_basis_skips_null_outputs_and_turns_without_translating() {
    let mut h = fake();
    h.set_field(OBJECT, FORWARD, v(1.0, 0.0, 0.0));
    h.set_field(OBJECT, UP, v(0.0, 0.0, 1.0));
    h.write32(OUT2, 0xdead);
    world_basis(&mut h, OBJECT, OUT, 0);
    assert_eq!((h.vector(OUT), h.read32(OUT2)), (v(1.0, 0.0, 0.0), 0xdead));

    h.set_field(OBJECT, ObjectCore::PARENT, guest_layout::Datum(PARENT));
    matrix(&mut h, PARENT, 0, 2.0);
    world_basis(&mut h, OBJECT, OUT, OUT2);
    assert_eq!((h.vector(OUT), h.vector(OUT2)), (v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)));
}

#[test]
fn the_root_velocity_is_the_roots_body_its_rigid_body_or_the_zero_vector() {
    let mut h = fake();
    h.set_field(OBJECT, ObjectCore::PARENT, guest_layout::Datum(PARENT));
    h.set_field(PARENT, ObjectCore::PARENT, guest_layout::Datum(ROOT));
    h.set_field(ROOT, VELOCITY, v(1.0, 2.0, 3.0));
    h.set_field(ROOT, ANGULAR_VELOCITY, v(4.0, 5.0, 6.0));
    block_on(root_velocity(&mut h, OBJECT, OUT, OUT2));
    assert_eq!((h.vector(OUT), h.vector(OUT2)), (v(1.0, 2.0, 3.0), v(4.0, 5.0, 6.0)));

    // A component with a valid rigid body: the callouts fill the outputs.
    let record = COMPONENT_DATA + 2 * 0xa0;
    h.set_field(ROOT, ObjectCore::PHYSICS, 0x0005_0002);
    h.write32(record + 0x74, 3);
    h.ram[(record + 0x18 - BASE) as usize] = 2;
    block_on(root_velocity(&mut h, OBJECT, 0, OUT2));
    assert_eq!(h.calls, [Call::Rigid(addr::RIGID_ANGULAR, 2, record, OUT2)]);

    // Riding an early mover: the zero vector, no callout.
    h.calls.clear();
    h.set_field(ROOT, MOVER_FLAGS, 1);
    h.put_vector(ZERO_AT, v(0.0, -0.0, 0.0));
    block_on(root_velocity(&mut h, OBJECT, OUT, 0));
    assert!(h.calls.is_empty());
    assert_eq!(h.vector(OUT), v(0.0, -0.0, 0.0));

    // An index at the count is no rigid body: the body's vectors.
    h.write32(record + 0x74, 2);
    block_on(root_velocity(&mut h, OBJECT, OUT, 0));
    assert_eq!(h.vector(OUT), v(1.0, 2.0, 3.0));
}

#[test]
fn the_velocity_setter_marks_the_bits_it_stored_unless_quiet() {
    let mut h = fake();
    h.set_field(OBJECT, ObjectCore::ENTITY, 9);
    h.put_vector(IN, v(1.0, 2.0, 3.0));
    block_on(set_velocity(&mut h, OBJECT, 0, IN, false));
    assert_eq!(h.field(OBJECT, ANGULAR_VELOCITY), v(1.0, 2.0, 3.0));
    assert_eq!(h.calls, [Call::Dirty(9, DIRTY_ANGULAR)]);
    h.calls.clear();
    block_on(set_velocity(&mut h, OBJECT, IN, IN, true));
    assert_eq!(h.field(OBJECT, VELOCITY), v(1.0, 2.0, 3.0));
    assert!(h.calls.is_empty());
}

#[test]
fn a_position_outside_the_world_is_refused_and_the_partition_relinks_around_the_rest() {
    let mut h = fake();
    h.set_field(OBJECT, ObjectCore::BODY_FLAGS, 1 << 8);
    h.set_field(OBJECT, ObjectCore::ENTITY, 9);
    h.set_field(OBJECT, POSITION, v(0.5, 0.5, 0.5));
    h.put_vector(IN, v(1.0, 60.0, 1.0));
    h.put_vector(OUT, v(0.0, 1.0, 0.0));
    h.put_vector(OUT2, v(0.0, 0.0, 1.0));
    let a = SetTransform::from_args([OBJECT, IN, OUT, OUT2, 7, 1, 0x101, 3, 0]);
    assert!(!block_on(set_transform(&mut h, a)));
    assert_eq!(h.field(OBJECT, POSITION), v(0.5, 0.5, 0.5), "a refused position is not stored");
    assert_eq!((h.field(OBJECT, FORWARD), h.field(OBJECT, UP)), (v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)));
    assert_eq!(
        h.calls,
        [Call::Disconnect(OBJECT), Call::Dirty(9, DIRTY_BASIS), Call::Notify(OBJECT, false, 3), Call::Refresh(OBJECT), Call::Connect(OBJECT, 7)]
    );

    // Parented, any position is accepted; kept connected, no relink.
    h.calls.clear();
    h.set_field(OBJECT, ObjectCore::PARENT, guest_layout::Datum(PARENT));
    let a = SetTransform::from_args([OBJECT, IN, 0, 0, 7, 0, 0, 0, 0x100]);
    assert!(!a.keep_connected, "only the low byte counts");
    let a = SetTransform { keep_connected: true, ..a };
    assert!(block_on(set_transform(&mut h, a)));
    assert_eq!(h.field(OBJECT, POSITION), v(1.0, 60.0, 1.0));
    assert_eq!(h.calls, [Call::Dirty(9, DIRTY_POSITION)]);
}

/// A definition at `DEF`: flags, the radius, the offset, the second
/// sphere's scale and offset.
const TAGS: u32 = 0x0060_a000;
const DEF: u32 = 0x0060_a400;

fn bounds_world(dynamic: f32, flags: u16, in_partition: bool) -> Fake {
    let mut h = fake();
    h.write32(points::TAG_ENTRIES.base, TAGS);
    h.write32(TAGS + (5 << 4) + 8, DEF);
    h.set_field(OBJECT, ObjectCore::DEFINITION, guest_layout::Datum(0xe0e0_0005));
    h.write_bytes(DEF + 2, &flags.to_le_bytes());
    h.write32(DEF + 4, 0.75f32.to_bits());
    h.put_vector(DEF + 8, v(1.0, 0.0, 0.0));
    h.write32(DEF + 0x20, dynamic.to_bits());
    h.put_vector(DEF + 0x24, v(0.0, 0.0, 1.0));
    h.write32(crate::bounds::update::ZERO, 0.0f32.to_bits());
    h.write32(crate::bounds::update::MOVED, 0.0625f32.to_bits());
    h.set_field(OBJECT, ObjectCore::SCALE, 2.0);
    h.set_field(OBJECT, ObjectCore::BODY_FLAGS, u32::from(in_partition) << 8);
    matrix(&mut h, OBJECT, 0, 1.0);
    h
}

#[test]
fn the_bounds_follow_the_root_matrix_and_relink_only_when_moved() {
    use crate::bounds::update::update;
    // Offset (1, 0, 0) turned to (0, 1, 0), plus (4, 5, 6).
    let mut h = bounds_world(3.0, 0x1000, false);
    assert!(block_on(update(&mut h, OBJECT)));
    assert_eq!(h.field(OBJECT, words(ObjectCore::BOUND_CENTER)), v(4.0, 6.0, 6.0));
    assert_eq!(h.field(OBJECT, ObjectCore::BOUND_RADIUS), 1.5);
    assert_eq!(h.field(OBJECT, words(ObjectCore::DYNAMIC_CENTER)), v(4.0, 6.0, 7.0));
    assert_eq!(h.field(OBJECT, ObjectCore::DYNAMIC_RADIUS), 6.0);
    // Flags bit 12: the partition registers the second sphere.
    assert_eq!(h.field(OBJECT, words(ObjectCore::PARTITION_CENTER)), v(4.0, 6.0, 7.0));
    assert!(h.calls.is_empty());

    // In the partition where the bounds land: nothing to do.
    let mut h = bounds_world(0.0, 0, true);
    h.set_field(OBJECT, words(ObjectCore::PARTITION_CENTER), v(4.0, 6.0, 6.0));
    h.set_field(OBJECT, ObjectCore::PARTITION_RADIUS, 1.5);
    assert!(!block_on(update(&mut h, OBJECT)));
    assert_eq!(h.field(OBJECT, ObjectCore::DYNAMIC_RADIUS), 1.5, "a copy of the first sphere");
    assert!(h.calls.is_empty());

    // Moved: out, stored, back in.
    h.set_field(OBJECT, ObjectCore::PARTITION_RADIUS, 9.0);
    assert!(block_on(update(&mut h, OBJECT)));
    assert_eq!(h.calls, [Call::Disconnect(OBJECT), Call::Connect(OBJECT, 0)]);
    assert_eq!(h.field(OBJECT, ObjectCore::PARTITION_RADIUS), 1.5);
}

#[test]
fn bounds_follow_live_edits_and_relocated_definitions_by_slot() {
    use crate::bounds::update::update;
    use guest_layout::tags::entry_layout;
    use sim_tags::generated::layout::Obje;

    let mut h = bounds_world(0.0, 0, false);
    assert!(block_on(update(&mut h, OBJECT)));
    assert_eq!(h.field(OBJECT, ObjectCore::PARTITION_RADIUS), 1.5);

    h.write32(Obje::LIGHT_VOLUME_RADIUS.at(DEF), 3.0f32.to_bits());
    h.write_bytes(Obje::FLAGS.at(DEF), &0x1000u16.to_le_bytes());
    assert!(block_on(update(&mut h, OBJECT)));
    assert_eq!(h.field(OBJECT, ObjectCore::PARTITION_RADIUS), 6.0);

    // Retail uses only the low word even when the salt changes.
    let moved = DEF + Obje::SIZE;
    h.write32(entry_layout::data_field(TAGS, 5), moved);
    h.set_field(OBJECT, ObjectCore::DEFINITION, Datum(0x1234_0005));
    h.write32(Obje::BOUNDING_RADIUS.at(moved), 2.0f32.to_bits());
    assert!(block_on(update(&mut h, OBJECT)));
    assert_eq!(h.field(OBJECT, ObjectCore::PARTITION_RADIUS), 4.0);
}

#[test]
fn a_crate_takes_its_sphere_from_the_component_when_it_answers() {
    use crate::bounds::update::update;
    let mut h = bounds_world(0.0, 0, false);
    h.set_field(OBJECT, ObjectCore::PHYSICS, 3);
    h.set_field(OBJECT, ObjectCore::BODY_KIND, 11);
    h.set_field(OBJECT, ObjectCore::PHYSICS_FLAGS, 0x40);
    h.sphere = true;
    assert!(block_on(update(&mut h, OBJECT)));
    let b = body(1);
    assert_eq!(h.calls, [Call::Sphere(COMPONENT_DATA + 3 * 0xa0, b + 0x30, b + 0x3c)]);
    assert_eq!(h.field(OBJECT, words(ObjectCore::BOUND_CENTER)), v(1.0, 2.0, 3.0));
    assert_eq!(h.field(OBJECT, ObjectCore::BOUND_RADIUS), 4.0);
}
