//! The typed step against a test host that logs each callout and answers
//! from a script. The differential against retail's function is
//! `sim_bridge::sim_projectile::tests` and `engine/tests/projectile_step_differential.rs`.

use super::*;
use crate::projectile_part::BODY_LEN;

pub(crate) fn block_on<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("the test host never answers"),
    }
}

pub(crate) const OBJECT: u32 = 0xe001_0007;
const ONE: f32 = 1.0;

pub(crate) struct Fake {
    pub(crate) body: ObjectRecord,
    pub(crate) def: StepDef,
    pub(crate) log: Vec<&'static str>,
    hit: bool,
    mode: u8,
    gravity: f32,
    tl: f32,
    position_set: Option<Vec3>,
    deleted: bool,
    stored: bool,
    pub(crate) drag: Option<Drag>,
    pub(crate) stick: Option<Stick>,
    pub(crate) detonation: Option<Detonation>,
    pub(crate) fuse: Fuse,
    pub(crate) settle: Option<Settle>,
    pub(crate) follow: Option<Vec3>,
    forward_set: Option<Vec3>,
}

impl Fake {
    pub(crate) fn new() -> Self {
        let mut body = ObjectRecord::with_core(0, 5, BODY_LEN as u16);
        body.set_field(ObjectCore::VELOCITY, [10.0, 0.0, 0.0]);
        body.set_field(ObjectCore::FORWARD, [1.0, 0.0, 0.0]);
        body.set_field(ObjectCore::UP, [0.0, 0.0, 1.0]);
        body.set_projectile_field(P::TARGET, guest_layout::Datum::NONE);
        body.set_projectile_field(P::FLAGS, flags::NO_ATTACHMENT);
        let mut def = vec![0; DEF_LEN];
        // No flyby.
        def[def::FLYBY..def::FLYBY + 4].copy_from_slice(&NONE.to_le_bytes());
        Fake {
            body,
            def: StepDef(def),
            log: Vec::new(),
            hit: false,
            mode: 0,
            gravity: 0.0,
            tl: 0.5,
            position_set: None,
            deleted: false,
            stored: false,
            drag: None,
            stick: None,
            detonation: None,
            fuse: Fuse::Run,
            settle: None,
            follow: None,
            forward_set: None,
        }
    }
    fn note(&mut self, what: &'static str) {
        self.log.push(what);
    }
}

