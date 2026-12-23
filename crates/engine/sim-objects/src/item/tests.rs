use super::*;
use crate::lights::block_on;

const OBJECT: u32 = 0x8001_0002;

#[derive(Default)]
struct Fake {
    calls: Vec<String>,
    ground: bool,
    holder: u32,
    mode: u8,
    effect: u32,
    follow: u32,
    /// The fall clears the latch, as a callee that frees the item does.
    unlatch: bool,
}

impl ItemHost for Fake {
    fn constants(&self) -> Constants {
        Constants { special: 7, step: 0.5, fall_scale: 4.0, fall_vector: [0.0, 0.0, -1.0], damping: 0.5 }
    }
    fn definition(&self, _: Datum) -> Definition {
        Definition { address: 0x6000, flags: 0, predicted_bitmap_count: 3, effect: self.effect, deleted: 0x77 }
    }
    fn network_mode(&self) -> u8 {
        self.mode
    }
    async fn ground_test(&mut self, _: &mut ObjectRecord, a: u8, b: i16) -> bool {
        self.calls.push(format!("ground {a} {b}"));
        self.ground
    }
    async fn lookup(&mut self, _: &mut ObjectRecord, holder: u32, edx: u32) -> (u32, u32) {
        self.calls.push(format!("lookup {holder:#x}"));
        (self.holder, edx)
    }
    async fn node_matrices(&mut self, _: &mut ObjectRecord, holder: u32, node: u32) -> u32 {
        self.calls.push(format!("nodes {holder:#x} {node}"));
        0x900
    }
    async fn transform(&mut self, _: &mut ObjectRecord, matrix: u32) -> u32 {
        self.calls.push(format!("transform {matrix:#x}"));
        0x910
    }
    async fn attached_move(&mut self, _: &mut ObjectRecord, _: u32, edx: u32) {
        self.calls.push(format!("move {edx:#x}"));
    }
    async fn fall(&mut self, body: &mut ObjectRecord, _: u32, vector: [f32; 3]) {
        self.calls.push(format!("fall {vector:?}"));
        if self.unlatch {
            body.set_field(LATCH, body.field(LATCH) & !1);
        }
    }
    async fn damped(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("damped".into());
    }
    async fn wake_for_post(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("wake".into());
    }
    async fn before_delete(&mut self, _: &mut ObjectRecord, _: u32) -> [u32; 3] {
        self.calls.push("before delete".into());
        [1, 2, 3]
    }
    async fn origin(&mut self, _: &mut ObjectRecord, _: u32) -> [u32; 3] {
        self.calls.push("origin".into());
        [4, 5, 6]
    }
    async fn effect_record(&mut self, _: &mut ObjectRecord, link: u32) {
        self.calls.push(format!("record {link:#x}"));
    }
    async fn effect_place(&mut self, _: &mut ObjectRecord, _: u32, vector: [u32; 3], origin: [u32; 3]) {
        self.calls.push(format!("place {vector:?} {origin:?}"));
    }
    async fn effect_new(&mut self, _: &mut ObjectRecord) {
        self.calls.push("new".into());
    }
    async fn delete_effect(&mut self, _: &mut ObjectRecord, _: u32, deleted: u32) {
        self.calls.push(format!("delete effect {deleted:#x}"));
    }
    async fn delete(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("delete".into());
    }
    async fn definition_call(&mut self, _: &mut ObjectRecord, address: u32) {
        self.calls.push(format!("definition {address:#x}"));
    }
    async fn follow(&mut self, _: &mut ObjectRecord, _: u32) -> u32 {
        self.calls.push("follow".into());
        self.follow
    }
}

fn item(woken: bool) -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, 1, 0x200);
    r.set_field(ObjectCore::BODY_FLAGS, 1 << 8);
    r.set_field(ObjectCore::PARENT, Datum(u32::MAX));
    r.set_field(FOLLOW, u32::MAX);
    r.set_field(LATCH, u8::from(woken));
    r
}

fn run(host: &mut Fake, body: &mut ObjectRecord) -> u32 {
    block_on(update(host, body, OBJECT))
}

#[test]
fn an_item_that_is_not_woken_is_woken_for_post() {
    let mut host = Fake { follow: 0x1234_5600, ..Default::default() };
    let mut body = item(false);
    assert_eq!(run(&mut host, &mut body), 0x1234_5601);
    assert_eq!(host.calls, ["wake", "follow"]);
}

#[test]
fn an_item_outside_the_world_only_follows() {
    let mut host = Fake::default();
    let mut body = item(true);
    body.set_field(ObjectCore::BODY_FLAGS, 0);
    body.set_field(ObjectCore::PARENT, Datum(0x8000_0001));
    assert_eq!(run(&mut host, &mut body), 0);
    assert_eq!(host.calls, ["definition 0x6104", "follow"]);
}

