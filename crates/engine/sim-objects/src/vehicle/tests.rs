use super::*;
use crate::lights::block_on;
use guest_layout::FlatRam;

#[test]
fn the_part_names_the_bytes_the_update_reads() {
    assert_eq!(VehiclePart::SIZE, BODY_END - 0x12c);
    let at = |name: &str| VehiclePart::FIELDS.iter().find(|f| f.name == name).map(|f| f.offset + 0x12c);
    assert_eq!(at("flags"), Some(0x134));
    assert_eq!(at("mode"), Some(0x148));
    assert_eq!(at("ramp"), Some(0x2c4));
    assert_eq!(at("state"), Some(0x348));
    assert_eq!(at("mover"), Some(0x349));
    assert_eq!(at("speed"), Some(0x354));
    assert_eq!(at("first_word"), Some(0x12c));
    assert_eq!(at("carrier"), Some(0x248));
    assert_eq!(at("input_358"), Some(0x358));
    assert_eq!(at("input_370"), Some(0x370));
    assert_eq!(at("input_374"), Some(0x374));
    assert_eq!(at("input_378"), Some(0x378));
    assert_eq!(at("gear"), Some(0x38b));
    assert_eq!(at("contact_mean"), Some(0x3fc));
    assert_eq!(at("channels"), Some(0x404));
    assert_eq!(at("indexed"), Some(0x41c));
}

fn definition(kind: i16, flier: u16) -> Definition {
    Definition { kind, flier, ..Default::default() }
}

#[test]
fn the_gate_answers_for_types_five_and_four_with_the_flag() {
    for (damage, kind, flier, yes) in [
        (4, 5, 0, true),
        (4, 4, 1, true),
        (4, 4, 0, false),
        (4, 2, 1, false),
        (0, 5, 1, false),
        (0x0e, 5, 0, true),
        (0x0b, 5, 0, false),
    ] {
        assert_eq!(gate(damage, &definition(kind, flier)), yes, "damage {damage:#x} type {kind} flier {flier}");
    }
}

fn inputs(values: [f32; 6]) -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, 1, 0x500);
    for (field, v) in [
        VehiclePart::INPUT_378,
        VehiclePart::SPEED,
        VehiclePart::STEER,
        VehiclePart::INPUT_358,
        VehiclePart::INPUT_370,
        VehiclePart::INPUT_374,
    ]
    .into_iter()
    .zip(values)
    {
        r.set_part_field(field, v);
    }
    r
}

fn input_values(r: &ObjectRecord) -> [f32; 6] {
    [
        VehiclePart::INPUT_378,
        VehiclePart::SPEED,
        VehiclePart::STEER,
        VehiclePart::INPUT_358,
        VehiclePart::INPUT_370,
        VehiclePart::INPUT_374,
    ]
    .map(|f| r.part_field(f))
}

#[test]
fn the_decay_zeroes_the_small_and_scales_the_rest() {
    // Step 0.5 and rate 0.5 make 0.25; the floor is 0.125.
    let mut r = inputs([1.0, -2.0, 0.1, -0.1, 0.125, f32::NAN]);
    r.set_part_field(VehiclePart::STATE, 0xff);
    decay_inputs(&mut r, 0.5, 0.5, 0.125);
    let v = input_values(&r);
    assert_eq!(&v[..5], &[0.25, -0.5, 0.0, 0.0, 0.125 * 0.25]);
    assert!(v[5].is_nan());
    // Bit 5 of the state goes; the byte at `+38b` is set.
    assert_eq!(r.part_field(VehiclePart::STATE), 0xdf);
    assert_eq!(r.part_field(VehiclePart::GEAR), 0xff);
    assert_eq!(r.body[0x38b], 0xff);
}

#[test]
fn the_decay_touches_nothing_else() {
    let mut r = inputs([1.0; 6]);
    let before = r.body.clone();
    decay_inputs(&mut r, 1.0, 1.0, 0.5);
    for (i, (a, b)) in before.iter().zip(&r.body).enumerate() {
        // `+348` (state), `+38b` (hold) and the six floats.
        let named = [0x348, 0x38b].contains(&i)
            || [0x378, 0x354, 0x35c, 0x358, 0x370, 0x374].iter().any(|&f| (f..f + 4).contains(&i));
        assert!(named || a == b, "byte {i:#x} changed");
    }
}

#[test]
fn the_carrier_word_is_this_bodys_without_a_carrier() {
    let mut r = vehicle();
    r.set_part_field(VehiclePart::CARRIER, u32::MAX);
    r.set_part_field(VehiclePart::FIRST_WORD, 5);
    assert!(carrier_word_set(&r, |_| panic!("no carrier to read")));
    r.set_part_field(VehiclePart::FIRST_WORD, u32::MAX);
    assert!(!carrier_word_set(&r, |_| panic!("no carrier to read")));
}

#[test]
fn the_carrier_word_is_the_carriers_when_there_is_one() {
    let mut r = vehicle();
    r.set_part_field(VehiclePart::CARRIER, 0x8001_0002);
    // This body's own word is not read.
    r.set_part_field(VehiclePart::FIRST_WORD, u32::MAX);
    assert!(carrier_word_set(&r, |d| {
        assert_eq!(d, Datum(0x8001_0002));
        0
    }));
    assert!(!carrier_word_set(&r, |_| u32::MAX));
}

#[test]
fn the_contact_reset_marks_sixteen_records_and_nothing_else() {
    let mut m = FlatRam::new(0x1000, 0x2000);
    reset_contacts(&mut m, 0x1000).unwrap();
    let mut bytes = vec![0u8; 0x2000];
    guest_layout::Mem::read_bytes(&m, 0x1000, &mut bytes).unwrap();
    for i in 0..16usize {
        let at = 0xbc0 + 0xd8 * i;
        assert_eq!(&bytes[at..at + 2], &[0xff, 0xff]);
        assert_eq!(&bytes[at + 2..at + 4], &[0, 0]);
    }
    assert_eq!(bytes.iter().filter(|&&b| b != 0).count(), 32);
}

/// A velocity change with nothing for the drag or the pull to do is left
/// as it was.
#[test]
fn the_drag_with_no_structure_leaves_the_vector() {
    let mut v = [1.0, 2.0, 3.0];
    drag(&mut v, [0.0; 3], &Structure::default(), 0.5, 0.9);
    assert_eq!(v, [1.0, 2.0, 3.0]);
}