impl StepHost for Fake {
    fn load(&mut self, _: u32) -> (ObjectRecord, StepDef) {
        (self.body.clone(), self.def.clone())
    }
    fn store(&mut self, body: &ObjectRecord) {
        self.stored = true;
        self.body = body.clone();
    }
    fn constants(&self) -> Constants {
        Constants { one: ONE, zero: 0.0, epsilon: 1.0e-6, half: 0.5, surface_limit: 0.7 }
    }
    fn tick_length(&self) -> f32 {
        self.tl
    }
    fn gravity(&self) -> f32 {
        self.gravity
    }
    fn network_mode(&self) -> u8 {
        self.mode
    }
    fn drag(&mut self, _: &ObjectRecord, _: &Flight) -> Option<Drag> {
        self.drag
    }
    fn stick(&mut self, _: &ObjectRecord, _: Vec3, _: &Collision) -> Option<Stick> {
        self.stick
    }
    fn detonation(&mut self, _: &ObjectRecord, _: &Collision) -> Option<Detonation> {
        self.detonation
    }
    fn fuse(&mut self, _: &ObjectRecord, _: &Tick) -> Fuse {
        self.fuse
    }
    fn follow(&mut self, _: &ObjectRecord) -> Option<Vec3> {
        self.follow
    }
    fn settle(&mut self, _: &ObjectRecord, _: f32) -> Option<Settle> {
        self.settle
    }
    async fn attachment(&mut self, _: &mut ObjectRecord) -> u32 {
        self.note("attachment");
        NONE
    }
    async fn attachment_stop(&mut self, _: &mut ObjectRecord, _: u32) {
        self.note("attachment_stop");
    }
    async fn attachment_free(&mut self, _: &mut ObjectRecord, _: u32) {
        self.note("attachment_free");
    }
    async fn attachment_set(&mut self, _: &mut ObjectRecord, _: u32) {
        self.note("attachment_set");
    }
    async fn lookup(&mut self, _: &mut ObjectRecord, _: u32) -> Option<Target> {
        self.note("lookup");
        None
    }
    async fn engine_scale(&mut self, _: u32) -> f32 {
        1.0
    }
    async fn target_point(&mut self, _: &mut ObjectRecord, _: u32) -> Vec3 {
        [0.0; 3]
    }
    async fn normalize(&mut self, v: Vec3) -> (Vec3, f32) {
        let len = ((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2]).sqrt();
        self.note("normalize");
        if len == 0.0 { (v, 0.0) } else { ([v[0] / len, v[1] / len, v[2] / len], len) }
    }
    async fn set_transform(
        &mut self,
        _: &mut ObjectRecord,
        position: Option<Vec3>,
        forward: Vec3,
        _: Vec3,
        _: Option<&mut Collision>,
    ) {
        self.note("set_transform");
        self.position_set = position;
        self.forward_set = Some(forward);
    }
    async fn raise_state(&mut self, b: &mut ObjectRecord, state: u32, argument: f32) -> f32 {
        self.note("raise_state");
        b.set_projectile_field(P::STATE, state as i16);
        argument
    }
    async fn vector_length(&mut self, v: Vec3) -> f64 {
        self.note("vector_length");
        (f64::from(v[0]) * f64::from(v[0]) + f64::from(v[1]) * f64::from(v[1]) + f64::from(v[2]) * f64::from(v[2]))
            .sqrt()
    }
    async fn collide(&mut self, _: &mut ObjectRecord, _: Vec3, record: &mut Collision) -> bool {
        self.note("collide");
        if self.hit {
            record.0[4..8].copy_from_slice(&0.5f32.to_le_bytes());
        }
        self.hit
    }
    async fn hit_surface(&mut self, _: &mut ObjectRecord, _: u32) {
        self.note("hit_surface");
    }
    async fn hit(&mut self, _: &mut ObjectRecord, _: &mut Vec3, _: &mut Collision, _: &mut Vec3, _: u32, _: i16) {
        self.note("hit");
    }
    async fn hit_effect(&mut self, _: &mut ObjectRecord, _: &mut Collision, _: u16) {
        self.note("hit_effect");
    }
    async fn flyby(&mut self, _: &mut ObjectRecord, _: u32, _: Vec3, _: u32, _: u32, _: &mut Collision) -> bool {
        self.note("flyby");
        false
    }
    async fn perpendicular(&mut self, v: Vec3) -> Vec3 {
        self.note("perpendicular");
        v
    }
    async fn set_velocity(&mut self, _: &mut ObjectRecord, _: &mut Vec3) {
        self.note("set_velocity");
    }
    async fn component_sync(&mut self, _: &mut ObjectRecord, _: &mut Vec3) {
        self.note("component_sync");
    }
    async fn moved(&mut self, _: &mut ObjectRecord) {
        self.note("moved");
    }
    async fn attachment_update(&mut self, _: &mut ObjectRecord, _: u32, _: f32) {
        self.note("attachment_update");
    }
    async fn detonate(&mut self, _: &mut ObjectRecord, flag: bool, _: f32) {
        self.note(if flag { "detonate_none_hit" } else { "detonate" });
    }
    async fn needs_refresh(&mut self, _: &mut ObjectRecord) -> bool {
        false
    }
    async fn attachment_refresh(&mut self, _: &mut ObjectRecord) {
        self.note("attachment_refresh");
    }
    async fn refresh_done(&mut self, _: &mut ObjectRecord) {
        self.note("refresh_done");
    }
    async fn delete(&mut self, _: u32) {
        self.note("delete");
        self.deleted = true;
    }
}

#[test]
fn the_speed_is_the_f64_root_stored_as_f32() {
    assert_eq!(speed([3.0, 4.0, 0.0]), 5.0);
    assert_eq!(speed([0.0; 3]), 0.0);
}

#[test]
fn the_turn_angle_is_the_x87_sine_and_cosine() {
    assert_eq!(sin_cos(1.0, 0.0), (0.0, 1.0));
    let (s, c) = sin_cos(2.0, 0.25);
    assert!((s - 0.5f32.sin()).abs() < 1e-6 && (c - 0.5f32.cos()).abs() < 1e-6);
}

