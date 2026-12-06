use super::*;
use crate::lights::block_on;

const COMPONENT: u32 = 0x7000_0000;
const SHAPES: u32 = 0x7000_1000;

/// A host that answers from fields and logs its callouts.
struct Fake {
    component: Option<u32>,
    shapes: Option<u32>,
    default_body: u8,
    /// Per rigid body: its shape bytes and whether it is static.
    rigid: Vec<(Vec<i8>, bool)>,
    /// The flag byte of each shape.
    flags: Vec<u8>,
    state: MoverState,
    record: MoverRecord,
    /// What `1d08e0` leaves in the record's transform.
    transform: [f32; 13],
    log: Vec<String>,
    cleared: bool,
    /// The rigid body index `1d08e0` was called with.
    transform_rigid: Option<u32>,
}

impl Fake {
    fn new() -> Self {
        let mut state = MoverState::default();
        state.set_linear([1.0, 2.0, 3.0]);
        state.set_angular([4.0, 5.0, 6.0]);
        state.set_centre([7.0, 8.0, 9.0]);
        Fake {
            component: Some(COMPONENT),
            shapes: Some(SHAPES),
            default_body: 0xff,
            rigid: vec![(vec![0], false), (vec![1, 2], false)],
            flags: vec![0, 0, 0x10],
            state,
            record: MoverRecord::default(),
            transform: [1.0; 13],
            log: Vec::new(),
            cleared: false,
            transform_rigid: None,
        }
    }
}

impl MoverHost for Fake {
    fn component(&self) -> Option<u32> {
        self.component
    }
    fn shapes(&self) -> Option<u32> {
        self.shapes
    }
    fn component_record(&self, component: u32) -> MoverComponent {
        assert_eq!(component, COMPONENT);
        let mut c = MoverComponent::default();
        c.set_default_body(self.default_body);
        c.set_rigid(0x100);
        c.set_count(self.rigid.len() as i32);
        c
    }
    fn rigid(&self, component: &MoverComponent, index: u32) -> MoverRigid {
        assert_eq!(component.rigid(), 0x100);
        let mut r = MoverRigid::default();
        r.set_body(index);
        r.set_shapes(index);
        r.set_shape_count(self.rigid[index as usize].0.len() as i32);
        r
    }
    fn shape(&self, rigid: &MoverRigid, index: i32) -> i8 {
        self.rigid[rigid.shapes() as usize].0[index as usize]
    }
    fn shape_flags(&self, shapes: u32, shape: i8) -> u8 {
        assert_eq!(shapes, SHAPES);
        self.flags[shape as usize]
    }
    fn body(&self, rigid: &MoverRigid) -> MoverBody {
        let mut b = MoverBody::default();
        b.set_fixed(u8::from(self.rigid[rigid.body() as usize].1));
        b
    }
    fn state(&self, _: &MoverBody) -> MoverState {
        self.state.clone()
    }
    fn zero(&self) -> [f32; 3] {
        [0.0; 3]
    }
    fn record(&self) -> MoverRecord {
        self.record.clone()
    }
    fn store(&mut self, record: &MoverRecord) {
        self.record = record.clone();
    }
    fn clear(&mut self) {
        self.cleared = true;
        self.record.set_written(0);
        self.record.set_previous_valid(0);
    }

    async fn body_transform(&mut self, component: u32, rigid: u32) {
        assert_eq!(component, COMPONENT);
        self.transform_rigid = Some(rigid);
        self.log.push("1d08e0".into());
        self.record.set_transform(self.transform);
    }
    async fn inverse(&mut self) {
        self.log.push("141590".into());
    }
    async fn product(&mut self) {
        self.log.push("142a60".into());
    }
    async fn normalise(&mut self, offset: u32) -> u32 {
        self.log.push(format!("30bf0 {offset:#x}"));
        0xabc0 + self.log.len() as u32
    }
}

fn run(h: &mut Fake) -> u32 {
    block_on(update(h))
}

#[test]
fn no_component_clears_the_record_and_answers_none() {
    let mut h = Fake::new();
    h.component = None;
    h.record.set_written(1);
    h.record.set_previous_valid(1);
    assert_eq!(run(&mut h), NONE);
    assert!(h.cleared && h.log.is_empty());
    assert_eq!((h.record.written(), h.record.previous_valid()), (0, 0));
}

#[test]
fn no_shape_definition_clears_the_record() {
    let mut h = Fake::new();
    h.shapes = None;
    assert_eq!(run(&mut h), NONE);
    assert!(h.cleared && h.log.is_empty());
}

#[test]
fn a_default_body_out_of_range_or_negative_is_none_without_a_flagged_shape() {
    for default in [0xff, 2, 0x80] {
        let mut h = Fake::new();
        h.default_body = default;
        h.flags = vec![0; 3];
        assert_eq!(run(&mut h), NONE, "{default:#x}");
        assert!(h.cleared, "{default:#x}");
    }
}