#[test]
fn the_drag_above_the_top_pulls_down_and_the_radius_pulls_in() {
    let s = Structure { top: 4.0, bottom: 0.0, radius: 0.0, point: [0.0; 3] };
    let mut v = [0.0, 0.0, 2.0];
    drag(&mut v, [0.0, 0.0, 1.0], &s, 0.5, 0.25);
    // (4 - 1) * 0.5 + 2 * 0.25
    assert_eq!(v[2], 2.0);
    let s = Structure { top: 0.0, bottom: 0.0, radius: 1.0, point: [3.0, 0.0, 0.0] };
    let mut v = [0.0; 3];
    drag(&mut v, [0.0; 3], &s, 0.5, 0.25);
    // distance 3, past the radius by 2: k = (3 - 1) / 3 * 0.5
    let k = (3.0f32 - 1.0) / 3.0 * 0.5;
    assert_eq!(v, [3.0 * k, 0.0, 0.0]);
    // Inside the radius: nothing.
    let mut v = [0.0; 3];
    drag(&mut v, [2.5, 0.0, 0.0], &s, 0.5, 0.25);
    assert_eq!(v, [0.0; 3]);
}

#[test]
fn the_drag_below_the_bottom_blends_toward_it() {
    let s = Structure { top: 0.0, bottom: 1.0, radius: 0.0, point: [0.0; 3] };
    let mut v = [0.0, 0.0, 8.0];
    drag(&mut v, [0.0, 0.0, 3.0], &s, 0.5, 0.5);
    // z above the bottom: `(1 - 3) * 0.5 + 8 * 0.5`.
    assert_eq!(v[2], 3.0);
}

/// The calls the update made, by name, in order.
#[derive(Default)]
struct Fake {
    calls: Vec<String>,
    /// The times the step's contacts were ended.
    contacts_ended: u32,
    definition: Definition,
    structure: Structure,
    matg: Matg,
    floats: Vec<f32>,
    mode: u8,
    gather: bool,
    post: bool,
    vector: [f32; 3],
    center_of_mass_eax: u32,
    actions: bool,
    animation: bool,
    child: Option<Child>,
    /// The match's movement model.
    model: crate::movement::MovementModel,
    /// The match plays the level's own game.
    own_game: bool,
    /// The definition's source format.
    format: sim_tags::formats::TagFormat,
    /// The game `game_behaviour` was asked for.
    behaviour: Option<crate::movement::MovementModel>,
    /// The movement steps the host holds, the process's when `None`.
    steps: Option<std::sync::Arc<crate::steps::MovementSteps>>,
    /// The velocities `step_velocity` was handed.
    handed: Option<([f32; 3], [f32; 3])>,
    /// The markers `step_markers` answers.
    markers: Vec<Marker>,
}

impl Fake {
    fn log(&mut self, s: impl Into<String>) {
        self.calls.push(s.into());
    }
}

impl VehicleHost for Fake {
    fn constants(&self) -> Constants {
        Constants {
            one: 1.0,
            rate_floor: 0.5,
            step_scale: 2.0,
            pow_base: 0.5,
            decay_rate: 0.5,
            input_floor: 0.125,
            idle_name: 7,
            pair: 9,
        }
    }
    fn definition(&self, _: Datum) -> Definition {
        self.definition.clone()
    }
    fn clock(&self) -> Clock {
        Clock { tick: 100, step: 0.25 }
    }
    fn network_mode(&self) -> u8 {
        self.mode
    }
    fn structure(&self) -> Structure {
        self.structure
    }
    fn matg(&self) -> Matg {
        self.matg
    }
    fn component(&self, index: u32) -> u32 {
        0x7000 + index
    }
    fn child(&self, _: Datum) -> Child {
        self.child.expect("a child")
    }
    /// The floats set, zero past them (a fixture with hover points and no
    /// contacts written).
    fn contact_floats(&self, count: usize) -> Vec<f32> {
        (0..count).map(|i| self.floats.get(i).copied().unwrap_or(0.0)).collect()
    }
    fn contacts_reset(&mut self) {
        self.log("contacts_reset");
    }
    async fn component_rate(&mut self, component: u32, rate: f32) {
        self.log(format!("component_rate {component:#x} {rate}"));
    }
    async fn component_commit(&mut self, component: u32) {
        self.log(format!("component_commit {component:#x}"));
    }
    async fn gated(&mut self, _: &mut ObjectRecord, _: u32) {
        self.log("gated");
    }
    async fn reattach(&mut self, _: &mut ObjectRecord, _: u32) {
        self.log("reattach");
    }
    async fn attach(&mut self, _: &mut ObjectRecord, _: u32, cell: &mut f32) {
        *cell = 0.75;
        self.log("attach");
    }
    async fn vehicle_update_flipping(&mut self, _: &mut ObjectRecord, _: u32) -> bool {
        self.log("ef870");
        false
    }
    async fn vehicle_should_override_deactivation(&mut self, _: &mut ObjectRecord, _: u32) -> bool {
        self.log("efb60");
        false
    }
    async fn mover(&mut self, _: &mut ObjectRecord, component: u32, definition: u32, _: &mut [f32; 3]) -> bool {
        self.log(format!("mover {component:#x} {definition:#x}"));
        true
    }
    async fn node_matrix(&mut self, _: &mut ObjectRecord, _: u32) -> [u32; 13] {
        self.log("node_matrix");
        [5; 13]
    }
    async fn mover_apply(&mut self, _: &mut ObjectRecord, _: u32, _: &[f32; 3], m: &[u32; 13]) {
        self.log(format!("mover_apply {}", m[0]));
    }
    async fn update_suspension(&mut self, _: &mut ObjectRecord, _: u32, flag: u32) {
        self.log(format!("f6670 {flag}"));
    }
    async fn object_reset_interpolation(&mut self, _: &mut ObjectRecord, _: u32) {
        self.log("ba3d0");
    }
    async fn root_velocity(&mut self, _: &mut ObjectRecord, _: u32, v: &mut [f32; 3]) {
        self.log("root_velocity");
        *v = self.vector;
    }
    async fn gather(&mut self, _: &mut ObjectRecord, _: u32) -> bool {
        self.log("gather");
        self.gather
    }
    async fn physics(&mut self, _: &mut ObjectRecord, _: u32, kind: u16, cell: f32) {
        self.log(format!("physics {kind} {cell}"));
    }
    async fn create_vehicle_specific_effects(&mut self, _: &mut ObjectRecord, _: u32) {
        self.log("f6010");
    }
    async fn compute_airborne_ticks(&mut self, _: &mut ObjectRecord, _: u32) {
        self.log("f6bd0");
    }
    async fn unit_driven_by_ai(&mut self, _: &mut ObjectRecord, _: u32) -> bool {
        self.log("cc380");
        false
    }
    async fn pow(&mut self, base: f64, exponent: f32) -> f32 {
        self.log(format!("pow {base} {exponent}"));
        0.5
    }
    async fn pull(&mut self, _: &mut ObjectRecord, _: u32, v: &[f32; 3]) {
        self.log(format!("pull {v:?}"));
    }
    async fn child_record(&mut self, _: &mut ObjectRecord, link: u32) {
        self.log(format!("child_record {link:#x}"));
    }
    async fn child_apply(&mut self, _: &mut ObjectRecord, child: Datum) {
        self.log(format!("child_apply {:#x}", child.raw()));
    }
    async fn object_set_model_state_property_per_region(&mut self, body: &mut ObjectRecord, _: u32, mask: u32) {
        self.log(format!("ba7f0 {mask:#x}"));
        // The callee may change the body: the update reads the state after.
        let s = body.part_field(VehiclePart::STATE);
        body.set_part_field(VehiclePart::STATE, s);
    }
    async fn post_state(&mut self, _: &mut ObjectRecord, _: u32) -> bool {
        self.log("post_state");
        self.post
    }
    async fn wake_for_post(&mut self, _: &mut ObjectRecord, _: u32) {
        self.log("wake_for_post");
    }
    async fn unit_actions(&mut self, _: &mut ObjectRecord, _: u32) -> bool {
        self.log("unit_actions");
        self.actions
    }
    async fn unit_animation(&mut self, _: &mut ObjectRecord, _: u32, w: [u32; 3]) -> bool {
        self.log(format!("unit_animation {w:?}"));
        self.animation
    }
    async fn object_get_center_of_mass(&mut self, _: &mut ObjectRecord, _: u32) -> u32 {
        self.log("b9ef0");
        self.center_of_mass_eax
    }
    fn movement_model(&mut self) -> crate::movement::MovementModel {
        self.model
    }
    fn own_game(&mut self) -> bool {
        self.own_game
    }
    fn definition_format(&self, _: u32) -> sim_tags::formats::TagFormat {
        self.format
    }
    async fn game_behaviour(&mut self, _: &mut ObjectRecord, _: u32, _: &Definition, game: crate::movement::MovementModel) {
        self.behaviour = Some(game);
    }
    fn movement_steps(&self) -> std::sync::Arc<crate::steps::MovementSteps> {
        self.steps.clone().unwrap_or_else(crate::steps::registered)
    }
    async fn step_velocity(&mut self, _: &mut ObjectRecord, _: u32, linear: [f32; 3], angular: [f32; 3]) {
        self.log("step_velocity");
        self.handed = Some((linear, angular));
    }
    async fn step_sound(&mut self, _: &mut ObjectRecord, _: u32, sound: StepSound, scale: f32) {
        self.log(format!("step_sound {sound:?} {scale}"));
    }
    async fn step_collision_damage(&mut self, _: &mut ObjectRecord, _: u32, scale: f32) {
        self.log(format!("step_collision_damage {scale}"));
    }
    async fn step_material_effect(
        &mut self,
        _: &mut ObjectRecord,
        _: u32,
        point: u8,
        material: Option<&'static str>,
        position: [f32; 3],
        direction: [f32; 3],
        scale: f32,
        wheel: Option<u8>,
        slip: f32,
        speed: f32,
        metallic: bool,
    ) {
        self.log(format!("step_material_effect {point} {material:?} {position:?} {direction:?} {scale} {wheel:?} {slip} {speed} {metallic}"));
    }
    async fn step_contacts_end(&mut self, _: &mut ObjectRecord, _: u32) {
        self.contacts_ended += 1;
    }
    async fn step_effect(&mut self, _: &mut ObjectRecord, _: u32, position: [f32; 3], forward: [f32; 3], normal: [f32; 3], scale: f32) {
        self.log(format!("step_effect {position:?} {forward:?} {normal:?} {scale}"));
    }
    fn step_markers(&mut self, _: &mut ObjectRecord, _: u32, name: &str) -> Option<Vec<Marker>> {
        self.log(format!("step_markers {name}"));
        Some(self.markers.clone())
    }
}