#[test]
fn rodrigues_turns_a_vector_about_an_axis() {
    // A quarter turn about z takes x to y.
    let r = rodrigues([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0, 0.0, 1.0, [0, 2, 1]);
    assert_eq!(r, [0.0, 1.0, 0.0]);
}

/// With nothing hit the step moves the projectile the whole tick and
/// ends the time.
#[test]
fn a_free_flight_moves_the_whole_tick() {
    let mut h = Fake::new();
    block_on(step(&mut h, OBJECT, 0x1234));
    assert_eq!(h.position_set, Some([5.0, 0.0, 0.0]));
    assert_eq!(h.log, ["collide", "vector_length", "set_transform", "set_velocity", "component_sync", "moved"]);
    assert!(h.stored && !h.deleted);
    assert_eq!(h.body.projectile_field(P::STEPS), 1);
    assert_eq!(h.body.projectile_field(P::TRAVELLED), 5.0);
}

/// A hit takes the fraction of the time, hits the surface and counts one.
#[test]
fn a_hit_keeps_the_time_after_it_and_calls_the_hit_functions_in_order() {
    let mut h = Fake::new();
    h.hit = true;
    block_on(step(&mut h, OBJECT, 0));
    let i = |name: &str| h.log.iter().position(|n| *n == name).unwrap_or_else(|| panic!("no {name}: {:?}", h.log));
    assert!(i("collide") < i("hit_surface") && i("hit_surface") < i("hit") && i("hit") < i("hit_effect"));
    assert_eq!(h.body.projectile_field(P::HIT_MARKER), NONE);
    assert_ne!(h.body.projectile_field(P::FLAGS) & 0x800, 0);
    // The second sub-step collided again: half the time twice over is
    // short of ten hits, so the loop ran until the time was spent.
    assert!(h.log.iter().filter(|n| **n == "collide").count() > 1);
}

#[test]
fn a_stopped_projectile_is_deleted_outside_network_mode_4() {
    let mut h = Fake::new();
    h.body.set_projectile_field(P::STATE, 2);
    block_on(step(&mut h, OBJECT, 0));
    assert!(h.deleted && h.stored);
    assert_eq!(h.log.last(), Some(&"delete"));
}

#[test]
fn an_ended_projectile_detonates_then_is_deleted() {
    let mut h = Fake::new();
    h.body.set_projectile_field(P::STATE, 1);
    h.body.set_projectile_field(P::AGE_STEP, 0.5);
    h.body.set_projectile_field(P::AGE, 2.0);
    block_on(step(&mut h, OBJECT, 0));
    assert_eq!(h.log.last(), Some(&"delete"));
    assert!(h.log.contains(&"detonate_none_hit"));
}

#[test]
fn a_parented_projectile_does_not_move() {
    let mut h = Fake::new();
    h.body.set_field(ObjectCore::PARENT, guest_layout::Datum(0xe002_0001));
    block_on(step(&mut h, OBJECT, 0));
    assert!(h.log.iter().all(|n| *n != "collide"));
    assert!(h.stored);
}

#[test]
fn the_range_ends_the_flight_at_the_fraction_that_reaches_it() {
    let mut h = Fake::new();
    h.def.0[def::MAX_RANGE..def::MAX_RANGE + 4].copy_from_slice(&2.0f32.to_le_bytes());
    block_on(step(&mut h, OBJECT, 0));
    assert_eq!(h.body.projectile_field(P::STATE), 1);
    // The raise stores its argument, the fraction 2 / 5, as the scale.
    assert_eq!(h.position_set, Some([2.0, 0.0, 0.0]));
}

/// A plasma-bolt-like projectile: initial and final velocity both set (the
/// acceleration branch runs), a damage range in front of it, and creation's
/// own bookkeeping (`f8200`: the last acceleration is the initial velocity
/// times the scale, the velocity is the initial velocity along the forward
/// vector). Each tick it advances by velocity times the tick length through
/// the collision sweep, and a tick with no hit raises no state, hits
/// nothing, detonates nothing and deletes nothing.
#[test]
fn a_plasma_like_bolt_advances_velocity_times_tick_and_does_not_impact_on_tick_one() {
    let speed = 30.0f32;
    let mut h = Fake::new();
    h.tl = 1.0 / 30.0;
    h.def.0[def::ACCEL_FROM..def::ACCEL_FROM + 4].copy_from_slice(&speed.to_le_bytes());
    h.def.0[def::ACCEL_TO..def::ACCEL_TO + 4].copy_from_slice(&speed.to_le_bytes());
    h.body.set_field(ObjectCore::VELOCITY, [speed, 0.0, 0.0]);
    h.body.set_field(ObjectCore::POSITION, [0.0, 0.0, 0.0]);
    h.body.set_projectile_field(P::ACCEL_SCALE, 1.0);
    h.body.set_projectile_field(P::ACCEL_LAST, speed);
    h.body.set_projectile_field(P::ARM_DISTANCE, 100.0);
    for tick in 1..=3u32 {
        h.log.clear();
        block_on(step(&mut h, OBJECT, 0));
        let at = h.position_set.expect("the tick moved the bolt");
        assert!((at[0] - tick as f32 * speed / 30.0).abs() < 1e-4, "tick {tick}: x = {}", at[0]);
        assert_eq!(h.body.projectile_field(P::STATE), 0, "tick {tick} raised the state");
        assert_eq!(h.log.iter().filter(|n| **n == "collide").count(), 1, "tick {tick}: {:?}", h.log);
        assert!(h.log.iter().all(|n| !matches!(*n, "hit" | "hit_surface" | "detonate" | "detonate_none_hit" | "delete")));
        assert!(!h.deleted);
        // The sweep's end is where the next tick starts.
        h.body.set_field(ObjectCore::POSITION, at);
    }
}

/// Retail's own rule, kept as it is: with no range in the definition
/// (`+d8`, `+e0` zero), a projectile whose distance flown has reached the
/// body's damage range (`+170`, copied from the definition's air or water
/// damage range by `f8200`) ends at once. A tag with no damage range ends
/// on its first tick, so the field is what a flight check reads first.
#[test]
fn a_bolt_with_no_damage_range_ends_on_its_first_tick() {
    let mut h = Fake::new();
    h.def.0[def::ACCEL_FROM..def::ACCEL_FROM + 4].copy_from_slice(&30.0f32.to_le_bytes());
    h.def.0[def::ACCEL_TO..def::ACCEL_TO + 4].copy_from_slice(&30.0f32.to_le_bytes());
    h.body.set_projectile_field(P::ACCEL_SCALE, 1.0);
    h.body.set_projectile_field(P::ARM_DISTANCE, 0.0);
    block_on(step(&mut h, OBJECT, 0));
    assert_eq!(h.body.projectile_field(P::STATE), 2);
}

/// The drag hook's velocity is the sub-step's: the projectile moves by it.
#[test]
fn a_game_drag_replaces_the_velocity_the_sub_step_moves_by() {
    let mut h = Fake::new();
    h.drag = Some(Drag { velocity: [4.0, 0.0, 0.0], turn: 0.0, spin: 0.0 });
    block_on(step(&mut h, OBJECT, 0));
    assert_eq!(h.position_set, Some([2.0, 0.0, 0.0]));
}

/// A sticking hit zeroes the velocity and holds the projectile (flags bit 3).
#[test]
fn a_game_stick_holds_the_projectile_where_the_hit_left_it() {
    let mut h = Fake::new();
    h.hit = true;
    h.stick = Some(Stick { spin: 0.0 });
    block_on(step(&mut h, OBJECT, 0));
    assert_ne!(h.body.projectile_field(P::FLAGS) & flags::ARMING_ON, 0);
    assert!(h.log.contains(&"set_velocity"));
    // Without the answer the hit leaves it free.
    let mut f = Fake::new();
    f.hit = true;
    block_on(step(&mut f, OBJECT, 0));
    assert_eq!(f.body.projectile_field(P::FLAGS) & flags::ARMING_ON, 0);
}

/// The end-state detonation plays from the game's origin.
#[test]
fn a_game_detonation_moves_the_projectile_before_halo_2s_runs() {
    let mut h = Fake::new();
    h.detonation = Some(Detonation { origin: [7.0, 8.0, 9.0] });
    h.body.set_projectile_field(P::STATE, 1);
    h.body.set_projectile_field(P::AGE_STEP, 0.5);
    h.body.set_projectile_field(P::AGE, 2.0);
    block_on(step(&mut h, OBJECT, 0));
    assert_eq!(h.position_set, Some([7.0, 8.0, 9.0]));
    let i = |n: &str| h.log.iter().position(|x| *x == n).expect(n);
    assert!(i("set_transform") < i("detonate_none_hit"));
}

/// A held fuse does not advance the age timer; the others leave it to Halo 2
/// or run it out.
#[test]
fn a_game_fuse_holds_or_runs_out_the_age_timer() {
    let mut h = Fake::new();
    h.body.set_projectile_field(P::AGE_STEP, 0.25);
    h.fuse = Fuse::Hold;
    block_on(step(&mut h, OBJECT, 0));
    assert_eq!(h.body.projectile_field(P::AGE), 0.0);
    let mut r = Fake::new();
    r.body.set_projectile_field(P::AGE_STEP, 0.25);
    block_on(step(&mut r, OBJECT, 0));
    assert_eq!(r.body.projectile_field(P::AGE), 0.25);
    let mut n = Fake::new();
    n.body.set_projectile_field(P::AGE_STEP, 0.25);
    n.fuse = Fuse::Now;
    block_on(step(&mut n, OBJECT, 0));
    assert!(n.log.contains(&"detonate_none_hit"));
    assert_eq!(n.log.last(), Some(&"delete"));
}

/// A held projectile's settle turns its nose; a free one is not asked.
#[test]
fn a_game_settle_turns_a_held_projectiles_nose() {
    let mut h = Fake::new();
    h.body.set_projectile_field(P::FLAGS, flags::NO_ATTACHMENT | flags::ARMING_ON);
    h.settle = Some(Settle { target: [0.0, 1.0, 0.0], turn: std::f32::consts::FRAC_PI_2, roll: 0.0 });
    block_on(step(&mut h, OBJECT, 0));
    let f = h.forward_set.expect("a transform");
    assert!(f[0].abs() < 1e-6 && (f[1] - 1.0).abs() < 1e-6, "{f:?}");
    let mut free = Fake::new();
    free.settle = h.settle;
    block_on(step(&mut free, OBJECT, 0));
    assert_eq!(free.forward_set, Some([1.0, 0.0, 0.0]));
}

/// The drag's turn and spin apply to a projectile the definition does not
/// orient from its velocity.
#[test]
fn a_game_drag_turns_the_nose_toward_the_velocity() {
    let mut h = Fake::new();
    h.body.set_field(ObjectCore::VELOCITY, [0.0, 10.0, 0.0]);
    h.drag = Some(Drag { velocity: [0.0, 10.0, 0.0], turn: std::f32::consts::FRAC_PI_2, spin: 0.0 });
    block_on(step(&mut h, OBJECT, 0));
    let f = h.forward_set.expect("a transform");
    assert!(f[0].abs() < 1e-5 && (f[1] - 1.0).abs() < 1e-5, "{f:?}");
}

/// A held projectile that follows an object is carried to the position the
/// game answers; a free one is not asked.
#[test]
fn a_game_follow_carries_a_held_projectile_with_its_object() {
    let mut h = Fake::new();
    h.body.set_projectile_field(P::FLAGS, flags::NO_ATTACHMENT | flags::ARMING_ON);
    h.follow = Some([4.0, 5.0, 6.0]);
    block_on(step(&mut h, OBJECT, 0));
    assert_eq!(h.position_set, Some([4.0, 5.0, 6.0]));
    let mut free = Fake::new();
    free.follow = h.follow;
    block_on(step(&mut free, OBJECT, 0));
    assert_ne!(free.position_set, Some([4.0, 5.0, 6.0]));
}

#[test]
fn a_type_4_record_names_its_hit_object_and_a_level_hit_names_none() {
    let mut record = Collision::new();
    record.0[0x40..0x44].copy_from_slice(&0xe001_0005u32.to_le_bytes());
    // Type 0 (no hit) and type 2 (the level) are not an object's.
    assert_eq!(record.hit_object(), None);
    record.0[0..4].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(record.hit_object(), None);
    record.0[0..4].copy_from_slice(&4u32.to_le_bytes());
    assert_eq!(record.kind(), 4);
    assert_eq!(record.hit_object(), Some(0xe001_0005));
    record.0[0x40..0x44].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(record.hit_object(), None);
}