#[test]
fn the_ground_test_and_the_fall_follow_the_flags() {
    let mut host = Fake::default();
    let mut body = item(true);
    body.set_field(FLAGS, 0x20);
    body.set_field(SPECIAL, 7);
    body.set_field(MODE, 8);
    body.set_field(GROUND_A, 9);
    body.set_field(GROUND_B, -2);
    assert_eq!(run(&mut host, &mut body) & 0xff, 1);
    assert_eq!(host.calls, ["ground 9 -2", "fall [0.0, 0.0, -2.0]", "follow"]);
    assert_eq!(body.field(FLAGS), 0, "the bit is cleared");

    let mut host = Fake { ground: true, ..Default::default() };
    let mut body = item(true);
    body.set_field(FLAGS, 0x20);
    body.set_field(SPECIAL, 7);
    body.set_field(MODE, 8);
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["ground 0 0", "follow"]);
}

#[test]
fn the_node_replaces_only_the_low_half_of_the_holder_register() {
    let mut host = Fake { holder: 1, ..Default::default() };
    let mut body = item(true);
    body.set_field(ObjectCore::BODY_FLAGS, 0x2000_0100);
    body.set_field(FLAGS, 0x60);
    body.set_field(SPECIAL, 0xffff);
    body.set_field(NODE, 5);
    run(&mut host, &mut body);
    assert_eq!(host.calls[1], format!("nodes 0x0 {}", 0x0020_0005));
}

#[test]
fn a_holder_hands_its_matrices_to_the_attached_move_or_the_item_falls() {
    let mut host = Fake { holder: 1, ..Default::default() };
    let mut body = item(true);
    body.set_field(FLAGS, 0x40);
    body.set_field(HOLDER, 0x8003_0003);
    body.set_field(NODE, 5);
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["lookup 0x80030003", "nodes 0x80030003 5", "transform 0x900", "move 0x910", "follow"]);

    let mut host = Fake::default();
    let mut body = item(true);
    body.set_field(FLAGS, 0x40);
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["lookup 0x0", "fall [0.0, 0.0, -2.0]", "follow"]);
    assert_eq!(body.field(FLAGS), 0);
}

#[test]
fn a_latch_a_callee_clears_wakes_the_item_the_same_tick() {
    // `10b6e6`: `test byte [ebp+c1], 1` again after the fall and the
    // damping; clear, the item is woken for post (`bba20`) this tick.
    let mut host = Fake { unlatch: true, ..Default::default() };
    let mut body = item(true);
    body.set_field(FLAGS, 0x40);
    assert_eq!(run(&mut host, &mut body) & 0xff, 1);
    assert_eq!(host.calls, ["lookup 0x0", "fall [0.0, 0.0, -2.0]", "wake", "follow"]);
}

#[test]
fn the_damping_scales_the_velocity_change() {
    let mut host = Fake::default();
    let mut body = item(true);
    body.set_field(FLAGS, 0x10);
    body.set_field(ANGULAR_VELOCITY, [1.0, -2.0, 4.0]);
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["damped", "follow"]);
    assert_eq!(body.field(ANGULAR_VELOCITY), [0.5, -1.0, 2.0]);
}

#[test]
fn the_garbage_timer_counts_down_and_deletes_at_zero_unless_network_mode_four() {
    let mut host = Fake { effect: 0x55, ..Default::default() };
    let mut body = item(true);
    body.set_field(TIMER, 1);
    assert_eq!(run(&mut host, &mut body) & 0xff, 1);
    assert_eq!(
        host.calls,
        [
            "before delete",
            "origin",
            "record 0x55",
            "place [1, 2, 3] [4, 5, 6]",
            "new",
            "delete effect 0x77",
            "delete",
            "follow"
        ]
    );
    assert_eq!(body.field(TIMER), 0);

    let mut host = Fake { mode: 4, ..Default::default() };
    let mut body = item(true);
    body.set_field(TIMER, 1);
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["follow"]);

    // No effect: the deletion calls `176780` and `b8540` only.
    let mut host = Fake { effect: NONE, ..Default::default() };
    let mut body = item(true);
    body.set_field(TIMER, 1);
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["before delete", "delete effect 0x77", "delete", "follow"]);
}

/// The weapon's part names the item base's fields it reads at the same
/// places the item kernels do.
#[test]
fn the_weapon_part_names_the_item_base_where_the_item_part_does() {
    use crate::weapon::part::WeaponPart;
    assert_eq!(WeaponPart::FLAGS.offset, ItemPart::FLAGS.offset);
    assert_eq!(WeaponPart::HOLDER.offset, ItemPart::HOLDER.offset);
    assert_eq!(WeaponPart::FIRED_FLAGS.offset, ItemPart::NOTICE_FLAGS.offset);
    assert_eq!(in_body(ItemPart::HOLDER).offset, 0x154);
    assert_eq!(in_body(ItemPart::NOTICE_FLAGS).offset, 0x16c);
}