fn vehicle() -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, 1, 0x500);
    r.set_field(ObjectCore::PHYSICS, u32::MAX);
    r.set_field(ObjectCore::ANIMATION_MANAGER, 0x440);
    // A manager that is idle: its state, tag and index set and its name idle's.
    r.body[0x440 + 0x68..][..4].copy_from_slice(&1u32.to_le_bytes());
    r.body[0x440..][..4].copy_from_slice(&1u32.to_le_bytes());
    r.body[0x440 + 6..][..2].copy_from_slice(&3u16.to_le_bytes());
    r.body[0x440 + 0x7c..][..4].copy_from_slice(&7u32.to_le_bytes());
    r
}

fn run(host: &mut Fake, body: &mut ObjectRecord) -> u32 {
    block_on(update(host, body, 0x8001_0002))
}

/// The definitions that carry [`LiftHalo1`]'s record (an `h1mv` entry,
/// native or made, in `h1-sim`'s): those with this bit in their datum,
/// whatever their format.
const RECORD: u32 = 0x0100_0000;

/// A Halo 1 step for the vehicles whose definition carries its record,
/// pinning Halo 1's format as `h1-sim`'s does: it hands the body a velocity.
struct LiftHalo1;

impl crate::steps::MovementStep for LiftHalo1 {
    fn model(&self) -> crate::movement::MovementModel {
        crate::movement::MovementModel::Halo1
    }
    fn serves(&self, _: crate::movement::Kind) -> bool {
        true
    }
    fn claims(&self, format: sim_tags::formats::TagFormat) -> bool {
        format == sim_tags::formats::TagFormat::Halo1
    }
    fn claims_vehicle(&self, definition: u32, _: &mut dyn crate::steps::StepHost) -> bool {
        definition & RECORD != 0
    }
    fn pins_vehicles(&self) -> bool {
        true
    }
    fn step(&self, _: crate::movement::Kind, object: u32, host: &mut dyn crate::steps::StepHost) -> crate::steps::Step {
        let Some(mut b) = host.body(object) else {
            return crate::steps::Step::Unported("no body");
        };
        let Some(control) = host.control(object) else {
            return crate::steps::Step::Unported("no control");
        };
        b.velocity = control.throttle;
        host.set_body(object, &b);
        crate::steps::Step::Ran
    }
}

/// A Halo 3 step that moves bipeds only, as `h3-sim`'s: its vehicles are
/// in Halo 2's form and Halo 2's step drives them.
struct BipedsHalo3;

impl crate::steps::MovementStep for BipedsHalo3 {
    fn model(&self) -> crate::movement::MovementModel {
        crate::movement::MovementModel::Halo3
    }
    fn serves(&self, kind: crate::movement::Kind) -> bool {
        kind == crate::movement::Kind::Biped
    }
    fn claims(&self, format: sim_tags::formats::TagFormat) -> bool {
        format == sim_tags::formats::TagFormat::Halo3
    }
    fn step(&self, _: crate::movement::Kind, _: u32, _: &mut dyn crate::steps::StepHost) -> crate::steps::Step {
        crate::steps::Step::Unported("bipeds only")
    }
}