#[test]
fn the_default_body_stands_when_no_shape_is_flagged() {
    let mut h = Fake::new();
    h.default_body = 1;
    h.flags = vec![0; 3];
    h.rigid[1].1 = true;
    run(&mut h);
    assert!(!h.cleared);
    // Body 1 is static: its velocities are the zero vector.
    assert_eq!((h.record.linear(), h.record.angular()), ([0.0; 3], [0.0; 3]));
}

#[test]
fn the_pick_loop_takes_the_first_flagged_rigid_body_over_the_default() {
    let mut h = Fake::new();
    h.default_body = 0;
    h.rigid[0].1 = true;
    // Rigid body 1's second shape (2) is flagged; body 0's shape is not.
    run(&mut h);
    assert!(!h.cleared);
    assert_eq!(h.record.linear(), [1.0, 2.0, 3.0]);
}

#[test]
fn a_flagged_first_body_stops_the_loop() {
    let mut h = Fake::new();
    h.flags = vec![0x10, 0, 0x10];
    h.rigid[0].1 = true;
    run(&mut h);
    assert_eq!(h.record.linear(), [0.0; 3]);
}

#[test]
fn a_written_record_becomes_the_previous_block() {
    let mut h = Fake::new();
    h.record.set_written(1);
    h.record.set_transform([2.0; 13]);
    h.record.set_linear([9.0, 9.0, 9.0]);
    h.record.set_angular([8.0, 8.0, 8.0]);
    h.record.set_centre([7.0, 7.0, 7.0]);
    run(&mut h);
    assert_eq!(h.record.previous_transform(), [2.0; 13]);
    assert_eq!(h.record.previous_linear(), [9.0; 3]);
    assert_eq!(h.record.previous_angular(), [8.0; 3]);
    assert_eq!(h.record.previous_centre(), [7.0; 3]);
    assert_eq!(h.record.previous_valid(), 1);
    // The callout's transform is reloaded; the state's vectors replace the block.
    assert_eq!(h.record.transform(), [1.0; 13]);
    assert_eq!(h.record.linear(), [1.0, 2.0, 3.0]);
    assert_eq!(h.record.centre(), [7.0, 8.0, 9.0]);
    assert_eq!(h.record.written(), 1);
}

/// `1d08e0` reads `eax` as the rigid body index (`imul eax, 60`), so the
/// callout must pass the index the search picked.
#[test]
fn the_body_transform_gets_the_flagged_rigid_body_index() {
    let mut h = Fake::new();
    run(&mut h);
    assert_eq!(h.transform_rigid, Some(1));
}

#[test]
fn the_body_transform_gets_the_default_rigid_body_index() {
    let mut h = Fake::new();
    h.default_body = 0;
    h.flags = vec![0, 0, 0];
    run(&mut h);
    assert_eq!(h.transform_rigid, Some(0));
}

#[test]
fn an_unwritten_record_keeps_its_previous_block() {
    let mut h = Fake::new();
    h.record.set_previous_transform([5.0; 13]);
    h.record.set_previous_valid(0);
    let eax = run(&mut h);
    assert_eq!(h.record.previous_transform(), [5.0; 13]);
    assert_eq!(h.log, ["1d08e0"]);
    // No previous block: the body ends with the state's first word.
    assert_eq!(eax, 7.0f32.to_bits() & !0xff);
    assert_eq!(h.record.written(), 1);
}

#[test]
fn a_previous_block_runs_the_inverse_product_and_five_normalises_in_order() {
    let mut h = Fake::new();
    h.record.set_previous_valid(1);
    let eax = run(&mut h);
    assert_eq!(h.log, ["1d08e0", "141590", "142a60", "30bf0 0xb4", "30bf0 0xc0", "30bf0 0xcc", "30bf0 0xcc", "30bf0 0xc0"]);
    assert_eq!(eax, 0xabc0 + 8);
}

#[test]
fn the_basis_is_orthogonalised_then_crossed() {
    let mut h = Fake::new();
    h.record.set_previous_valid(1);
    h.record.set_forward([1.0, 0.0, 0.0]);
    h.record.set_up([1.0, 1.0, 0.0]);
    h.record.set_left([5.0, 5.0, 5.0]);
    run(&mut h);
    // The fake's normalises leave the vectors as they are.
    assert_eq!(h.record.up(), [0.0, 1.0, 0.0]);
    assert_eq!(h.record.left(), [0.0, 0.0, -1.0]);
    assert_eq!(h.record.forward(), [1.0, 0.0, 0.0]);
}

#[test]
fn the_cross_product_rows_are_retails() {
    let (up, forward) = ([1.0, 2.0, 3.0], [4.0, 5.0, 6.0]);
    assert_eq!(cross(up, forward), [2.0 * 6.0 - 3.0 * 5.0, 4.0 * 3.0 - 6.0 * 1.0, 5.0 * 1.0 - 4.0 * 2.0]);
}

#[test]
fn the_dot_product_adds_z_then_y_then_x() {
    // z + y = 1e8 (the 4 is a tie that rounds away), then x cancels it:
    // the dot is 0. Added x first it would be 4.
    let up = [-1.0e8, 4.0, 1.0e8];
    assert_eq!(orthogonalise(up, [1.0, 1.0, 1.0]), up);
}