/// A ground vehicle of definition `datum` in `format`, run once under the
/// sandbox's Gameplay (`model`, `own_game`) with [`LiftHalo1`] registered:
/// the update's answer and the host.
fn under(
    model: crate::movement::MovementModel,
    own_game: bool,
    format: sim_tags::formats::TagFormat,
    datum: u32,
) -> (u32, Fake) {
    under_def(model, own_game, format, datum, definition(2, 0))
}

/// [`under`] with the definition `def` (its friction points, say), with
/// Halo 2's step, [`LiftHalo1`] and [`BipedsHalo3`] registered, as the
/// composition root registers the games.
fn under_def(
    model: crate::movement::MovementModel,
    own_game: bool,
    format: sim_tags::formats::TagFormat,
    datum: u32,
    def: Definition,
) -> (u32, Fake) {
    let mut steps = crate::steps::MovementSteps::default();
    steps.register(std::sync::Arc::new(super::Halo2Step));
    steps.register(std::sync::Arc::new(LiftHalo1));
    steps.register(std::sync::Arc::new(BipedsHalo3));
    under_steps(model, own_game, format, datum, def, steps)
}

/// [`under_def`] with the registry `steps`.
fn under_steps(
    model: crate::movement::MovementModel,
    own_game: bool,
    format: sim_tags::formats::TagFormat,
    datum: u32,
    def: Definition,
    steps: crate::steps::MovementSteps,
) -> (u32, Fake) {
    let mut body = vehicle();
    body.set_field(ObjectCore::DEFINITION, Datum(datum));
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    body.set_field(LATCH, 0);
    body.set_unit_field(crate::UnitPart::THROTTLE, [0.75, -0.25, 0.0]);
    let mut host = Fake {
        definition: def,
        gather: true,
        model,
        own_game,
        format,
        steps: Some(std::sync::Arc::new(steps)),
        ..Default::default()
    };
    let eax = run(&mut host, &mut body);
    (eax, host)
}

/// A definition carrying a Halo 2 drive's friction points (a refit one)
/// with no wheel phantom: an incomplete body.
fn refit() -> Definition {
    Definition { blocks: vec![Block { flags: 0, id: 1 }], ..definition(2, 0) }
}

/// A refit wheeled definition with its complete Halo 2 body: four friction
/// points and their four phantom spheres.
fn refit_body() -> Definition {
    let body = crate::vehicle_body::Halo2Body {
        kind: 1,
        friction_points: 4,
        phantom_spheres: 4,
        phantom_box: true,
        powered_seats: 1,
        ..Default::default()
    };
    Definition { blocks: vec![Block { flags: 0, id: 1 }; 4], body, ..definition(1, 0) }
}

fn listed(datum: u32) -> bool {
    noted(datum) > 0
}

/// How many times the match lists the vehicle definition `datum` as a gap.
fn noted(datum: u32) -> usize {
    crate::movement::gaps().iter().filter(|g| g.definition == datum && g.kind == crate::movement::Kind::Vehicle).count()
}

#[test]
fn playback_and_hover_keep_the_placed_vehicles_physics_until_release() {
    use crate::movement::MovementModel::Halo2;
    use sim_tags::formats::TagFormat;

    let datum = RECORD | 0x00f1_0002;
    let mut body = vehicle();
    body.set_field(ObjectCore::DEFINITION, Datum(datum));
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    let (_, mut host) = under_def(Halo2, false, TagFormat::Halo1, datum, refit());
    // A pinned Halo 1 vehicle runs Halo 1's step with or without them.
    for (flags, state) in [(1 << 22, 0), (0, HOVER), (1 << 23, 0)] {
        body.set_unit_field(crate::UnitPart::FLAGS, flags);
        body.set_part_field(VehiclePart::STATE, state);
        host.handed = None;
        run(&mut host, &mut body);
        assert!(host.handed.is_some(), "flags {flags:#x}, state {state}");
    }
    // Changing the vehicle data changes which step owns the recording.
    host.format = TagFormat::Halo2;
    host.handed = None;
    body.set_unit_field(crate::UnitPart::FLAGS, 1 << 22);
    run(&mut host, &mut body);
    assert!(host.handed.is_none());
}

#[test]
fn gameplay_halo_2_keeps_halo_1_vehicles_on_halo_1s_step_and_the_rest_on_halo_2s_update() {
    use crate::movement::MovementModel::Halo2;
    use sim_tags::formats::TagFormat;
    // A Halo 1 vehicle with no complete Halo 2 body is pinned.
    let datum = RECORD | 0x00f1_0001;
    let (eax, host) = under_def(Halo2, false, TagFormat::Halo1, datum, refit());
    assert_eq!(eax, 1, "Halo 1's step ran");
    assert!(host.handed.is_some() && host.behaviour.is_none());
    assert_eq!(host.handed.unwrap().0, [0.75, -0.25, 0.0], "driver input reaches the step");
    assert!(!listed(datum));
    // With its complete body it runs Halo 2's update, no gap; under Halo
    // 1's gameplay it keeps Halo 1's step.
    let datum = RECORD | 0x00f1_0003;
    let (_, host) = under_def(Halo2, false, TagFormat::Halo1, datum, refit_body());
    assert!(host.handed.is_none());
    assert_eq!(host.behaviour, Some(Halo2));
    assert!(!listed(datum));
    let (_, host) = under_def(crate::movement::MovementModel::Halo1, false, TagFormat::Halo1, datum, refit_body());
    assert!(host.handed.is_some());
    for (format, datum) in [(TagFormat::Halo2, 0x00f2_0001), (TagFormat::Halo3, 0x00f3_0001)] {
        let (_, host) = under(Halo2, false, format, datum);
        assert!(host.handed.is_none(), "{format:?}");
        assert_eq!(host.behaviour, Some(Halo2), "{format:?}: Halo 2's, no game's behaviour");
        assert!(!listed(datum), "{format:?}: no gap");
    }
}

#[test]
fn a_vehicle_with_another_games_record_and_no_halo_2_drive_is_a_named_gap() {
    use crate::movement::MovementModel::{Halo2, Halo3};
    use sim_tags::formats::TagFormat;
    // A vehicle of an unpinned format with another game's record reaches
    // Halo 2's update.
    for (model, datum) in [(Halo2, RECORD | 0x00fc_0001), (Halo3, RECORD | 0x00fc_0002)] {
        let (_, host) = under_def(model, false, TagFormat::Halo2, datum, definition(1, 0));
        assert!(host.handed.is_none(), "{model}: Halo 2's update runs");
        assert_eq!(noted(datum), 1, "{model}: no friction or hover points");
        assert!(crate::movement::gaps().iter().any(|g| g.definition == datum && g.model == Halo2));
    }
    // Hover points are a Halo 2 drive too.
    let datum = RECORD | 0x00fc_0003;
    under_def(Halo2, false, TagFormat::Halo2, datum, Definition { contacts: 2, ..definition(1, 0) });
    assert!(!listed(datum));
    // A type that has no points in Halo 2's own definitions (type 2) is no gap.
    let datum = RECORD | 0x00fc_0004;
    under(Halo2, false, TagFormat::Halo2, datum);
    assert!(!listed(datum));
}

#[test]
fn a_vehicle_with_no_step_for_its_game_is_a_named_gap_and_runs_halo_2s_update() {
    use crate::movement::MovementModel::{Halo2, Halo3};
    use sim_tags::formats::TagFormat;
    // Halo 2's step unregistered: a Halo 2 vehicle under Halo 2's gameplay,
    // and a Halo 3 one its game hands to Halo 2's step, have none.
    for (model, format, datum) in [(Halo2, TagFormat::Halo2, 0x00fd_0001), (Halo3, TagFormat::Halo3, 0x00fd_0002)] {
        let mut steps = crate::steps::MovementSteps::default();
        steps.register(std::sync::Arc::new(LiftHalo1));
        steps.register(std::sync::Arc::new(BipedsHalo3));
        let (_, host) = under_steps(model, false, format, datum, definition(2, 0), steps);
        assert!(host.handed.is_none(), "{model}: Halo 2's update runs");
        assert_eq!(noted(datum), 1, "{model}: no step to drive it");
        assert!(crate::movement::gaps().iter().any(|g| g.definition == datum && g.model == model));
    }
    // No game at all registered: every vehicle is a gap.
    let datum = 0x00fd_0003;
    under_steps(Halo2, false, TagFormat::Halo2, datum, definition(2, 0), crate::steps::MovementSteps::default());
    assert_eq!(noted(datum), 1);
}

#[test]
fn gameplay_halo_1_runs_halo_1s_step_on_every_vehicle_with_a_record_and_names_the_rest() {
    use crate::movement::MovementModel::Halo1;
    use sim_tags::formats::TagFormat;
    let (eax, host) = under(Halo1, false, TagFormat::Halo1, RECORD | 0x00f4_0001);
    assert_eq!(eax, 1, "Halo 1's step ran");
    assert!(host.handed.is_some() && host.behaviour.is_none(), "nothing of Halo 2's update runs");
    // A Halo 2 vehicle whose level build made it a record.
    let (eax, host) = under(Halo1, false, TagFormat::Halo2, RECORD | 0x00f4_0002);
    assert_eq!(eax, 1, "Halo 1's step ran on the made record");
    assert_eq!(host.handed.unwrap().0, [0.75, -0.25, 0.0], "driver input reaches the step");
    for (format, datum) in [(TagFormat::Halo2, 0x00f5_0001), (TagFormat::Halo3, 0x00f6_0001)] {
        let (_, host) = under(Halo1, false, format, datum);
        assert!(host.handed.is_none(), "{format:?}: Halo 2's update");
        under(Halo1, false, format, datum);
        assert_eq!(noted(datum), 1, "{format:?}: a vehicle lacking the record is a gap, noted once");
    }
}

#[test]
fn gameplay_halo_3_asks_for_halo_3s_behaviours_on_halo_2s_update() {
    use crate::movement::MovementModel::Halo3;
    use sim_tags::formats::TagFormat;
    let datum = RECORD | 0x00f7_0001;
    let (eax, host) = under_def(Halo3, false, TagFormat::Halo1, datum, refit());
    assert_eq!(eax, 1, "a Halo 1 vehicle runs Halo 1's step");
    assert!(host.handed.is_some() && host.behaviour.is_none());
    assert!(!listed(datum));
    for (format, datum) in [(TagFormat::Halo3, 0x00f8_0001), (TagFormat::Halo2, 0x00f8_0002)] {
        let (_, host) = under(Halo3, false, format, datum);
        assert!(host.handed.is_none(), "{format:?}");
        // The behaviours run only on Halo 3's data (VehicleBehaviours::for_vehicle).
        assert_eq!(host.behaviour, Some(Halo3), "{format:?}");
        assert!(!listed(datum), "{format:?}");
    }
}

#[test]
fn its_own_game_runs_each_vehicle_by_its_format() {
    use crate::movement::MovementModel::{Halo1, Halo2, Halo3};
    use sim_tags::formats::TagFormat;
    let (eax, host) = under(Halo2, true, TagFormat::Halo1, RECORD | 0x00f9_0001);
    assert_eq!(eax, 1, "a Halo 1 vehicle runs Halo 1's step");
    assert!(host.handed.is_some());
    let (_, host) = under(Halo1, true, TagFormat::Halo3, 0x00fa_0001);
    assert_eq!(host.behaviour, Some(Halo3), "a Halo 3 vehicle asks for Halo 3's behaviours");
    let (_, host) = under(Halo3, true, TagFormat::Halo2, 0x00fb_0001);
    assert!(host.handed.is_none());
    assert_eq!(host.behaviour, Some(Halo2), "a Halo 2 vehicle is Halo 2's");
}

#[test]
fn a_parented_vehicle_is_reattached_and_nothing_else_moves() {
    let mut body = vehicle();
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    body.set_field(ObjectCore::PARENT, Datum(0x8002_0003));
    body.set_field(LATCH, 1);
    let mut host = Fake { definition: definition(2, 0), center_of_mass_eax: 0x1234_5600, ..Default::default() };
    let eax = run(&mut host, &mut body);
    assert_eq!(
        host.calls,
        ["reattach", "post_state", "unit_actions", "unit_animation [9, 9, 0]", "b9ef0"]
    );
    // `f0645 push ebp` comes before the two stores of the name, so they
    // land on the request's words `+0` and `+4`; its bytes `+8` and `+9`,
    // which `111650` passes to `1103a0` and `10eef0`, are zero.
    // The four links are cleared, the callee's `eax` keeps its high bytes
    // and `al` is the OR of the three answers.
    assert_eq!(body.part_field(VehiclePart::LINK_A), u32::MAX);
    assert_eq!(body.part_field(VehiclePart::LINK_D), u32::MAX);
    assert_eq!(eax, 0x1234_5600);
}

#[test]
fn an_unlatched_ground_vehicle_runs_the_physics_and_the_mean() {
    let mut body = vehicle();
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    body.set_field(LATCH, 0);
    let mut host = Fake {
        definition: Definition { kind: 3, contacts: 2, speed: 10.0, ..definition(3, 0) },
        floats: vec![1.0, 4.0],
        gather: true,
        ..Default::default()
    };
    run(&mut host, &mut body);
    assert_eq!(
        host.calls[..10],
        [
            "attach",
            "ef870",
            "contacts_reset",
            "root_velocity",
            "gather",
            "physics 3 0.75",
            "f6010",
            "f6670 1",
            "f6bd0",
            "post_state"
        ]
    );
    assert_eq!(body.part_field(VehiclePart::CONTACT_MEAN), 2.5);
    assert_eq!(body.field(WOKEN), 100);
}

#[test]
fn a_type_three_vehicle_over_a_structure_asks_pow_and_the_pull() {
    let mut body = vehicle();
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    body.set_part_field(VehiclePart::PULL, 1.0);
    let mut host = Fake {
        definition: Definition { kind: 3, contacts: 0, ..definition(3, 0) },
        structure: Structure { top: 0.0, bottom: 0.0, radius: 1.0, point: [3.0, 0.0, 0.0] },
        gather: true,
        ..Default::default()
    };
    run(&mut host, &mut body);
    let pow = host.calls.iter().position(|c| c.starts_with("pow")).expect("pow");
    assert_eq!(host.calls[pow], "pow 0.5 0.25");
    let k = (3.0f32 - 1.0) / 3.0 * (0.25 * 2.0);
    assert_eq!(host.calls[pow + 2], format!("pull {:?}", [3.0 * k, 0.0, 0.0f32]));
}

#[test]
fn the_early_mover_runs_when_latched_and_the_mover_byte_is_set() {
    let mut body = vehicle();
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    body.set_field(LATCH, 1);
    body.set_field(ObjectCore::PHYSICS, 0x0002_0005);
    body.set_part_field(VehiclePart::MOVER, 1);
    let mut host = Fake { definition: Definition { address: 0x6000, ..definition(2, 0) }, ..Default::default() };
    run(&mut host, &mut body);
    assert_eq!(
        host.calls[..8],
        ["attach", "ef870", "efb60", "mover 0x7005 0x62ac", "node_matrix", "mover_apply 5", "f6670 0", "ba3d0"]
    );
}

#[test]
fn the_ramp_rises_to_one_and_falls_to_zero() {
    let mut body = vehicle();
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    body.set_field(LATCH, 1);
    body.set_part_field(VehiclePart::MODE, 1);
    body.set_part_field(VehiclePart::RAMP, 0.9);
    let mut host = Fake { definition: Definition { ramp_rate: 1.0, ..definition(2, 0) }, ..Default::default() };
    run(&mut host, &mut body);
    assert_eq!(body.part_field(VehiclePart::RAMP), 1.0);
    assert_ne!(body.part_field(VehiclePart::FLAGS) & 0x80_0000, 0);
    body.set_part_field(VehiclePart::MODE, 0);
    body.set_part_field(VehiclePart::RAMP, 0.1);
    run(&mut host, &mut body);
    assert_eq!(body.part_field(VehiclePart::RAMP), 0.0);
    assert_eq!(body.part_field(VehiclePart::FLAGS) & 0x80_0000, 0);
}

#[test]
fn the_state_bits_follow_the_speed_test() {
    let mut body = vehicle();
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    body.set_field(LATCH, 1);
    // A latched component: the vehicle is not its own root, so nothing
    // else sets the result byte.
    body.set_field(ObjectCore::PHYSICS, 1);
    body.set_part_field(VehiclePart::SPEED, -5.0);
    let mut host = Fake { definition: Definition { speed: 2.0, ..definition(2, 0) }, ..Default::default() };
    let eax = run(&mut host, &mut body);
    assert!(host.calls.contains(&"ba7f0 0xffffffff".to_string()));
    assert_eq!(body.part_field(VehiclePart::STATE) & 3, 1);
    // `f057a..f05be`: the new bits are not a change of the result byte.
    assert_eq!(eax & 0xff, 0, "{:?}", host.calls);
    // The bit is set now: the same speed changes nothing.
    host.calls.clear();
    run(&mut host, &mut body);
    assert!(!host.calls.iter().any(|c| c.starts_with("ba7f0")));
    // Bit 5 selects bit 1, and the flagged blocks come out of the mask.
    body.set_part_field(VehiclePart::STATE, 0x20);
    host.definition.blocks = vec![Block { flags: 0x10, id: 3 }, Block { flags: 0, id: 4 }, Block { flags: 0x10, id: NONE }];
    host.calls.clear();
    run(&mut host, &mut body);
    assert!(host.calls.contains(&format!("ba7f0 {:#x}", !(1u32 << 3))));
    assert_eq!(body.part_field(VehiclePart::STATE), 0x22);
}

#[test]
#[should_panic(expected = "vehicle: the animation manager offset")]
fn a_missing_animation_manager_is_a_named_panic() {
    let mut body = vehicle();
    body.set_field(ObjectCore::ANIMATION_MANAGER, -1);
    let mut host = Fake { definition: definition(6, 0), post: true, ..Default::default() };
    run(&mut host, &mut body);
}

#[test]
fn the_wake_follows_the_post_state_and_the_manager() {
    let mut body = vehicle();
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0);
    body.set_field(ObjectCore::PHYSICS, 1);
    body.set_field(LATCH, 1);
    let mut host = Fake { definition: definition(6, 0), post: true, ..Default::default() };
    run(&mut host, &mut body);
    assert!(!host.calls.contains(&"wake_for_post".to_string()), "an idle manager and no isolated root: no wake");
    // Another name wakes it.
    body.body[0x440 + 0x7c..][..4].copy_from_slice(&8u32.to_le_bytes());
    host.calls.clear();
    run(&mut host, &mut body);
    assert!(host.calls.contains(&"wake_for_post".to_string()));
    // Unposted and isolated wakes too.
    let mut body = vehicle();
    body.set_field(LATCH, 0);
    let mut host = Fake { definition: definition(6, 0), post: false, ..Default::default() };
    run(&mut host, &mut body);
    assert!(host.calls.contains(&"wake_for_post".to_string()));
}

#[test]
fn the_biped_children_get_their_record_and_apply_it() {
    let mut body = vehicle();
    body.set_field(ObjectCore::PHYSICS_FLAGS, 0x40);
    body.set_field(LATCH, 1);
    body.set_field(ObjectCore::FIRST_CHILD, Datum(0x8004_0004));
    let mut host = Fake {
        definition: Definition { flags_1ec: 0x40, ..definition(2, 0) },
        matg: Matg { link: 0x55, floor: 1.0 },
        vector: [0.0, 0.0, -2.0],
        child: Some(Child { kind: 0, damage: 0, next: Datum::NONE }),
        ..Default::default()
    };
    run(&mut host, &mut body);
    assert!(host.calls.contains(&"child_record 0x55".to_string()));
    assert!(host.calls.contains(&"child_apply 0x80040004".to_string()));
    // A vehicle above the floor leaves its children.
    host.calls.clear();
    host.vector = [0.0, 0.0, 2.0];
    run(&mut host, &mut body);
    assert!(!host.calls.iter().any(|c| c.starts_with("child_")));
}

/// A registered step that reads the vehicle's body and its driver's
/// control and leaves the body a unit higher, moving at the throttle.
struct Lift;

impl crate::steps::MovementStep for Lift {
    fn model(&self) -> crate::movement::MovementModel {
        crate::movement::MovementModel::Halo1
    }
    fn serves(&self, _: crate::movement::Kind) -> bool {
        true
    }
    fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
        true
    }
    fn claims_vehicle(&self, _: u32, _: &mut dyn crate::steps::StepHost) -> bool {
        true
    }
    fn step(&self, _: crate::movement::Kind, object: u32, host: &mut dyn crate::steps::StepHost) -> crate::steps::Step {
        let (Some(mut b), Some(c)) = (host.body(object), host.control(object)) else {
            return crate::steps::Step::Unported("no body or control");
        };
        assert_eq!(host.definition(object), Some(0x00e1_0001), "the definition's datum");
        b.position[2] += if c.crouch { -1.0 } else { 1.0 };
        b.velocity = c.throttle;
        b.angular = [0.0, 0.0, if c.jump { 0.5 } else { 0.25 }];
        host.set_body(object, &b);
        crate::steps::Step::Ran
    }
}

#[test]
fn a_registered_step_reads_the_body_and_control_and_its_body_is_placed() {
    let mut steps = crate::steps::MovementSteps::default();
    steps.register(std::sync::Arc::new(Lift));
    let mut body = vehicle();
    body.set_field(ObjectCore::DEFINITION, Datum(0x00e1_0001));
    body.set_field(ObjectCore::POSITION, [1.0, 2.0, 3.0]);
    body.set_field(ObjectCore::FORWARD, [1.0, 0.0, 0.0]);
    body.set_field(ObjectCore::UP, [0.0, 0.0, 1.0]);
    body.set_unit_field(crate::UnitPart::THROTTLE, [0.5, -0.25, 0.0]);
    body.set_unit_field(crate::UnitPart::CONTROL_FLAGS, 1 << 1);
    let mut host = Fake {
        definition: definition(6, 0),
        model: crate::movement::MovementModel::Halo1,
        steps: Some(std::sync::Arc::new(steps)),
        ..Default::default()
    };
    assert_eq!(run(&mut host, &mut body), 1, "a step that ran answers 1");
    assert_eq!(host.calls, ["step_velocity"], "nothing of Halo 2's update runs");
    assert_eq!(body.field(ObjectCore::POSITION), [1.0, 2.0, 4.0]);
    assert_eq!(host.handed, Some(([0.5, -0.25, 0.0], [0.0, 0.0, 0.5])));

    // Recorded descent holds action 0 without setting the biped flag.
    host.format = sim_tags::formats::TagFormat::Halo1;
    host.model = crate::movement::MovementModel::Halo2;
    body.set_unit_field(crate::UnitPart::FLAGS, 1 << 22);
    body.set_unit_field(crate::UnitPart::CONTROL_FLAGS, 1);
    assert_eq!(run(&mut host, &mut body), 1);
    assert_eq!(body.field(ObjectCore::POSITION)[2], 3.0);
    assert_eq!(host.handed.unwrap().1[2], 0.25);
    body.set_unit_field(crate::UnitPart::CONTROL_FLAGS, 0);
    run(&mut host, &mut body);
    assert_eq!(body.field(ObjectCore::POSITION)[2], 4.0);
}

/// A registered step that emits `events` (and, with `thrusters`, an effect
/// at each marker the host answers for them) and leaves the body as it is.
struct Emit {
    events: Vec<StepEvent>,
    thrusters: bool,
}

impl crate::steps::MovementStep for Emit {
    fn model(&self) -> crate::movement::MovementModel {
        crate::movement::MovementModel::Halo1
    }
    fn serves(&self, _: crate::movement::Kind) -> bool {
        true
    }
    fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
        true
    }
    fn claims_vehicle(&self, _: u32, _: &mut dyn crate::steps::StepHost) -> bool {
        true
    }
    fn step(&self, _: crate::movement::Kind, object: u32, host: &mut dyn crate::steps::StepHost) -> crate::steps::Step {
        for e in &self.events {
            host.event(object, e);
        }
        if self.thrusters {
            for m in host.markers(object, "hover thrusters").unwrap_or_default() {
                host.event(object, &StepEvent::Effect { position: m.position, forward: m.forward, normal: [0.0, 0.0, 1.0], scale: 0.5 });
            }
        }
        crate::steps::Step::Ran
    }
}

/// `body` stepped once by [`Emit`] on `host`; the update's `eax`.
fn emit(host: &mut Fake, body: &mut ObjectRecord, events: Vec<StepEvent>, thrusters: bool) -> u32 {
    let mut steps = crate::steps::MovementSteps::default();
    steps.register(std::sync::Arc::new(Emit { events, thrusters }));
    host.model = crate::movement::MovementModel::Halo1;
    host.steps = Some(std::sync::Arc::new(steps));
    run(host, body)
}

#[test]
fn a_registered_steps_sounds_damage_and_effects_reach_the_host() {
    let mut body = vehicle();
    let mut host = Fake { definition: definition(2, 0), ..Default::default() };
    let events = vec![
        StepEvent::Sound { sound: StepSound::Suspension, scale: 0.25 },
        StepEvent::Sound { sound: StepSound::Crash, scale: 1.0 },
        StepEvent::CollisionDamage { scale: 0.5 },
        StepEvent::MaterialEffect {
            point: 2,
            material: Some("dirt"),
            position: [1.0, 2.0, 3.0],
            direction: [0.0, 0.0, 1.0],
            scale: 0.75,
            wheel: Some(1),
            slip: 0.5,
            speed: 6.0,
            metallic: true,
        },
        StepEvent::Effect { position: [4.0, 5.0, 6.0], forward: [1.0, 0.0, 0.0], normal: [-1.0, 0.0, 0.0], scale: 0.125 },
    ];
    assert_eq!(emit(&mut host, &mut body, events, false), 1, "a step that ran answers 1");
    assert_eq!(
        host.calls,
        [
            "step_sound Suspension 0.25",
            "step_sound Crash 1",
            "step_collision_damage 0.5",
            "step_material_effect 2 Some(\"dirt\") [1.0, 2.0, 3.0] [0.0, 0.0, 1.0] 0.75 Some(1) 0.5 6 true",
            "step_effect [4.0, 5.0, 6.0] [1.0, 0.0, 0.0] [-1.0, 0.0, 0.0] 0.125",
        ],
        "in the order emitted, and nothing of Halo 2's update"
    );
    assert_eq!(host.contacts_ended, 1, "the contacts end once, after the events");
}

#[test]
fn a_registered_steps_markers_are_the_hosts() {
    let mut body = vehicle();
    let marker = Marker { position: [1.0, 0.0, 0.5], forward: [0.0, 0.0, -1.0] };
    let mut host = Fake { definition: definition(4, 0), markers: vec![marker; 2], ..Default::default() };
    emit(&mut host, &mut body, Vec::new(), true);
    assert_eq!(
        host.calls,
        [
            "step_markers hover thrusters",
            "step_effect [1.0, 0.0, 0.5] [0.0, 0.0, -1.0] [0.0, 0.0, 1.0] 0.5",
            "step_effect [1.0, 0.0, 0.5] [0.0, 0.0, -1.0] [0.0, 0.0, 1.0] 0.5",
        ]
    );
}

#[test]
fn a_registered_steps_riders_take_the_globals_falling_damage() {
    let mut body = vehicle();
    body.set_field(ObjectCore::FIRST_CHILD, Datum(0x8004_0004));
    let mut host = Fake {
        definition: definition(2, 0),
        matg: Matg { link: 0x55, floor: 1.0 },
        child: Some(Child { kind: 0, damage: 0, next: Datum::NONE }),
        ..Default::default()
    };
    emit(&mut host, &mut body, vec![StepEvent::RiderDamage], false);
    // The step made the fall test: no velocity is read.
    assert_eq!(host.calls, ["child_record 0x55", "child_apply 0x80040004"]);
    // A child that is no biped, or one flagged at `+10a` bit 7, is left.
    for child in [Child { kind: 1, damage: 0, next: Datum::NONE }, Child { kind: 0, damage: 0x80, next: Datum::NONE }] {
        host.calls.clear();
        host.child = Some(child);
        emit(&mut host, &mut body, vec![StepEvent::RiderDamage], false);
        assert!(host.calls.is_empty(), "{:?}", host.calls);
    }
}

#[test]
fn a_registered_steps_blur_goes_through_the_state_bits() {
    let mut body = vehicle();
    let mut host = Fake { definition: definition(2, 0), ..Default::default() };
    emit(&mut host, &mut body, vec![StepEvent::Blur { on: true }], false);
    assert_eq!(host.calls, ["ba7f0 0xffffffff"]);
    assert_eq!(body.part_field(VehiclePart::STATE) & 3, 1);
    // On again: the bit is set already, so nothing is called.
    host.calls.clear();
    emit(&mut host, &mut body, vec![StepEvent::Blur { on: true }], false);
    assert!(host.calls.is_empty(), "{:?}", host.calls);
    emit(&mut host, &mut body, vec![StepEvent::Blur { on: false }], false);
    assert_eq!(host.calls, ["ba7f0 0x0"]);
    assert_eq!(body.part_field(VehiclePart::STATE) & 3, 0);
}

#[test]
fn a_registered_steps_animation_runs_the_updates_tail_last() {
    let mut body = vehicle();
    // Not its own root and an idle manager: no wake.
    body.set_field(ObjectCore::PHYSICS, 1);
    body.set_field(LATCH, 1);
    let mut host = Fake { definition: definition(2, 0), post: true, center_of_mass_eax: 0x1234_5600, ..Default::default() };
    let eax = emit(&mut host, &mut body, vec![StepEvent::Animate, StepEvent::Blur { on: true }], false);
    assert_eq!(
        host.calls,
        ["ba7f0 0xffffffff", "post_state", "unit_actions", "unit_animation [9, 9, 0]", "b9ef0"],
        "the blur first, then the tail once"
    );
    assert_eq!(body.part_field(VehiclePart::LINK_A), u32::MAX);
    assert_eq!(eax, 0x1234_5601, "b9ef0's high bytes, and al 1 as the step ran");
}

#[test]
fn a_registered_steps_pose_is_the_words_the_vehicle_pose_reads() {
    let mut body = vehicle();
    let mut host = Fake { definition: Definition { engine_top: 8.0, ..definition(2, 0) }, ..Default::default() };
    let pose = StepEvent::Pose {
        steering: 0.25,
        speed: 2.0,
        slide: -0.5,
        thrust: 0.5,
        brake: 0.125,
        treads: [0.75, 1.5],
        hover: 0.375,
        flight: 0.625,
        engine: 0.25,
        gear: 0,
        suspension: vec![0, 0x80, 0xff],
    };
    emit(&mut host, &mut body, vec![pose], false);
    assert!(host.calls.is_empty(), "{:?}", host.calls);
    assert_eq!(body.part_field(VehiclePart::STEER), 0.25);
    assert_eq!(body.part_field(VehiclePart::SPEED), 2.0);
    assert_eq!(body.part_field(VehiclePart::FRONT_WHEEL_TRAVEL), 0.5);
    assert_eq!(body.part_field(VehiclePart::BACK_WHEEL_TRAVEL), 0.125);
    assert_eq!(body.part_field(VehiclePart::TREADS), [0.75, 1.5]);
    assert_eq!(body.part_field(VehiclePart::INPUT_358), -0.5);
    assert_eq!(body.part_field(VehiclePart::INPUT_370), 0.375);
    assert_eq!(body.part_field(VehiclePart::INPUT_374), 0.625);
    // The engine's share of the definition's top angular velocity.
    assert_eq!(body.part_field(VehiclePart::INPUT_378), 2.0);
    assert_eq!(body.part_field(VehiclePart::GEAR), 0);
    assert_eq!(&body.body[0x368..0x370], [0.75f32.to_le_bytes(), 1.5f32.to_le_bytes()].concat());
    assert_eq!(&body.body[0x398..0x39c], &[0, 0x80, 0xff, 0]);
}

#[test]
fn the_mover_is_the_last_engine_noted_for_the_object() {
    use crate::movement::MovementModel;
    let object = 0xe7b2_0c41;
    assert_eq!(mover(object), None);
    note_mover(object, 40, MovementModel::Halo1);
    note_mover(object, 41, MovementModel::Halo2);
    assert_eq!(mover(object), Some((41, MovementModel::Halo2)));
}

/// A step's seat power is Halo 2's ramp for a powered seat, else whether
/// the seat is held: an empty vehicle's is 0.
#[test]
fn seat_power_is_the_ramp_or_whether_the_seat_is_held() {
    assert_eq!(seat_power([0.25, 0.5], [true, true], 2), [0.25, 0.5]);
    assert_eq!(seat_power([0.25, 0.5], [true, true], 1), [0.25, 1.0]);
    assert_eq!(seat_power([0.25, 0.5], [false, false], 0), [0.0, 0.0]);
    assert_eq!(seat_power([0.0, 0.0], [true, false], 0), [1.0, 0.0]);
}
